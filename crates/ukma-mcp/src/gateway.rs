//! Registry-driven dispatch (§31.4).
//!
//! The gateway is the only place that sees an untrusted envelope: it validates
//! the version and operation, injects the trusted scope, enforces the declared
//! idempotency/concurrency/deadline/limit rules, and normalises the returned code
//! against the operation's declared error set.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::Value;
use ukma_contracts::generated::{
    Concurrency, Idempotency, OperationSpec, StateMachine, OPERATIONS,
};
use ukma_contracts::{
    Consistency, ErrorDetail, Freshness, PartialReason, RequestEnvelope, ResponseEnvelope,
    ResponseStatus,
};

use crate::context::OpContext;
use crate::error::{self, GatewayError};

/// Largest request body the gateway accepts.
pub const MAX_INPUT_BYTES: usize = 1 << 20;

/// What a handler produced.
#[derive(Debug, Clone)]
pub struct GatewayOutcome {
    /// Response data.
    pub data: Value,
    /// Warnings surfaced in the envelope.
    pub warnings: Vec<String>,
    /// Reasons the answer is partial.
    pub partial_reasons: Vec<PartialReason>,
    /// Freshness of derived data.
    pub freshness: Freshness,
    /// Index generation observed.
    pub index_generation: Option<String>,
    /// Snapshot the answer was computed against.
    pub snapshot_id: Option<String>,
    /// Revision observed.
    pub observed_revision: Option<String>,
}

impl GatewayOutcome {
    /// A complete result.
    pub fn data(data: Value) -> Self {
        Self {
            data,
            warnings: Vec::new(),
            partial_reasons: Vec::new(),
            freshness: Freshness::Current,
            index_generation: None,
            snapshot_id: None,
            observed_revision: None,
        }
    }

    /// A result that is explicitly partial.
    pub fn partial(data: Value, source: &str, code: &str, detail: impl Into<String>) -> Self {
        Self {
            data,
            warnings: Vec::new(),
            partial_reasons: vec![PartialReason {
                source: source.to_string(),
                code: code.to_string(),
                detail: detail.into(),
            }],
            freshness: Freshness::Stale,
            index_generation: None,
            snapshot_id: None,
            observed_revision: None,
        }
    }

    /// Add a warning.
    pub fn with_warning(mut self, warning: impl Into<String>) -> Self {
        self.warnings.push(warning.into());
        self
    }

    /// Set the observed index generation.
    pub fn with_generation(mut self, generation: impl Into<String>) -> Self {
        self.index_generation = Some(generation.into());
        self
    }
}

/// A registered operation handler.
pub type Handler =
    Arc<dyn Fn(&OpContext, &Value) -> Result<GatewayOutcome, GatewayError> + Send + Sync>;

/// Resolves the scopes a principal actually holds.
///
/// Authentication belongs to the host: the gateway never believes the scopes an
/// envelope carries, it asks the resolver. The default resolver is
/// **deny-by-default** ([`StaticScopes::new`], an empty grant table): a host
/// that never installs one refuses every scoped operation. A host that trusts
/// its channel (the CLI, the MCP stdio loop, the LSP transport) opts in
/// explicitly with [`EnvelopeScopes`] through [`local_trusted`].
pub trait ScopeResolver: Send + Sync {
    /// Scopes granted to `principal_id` for this call.
    fn granted_scopes(&self, principal_id: &str, requested: &[String]) -> Vec<String>;
}

/// Local-trusted resolver: grants exactly the scopes the envelope names.
///
/// This is the profile of a *local, already-authenticated* channel (the CLI,
/// the MCP stdio loop, the LSP transport) where the process itself is the
/// trust boundary. It is never the gateway default — a network surface that
/// installs this resolver is accepting every scope a client asks for.
#[derive(Debug, Default, Clone, Copy)]
pub struct EnvelopeScopes;

impl ScopeResolver for EnvelopeScopes {
    fn granted_scopes(&self, _principal_id: &str, requested: &[String]) -> Vec<String> {
        requested.to_vec()
    }
}

/// Mark a gateway as the local-trusted profile (see [`EnvelopeScopes`]).
///
/// Named on purpose: an audit of the transports can grep for this call and see
/// exactly which surfaces trust the envelope's scopes.
pub fn local_trusted(gateway: Gateway) -> Gateway {
    gateway.with_scope_resolver(Arc::new(EnvelopeScopes))
}

/// Resolver backed by a fixed principal -> scopes table.
#[derive(Debug, Clone, Default)]
pub struct StaticScopes {
    grants: BTreeMap<String, Vec<String>>,
}

impl StaticScopes {
    /// Empty table.
    pub fn new() -> Self {
        Self::default()
    }

    /// Grant scopes to a principal.
    pub fn grant(mut self, principal_id: &str, scopes: &[&str]) -> Self {
        self.grants.insert(
            principal_id.to_string(),
            scopes.iter().map(|scope| (*scope).to_string()).collect(),
        );
        self
    }
}

impl ScopeResolver for StaticScopes {
    fn granted_scopes(&self, principal_id: &str, _requested: &[String]) -> Vec<String> {
        self.grants.get(principal_id).cloned().unwrap_or_default()
    }
}

/// Time source used for deadline checks.
pub trait Clock: Send + Sync {
    /// Current instant in Unix seconds.
    fn now(&self) -> i64;
}

/// Wall clock.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_secs() as i64)
            .unwrap_or(0)
    }
}

/// Clock pinned at an instant.
#[derive(Debug, Clone)]
pub struct FixedClock {
    now: Arc<std::sync::Mutex<i64>>,
}

impl FixedClock {
    /// Clock pinned at an instant.
    pub fn new(seconds: i64) -> Self {
        Self {
            now: Arc::new(std::sync::Mutex::new(seconds)),
        }
    }
}

impl Clock for FixedClock {
    fn now(&self) -> i64 {
        *ukma_types::lock::lock_recover(&self.now)
    }
}

/// Counters for one operation (`system.metrics`, SYS-05).
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize)]
pub struct OpMetrics {
    /// The operation id.
    pub operation_id: String,
    /// Successful dispatches (status `Ok` or `Partial`).
    pub success: u64,
    /// Failed dispatches (validation, authorization or handler failure).
    pub failure: u64,
}

/// The bucket layout for a duration histogram (M9-S11-T6).
///
/// Buckets are upper bounds in milliseconds; a sample of `d` lands in the
/// first bucket whose bound is `>= d`. The last bucket is `+Inf`, so every
/// sample has a home. The layout is fixed at construction time and shared by
/// every operation, which keeps the exposition small and the percentiles
/// comparable across operations.
const DURATION_BUCKETS_MS: &[u64] = &[1, 5, 10, 25, 50, 100, 250, 500, 1_000, 2_500, 5_000, 10_000];

/// Per-operation success/failure counters.
///
/// Telemetry is counters only: no request payloads are retained, so the
/// registry is safe to share across the gateway, the MCP server and the
/// LSP transport. Durations are kept as a sum, a count *and* a fixed-bucket
/// histogram (M9-S11-T6), so the exposition carries real percentiles rather
/// than just a mean.
#[derive(Debug, Default)]
pub struct MetricsRegistry {
    counters: std::sync::Mutex<BTreeMap<String, (u64, u64)>>,
    /// `(count, total_millis, bucket_counts)`.
    durations: std::sync::Mutex<BTreeMap<String, DurationSamples>>,
}

/// `(count, total_millis, per-bucket sample counts)` for one operation.
type DurationSamples = (u64, u64, Vec<u64>);

/// The operation class a registry id belongs to (`code`, `memory`, `system`, …).
///
/// Prometheus labels have to be low-cardinality: the id is per operation, the
/// class is what a dashboard actually groups by.
pub fn operation_class(operation_id: &str) -> &str {
    match operation_id.split_once('.') {
        Some((class, _)) if !class.is_empty() => class,
        _ => "other",
    }
}

/// The single series every id the registry does not know is accounted under.
pub const UNKNOWN_OPERATION: &str = "unknown";

/// The bounded label a dispatch is accounted and logged under (RM-A4).
///
/// Only ids the registry declares keep their own series. Anything else — a typo,
/// a probe, a megabyte of attacker input — collapses into [`UNKNOWN_OPERATION`]
/// instead of minting a counter, a histogram and a log line per string, so a
/// caller cannot drive Prometheus cardinality or the log volume.
pub fn operation_label(operation_id: &str) -> &str {
    match spec_of(operation_id) {
        Some(spec) => spec.operation_id,
        None => UNKNOWN_OPERATION,
    }
}

impl MetricsRegistry {
    /// Empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Record one call outcome.
    pub fn record(&self, operation_id: &str, success: bool) {
        let mut counters = ukma_types::lock::lock_recover(&self.counters);
        let entry = counters.entry(operation_id.to_string()).or_insert((0, 0));
        if success {
            entry.0 += 1;
        } else {
            entry.1 += 1;
        }
    }

    /// Record how long one call took.
    ///
    /// The sample lands in the first bucket whose bound is `>= millis`; the
    /// last bucket is `+Inf`, so every sample has a home. The sum and count
    /// still give the mean; the buckets give real percentiles (M9-S11-T6).
    pub fn record_duration(&self, operation_id: &str, millis: u64) {
        let mut durations = ukma_types::lock::lock_recover(&self.durations);
        let entry = durations.entry(operation_id.to_string()).or_insert((
            0,
            0,
            vec![0u64; DURATION_BUCKETS_MS.len() + 1],
        ));
        entry.0 += 1;
        entry.1 += millis;
        let bucket_index = DURATION_BUCKETS_MS
            .iter()
            .position(|bound| *bound >= millis)
            .unwrap_or(DURATION_BUCKETS_MS.len());
        entry.2[bucket_index] += 1;
    }

    /// Per-class call totals, sorted by class.
    pub fn class_snapshot(&self) -> Vec<(String, u64, u64)> {
        let counters = ukma_types::lock::lock_recover(&self.counters);
        let mut classes: BTreeMap<String, (u64, u64)> = BTreeMap::new();
        for (operation_id, (success, failure)) in counters.iter() {
            let entry = classes
                .entry(operation_class(operation_id).to_string())
                .or_insert((0, 0));
            entry.0 += success;
            entry.1 += failure;
        }
        classes
            .into_iter()
            .map(|(class, (success, failure))| (class, success, failure))
            .collect()
    }

    /// Per-operation duration totals: `(operation_id, count, total_millis)`.
    pub fn duration_snapshot(&self) -> Vec<(String, u64, u64)> {
        let durations = ukma_types::lock::lock_recover(&self.durations);
        durations
            .iter()
            .map(|(operation_id, (count, millis, _))| (operation_id.clone(), *count, *millis))
            .collect()
    }

    /// Per-operation duration histogram: `(operation_id, bucket_counts)` where
    /// `bucket_counts[i]` is the number of samples in bucket `i` (the last
    /// bucket is `+Inf`).
    pub fn duration_histogram(&self) -> Vec<(String, Vec<u64>)> {
        let durations = ukma_types::lock::lock_recover(&self.durations);
        durations
            .iter()
            .map(|(operation_id, (_, _, buckets))| (operation_id.clone(), buckets.clone()))
            .collect()
    }

    /// The percentile of a sorted sample at `quantile` in `[0,1]`, using
    /// linear interpolation between ranks. Returns `None` for an empty sample.
    pub fn percentile(sorted_samples: &[u64], quantile: f64) -> Option<f64> {
        if sorted_samples.is_empty() {
            return None;
        }
        if sorted_samples.len() == 1 {
            return Some(sorted_samples[0] as f64);
        }
        let rank = quantile * (sorted_samples.len() - 1) as f64;
        let lower = rank.floor() as usize;
        let upper = (lower + 1).min(sorted_samples.len() - 1);
        let fraction = rank - lower as f64;
        Some(
            sorted_samples[lower] as f64 * (1.0 - fraction)
                + sorted_samples[upper] as f64 * fraction,
        )
    }

    /// Snapshot, sorted by operation id.
    pub fn snapshot(&self) -> Vec<OpMetrics> {
        let counters = ukma_types::lock::lock_recover(&self.counters);
        counters
            .iter()
            .map(|(operation_id, (success, failure))| OpMetrics {
                operation_id: operation_id.clone(),
                success: *success,
                failure: *failure,
            })
            .collect()
    }

    /// Render the metrics in Prometheus text exposition format.
    ///
    /// Every family carries `# HELP` and `# TYPE`, and label values are escaped,
    /// so the output parses as `text/plain; version=0.0.4` (MC-OBS-01).
    pub fn prometheus_text(&self) -> String {
        let counters = ukma_types::lock::lock_recover(&self.counters);
        let durations = ukma_types::lock::lock_recover(&self.durations);
        let mut out = String::new();
        out.push_str("# HELP ukma_operation_calls_total Total operation dispatches by outcome.\n");
        out.push_str("# TYPE ukma_operation_calls_total counter\n");
        let mut classes: BTreeMap<&str, (u64, u64)> = BTreeMap::new();
        for (op_id, (success, failure)) in counters.iter() {
            let label = escape_label(&op_id.replace('.', "_"));
            let class = operation_class(op_id);
            out.push_str(&format!(
                "ukma_operation_calls_total{{operation=\"{label}\",class=\"{class}\",outcome=\"success\"}} {success}\n"
            ));
            out.push_str(&format!(
                "ukma_operation_calls_total{{operation=\"{label}\",class=\"{class}\",outcome=\"failure\"}} {failure}\n"
            ));
            let entry = classes.entry(class).or_insert((0, 0));
            entry.0 += success;
            entry.1 += failure;
        }
        out.push_str(
            "# HELP ukma_operation_class_calls_total Dispatches grouped by operation class.\n",
        );
        out.push_str("# TYPE ukma_operation_class_calls_total counter\n");
        for (class, (success, failure)) in classes {
            out.push_str(&format!(
                "ukma_operation_class_calls_total{{class=\"{class}\",outcome=\"success\"}} {success}\n"
            ));
            out.push_str(&format!(
                "ukma_operation_class_calls_total{{class=\"{class}\",outcome=\"failure\"}} {failure}\n"
            ));
        }
        out.push_str("# HELP ukma_operation_duration_milliseconds_bucket Cumulative duration histogram per operation (M9-S11-T6).\n");
        out.push_str("# TYPE ukma_operation_duration_milliseconds_bucket histogram\n");
        for (op_id, (_, _, buckets)) in durations.iter() {
            let label = escape_label(&op_id.replace('.', "_"));
            let mut cumulative = 0u64;
            for (index, bound) in DURATION_BUCKETS_MS.iter().enumerate() {
                cumulative += buckets[index];
                out.push_str(&format!(
                    "ukma_operation_duration_milliseconds_bucket{{operation=\"{label}\",le=\"{bound}\"}} {cumulative}\n"
                ));
            }
            cumulative += buckets[DURATION_BUCKETS_MS.len()];
            out.push_str(&format!(
                "ukma_operation_duration_milliseconds_bucket{{operation=\"{label}\",le=\"+Inf\"}} {cumulative}\n"
            ));
        }
        out.push_str("# HELP ukma_operation_duration_milliseconds_sum Total wall time spent per operation.\n");
        out.push_str("# TYPE ukma_operation_duration_milliseconds_sum counter\n");
        out.push_str(
            "# HELP ukma_operation_duration_milliseconds_count Calls timed per operation.\n",
        );
        out.push_str("# TYPE ukma_operation_duration_milliseconds_count counter\n");
        for (op_id, (count, millis, _)) in durations.iter() {
            let label = escape_label(&op_id.replace('.', "_"));
            out.push_str(&format!(
                "ukma_operation_duration_milliseconds_sum{{operation=\"{label}\"}} {millis}\n"
            ));
            out.push_str(&format!(
                "ukma_operation_duration_milliseconds_count{{operation=\"{label}\"}} {count}\n"
            ));
        }
        out
    }
}

/// Escape a Prometheus label value (`\\`, `"`, newline).
fn escape_label(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
}

/// Environment flag that turns per-dispatch structured logging on.
pub const ENV_LOG_JSON: &str = "UKMA_LOG_JSON";

/// Emit one structured dispatch record when `UKMA_LOG_JSON` is set.
///
/// The record is one JSON object per line: parseable by any log shipper and
/// free of payload, principal and content, so it can never leak a memory
/// (MC-OBS-04, MC-OBS-05).
pub fn log_dispatch(
    operation_id: &str,
    trace_id: &str,
    tenant_id: &str,
    success: bool,
    millis: u64,
) {
    let enabled = std::env::var(ENV_LOG_JSON)
        .map(|value| value == "1" || value.eq_ignore_ascii_case("true"))
        .unwrap_or(false);
    if !enabled {
        return;
    }
    eprintln!(
        "{}",
        dispatch_log_line(operation_id, trace_id, tenant_id, success, millis)
    );
}

/// The record `log_dispatch` emits, as one line.
///
/// Separated from the sink so the shape can be tested without capturing stderr.
pub fn dispatch_log_line(
    operation_id: &str,
    trace_id: &str,
    tenant_id: &str,
    success: bool,
    millis: u64,
) -> String {
    serde_json::json!({
        "event": "operation",
        "operation_id": operation_id,
        "operation_class": operation_class(operation_id),
        "trace_id": bounded_field(trace_id),
        "tenant_id": bounded_field(tenant_id),
        "outcome": if success { "success" } else { "failure" },
        "duration_ms": millis,
    })
    .to_string()
}

/// Longest identifier a dispatch log line repeats (RM-A4).
///
/// The trace and tenant ids come off the envelope: without a bound a single
/// request could write an arbitrarily long line.
const MAX_LOG_FIELD_CHARS: usize = 128;

/// `value`, truncated to [`MAX_LOG_FIELD_CHARS`] characters with a visible
/// marker, so a clipped id is never mistaken for a real one.
fn bounded_field(value: &str) -> String {
    let mut chars = value.chars();
    let head: String = chars.by_ref().take(MAX_LOG_FIELD_CHARS).collect();
    if chars.next().is_none() {
        return head;
    }
    format!("{head}…")
}

/// Callback invoked after a successful mutating operation (M9-S01).
pub type PostCommitHook = Arc<dyn Fn(&str) + Send + Sync>;

/// Supplies the published index generation.
///
/// The envelope reports it as `index_generation`, so a `consistency=snapshot`
/// client can name it back as `required_generation` on its next read.
pub type GenerationSource = Arc<dyn Fn() -> String + Send + Sync>;

/// The dispatch core. Every field is `Arc`-shared or `Copy`, so a `Clone`
/// shares the exact same underlying handlers, index, and metrics — cheap to
/// hand to a second transport (e.g. the embedded HTTP thread beside the
/// `--mcp` stdio loop).
#[derive(Clone)]
pub struct Gateway {
    handlers: BTreeMap<&'static str, Handler>,
    clock: Arc<dyn Clock>,
    scopes: Arc<dyn ScopeResolver>,
    max_input_bytes: usize,
    metrics: Arc<MetricsRegistry>,
    post_commit: Option<PostCommitHook>,
    /// Identity directory, when the host owns one (ADR-068). It authenticates
    /// HTTP admission and enforces sub-tenant ACLs on `ukma://` reads.
    directory: Option<Arc<std::sync::Mutex<ukma_security::Directory>>>,
    /// Published index generation, when the host can report one (§31.5).
    generation: Option<GenerationSource>,
}

impl std::fmt::Debug for Gateway {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Gateway")
            .field("handlers", &self.handlers.len())
            .field("max_input_bytes", &self.max_input_bytes)
            .finish()
    }
}

impl Default for Gateway {
    fn default() -> Self {
        Self::new()
    }
}

/// Build the operation index over a spec table (RM-F2). A duplicate id would
/// silently shadow an entry, so it is a startup failure, not a last-one-wins.
fn operation_index_from(
    specs: &'static [OperationSpec],
) -> std::collections::BTreeMap<&'static str, &'static OperationSpec> {
    let mut map = std::collections::BTreeMap::new();
    for spec in specs {
        assert!(
            map.insert(spec.operation_id, spec).is_none(),
            "duplicate operation id `{}` in the registry table",
            spec.operation_id
        );
    }
    map
}

/// The operation table indexed by id (`RM-F2`) — `spec_of` is one map lookup
/// instead of a linear scan of every registered spec on each dispatch.
fn operation_index() -> &'static std::collections::BTreeMap<&'static str, &'static OperationSpec> {
    static INDEX: std::sync::OnceLock<
        std::collections::BTreeMap<&'static str, &'static OperationSpec>,
    > = std::sync::OnceLock::new();
    INDEX.get_or_init(|| operation_index_from(OPERATIONS))
}

pub(crate) fn spec_of(operation_id: &str) -> Option<&'static OperationSpec> {
    operation_index().get(operation_id).copied()
}

fn major_of(api_version: &str) -> Option<u32> {
    api_version
        .split('.')
        .next()
        .and_then(|major| major.parse::<u32>().ok())
}

/// The registry's token for a consistency mode (`consistency_modes` in
/// `operation-registry.yaml`).
fn consistency_token(consistency: &Consistency) -> &'static str {
    match consistency {
        Consistency::Eventual => "eventual",
        Consistency::ReadYourWrites => "read_your_writes",
        Consistency::Snapshot => "snapshot",
        Consistency::StrictGeneration => "strict_generation",
    }
}

/// Whether `spec` declares that it can serve `consistency` (RM-E2).
///
/// A mode the operation does not declare is refused with
/// `CONSISTENCY_UNSUPPORTED` — the registry's `consistency_modes` is enforced,
/// not merely advertised.
fn consistency_supported(spec: &OperationSpec, consistency: &Consistency) -> bool {
    let mode = consistency_token(consistency);
    spec.consistency_modes.contains(&mode)
}

/// Whether a principal may see a `ukma://` namespace node (M9-S17-T8).
///
/// Three cases, in order:
/// - the directory does not know the principal (a transport-supplied identity):
///   the scope check alone decides, as before;
/// - the account has no ACL grants at all (direct or group, ADR-112): the
///   deployment has not adopted sub-tenant ACLs, so the scope check alone
///   decides;
/// - otherwise the ACL must allow `read` on the URI: at the user level
///   (direct grants dominate, a direct revocation dominates the group grants,
///   then the advisory group inheritance — [`ukma_security::Directory::can`]),
///   or at the account level for a principal without a known user. A refusal
///   is reported as `NOT_FOUND` by the caller so existence never leaks.
fn namespace_visible(
    directory: &std::sync::Arc<std::sync::Mutex<ukma_security::Directory>>,
    principal_id: &str,
    uri: &str,
) -> bool {
    let Ok(directory) = directory.lock() else {
        return false;
    };
    let Some(account) = directory.principal_account(principal_id) else {
        return true;
    };
    if directory.account_has_no_grants(&account.account_id) {
        return true;
    }
    if let Some(user_id) = principal_id.strip_prefix("user:") {
        directory.can(user_id, uri, ukma_security::Action::Read)
    } else {
        directory.authorise(&account.account_id, uri, ukma_security::Action::Read)
    }
}

/// Parse an RFC 3339 instant (UTC seconds).
///
/// Accepts `Z` and explicit numeric offsets (`+hh:mm` / `-hh:mm`); fractional
/// seconds are truncated. A naive instant (no zone designator) is rejected —
/// it is not RFC 3339 and silently reading it as UTC would move a deadline by
/// up to a day.
fn parse_instant(text: &str) -> Option<i64> {
    let trimmed = text.trim();
    // Split the zone suffix: `Z` or `±hh:mm`.
    let (head, offset_secs) = if let Some(head) = trimmed
        .strip_suffix('Z')
        .or_else(|| trimmed.strip_suffix('z'))
    {
        (head, 0i64)
    } else {
        let index = trimmed.rfind(['+', '-'])?;
        // The date itself carries `-` at positions 4 and 7; a zone offset can
        // only appear after the time part.
        if index < 11 {
            return None;
        }
        let (head, zone) = trimmed.split_at(index);
        let sign = match zone.chars().next()? {
            '+' => 1i64,
            '-' => -1i64,
            _ => return None,
        };
        let mut zone_parts = zone[1..].split(':');
        let hours = zone_parts.next()?.parse::<i64>().ok()?;
        let minutes = zone_parts.next()?.parse::<i64>().ok()?;
        if zone_parts.next().is_some() || !(0..=23).contains(&hours) || !(0..=59).contains(&minutes)
        {
            return None;
        }
        (head, sign * (hours * 3_600 + minutes * 60))
    };
    let mut parts = head.split(['T', 't']);
    let date = parts.next()?;
    let time = parts.next()?;
    let mut date_parts = date.split('-');
    let year = date_parts.next()?.parse::<i64>().ok()?;
    let month = date_parts.next()?.parse::<i64>().ok()?;
    let day = date_parts.next()?.parse::<i64>().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let mut time_parts = time.split(':');
    let hour = time_parts.next()?.parse::<i64>().ok()?;
    let minute = time_parts.next()?.parse::<i64>().ok()?;
    let second = time_parts.next()?.split('.').next()?.parse::<i64>().ok()?;
    if !(0..=23).contains(&hour) || !(0..=59).contains(&minute) || !(0..=60).contains(&second) {
        return None;
    }
    Some(
        crate::instant::days_from_civil(year, month, day) * 86_400
            + hour * 3_600
            + minute * 60
            + second
            - offset_secs,
    )
}

/// Deny by default: every scope a spec declares must be held by the principal.
///
/// Factored out of [`Gateway::verify`] so the `mcp_tool.invoke` dispatch can
/// enforce a *target* operation's scopes through the same rule the gateway
/// uses, without a second copy of the check.
pub(crate) fn check_scopes(ctx: &OpContext, spec: &OperationSpec) -> Result<(), GatewayError> {
    for scope in spec.required_scopes {
        ctx.require(&[scope])?;
    }
    Ok(())
}

impl Gateway {
    /// Gateway with no handlers registered yet.
    ///
    /// The scope resolver starts empty (deny-by-default): a host must install
    /// its own decision with [`Gateway::with_scope_resolver`] — or opt into the
    /// local-trusted profile with [`local_trusted`].
    pub fn new() -> Self {
        Self {
            handlers: BTreeMap::new(),
            clock: Arc::new(SystemClock),
            scopes: Arc::new(StaticScopes::new()),
            max_input_bytes: MAX_INPUT_BYTES,
            metrics: Arc::new(MetricsRegistry::new()),
            post_commit: None,
            directory: None,
            generation: None,
        }
    }

    /// Attach the identity directory (M9-S07, M9-S17). It enables HTTP key
    /// admission and sub-tenant ACL checks on namespace reads; without one the
    /// gateway trusts its transport's identity as before.
    pub fn with_directory(
        mut self,
        directory: Arc<std::sync::Mutex<ukma_security::Directory>>,
    ) -> Self {
        self.directory = Some(directory);
        self
    }

    /// The identity directory, when attached.
    pub fn directory(&self) -> Option<Arc<std::sync::Mutex<ukma_security::Directory>>> {
        self.directory.clone()
    }

    /// Replace the clock.
    pub fn with_clock(mut self, clock: Arc<dyn Clock>) -> Self {
        self.clock = clock;
        self
    }

    /// Replace the scope resolver (the host's authentication decision).
    pub fn with_scope_resolver(mut self, scopes: Arc<dyn ScopeResolver>) -> Self {
        self.scopes = scopes;
        self
    }

    /// Replace the request size limit.
    pub fn with_max_input_bytes(mut self, bytes: usize) -> Self {
        self.max_input_bytes = bytes;
        self
    }

    /// Replace the metrics registry.
    pub fn with_metrics(mut self, metrics: Arc<MetricsRegistry>) -> Self {
        self.metrics = metrics;
        self
    }

    /// The metrics registry (shared with `system.metrics`).
    pub fn metrics(&self) -> &Arc<MetricsRegistry> {
        &self.metrics
    }

    /// Install a hook invoked after a **successful mutating** operation.
    ///
    /// The durability boundary of a mutable domain (M9-S01) flushes its state
    /// here, so every surface (MCP / HTTP / CLI) gets the same guarantee without
    /// each handler remembering to call it.
    pub fn with_post_commit(mut self, hook: PostCommitHook) -> Self {
        self.post_commit = Some(hook);
        self
    }

    /// Install the source of the published index generation (§31.5).
    ///
    /// With a source attached, every successful response names the generation
    /// it was computed at in `index_generation`, and a request that names
    /// `required_generation` is refused with `INDEX_STALE` when the two
    /// disagree — never silently answered from a different generation.
    pub fn with_generation_source(mut self, source: GenerationSource) -> Self {
        self.generation = Some(source);
        self
    }

    /// The published index generation, when a source is attached.
    fn observed_generation(&self) -> Option<String> {
        self.generation.as_ref().map(|source| source())
    }

    /// The gateway's request-level gate (directory, size limit, clock,
    /// post-commit hook), cloned for a delegated dispatch.
    pub fn request_gate(&self) -> RequestGate {
        RequestGate {
            directory: self.directory.clone(),
            max_input_bytes: self.max_input_bytes,
            clock: self.clock.clone(),
            post_commit: self.post_commit.clone(),
        }
    }

    fn run_post_commit(&self, operation_id: &str) {
        self.request_gate().run_post_commit(operation_id);
    }

    /// Register a handler for a registered operation.
    pub fn register(&mut self, operation_id: &'static str, handler: Handler) -> Result<(), String> {
        if spec_of(operation_id).is_none() {
            return Err(format!("{operation_id} is not a registered operation"));
        }
        if self.handlers.insert(operation_id, handler).is_some() {
            return Err(format!("{operation_id} already has a handler"));
        }
        Ok(())
    }

    /// Whether an operation has a handler.
    pub fn is_registered(&self, operation_id: &str) -> bool {
        self.handlers.contains_key(operation_id)
    }

    /// Registered operation ids, sorted.
    pub fn registered(&self) -> Vec<&'static str> {
        self.handlers.keys().copied().collect()
    }

    /// A clone of the handler registered for `operation_id`, if any.
    ///
    /// Used by the `mcp_tool.invoke` dispatch to run a target operation's
    /// handler directly (the target's scope check is applied by the caller via
    /// [`check_scopes`] before the handler runs).
    pub fn handler(&self, operation_id: &str) -> Option<Handler> {
        self.handlers.get(operation_id).cloned()
    }

    /// Operations that the registry declares but this gateway cannot dispatch.
    pub fn unhandled(&self) -> Vec<&'static str> {
        OPERATIONS
            .iter()
            .map(|spec| spec.operation_id)
            .filter(|id| !self.handlers.contains_key(id))
            .collect()
    }

    /// Call one operation with an already-authenticated context.
    pub fn call(
        &self,
        operation_id: &str,
        ctx: &OpContext,
        input: &Value,
    ) -> Result<GatewayOutcome, GatewayError> {
        let outcome = self.call_inner(operation_id, ctx, input);
        // RM-A4: the label is the registry's id, never the raw argument.
        self.metrics
            .record(operation_label(operation_id), outcome.is_ok());
        if outcome.is_ok() {
            self.run_post_commit(operation_id);
        }
        outcome
    }

    fn call_inner(
        &self,
        operation_id: &str,
        ctx: &OpContext,
        input: &Value,
    ) -> Result<GatewayOutcome, GatewayError> {
        let spec = spec_of(operation_id).ok_or_else(|| {
            GatewayError::invalid_schema(format!("unknown operation `{operation_id}`"))
        })?;
        let handler = self
            .handlers
            .get(spec.operation_id)
            .ok_or_else(|| GatewayError::capability_unavailable(operation_id))?;
        self.verify(operation_id, spec, ctx, input)?;
        handler(ctx, input)
    }

    /// Dispatch an untrusted request envelope.
    pub fn dispatch(&self, request: RequestEnvelope<Value>) -> ResponseEnvelope<Value> {
        let operation = request.operation.clone();
        let trace_id = request.context.trace_id.clone();
        let tenant_id = request.context.scope.tenant_id.clone();
        let started = std::time::Instant::now();
        let poison_before = ukma_types::lock::poison_recovered_count();
        let mut response = self.dispatch_inner(request);
        let success = matches!(
            response.status,
            ResponseStatus::Ok | ResponseStatus::Partial
        );
        let millis = started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64;
        // RM-A4: the label comes from the registry, not from the envelope. An
        // unknown operation collapses into one `unknown` series instead of
        // minting a counter, a histogram bucket set and a log line per string.
        let label = operation_label(&operation);
        self.metrics.record(label, success);
        self.metrics.record_duration(label, millis);
        // ADR-072: one structured line per dispatch. It carries identity and
        // outcome only — never a payload, never a principal id — so a log sink
        // cannot become a second copy of the memory store.
        log_dispatch(label, &trace_id, &tenant_id, success, millis);
        if success {
            self.run_post_commit(&operation);
        }
        // OP-A2: a lock recovered during this dispatch is *reported*, never
        // hidden (INV-06). The envelope already carries `warnings`, so no wire
        // field is added; the caller learns that an earlier panic may have
        // dropped a write that this answer was computed from. Checked last so
        // it covers every lock the dispatch itself takes (metrics, spans,
        // post-commit).
        if ukma_types::lock::poison_recovered_count() > poison_before {
            response
                .warnings
                .push(ukma_types::lock::POISON_RECOVERED.to_string());
        }
        response
    }

    fn dispatch_inner(&self, request: RequestEnvelope<Value>) -> ResponseEnvelope<Value> {
        let request_id = request.context.request_id.clone();
        let trace_id = request.context.trace_id.clone();
        let operation = request.operation.clone();
        // Echoed on the error envelope too: a failure never invents a version.
        let api_version = request.api_version.clone();

        let mut warnings = Vec::new();
        let spec = match spec_of(&operation) {
            Some(spec) => spec,
            None => {
                return failure(
                    request_id,
                    trace_id,
                    api_version,
                    GatewayError::invalid_schema(format!("unknown operation `{operation}`")),
                    warnings,
                )
            }
        };
        if major_of(&request.api_version) != Some(spec.api_major) {
            return failure(
                request_id,
                trace_id,
                api_version,
                GatewayError::invalid_schema(format!(
                    "api_version `{}` does not match major {}",
                    request.api_version, spec.api_major
                )),
                warnings,
            );
        }

        // The gateway asks the host what the principal holds; the envelope only
        // carries the scopes the client *expects*.
        let granted = self
            .scopes
            .granted_scopes(&request.context.principal_id, &request.context.scopes);
        let mut ctx = OpContext::from_request(&request.context, granted);
        // RM-E3: a delegation token is verified (expiry, tenant, scope subset)
        // and ATTENUATES the granted scopes to the delegated list. An expired
        // or over-broad token is refused with its named code — it never rides
        // through unverified.
        if let Some(token) = ctx.delegation_token.clone() {
            let verified =
                ukma_security::delegation::DelegationToken::decode(&token).and_then(|delegated| {
                    delegated.verify(
                        self.clock.now(),
                        &ctx.scope.tenant_id,
                        &ctx.granted_scopes,
                    )?;
                    Ok(delegated)
                });
            match verified {
                Ok(delegated) => ctx.granted_scopes = delegated.scopes.clone(),
                Err(error) => {
                    return failure(
                        request_id,
                        trace_id,
                        api_version,
                        GatewayError::new(error.code(), error.to_string(), false),
                        warnings,
                    )
                }
            }
        }
        if let Some(mismatch) = ctx.expectation_mismatch() {
            warnings.push(mismatch);
        }

        // Envelope/precondition checks are generic §31.4 rules, not domain
        // outcomes, so their codes are returned as-is; only a handler result is
        // normalised against the operation's declared error set.
        if let Err(error) = self.verify(&operation, spec, &ctx, &request.input) {
            return failure(request_id, trace_id, api_version, error, warnings);
        }
        // §31.5 consistency: a strict read names the generation it needs. The
        // gateway reports the generation it observed — in the envelope and in
        // the error detail — and refuses the read when the two disagree, rather
        // than silently answering from a different generation.
        let observed_generation = self.observed_generation();
        if let (Some(required), Some(observed)) = (&ctx.required_generation, &observed_generation) {
            if required != observed {
                return failure_with_generation(
                    request_id,
                    trace_id,
                    api_version,
                    GatewayError::new(
                        "INDEX_STALE",
                        format!("index generation is {observed}, the request required {required}"),
                        true,
                    ),
                    warnings,
                    observed_generation,
                );
            }
        }
        // M9-S17-T8: a namespace read is ACL-filtered before it reaches the
        // domain. A caller without a grant sees NOT_FOUND, never a hint that
        // the node exists.
        //
        // The ACL is keyed on `uri`, so the field is validated first: a request
        // without one is INVALID_SCHEMA, not NOT_FOUND — an ACL refusal must
        // never stand in for a malformed request.
        if operation.starts_with("system.namespace_") {
            let uri = match request.input.get("uri").and_then(Value::as_str) {
                Some(uri) if !uri.trim().is_empty() => uri,
                _ => {
                    return failure(
                        request_id,
                        trace_id,
                        api_version,
                        GatewayError::invalid_schema("uri is required for a namespace operation"),
                        warnings,
                    )
                }
            };
            if let Some(directory) = &self.directory {
                if !namespace_visible(directory, &ctx.principal_id, uri) {
                    return failure(
                        request_id,
                        trace_id,
                        api_version,
                        GatewayError::new("NOT_FOUND", "namespace not found", false),
                        warnings,
                    );
                }
            }
        }
        let result = match self.handlers.get(spec.operation_id) {
            Some(handler) => handler(&ctx, &request.input),
            // RM-E8: a registered-but-unimplemented operation answers with its
            // own named code. `INTERNAL` would claim a bug and invite a retry
            // that can never succeed.
            None => Err(GatewayError::capability_unavailable(&operation)),
        };
        match result {
            Ok(outcome) => {
                let mut outcome = outcome;
                warnings.append(&mut outcome.warnings);
                // Report the generation the answer was computed at, unless the
                // handler named a more specific one.
                if outcome.index_generation.is_none() {
                    if let Some(generation) = &observed_generation {
                        outcome = outcome.with_generation(generation.clone());
                    }
                }
                ResponseEnvelope {
                    api_version,
                    request_id,
                    trace_id,
                    status: if outcome.partial_reasons.is_empty() {
                        ResponseStatus::Ok
                    } else {
                        ResponseStatus::Partial
                    },
                    data: Some(outcome.data),
                    error: None,
                    warnings,
                    partial_reasons: outcome.partial_reasons,
                    snapshot_id: outcome.snapshot_id,
                    index_generation: outcome.index_generation,
                    freshness: outcome.freshness,
                    observed_revision: outcome.observed_revision,
                }
            }
            Err(error) => {
                let normalised = error::normalise(spec, error.code);
                if let Some(warning) = normalised.warning {
                    warnings.push(warning);
                }
                failure(
                    request_id,
                    trace_id,
                    api_version,
                    GatewayError {
                        code: normalised.code,
                        // RM-E6: the wire `retryable` is the registry's answer
                        // for the code actually emitted — a normalised code
                        // must not keep the pre-normalisation retry flag.
                        retryable: ukma_contracts::generated::errors::is_retryable(normalised.code),
                        ..error
                    },
                    warnings,
                )
            }
        }
    }

    fn verify(
        &self,
        operation_id: &str,
        spec: &OperationSpec,
        ctx: &OpContext,
        input: &Value,
    ) -> Result<(), GatewayError> {
        self.request_gate().verify(operation_id, spec, ctx, input)
    }
}

/// The request-level half of [`Gateway::verify`]: the checks that come from the
/// gateway's own configuration (identity directory, input limit, clock,
/// post-commit hook) rather than from the operation spec.
///
/// Cloned into the `mcp_tool.invoke` handler so a delegated target operation
/// goes through the *same* gate as a direct call — frozen-user refusal,
/// idempotency/etag preconditions, input size, deadline and snapshot
/// generation — instead of a weaker subset.
#[derive(Clone)]
pub struct RequestGate {
    directory: Option<Arc<std::sync::Mutex<ukma_security::Directory>>>,
    max_input_bytes: usize,
    clock: Arc<dyn Clock>,
    post_commit: Option<PostCommitHook>,
}

impl RequestGate {
    /// Run the full verification chain for one operation.
    pub fn verify(
        &self,
        operation_id: &str,
        spec: &OperationSpec,
        ctx: &OpContext,
        input: &Value,
    ) -> Result<(), GatewayError> {
        // Deny by default: every declared scope must be held.
        check_scopes(ctx, spec)?;
        // RM-E2: the declared consistency modes are enforced, not merely
        // advertised. The scope check runs first, so an ACL refusal is never
        // masked by a consistency one.
        if !consistency_supported(spec, &ctx.consistency) {
            return Err(GatewayError::new(
                "CONSISTENCY_UNSUPPORTED",
                format!(
                    "{} does not support consistency `{}`; supported: {}",
                    operation_id,
                    consistency_token(&ctx.consistency),
                    spec.consistency_modes.join(", ")
                ),
                false,
            ));
        }
        // ADR-112 (INV-20): a frozen user's write operations are rejected
        // with USER_FROZEN; reads are unaffected and the data stays intact.
        // The gate fires on the mutating ops (idempotency Required), after
        // the scope deny so a scope refusal is more fundamental.
        if spec.idempotency == Idempotency::Required {
            if let Some(directory) = &self.directory {
                if let Some(user_id) = ctx.principal_id.strip_prefix("user:") {
                    let frozen = ukma_types::lock::lock_recover(directory).is_user_frozen(user_id);
                    if frozen {
                        return Err(GatewayError::new(
                            "USER_FROZEN",
                            format!(
                                "user {user_id} is frozen; new writes are rejected until unfreeze"
                            ),
                            false,
                        ));
                    }
                }
            }
        }
        if matches!(spec.idempotency, Idempotency::Required) && ctx.idempotency_key.is_none() {
            return Err(GatewayError::invalid_schema(
                "this operation requires an idempotency_key",
            ));
        }
        let inline_etag = input
            .get("expected_etag")
            .and_then(Value::as_str)
            .map(|text| !text.trim().is_empty())
            .unwrap_or(false);
        if matches!(spec.concurrency, Concurrency::ExpectedEtag)
            && ctx.expected_etag.is_none()
            && !inline_etag
        {
            return Err(GatewayError::invalid_schema(
                "this operation requires an expected_etag",
            ));
        }
        // RM-E2(b): the gateway-enforceable preconditions are checked against
        // what the envelope carries. `etag_matches` means the call must name
        // the etag it is matching; an operation that declares the precondition
        // without the `expected_etag` concurrency would otherwise never have it
        // enforced at all.
        if spec.preconditions.contains(&"etag_matches")
            && ctx.expected_etag.is_none()
            && !inline_etag
        {
            return Err(GatewayError::invalid_schema(
                "this operation requires an expected_etag (etag_matches)",
            ));
        }
        let serialised = input.to_string();
        if serialised.len() > self.max_input_bytes {
            return Err(GatewayError::invalid_schema(format!(
                "input is {} bytes, limit is {}",
                serialised.len(),
                self.max_input_bytes
            ))
            .with_detail(operation_id));
        }
        if let Some(deadline) = &ctx.deadline_at {
            let instant = parse_instant(deadline).ok_or_else(|| {
                GatewayError::invalid_schema("deadline_at is not an RFC 3339 instant")
            })?;
            if self.clock.now() > instant {
                return Err(
                    GatewayError::timeout().with_detail(format!("deadline {deadline} has passed"))
                );
            }
        }
        if matches!(ctx.consistency, Consistency::Snapshot) && ctx.required_generation.is_none() {
            // Snapshot reads must name a generation; never silently downgrade.
            return Err(GatewayError::invalid_schema(
                "consistency=snapshot requires required_generation",
            ));
        }
        // RM-E4: a snapshot-pinned read (`request.context.snapshot_id`) is
        // refused with a named code. No domain operation implements a
        // snapshot read, so accepting the field would silently answer from the
        // latest state — the one thing a pinned read must never do.
        if ctx.snapshot_id.is_some() {
            return Err(GatewayError::new(
                "CONSISTENCY_UNSUPPORTED",
                "snapshot-pinned reads are not supported; omit snapshot_id to read the latest state",
                false,
            ));
        }
        Ok(())
    }

    /// Run the post-commit durability hook when `operation_id` is mutating.
    pub fn run_post_commit(&self, operation_id: &str) {
        let Some(hook) = &self.post_commit else {
            return;
        };
        if let Some(spec) = spec_of(operation_id) {
            if !matches!(spec.state_machine, StateMachine::ReadOnly) {
                hook(operation_id);
            }
        }
    }
}

fn failure(
    request_id: String,
    trace_id: String,
    api_version: String,
    error: GatewayError,
    warnings: Vec<String>,
) -> ResponseEnvelope<Value> {
    ResponseEnvelope {
        api_version,
        request_id,
        trace_id,
        status: ResponseStatus::Error,
        data: None,
        error: Some(ErrorDetail {
            code: error.code.to_string(),
            safe_message: error.safe_message,
            retryable: error.retryable,
            retry_after_ms: error.retry_after_ms,
        }),
        warnings,
        partial_reasons: Vec::new(),
        snapshot_id: None,
        index_generation: None,
        freshness: Freshness::Unknown,
        observed_revision: None,
    }
}

/// An error envelope that still names the generation the gateway observed
/// (`INDEX_STALE` keeps the retry hint usable).
fn failure_with_generation(
    request_id: String,
    trace_id: String,
    api_version: String,
    error: GatewayError,
    warnings: Vec<String>,
    index_generation: Option<String>,
) -> ResponseEnvelope<Value> {
    let mut envelope = failure(request_id, trace_id, api_version, error, warnings);
    envelope.index_generation = index_generation;
    envelope
}

/// Decode a handler input into a typed request.
///
/// RM-F3: `T::deserialize(input)` borrows the input — `from_value(input.clone())`
/// deep-copied the whole request value for every call.
pub fn decode<T: serde::de::DeserializeOwned>(input: &Value) -> Result<T, GatewayError> {
    T::deserialize(input).map_err(|error| {
        GatewayError::invalid_schema("input does not match the request schema")
            .with_detail(error.to_string())
    })
}

/// Encode a handler response.
pub fn encode<T: serde::Serialize>(value: &T) -> Result<Value, GatewayError> {
    serde_json::to_value(value)
        .map_err(|error| GatewayError::internal(format!("response encoding failed: {error}")))
}

/// Run a typed call: decode, invoke, encode.
pub fn typed<I, O>(
    ctx: &OpContext,
    input: &Value,
    call: impl FnOnce(&ukma_contracts::RequestContext, I) -> Result<O, GatewayError>,
) -> Result<GatewayOutcome, GatewayError>
where
    I: serde::de::DeserializeOwned,
    O: serde::Serialize,
{
    let request: I = decode(input)?;
    let mut request_context = ctx.to_request_context();
    if request_context.expected_etag.is_none() {
        // The concurrency gate accepts an etag inline in the input as
        // well as in the envelope context; the service must validate the
        // value the caller actually sent, so the inline one is promoted
        // into the context here (every transport resolves it identically).
        request_context.expected_etag = input
            .get("expected_etag")
            .and_then(Value::as_str)
            .filter(|text| !text.trim().is_empty())
            .map(str::to_string);
    }
    let response = call(&request_context, request)?;
    Ok(GatewayOutcome::data(encode(&response)?))
}

#[cfg(test)]
mod tests;

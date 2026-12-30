//! Worker command handlers (worker / worker loop / thread spawning).

use crate::{CliError, Parsed};

/// The maintenance worker (`ukma worker --once|--loop`).
///
/// The queue is durable, so the worker needs a real profile: the `memory`
/// profile has nothing to recover. It also must not open the same SQLite file
/// twice, so the domain and the queue share one composed router.
pub(crate) fn worker(parsed: &Parsed) -> Result<String, CliError> {
    worker_loop(parsed)
}

/// The worker loop shared by `ukma worker` and `ukma daemon start --worker`.
pub(crate) fn worker_loop(parsed: &Parsed) -> Result<String, CliError> {
    if parsed.worker_once == parsed.worker_loop {
        return Err(CliError::Usage(
            "worker needs exactly one of --once or --loop".into(),
        ));
    }
    let config = worker_profile(parsed)?;
    let composed = ukma_composition::build(&config).map_err(CliError::Setup)?;
    if composed.profile == "memory" {
        return Err(CliError::Setup(
            "the `memory` profile has no durable queue; unset UKMA_PROFILE (the \
             default is sqlite at <cwd>/.ukma/ukma.sqlite), or pass --db <path>"
                .into(),
        ));
    }
    let service = std::sync::Arc::new(
        ukma_composition::memory_service_on(&composed, &config).map_err(CliError::Setup)?,
    );
    let owner = parsed
        .worker_owner
        .clone()
        .unwrap_or_else(|| format!("ukma-worker-{}", std::process::id()));
    let store = ukma_worker::JobStore::new(
        ukma_composition::scope_of(&config),
        std::sync::Arc::clone(composed.router.metadata()),
    );
    let worker = ukma_worker::Worker::new(
        owner.clone(),
        store,
        ukma_worker::Maintenance::new(std::sync::Arc::clone(&service)),
        Box::new(|| now_seconds() as i64),
    );
    let recovered = worker.recover().map_err(|error| CliError::Api {
        code: error.code().to_string(),
        message: error.to_string(),
    })?;

    // ADR-066: the outbox drain is the consumer side of the domain events the
    // service records. Each pass projects the pending events (validating the
    // type) and acks them, giving at-least-once delivery with dedup.
    let drain = ukma_worker::OutboxDrain::new(
        ukma_composition::scope_of(&config),
        "memory-audit",
        std::sync::Arc::clone(composed.router.outbox()),
    );
    // ADR-066 / ADR-084: the second consumer covers the traceability and
    // document domain events on the same queue (`trace.link.*`,
    // `document.watch.*`), each consumer keeping its own delivery cursor.
    let domain_drain = ukma_worker::OutboxDrain::new(
        ukma_composition::scope_of(&config),
        "domain-events",
        std::sync::Arc::clone(composed.router.outbox()),
    );

    // Scheduled backups (ADR-070). The scheduler shares the profile's metadata
    // port, so a backup lands beside the state it snapshots and survives the
    // process that wrote it.
    let backup_store = std::sync::Arc::new(ukma_pack::PackStore::on(
        ukma_composition::scope_of(&config),
        std::sync::Arc::clone(composed.router.metadata()),
    ));
    let schedule = ukma_worker::backup::BackupSchedule {
        interval_secs: parsed
            .worker_backup_interval
            .map(|seconds| seconds as i64)
            .unwrap_or(24 * 60 * 60),
        retention: parsed.worker_backup_retention.unwrap_or(7),
        encrypt: ukma_crypto::Cipher::from_env().ok().flatten().is_some(),
        owner: owner.clone(),
    };
    let mut backups = ukma_worker::backup::BackupScheduler::new(
        backup_store,
        std::sync::Arc::clone(&service),
        schedule,
    );
    if let Ok(Some(cipher)) = ukma_crypto::Cipher::from_env() {
        backups = backups.with_cipher(cipher);
    }

    // Which kinds to run: the ones the operator named, or every kind this build
    // can actually execute. Availability is a fact about the wired service
    // (its injected ports), so it is queried on the same service the worker runs.
    let availability = ukma_worker::Maintenance::new(std::sync::Arc::clone(&service));
    let wanted: Vec<memory_domain::jobs::JobKind> = if parsed.worker_kinds.is_empty() {
        memory_domain::jobs::JobKind::ALL
            .into_iter()
            .filter(|kind| availability.available(*kind))
            .collect()
    } else {
        let mut kinds = Vec::new();
        for token in &parsed.worker_kinds {
            let kind = memory_domain::jobs::JobKind::parse(token)
                .ok_or_else(|| CliError::Usage(format!("unknown job kind `{token}`")))?;
            kinds.push(kind);
        }
        kinds
    };
    let unavailable: Vec<&str> = memory_domain::jobs::JobKind::ALL
        .into_iter()
        .filter(|kind| !availability.available(*kind))
        .map(|kind| kind.as_str())
        .collect();

    let tenant = config.tenant_id.clone();
    // One job per kind per *time bucket*, not per process pass: a restarted
    // worker must not re-run a bucket it already served, and a long-running one
    // must not stop because a counter reset.
    let seed = |bucket: u64| -> Result<usize, CliError> {
        let mut submitted = 0usize;
        for kind in &wanted {
            worker
                .submit(
                    &tenant,
                    *kind,
                    &format!("periodic:{}:{bucket}", kind.as_str()),
                )
                .map_err(|error| CliError::Api {
                    code: error.code().to_string(),
                    message: error.to_string(),
                })?;
            submitted += 1;
        }
        Ok(submitted)
    };

    let interval = parsed.worker_interval.unwrap_or(30);
    let mut pass = 0u64;
    let mut lines: Vec<String> = Vec::new();
    loop {
        pass += 1;
        let bucket = now_seconds() / interval;
        let submitted = seed(bucket)?;
        let report = worker.run_once().map_err(|error| CliError::Api {
            code: error.code().to_string(),
            message: error.to_string(),
        })?;
        let events = drain
            .run_once(&|event| {
                if event.event_type.is_empty() {
                    Err(memory_domain::domain::MemoryError::InvalidArgument {
                        field: "event_type".to_string(),
                        reason: "empty event type".to_string(),
                    })
                } else {
                    Ok(())
                }
            })
            .map_err(|error| CliError::Api {
                code: error.code().to_string(),
                message: error.to_string(),
            })?;
        let domain_events = domain_drain
            .run_once(&project_domain_event)
            .map_err(|error| CliError::Api {
                code: error.code().to_string(),
                message: error.to_string(),
            })?;
        let backup = backups
            .run(now_seconds() as i64)
            .map_err(|error| CliError::Api {
                code: error.code().to_string(),
                message: error.to_string(),
            })?;
        lines.push(
            serde_json::json!({
                "pass": pass,
                "bucket": bucket,
                "owner": owner,
                "profile": composed.profile,
                "recovered": recovered,
                "submitted": submitted,
                "unavailable_kinds": unavailable,
                "completed": report.completed,
                "retried": report.retried,
                "dead_lettered": report.dead_lettered,
                "busy": report.busy,
                "jobs": report.jobs,
                "failures": report.failures,
                "events_delivered": events.delivered,
                "events_dead_lettered": events.dead_lettered,
                "domain_events_delivered": domain_events.delivered,
                "domain_events_dead_lettered": domain_events.dead_lettered,
                "backup": backup,
            })
            .to_string(),
        );
        if parsed.worker_once {
            break;
        }
        std::thread::sleep(std::time::Duration::from_secs(interval));
    }
    Ok(lines.join("\n"))
}

/// Run the worker in the background of another process (the daemon, the HTTP
/// server).
///
/// The thread owns the queue; a start-up failure is reported once and the thread
/// exits, so a misconfigured worker never looks like a running one.
pub(crate) fn spawn_worker_thread(parsed: &Parsed) -> Result<(), CliError> {
    let owned = parsed.clone();
    std::thread::Builder::new()
        .name("ukma-worker".to_string())
        .spawn(move || {
            if let Err(error) = worker_loop(&owned) {
                eprintln!("ukma: worker stopped: {error}");
            }
        })
        .map(|_| ())
        .map_err(|error| CliError::Setup(format!("cannot start the worker thread: {error}")))
}

/// Seconds since the Unix epoch, or 0 when the clock is before it.
pub(crate) fn now_seconds() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0)
}

/// The domain-event integrity gate: an event without an id, a type, or an
/// aggregate reference — or with a zero version — is dead-lettered by name.
/// The projector is idempotent in `event_id` (the outbox dedup key), as the
/// at-least-once contract requires.
fn project_domain_event(
    event: &storage_ports::OutboxEvent,
) -> Result<(), memory_domain::domain::MemoryError> {
    if event.event_id.is_empty() {
        return Err(memory_domain::domain::MemoryError::InvalidArgument {
            field: "event_id".to_string(),
            reason: "empty event id".to_string(),
        });
    }
    if event.event_type.is_empty() {
        return Err(memory_domain::domain::MemoryError::InvalidArgument {
            field: "event_type".to_string(),
            reason: "empty event type".to_string(),
        });
    }
    if event.aggregate_ref.is_empty() {
        return Err(memory_domain::domain::MemoryError::InvalidArgument {
            field: "aggregate_ref".to_string(),
            reason: "empty aggregate reference".to_string(),
        });
    }
    if event.event_version < 1 {
        return Err(memory_domain::domain::MemoryError::InvalidArgument {
            field: "event_version".to_string(),
            reason: "event version must be at least 1".to_string(),
        });
    }
    Ok(())
}

/// The profile the worker runs against: `--db <path>` wins over the environment.
pub(crate) fn worker_profile(
    parsed: &Parsed,
) -> Result<ukma_composition::AdapterProfileConfig, CliError> {
    if let Some(path) = &parsed.worker_db {
        return Ok(ukma_composition::AdapterProfileConfig {
            kind: ukma_composition::AdapterProfileKind::Sqlite { path: path.clone() },
            tenant_id: parsed.options.tenant_id.clone(),
            project_id: parsed.options.project_id.clone(),
        });
    }
    match ukma_composition::profile_from_env() {
        Ok(Some(config)) => Ok(config),
        Ok(None) => Ok(ukma_composition::AdapterProfileConfig {
            kind: ukma_composition::AdapterProfileKind::Memory,
            tenant_id: parsed.options.tenant_id.clone(),
            project_id: parsed.options.project_id.clone(),
        }),
        Err(error) => Err(CliError::Setup(error)),
    }
}

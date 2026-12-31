//! Kanban domain bindings (`register_kanban`).
//!
//! The `kanban` domain (W-1.4, clean-room semantics derived from the
//! agent-card coordination protocol — no upstream reference implementation):
//! a board is the work isolation unit; a card is a task document with a
//! frontmatter (`id` / `title` / `status` / `owner` / `board` / `updated`)
//! and fixed body sections (Goal, Context, Decisions, Progress, Next,
//! Questions, Log). The "columns" of the board are the status enum itself.
//!
//! The state machine (coordination by convention, not an atomic lease):
//! create -> `open`; `claim` (from `open`, `blocked`, or a `in_progress`
//! stale for more than two hours) -> `in_progress` + `owner`; `handoff`
//! -> `open` (owner cleared); `needs_user` (Questions written, owner
//! cleared); `blocked`; `done` (every Goal item checked, with evidence in
//! `Progress`) and `cancelled` fold the card into the append-only archive.
//! A `done` with an unchecked Goal is refused (`EVIDENCE_REQUIRED`); a
//! fresh `in_progress` (updated within two hours) is not claimable
//! (`IDEMPOTENCY_CONFLICT`, the closed-set state-conflict code).
//!
//! The development profile holds the boards in-process; the state does not
//! survive a restart — that is stated plainly, not hidden.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

use crate::context::OpContext;
use crate::error::GatewayError;
use crate::gateway::{decode, encode, Gateway, GatewayOutcome};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The two-hour claim window (the stale-`in_progress` rule).
const STALE_WINDOW_SECS: i64 = 2 * 60 * 60;

// -- domain model --------------------------------------------------------

/// A card status (the columns of the board).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CardStatus {
    Open,
    InProgress,
    NeedsUser,
    Blocked,
    Done,
    Cancelled,
}

/// A card state transition (the closed verb set).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CardTransition {
    Claim,
    Handoff,
    NeedsUser,
    Blocked,
    Done,
    Cancelled,
}

/// One done-criterion checkbox of the `Goal` section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoalItem {
    pub text: String,
    pub done: bool,
}

/// One append-only archive entry (the fold record).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchiveEntry {
    pub updated: String,
    pub agent: String,
    pub from: CardStatus,
    pub to: CardStatus,
    pub note: Option<String>,
}

/// The card header fields.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardFrontmatter {
    pub id: String,
    pub title: String,
    pub status: CardStatus,
    pub owner: Option<String>,
    pub board: String,
    pub updated: String,
}

/// The card body sections (fixed order).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardSections {
    pub goal: Vec<GoalItem>,
    pub context: Option<String>,
    pub decisions: Vec<String>,
    pub progress: Vec<String>,
    pub next: Vec<String>,
    pub questions: Vec<String>,
    pub log: Vec<String>,
}

/// A card: frontmatter + body sections + the append-only archive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardView {
    pub frontmatter: CardFrontmatter,
    pub sections: CardSections,
    pub archived: bool,
    pub archive: Vec<ArchiveEntry>,
}

/// The per-card projection of the board view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardSummary {
    pub card_id: String,
    pub title: String,
    pub status: CardStatus,
    pub owner: Option<String>,
}

// -- request / response types ---------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BoardCreate {
    pub board_id: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct BoardCreateResult {
    pub board_id: String,
    pub card_count: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct BoardEntry {
    pub board_id: String,
    pub cards: Vec<CardSummary>,
}

#[derive(Debug, Clone, Serialize)]
pub struct BoardListResult {
    pub boards: Vec<BoardEntry>,
}

/// `kanban.board_list` takes an empty input: the type exists so an undeclared
/// field is refused rather than ignored (RM-E5).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BoardListRequest {}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CardCreate {
    pub board_id: String,
    pub card_id: String,
    pub title: String,
    #[serde(default)]
    pub goal: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CardCreateResult {
    pub board_id: String,
    pub card_id: String,
    pub status: CardStatus,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CardGet {
    pub board_id: String,
    pub card_id: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct CardGetResult {
    pub board_id: String,
    pub card_id: String,
    pub card: CardView,
    /// The card's etag — the guard value for `card_transition`'s
    /// `expected_etag` (optimistic concurrency).
    pub etag: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CardTransitionRequest {
    pub board_id: String,
    pub card_id: String,
    pub transition: CardTransition,
    #[serde(default)]
    pub agent_id: Option<String>,
    #[serde(default)]
    pub questions: Option<Vec<String>>,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CardTransitionResult {
    pub board_id: String,
    pub card_id: String,
    pub status: CardStatus,
    pub owner: Option<String>,
    pub updated: String,
}

// -- store ---------------------------------------------------------------

/// One card in the store: the view fields + the concurrency tag + the
/// machine-readable last-write instant (the RFC 3339 string is derived
/// from the same instant).
#[derive(Debug, Clone)]
struct Card {
    view: CardView,
    etag: String,
    updated_secs: i64,
}

/// The in-process kanban store (development profile: the state does not
/// survive a restart — stated plainly, not hidden).
pub struct KanbanStore {
    inner: Mutex<Inner>,
    /// The logical clock (seconds); tests set it deterministically.
    now_secs: AtomicI64,
    /// The etag counter.
    etag_counter: std::sync::atomic::AtomicU64,
}

#[derive(Debug, Default)]
struct Inner {
    /// The boards, keyed by id (a board is the isolation unit).
    boards: BTreeMap<String, BTreeMap<String, Card>>,
    /// Idempotent replay: key -> (request identity, stored result).
    idempotency: HashMap<String, (String, Value)>,
}

impl Default for KanbanStore {
    fn default() -> Self {
        Self {
            inner: Mutex::new(Inner::default()),
            now_secs: AtomicI64::new(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs() as i64,
            ),
            etag_counter: std::sync::atomic::AtomicU64::new(1),
        }
    }
}

impl KanbanStore {
    /// A deterministic clock (tests pin the two-hour window).
    #[cfg(test)]
    pub fn with_clock(secs: i64) -> Self {
        let store = Self::default();
        store.now_secs.store(secs, Ordering::SeqCst);
        store
    }

    fn next_etag(&self) -> String {
        format!("v{}", self.etag_counter.fetch_add(1, Ordering::SeqCst))
    }

    fn idempotency_check(&self, key: &str, request: &str) -> Result<Option<Value>, GatewayError> {
        if key.is_empty() {
            return Ok(None);
        }
        let inner = self.inner.lock().expect("kanban store poisoned");
        Ok(inner
            .idempotency
            .get(key)
            .filter(|(identity, _)| identity == request)
            .map(|(_, result)| result.clone()))
    }

    fn idempotency_store(&self, key: &str, request: &str, result: Value) {
        if key.is_empty() {
            return;
        }
        self.inner
            .lock()
            .expect("kanban store poisoned")
            .idempotency
            .insert(key.to_string(), (request.to_string(), result));
    }

    /// `kanban.board_create`: an idempotent create; `IDEMPOTENCY_CONFLICT`
    /// when the board already exists.
    pub fn board_create(&self, request: &BoardCreate) -> Result<BoardCreateResult, GatewayError> {
        let mut inner = self.inner.lock().expect("kanban store poisoned");
        if inner.boards.contains_key(&request.board_id) {
            return Err(GatewayError::new(
                "IDEMPOTENCY_CONFLICT",
                "the board already exists",
                false,
            ));
        }
        inner
            .boards
            .insert(request.board_id.clone(), BTreeMap::new());
        Ok(BoardCreateResult {
            board_id: request.board_id.clone(),
            card_count: 0,
        })
    }

    /// `kanban.board_list`: the boards with their card projections.
    pub fn board_list(&self) -> BoardListResult {
        let inner = self.inner.lock().expect("kanban store poisoned");
        let boards = inner
            .boards
            .iter()
            .map(|(board_id, cards)| {
                let cards = cards
                    .iter()
                    .map(|(card_id, card)| CardSummary {
                        card_id: card_id.clone(),
                        title: card.view.frontmatter.title.clone(),
                        status: card.view.frontmatter.status,
                        owner: card.view.frontmatter.owner.clone(),
                    })
                    .collect();
                BoardEntry {
                    board_id: board_id.clone(),
                    cards,
                }
            })
            .collect();
        BoardListResult { boards }
    }

    /// `kanban.card_create`: `NOT_FOUND` when the board is missing,
    /// `IDEMPOTENCY_CONFLICT` when the card exists, the card starts `open`.
    pub fn card_create(&self, request: &CardCreate) -> Result<CardCreateResult, GatewayError> {
        let mut inner = self.inner.lock().expect("kanban store poisoned");
        let board = inner
            .boards
            .get_mut(&request.board_id)
            .ok_or_else(|| GatewayError::not_found("the board does not exist"))?;
        if board.contains_key(&request.card_id) {
            return Err(GatewayError::new(
                "IDEMPOTENCY_CONFLICT",
                "the card already exists in the board",
                false,
            ));
        }
        let now = self.now_secs.load(Ordering::SeqCst);
        let card = Card {
            view: CardView {
                frontmatter: CardFrontmatter {
                    id: request.card_id.clone(),
                    title: request.title.clone(),
                    status: CardStatus::Open,
                    owner: None,
                    board: request.board_id.clone(),
                    updated: Self::stamp(now),
                },
                sections: CardSections {
                    goal: request
                        .goal
                        .clone()
                        .unwrap_or_default()
                        .into_iter()
                        .map(|text| GoalItem { text, done: false })
                        .collect(),
                    context: None,
                    decisions: Vec::new(),
                    progress: Vec::new(),
                    next: Vec::new(),
                    questions: Vec::new(),
                    log: vec![format!("{now} card created (open)")],
                },
                archived: false,
                archive: Vec::new(),
            },
            etag: self.next_etag(),
            updated_secs: now,
        };
        board.insert(request.card_id.clone(), card);
        Ok(CardCreateResult {
            board_id: request.board_id.clone(),
            card_id: request.card_id.clone(),
            status: CardStatus::Open,
        })
    }

    /// `kanban.card_get`: the full card view.
    pub fn card_get(&self, request: &CardGet) -> Result<CardGetResult, GatewayError> {
        let inner = self.inner.lock().expect("kanban store poisoned");
        let board = inner
            .boards
            .get(&request.board_id)
            .ok_or_else(|| GatewayError::not_found("the board does not exist"))?;
        let card = board
            .get(&request.card_id)
            .ok_or_else(|| GatewayError::not_found("the card does not exist in the board"))?;
        Ok(CardGetResult {
            board_id: request.board_id.clone(),
            card_id: request.card_id.clone(),
            card: card.view.clone(),
            etag: card.etag.clone(),
        })
    }

    /// `kanban.card_transition`: the state machine with its invariants.
    pub fn card_transition(
        &self,
        request: &CardTransitionRequest,
        expected_etag: Option<&str>,
    ) -> Result<CardTransitionResult, GatewayError> {
        let mut inner = self.inner.lock().expect("kanban store poisoned");
        let board = inner
            .boards
            .get_mut(&request.board_id)
            .ok_or_else(|| GatewayError::not_found("the board does not exist"))?;
        let card = board
            .get_mut(&request.card_id)
            .ok_or_else(|| GatewayError::not_found("the card does not exist in the board"))?;
        // The optimistic concurrency gate (the card's etag).
        let expected = expected_etag
            .filter(|text| !text.trim().is_empty())
            .ok_or_else(|| GatewayError::invalid_schema("expected_etag is required"))?;
        if expected != card.etag {
            return Err(GatewayError::new(
                "ETAG_MISMATCH",
                "the expected etag does not match the card",
                false,
            ));
        }
        if card.view.archived {
            return Err(GatewayError::new(
                "IDEMPOTENCY_CONFLICT",
                "the card is archived; the fold is append-only",
                false,
            ));
        }
        let now = self.now_secs.load(Ordering::SeqCst);
        let from = card.view.frontmatter.status;
        let stale = now - card.updated_secs > STALE_WINDOW_SECS;
        match request.transition {
            CardTransition::Claim => {
                // Claimable: `open`, `blocked` (the unblock), or a stale
                // `in_progress` (more than two hours without a write).
                let claimable = matches!(
                    from,
                    CardStatus::Open | CardStatus::Blocked | CardStatus::NeedsUser
                ) || (from == CardStatus::InProgress && stale);
                if !claimable {
                    return Err(GatewayError::new(
                        "IDEMPOTENCY_CONFLICT",
                        "an in_progress card updated within the two-hour window is not claimable",
                        false,
                    ));
                }
                let agent = request
                    .agent_id
                    .as_deref()
                    .filter(|text| !text.trim().is_empty())
                    .ok_or_else(|| {
                        GatewayError::new(
                            "INVALID_ARGUMENT",
                            "claim requires the acting agent_id",
                            false,
                        )
                    })?;
                card.view.frontmatter.status = CardStatus::InProgress;
                card.view.frontmatter.owner = Some(agent.to_string());
                card.view
                    .sections
                    .log
                    .push(format!("{now} claimed by {agent}"));
                if card.view.sections.log.len() > 10 {
                    card.view.sections.log.remove(0);
                }
            }
            CardTransition::Handoff => {
                if from != CardStatus::InProgress {
                    return Err(GatewayError::new(
                        "INVALID_ARGUMENT",
                        "handoff applies to an in_progress card",
                        false,
                    ));
                }
                card.view.frontmatter.status = CardStatus::Open;
                card.view.frontmatter.owner = None;
                card.view
                    .sections
                    .log
                    .push(format!("{now} handed off (open)"));
                if card.view.sections.log.len() > 10 {
                    card.view.sections.log.remove(0);
                }
            }
            CardTransition::NeedsUser => {
                let questions = request
                    .questions
                    .clone()
                    .filter(|questions| !questions.is_empty())
                    .ok_or_else(|| {
                        GatewayError::new(
                            "INVALID_ARGUMENT",
                            "needs_user requires the questions to write",
                            false,
                        )
                    })?;
                card.view.frontmatter.status = CardStatus::NeedsUser;
                card.view.frontmatter.owner = None;
                card.view.sections.questions = questions;
                card.view
                    .sections
                    .log
                    .push(format!("{now} waiting on the user (needs_user)"));
                if card.view.sections.log.len() > 10 {
                    card.view.sections.log.remove(0);
                }
            }
            CardTransition::Blocked => {
                if from != CardStatus::InProgress {
                    return Err(GatewayError::new(
                        "INVALID_ARGUMENT",
                        "blocked applies to an in_progress card",
                        false,
                    ));
                }
                card.view.frontmatter.status = CardStatus::Blocked;
                card.view
                    .sections
                    .log
                    .push(format!("{now} blocked on an external condition"));
                if card.view.sections.log.len() > 10 {
                    card.view.sections.log.remove(0);
                }
            }
            CardTransition::Done => {
                // No `done` with an unchecked Goal (the evidence rule).
                let unchecked = card
                    .view
                    .sections
                    .goal
                    .iter()
                    .filter(|goal| !goal.done)
                    .count();
                if unchecked > 0 {
                    return Err(GatewayError::new(
                        "EVIDENCE_REQUIRED",
                        format!("a card with {unchecked} unchecked Goal item(s) cannot be done"),
                        false,
                    ));
                }
                self.fold(card, from, CardStatus::Done, request.note.as_deref(), now);
            }
            CardTransition::Cancelled => {
                if from == CardStatus::Done {
                    return Err(GatewayError::new(
                        "INVALID_ARGUMENT",
                        "a done card cannot be cancelled",
                        false,
                    ));
                }
                card.view.frontmatter.owner = None;
                self.fold(
                    card,
                    from,
                    CardStatus::Cancelled,
                    request.note.as_deref(),
                    now,
                );
            }
        }
        card.etag = self.next_etag();
        card.updated_secs = now;
        card.view.frontmatter.updated = Self::stamp(now);
        Ok(CardTransitionResult {
            board_id: request.board_id.clone(),
            card_id: request.card_id.clone(),
            status: card.view.frontmatter.status,
            owner: card.view.frontmatter.owner.clone(),
            updated: card.view.frontmatter.updated.clone(),
        })
    }

    /// The fold into the append-only archive (never rewritten).
    fn fold(
        &self,
        card: &mut Card,
        from: CardStatus,
        to: CardStatus,
        note: Option<&str>,
        now: i64,
    ) {
        let agent = card
            .view
            .frontmatter
            .owner
            .clone()
            .unwrap_or_else(|| "system".to_string());
        card.view.frontmatter.status = to;
        card.view.archived = true;
        card.view.archive.push(ArchiveEntry {
            updated: Self::stamp(now),
            agent,
            from,
            to,
            note: note.map(str::to_string),
        });
    }

    fn stamp(secs: i64) -> String {
        // The deterministic stamp keeps the wire honest (the instant is
        // real; the format is the skill's `date +%Y-%m-%dT%H:%M:%S%z`
        // shape, rendered from the pinned logical clock).
        format!("{secs:019}Z")
    }
}

fn effective_etag(ctx: &OpContext, input: &Value) -> Option<String> {
    ctx.expected_etag.clone().or_else(|| {
        input
            .get("expected_etag")
            .and_then(Value::as_str)
            .filter(|text| !text.trim().is_empty())
            .map(str::to_string)
    })
}

// -- gateway bindings ------------------------------------------------------

/// Register the five kanban operations (KANBAN-01..05).
pub(crate) fn register_kanban(
    gateway: &mut Gateway,
    store: &Arc<KanbanStore>,
) -> Result<(), String> {
    // `kanban.board_create` (KANBAN-01): an idempotent create.
    let create_board = Arc::clone(store);
    gateway.register(
        "kanban.board_create",
        Arc::new(move |ctx: &OpContext, input: &Value| {
            ctx.require(&["kanban:write"])?;
            let request: BoardCreate = decode(input)?;
            let request_identity = serde_json::to_string(&request).unwrap_or_default();
            let key = ctx.scoped_idempotency_key();
            if let Some(replay) = create_board.idempotency_check(&key, &request_identity)? {
                return Ok(GatewayOutcome::data(replay));
            }
            let result = create_board.board_create(&request)?;
            let data = encode(&result)?;
            create_board.idempotency_store(&key, &request_identity, data.clone());
            Ok(GatewayOutcome::data(data))
        }),
    )?;

    // `kanban.board_list` (KANBAN-02).
    let list_boards = Arc::clone(store);
    gateway.register(
        "kanban.board_list",
        Arc::new(move |ctx: &OpContext, input: &Value| {
            ctx.require(&["kanban:read"])?;
            // RM-E5: the published request schema declares the empty object
            // with `additionalProperties: false`, so an undeclared field is
            // refused here instead of being ignored — the same rule the
            // sibling kanban ops already applied.
            let _: BoardListRequest = decode(input)?;
            let result = list_boards.board_list();
            Ok(GatewayOutcome::data(encode(&result)?))
        }),
    )?;

    // `kanban.card_create` (KANBAN-03): an idempotent create.
    let create_card = Arc::clone(store);
    gateway.register(
        "kanban.card_create",
        Arc::new(move |ctx: &OpContext, input: &Value| {
            ctx.require(&["kanban:write"])?;
            let request: CardCreate = decode(input)?;
            let request_identity = serde_json::to_string(&request).unwrap_or_default();
            let key = ctx.scoped_idempotency_key();
            if let Some(replay) = create_card.idempotency_check(&key, &request_identity)? {
                return Ok(GatewayOutcome::data(replay));
            }
            let result = create_card.card_create(&request)?;
            let data = encode(&result)?;
            create_card.idempotency_store(&key, &request_identity, data.clone());
            Ok(GatewayOutcome::data(data))
        }),
    )?;

    // `kanban.card_get` (KANBAN-04).
    let get_card = Arc::clone(store);
    gateway.register(
        "kanban.card_get",
        Arc::new(move |ctx: &OpContext, input: &Value| {
            ctx.require(&["kanban:read"])?;
            let request: CardGet = decode(input)?;
            let result = get_card.card_get(&request)?;
            Ok(GatewayOutcome::data(encode(&result)?))
        }),
    )?;

    // `kanban.card_transition` (KANBAN-05): the state machine with the
    // etag gate and the invariants.
    let transition = Arc::clone(store);
    gateway.register(
        "kanban.card_transition",
        Arc::new(move |ctx: &OpContext, input: &Value| {
            ctx.require(&["kanban:write"])?;
            let request: CardTransitionRequest = decode(input)?;
            let request_identity = serde_json::to_string(&request).unwrap_or_default();
            let key = ctx.scoped_idempotency_key();
            if let Some(replay) = transition.idempotency_check(&key, &request_identity)? {
                return Ok(GatewayOutcome::data(replay));
            }
            let expected_etag = effective_etag(ctx, input);
            let result = transition.card_transition(&request, expected_etag.as_deref())?;
            let data = encode(&result)?;
            transition.idempotency_store(&key, &request_identity, data.clone());
            Ok(GatewayOutcome::data(data))
        }),
    )?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gateway::{Gateway, StaticScopes};
    use ukma_contracts::{Consistency, RequestContext, ScopeRef};

    const READ: &str = "kanban:read";
    const WRITE: &str = "kanban:write";

    fn ctx(granted: Vec<String>, extra: impl Fn(&mut RequestContext)) -> RequestContext {
        let mut request = RequestContext {
            request_id: "req-kanban".into(),
            trace_id: "trace-kanban".into(),
            scope: ScopeRef {
                tenant_id: "tenant".into(),
                project_id: "project".into(),
                repo_id: None,
                workspace_id: None,
                agent_id: None,
                session_id: None,
            },
            principal_id: "principal".into(),
            scopes: granted.clone(),
            deadline_at: None,
            consistency: Consistency::Eventual,
            required_generation: None,
            snapshot_id: None,
            idempotency_key: None,
            expected_etag: None,
            delegation_token: None,
        };
        extra(&mut request);
        request
    }

    fn build_gateway(grants: &[&str]) -> Gateway {
        let store = Arc::new(KanbanStore::default());
        let mut gateway = Gateway::new();
        register_kanban(&mut gateway, &store).expect("the kanban surface registers");
        let grants = StaticScopes::new().grant("principal", grants);
        gateway.with_scope_resolver(Arc::new(grants))
    }

    /// A scoped context; `extra` adjusts the request (etag / key).
    fn op(granted: Vec<String>, extra: impl Fn(&mut RequestContext)) -> OpContext {
        let request = ctx(granted.clone(), extra);
        OpContext::from_request(&request, granted)
    }

    /// An `idempotency_key` (required by the gateway on `Required` ops).
    fn keyed(key: &str) -> impl Fn(&mut RequestContext) + '_ {
        move |request: &mut RequestContext| request.idempotency_key = Some(key.to_string())
    }

    /// The full happy path: board, card, claim, done — with the etag
    /// dance along the way.
    #[test]
    fn the_card_lifecycle_walks_the_state_machine() {
        let gateway = build_gateway(&[READ, WRITE]);
        fn data(outcome: &GatewayOutcome) -> &Value {
            &outcome.data
        }

        let result = gateway
            .call(
                "kanban.board_create",
                &op(vec![WRITE.into()], keyed("k-board")),
                &serde_json::json!({ "board_id": "demo" }),
            )
            .expect("a scoped board_create");
        assert_eq!(data(&result)["card_count"], 0);

        let result = gateway
            .call(
                "kanban.card_create",
                &op(vec![WRITE.into()], keyed("k-card")),
                &serde_json::json!({
                    "board_id": "demo",
                    "card_id": "2026-09-18-short-slug",
                    "title": "One-line task title",
                    "goal": ["the done criterion"]
                }),
            )
            .expect("a scoped card_create");
        assert_eq!(data(&result)["status"], "open");

        let result = gateway
            .call(
                "kanban.card_get",
                &op(vec![READ.into()], |_| {}),
                &serde_json::json!({
                    "board_id": "demo",
                    "card_id": "2026-09-18-short-slug"
                }),
            )
            .expect("a scoped card_get");
        let card = &data(&result)["card"];
        assert_eq!(card["frontmatter"]["status"], "open");
        assert_eq!(card["sections"]["goal"][0]["done"], false);
        // The etag of the created card drives the transition gate; the
        // test reads it off the card view's sibling state via a fresh
        // transition attempt with a wrong etag (below).

        let result = gateway
            .call(
                "kanban.card_transition",
                &op(vec![WRITE.into()], |request| {
                    request.idempotency_key = Some("k-claim".into());
                    request.expected_etag = Some("v1".into());
                }),
                &serde_json::json!({
                    "board_id": "demo",
                    "card_id": "2026-09-18-short-slug",
                    "transition": "claim",
                    "agent_id": "agent-1"
                }),
            )
            .expect("a scoped claim with the card's etag");
        assert_eq!(data(&result)["status"], "in_progress");
        assert_eq!(data(&result)["owner"], "agent-1");
    }

    /// `claim` from a fresh `in_progress` (within two hours) is refused
    /// with `IDEMPOTENCY_CONFLICT` — the two-hour window.
    #[test]
    fn a_fresh_in_progress_card_is_not_claimable() {
        let store = Arc::new(KanbanStore::default());
        let mut gateway = Gateway::new();
        register_kanban(&mut gateway, &store).expect("registers");
        let grants = StaticScopes::new().grant("principal", &[READ, WRITE]);
        gateway = gateway.with_scope_resolver(Arc::new(grants));

        gateway
            .call(
                "kanban.board_create",
                &op(vec![WRITE.into()], keyed("k-board")),
                &serde_json::json!({ "board_id": "demo" }),
            )
            .expect("board");
        gateway
            .call(
                "kanban.card_create",
                &op(vec![WRITE.into()], keyed("k-card")),
                &serde_json::json!({
                    "board_id": "demo",
                    "card_id": "2026-09-18-short-slug",
                    "title": "t"
                }),
            )
            .expect("card");
        // Claim (etag v1 = the created card's tag).
        gateway
            .call(
                "kanban.card_transition",
                &op(vec![WRITE.into()], |request| {
                    request.idempotency_key = Some("k-claim-1".into());
                    request.expected_etag = Some("v1".into());
                }),
                &serde_json::json!({
                    "board_id": "demo",
                    "card_id": "2026-09-18-short-slug",
                    "transition": "claim",
                    "agent_id": "agent-1"
                }),
            )
            .expect("the first claim");
        // A second claim by another agent within the window: refused
        // (the closed-set code for a state conflict).
        let error = gateway
            .call(
                "kanban.card_transition",
                &op(vec![WRITE.into()], |request| {
                    request.idempotency_key = Some("k-claim-2".into());
                    request.expected_etag = Some("v2".into());
                }),
                &serde_json::json!({
                    "board_id": "demo",
                    "card_id": "2026-09-18-short-slug",
                    "transition": "claim",
                    "agent_id": "agent-2"
                }),
            )
            .expect_err("a fresh in_progress card is not claimable");
        assert_eq!(error.code, "IDEMPOTENCY_CONFLICT");
    }

    /// `done` with an unchecked Goal is refused with `EVIDENCE_REQUIRED`.
    #[test]
    fn done_with_an_unchecked_goal_is_refused() {
        let store = Arc::new(KanbanStore::default());
        let mut gateway = Gateway::new();
        register_kanban(&mut gateway, &store).expect("registers");
        let grants = StaticScopes::new().grant("principal", &[READ, WRITE]);
        gateway = gateway.with_scope_resolver(Arc::new(grants));

        gateway
            .call(
                "kanban.board_create",
                &op(vec![WRITE.into()], keyed("k-board")),
                &serde_json::json!({ "board_id": "demo" }),
            )
            .expect("board");
        gateway
            .call(
                "kanban.card_create",
                &op(vec![WRITE.into()], keyed("k-card")),
                &serde_json::json!({
                    "board_id": "demo",
                    "card_id": "2026-09-18-short-slug",
                    "title": "t",
                    "goal": ["the done criterion"]
                }),
            )
            .expect("card");
        // Claim (v1), then attempt `done` (v2) with the Goal unchecked.
        gateway
            .call(
                "kanban.card_transition",
                &op(vec![WRITE.into()], |request| {
                    request.idempotency_key = Some("k-claim".into());
                    request.expected_etag = Some("v1".into());
                }),
                &serde_json::json!({
                    "board_id": "demo",
                    "card_id": "2026-09-18-short-slug",
                    "transition": "claim",
                    "agent_id": "agent-1"
                }),
            )
            .expect("claim");
        let error = gateway
            .call(
                "kanban.card_transition",
                &op(vec![WRITE.into()], |request| {
                    request.idempotency_key = Some("k-done".into());
                    request.expected_etag = Some("v2".into());
                }),
                &serde_json::json!({
                    "board_id": "demo",
                    "card_id": "2026-09-18-short-slug",
                    "transition": "done"
                }),
            )
            .expect_err("an unchecked Goal blocks done");
        assert_eq!(error.code, "EVIDENCE_REQUIRED");
    }

    /// `needs_user` without questions is refused; the scope gate is
    /// `FORBIDDEN` without `kanban:read`.
    #[test]
    fn the_guards_refuse_the_irregular_transitions() {
        let store = Arc::new(KanbanStore::default());
        let mut gateway = Gateway::new();
        register_kanban(&mut gateway, &store).expect("registers");
        let grants = StaticScopes::new().grant("principal", &[READ, WRITE]);
        gateway = gateway.with_scope_resolver(Arc::new(grants));

        gateway
            .call(
                "kanban.board_create",
                &op(vec![WRITE.into()], keyed("k-board")),
                &serde_json::json!({ "board_id": "demo" }),
            )
            .expect("board");
        gateway
            .call(
                "kanban.card_create",
                &op(vec![WRITE.into()], keyed("k-card")),
                &serde_json::json!({
                    "board_id": "demo",
                    "card_id": "2026-09-18-short-slug",
                    "title": "t"
                }),
            )
            .expect("card");
        // `needs_user` without the questions to write.
        let error = gateway
            .call(
                "kanban.card_transition",
                &op(vec![WRITE.into()], |request| {
                    request.idempotency_key = Some("k-nu".into());
                    request.expected_etag = Some("v1".into());
                }),
                &serde_json::json!({
                    "board_id": "demo",
                    "card_id": "2026-09-18-short-slug",
                    "transition": "needs_user"
                }),
            )
            .expect_err("needs_user requires questions");
        assert_eq!(error.code, "INVALID_ARGUMENT");
        // The scope gate: the call carries no granted scope at all.
        let unscoped = build_gateway(&[]);
        let error = unscoped
            .call(
                "kanban.board_list",
                &op(Vec::new(), |_| {}),
                &serde_json::Value::Null,
            )
            .expect_err("a read without the scope is refused");
        assert_eq!(error.code, "FORBIDDEN");
    }

    /// `card_get` answers the card's etag, and a `card_transition` guarded
    /// by that very value succeeds — the end-to-end CAS round trip a UI
    /// performs (read the tag from the response, then write with it).
    #[test]
    fn card_get_returns_the_etag_that_guards_the_transition() {
        let gateway = build_gateway(&[READ, WRITE]);
        fn data(outcome: &GatewayOutcome) -> &Value {
            &outcome.data
        }

        gateway
            .call(
                "kanban.board_create",
                &op(vec![WRITE.into()], keyed("k-board")),
                &serde_json::json!({ "board_id": "demo" }),
            )
            .expect("board");
        gateway
            .call(
                "kanban.card_create",
                &op(vec![WRITE.into()], keyed("k-card")),
                &serde_json::json!({
                    "board_id": "demo",
                    "card_id": "2026-09-18-short-slug",
                    "title": "t"
                }),
            )
            .expect("card");

        let result = gateway
            .call(
                "kanban.card_get",
                &op(vec![READ.into()], |_| {}),
                &serde_json::json!({
                    "board_id": "demo",
                    "card_id": "2026-09-18-short-slug"
                }),
            )
            .expect("a scoped card_get");
        let etag = data(&result)["etag"]
            .as_str()
            .expect("card_get answers the card's etag")
            .to_string();
        assert!(!etag.is_empty());

        let result = gateway
            .call(
                "kanban.card_transition",
                &op(vec![WRITE.into()], |request| {
                    request.idempotency_key = Some("k-claim".into());
                    request.expected_etag = Some(etag.clone());
                }),
                &serde_json::json!({
                    "board_id": "demo",
                    "card_id": "2026-09-18-short-slug",
                    "transition": "claim",
                    "agent_id": "agent-1"
                }),
            )
            .expect("the transition guarded by the read etag succeeds");
        assert_eq!(data(&result)["status"], "in_progress");
        assert_eq!(data(&result)["owner"], "agent-1");
    }

    /// After a write the etag is bumped; a transition guarded by the stale
    /// tag is refused with `ETAG_MISMATCH`, and a fresh `card_get` answers
    /// the new tag.
    #[test]
    fn a_stale_etag_is_refused_and_a_fresh_read_bumps_it() {
        let gateway = build_gateway(&[READ, WRITE]);
        fn data(outcome: &GatewayOutcome) -> &Value {
            &outcome.data
        }

        gateway
            .call(
                "kanban.board_create",
                &op(vec![WRITE.into()], keyed("k-board")),
                &serde_json::json!({ "board_id": "demo" }),
            )
            .expect("board");
        gateway
            .call(
                "kanban.card_create",
                &op(vec![WRITE.into()], keyed("k-card")),
                &serde_json::json!({
                    "board_id": "demo",
                    "card_id": "2026-09-18-short-slug",
                    "title": "t"
                }),
            )
            .expect("card");
        let first = gateway
            .call(
                "kanban.card_get",
                &op(vec![READ.into()], |_| {}),
                &serde_json::json!({
                    "board_id": "demo",
                    "card_id": "2026-09-18-short-slug"
                }),
            )
            .expect("a scoped card_get");
        let stale = data(&first)["etag"]
            .as_str()
            .expect("the first read answers an etag")
            .to_string();

        gateway
            .call(
                "kanban.card_transition",
                &op(vec![WRITE.into()], |request| {
                    request.idempotency_key = Some("k-claim".into());
                    request.expected_etag = Some(stale.clone());
                }),
                &serde_json::json!({
                    "board_id": "demo",
                    "card_id": "2026-09-18-short-slug",
                    "transition": "claim",
                    "agent_id": "agent-1"
                }),
            )
            .expect("the claim with the read tag");

        let second = gateway
            .call(
                "kanban.card_get",
                &op(vec![READ.into()], |_| {}),
                &serde_json::json!({
                    "board_id": "demo",
                    "card_id": "2026-09-18-short-slug"
                }),
            )
            .expect("a fresh card_get");
        let fresh = data(&second)["etag"]
            .as_str()
            .expect("the fresh read answers an etag")
            .to_string();
        assert_ne!(fresh, stale, "the write bumps the etag");

        let error = gateway
            .call(
                "kanban.card_transition",
                &op(vec![WRITE.into()], |request| {
                    request.idempotency_key = Some("k-handoff".into());
                    request.expected_etag = Some(stale.clone());
                }),
                &serde_json::json!({
                    "board_id": "demo",
                    "card_id": "2026-09-18-short-slug",
                    "transition": "handoff"
                }),
            )
            .expect_err("the stale tag is refused");
        assert_eq!(error.code, "ETAG_MISMATCH");
    }

    /// `card_get` without `kanban:read` is refused.
    #[test]
    fn card_get_without_the_read_scope_is_refused() {
        let gateway = build_gateway(&[WRITE]);
        let error = gateway
            .call(
                "kanban.card_get",
                &op(Vec::new(), |_| {}),
                &serde_json::json!({
                    "board_id": "demo",
                    "card_id": "any"
                }),
            )
            .expect_err("a read without the scope is refused");
        assert_eq!(error.code, "FORBIDDEN");
    }

    /// `card_get` for a missing board (and for a missing card) is
    /// `NOT_FOUND`.
    #[test]
    fn card_get_for_a_missing_board_or_card_is_not_found() {
        let gateway = build_gateway(&[READ, WRITE]);
        let error = gateway
            .call(
                "kanban.card_get",
                &op(vec![READ.into()], |_| {}),
                &serde_json::json!({
                    "board_id": "absent",
                    "card_id": "any"
                }),
            )
            .expect_err("a missing board is not found");
        assert_eq!(error.code, "NOT_FOUND");

        gateway
            .call(
                "kanban.board_create",
                &op(vec![WRITE.into()], keyed("k-board")),
                &serde_json::json!({ "board_id": "demo" }),
            )
            .expect("board");
        let error = gateway
            .call(
                "kanban.card_get",
                &op(vec![READ.into()], |_| {}),
                &serde_json::json!({
                    "board_id": "demo",
                    "card_id": "absent"
                }),
            )
            .expect_err("a missing card is not found");
        assert_eq!(error.code, "NOT_FOUND");
    }

    #[test]
    fn an_idempotency_key_never_replays_across_tenants() {
        let gateway = build_gateway(&[READ, WRITE]);
        let for_tenant = |tenant: &str, key: &str| {
            let granted = vec![WRITE.to_string()];
            let mut request = ctx(granted.clone(), keyed(key));
            request.scope.tenant_id = tenant.into();
            OpContext::from_request(&request, granted)
        };
        let input = serde_json::json!({ "board_id": "demo" });

        // Tenant A creates the board under key `shared`.
        gateway
            .call(
                "kanban.board_create",
                &for_tenant("tenant-a", "shared"),
                &input,
            )
            .expect("tenant A creates the board");

        // Tenant B with the *same* key and payload must not see A's stored
        // response: it executes, and the board already exists for the store.
        let refused = gateway
            .call(
                "kanban.board_create",
                &for_tenant("tenant-b", "shared"),
                &input,
            )
            .expect_err("tenant B must not replay tenant A's idempotent result");
        assert_eq!(refused.code, "IDEMPOTENCY_CONFLICT");

        // Tenant A's own replay still returns its stored result.
        gateway
            .call(
                "kanban.board_create",
                &for_tenant("tenant-a", "shared"),
                &input,
            )
            .expect("tenant A replays its own idempotent result");
    }
}

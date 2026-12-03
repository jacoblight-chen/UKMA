//! Conversation sessions (MAPI-29..33, ADR-064).
//!
//! Split out of `service/mod.rs`. A child module may read its parent's
//! private names, so nothing here is more public than it was before.

use super::*;

impl MemoryService {
    // -- Session sub-domain (MAPI-29..33, ADR-064) ----------------------------

    /// Session visible to the caller, or `NOT_FOUND`.
    fn session_of<'a>(
        state: &'a ServiceState,
        requested: &ItemScope,
        session_id: &str,
    ) -> Result<&'a crate::session::SessionRecord> {
        let session = state
            .sessions
            .get(session_id)
            .filter(|session| session.state != crate::session::SessionState::Deleted)
            .ok_or_else(|| MemoryError::NotFound {
                resource: format!("session {session_id}"),
            })?;
        if session.tenant_id != requested.tenant_id
            || session.project_id != requested.project_id
            || requested
                .agent_id
                .as_deref()
                .is_some_and(|agent| agent != session.agent_id)
        {
            return Err(MemoryError::NotFound {
                resource: format!("session {session_id}"),
            });
        }
        Ok(session)
    }

    fn archive_uri(tenant: &str, project: &str, session_id: &str, ordinal: usize) -> String {
        format!("ukma://{tenant}/{project}/session/{session_id}/archive/{ordinal}")
    }

    /// `memory.session_append` (MAPI-29).
    pub fn session_append(
        &self,
        ctx: &RequestContext,
        request: &AppendTurn,
    ) -> Result<TurnReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_WRITE)?;
        if request.session_id.trim().is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "session_id".to_string(),
                reason: "must be non-empty".to_string(),
            });
        }
        let requested = ItemScope::from_context(ctx);
        let agent_id = requested
            .agent_id
            .clone()
            .unwrap_or_else(|| ctx.principal_id.clone());
        // ADR-069: when masking is active, the body is replaced before it is
        // stored. The digest is taken over the masked text so an idempotent retry
        // still matches.
        let digest = crate::session::digest_of(&request.text);
        let now = self.now();
        let mut state = self.lock();
        let masked = self.mask_on_write(&mut state, "text", &request.text)?;
        let digest = if masked == request.text {
            digest
        } else {
            crate::session::digest_of(&masked)
        };

        if state.sessions.contains_key(&request.session_id) {
            Self::session_of(&state, &requested, &request.session_id)?;
        } else {
            state.sessions.insert(
                request.session_id.clone(),
                crate::session::SessionRecord::new(
                    request.session_id.clone(),
                    requested.tenant_id.clone(),
                    requested.project_id.clone(),
                    agent_id,
                    now,
                ),
            );
        }
        let session = state
            .sessions
            .get_mut(&request.session_id)
            .expect("session just ensured");
        let (index, appended) =
            session.append(request.index, &request.role, &masked, digest, now)?;
        let etag = session.etag();
        Ok(TurnReceipt {
            session_id: request.session_id.clone(),
            index,
            etag,
            appended,
        })
    }

    /// `memory.session_get` (MAPI-30).
    pub fn session_get(&self, ctx: &RequestContext, request: &GetSession) -> Result<SessionView> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let requested = ItemScope::from_context(ctx);
        let state = self.lock();
        let session = Self::session_of(&state, &requested, &request.session_id)?;
        let turns = if request.include_turns {
            session
                .turns
                .values()
                .map(|turn| TurnView {
                    index: turn.index,
                    role: turn.role.clone(),
                    text: if turn.redacted {
                        None
                    } else {
                        Some(turn.text.clone())
                    },
                    redacted: turn.redacted,
                    created_at: crate::time::format_rfc3339(turn.created_at),
                })
                .collect()
        } else {
            Vec::new()
        };
        Ok(SessionView {
            session_id: session.session_id.clone(),
            state: session.state.as_str().to_string(),
            turn_count: session.turn_count() as u32,
            archived_through: session.archived_through,
            archives: session.archives.clone(),
            created_at: crate::time::format_rfc3339(session.created_at),
            updated_at: crate::time::format_rfc3339(session.updated_at),
            etag: session.etag(),
            turns,
        })
    }

    /// `memory.session_list` (MAPI-31).
    pub fn session_list(
        &self,
        ctx: &RequestContext,
        request: &ListSessions,
    ) -> Result<Page<SessionSummary>> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let requested = ItemScope::from_context(ctx);
        let wanted = match &request.state {
            Some(token) => Some(crate::session::SessionState::parse(token).ok_or_else(|| {
                MemoryError::InvalidArgument {
                    field: "state".to_string(),
                    reason: format!("unknown state `{token}`"),
                }
            })?),
            None => None,
        };
        let state = self.lock();
        let mut rows: Vec<SessionSummary> = state
            .sessions
            .values()
            .filter(|session| {
                session.tenant_id == requested.tenant_id
                    && session.project_id == requested.project_id
                    && (wanted.is_none() || Some(session.state) == wanted)
            })
            .map(|session| SessionSummary {
                session_id: session.session_id.clone(),
                state: session.state.as_str().to_string(),
                turn_count: session.turn_count() as u32,
                updated_at: crate::time::format_rfc3339(session.updated_at),
                etag: session.etag(),
            })
            .collect();
        rows.sort_by(|left, right| left.session_id.cmp(&right.session_id));
        Page::of(rows, &request.page)
    }

    /// `memory.session_commit` (MAPI-32).
    pub fn session_commit(
        &self,
        ctx: &RequestContext,
        request: &CommitSession,
    ) -> Result<SessionCommit> {
        self.authorizer.require_scope(ctx, SCOPE_WRITE)?;
        let requested = ItemScope::from_context(ctx);
        let now = self.now();
        let mut state = self.lock();
        Self::session_of(&state, &requested, &request.session_id)?;
        let session = state
            .sessions
            .get_mut(&request.session_id)
            .expect("session visible");
        let tenant = session.tenant_id.clone();
        let project = session.project_id.clone();
        let ordinal = session.archives.len() + 1;
        let uri = Self::archive_uri(&tenant, &project, &request.session_id, ordinal);
        let archived_through = session.commit(request.retain_recent_turns, uri.clone(), now)?;
        let etag = session.etag();
        let archive_uri = archived_through.map(|_| uri);
        // `extract: true` records a durable request; it never calls a model from
        // the domain (ADR-065). The request id is deterministic for a session
        // range, so a retried commit cannot queue the same range twice.
        let job_id = match (request.extract, archived_through) {
            (true, Some(through)) => {
                let request_id = format!("job:extract:{}:{through}", request.session_id);
                state
                    .extraction_requests
                    .entry(request_id.clone())
                    .or_insert_with(|| ExtractionRequest {
                        request_id: request_id.clone(),
                        session_id: request.session_id.clone(),
                        from_index: 0,
                        through_index: through,
                        created_at: now,
                    });
                Some(request_id)
            }
            _ => None,
        };
        Ok(SessionCommit {
            session_id: request.session_id.clone(),
            archive_uri,
            archived_through,
            job_id,
            etag,
        })
    }

    /// `memory.session_delete` (MAPI-33).
    pub fn session_delete(
        &self,
        ctx: &RequestContext,
        request: &DeleteSession,
    ) -> Result<SessionDeletionReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_SESSION_MANAGE)?;
        if request.reason.trim().is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "reason".to_string(),
                reason: "a deletion needs a recorded reason".to_string(),
            });
        }
        let requested = ItemScope::from_context(ctx);
        let now = self.now();
        let mut state = self.lock();
        Self::session_of(&state, &requested, &request.session_id)?;
        let session = state
            .sessions
            .get_mut(&request.session_id)
            .expect("session visible");
        session.delete(now)?;
        Ok(SessionDeletionReceipt {
            session_id: request.session_id.clone(),
            tombstoned_at: crate::time::format_rfc3339(now),
            deletion_ledger_ref: format!(
                "ukma://{}/{}/session/{}/deletion/{}",
                session.tenant_id, session.project_id, request.session_id, now
            ),
        })
    }
}

//! Local history import (MAPI-45, Phase 11 S10 / G-110, ADR-098).
//!
//! `memory.import_history` accepts the caller's own local agent log
//! (Claude-Code style, JSONL or plain JSON) and converts it into
//! session/episode memory objects in the caller's own sandbox, under
//! `memory:write`. The `import_key` is the idempotency identity: the same
//! key with the same content is a no-op replay, the same key with
//! different content conflicts. `preview: true` parses only (no writes),
//! the key is not consumed, so the real import can follow.
//!
//! Privacy: every turn body is passed through `mask_on_write` before it is
//! stored, and the digest is taken over the masked text so a retry of the
//! same plaintext still matches. The `memory.history.imported` event is
//! recorded through the outbox (a no-op without one, like every other
//! domain operation).

use std::collections::BTreeMap;

use super::governance::ROOT_PURGE_AFTER_DAYS;
use super::*;
use crate::domain::{HistoryImportReceipt, ImportProvenance, ImportedSessionRef};

/// Maximum import size (bytes).
const MAX_IMPORT_BYTES: usize = 16 * 1024 * 1024;
/// The group name when a turn has no `session_id` field.
const DEFAULT_GROUP: &str = "default";

/// One parsed turn of an imported history.
#[derive(Debug, Clone)]
struct Turn {
    role: String,
    text: String,
}

impl MemoryService {
    /// `memory.import_history` (MAPI-45, Phase 11 S10 / G-110, ADR-098).
    pub fn import_history(
        &self,
        ctx: &RequestContext,
        request: &crate::domain::HistoryImport,
    ) -> Result<crate::domain::HistoryImportReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_WRITE)?;
        if request.import_key.trim().is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "import_key".to_string(),
                reason: "must be a non-empty key identifying the imported history".to_string(),
            });
        }
        if request.content.len() > MAX_IMPORT_BYTES {
            return Err(MemoryError::ResourceLimit {
                detail: format!(
                    "history import exceeds the {} byte limit ({} bytes)",
                    MAX_IMPORT_BYTES,
                    request.content.len()
                ),
            });
        }
        let (format, groups) = parse_history(&request.content)?;
        let content_hash = sha256_hex(&request.content);
        let requested = ItemScope::from_context(ctx);
        let tenant_id = requested.tenant_id.clone();
        let project_id = requested.project_id.clone();
        let now = self.now();

        // Idempotency on the import key: same key + same content is a no-op
        // replay; same key + different content is a conflict (the key is the
        // identity of the imported history).
        {
            let state = self.lock();
            if let Some(previous) = state.imports.get(&request.import_key) {
                if previous.content_hash == content_hash {
                    return Ok(HistoryImportReceipt {
                        import_key: request.import_key.clone(),
                        changed: false,
                        idempotent_replay: true,
                        format: previous.format.clone(),
                        session_count: previous.session_count,
                        turn_count: previous.turn_count,
                        session_ids: previous
                            .sessions
                            .iter()
                            .map(|entry| entry.session_id.clone())
                            .collect(),
                        content_hash,
                        provenance: Some(previous.clone()),
                    });
                }
                return Err(MemoryError::IdempotencyConflict {
                    key: request.import_key.clone(),
                });
            }
        }

        // Preview: parse only. No writes, and the key is not consumed, so the
        // real import (same key, same content) still happens afterwards.
        if request.preview {
            return Ok(HistoryImportReceipt {
                import_key: request.import_key.clone(),
                changed: false,
                idempotent_replay: false,
                format,
                session_count: groups.len() as u32,
                turn_count: groups.values().map(|turns| turns.len() as u32).sum(),
                session_ids: Vec::new(),
                content_hash,
                provenance: None,
            });
        }

        // The imported objects belong to the caller's sandbox: the session and
        // agent come from the request context (the agent falls back to the
        // principal, like `memory.session_append`). The session ids inside the
        // source log stay in `source_refs` and the provenance only.
        let agent_id = requested
            .agent_id
            .clone()
            .unwrap_or_else(|| ctx.principal_id.clone());

        let mut state = self.lock();
        let mut session_ids = Vec::new();
        let mut session_refs = Vec::new();
        let mut total_turns = 0u32;
        for (log_session_id, turns) in &groups {
            let session_id = format!("import:{}:{log_session_id}", request.import_key);
            // ADR-069: mask each body before it is stored; the digest is over
            // the masked text so a retry of the same plaintext still matches.
            // The masking loop ends the mutable borrow before the session
            // borrow below starts (NLL keeps them separate).
            let mut masked_turns: Vec<(String, String)> = Vec::with_capacity(turns.len());
            for turn in turns {
                let masked = self.mask_on_write(&mut state, "history_import", &turn.text)?;
                masked_turns.push((turn.role.clone(), masked));
            }
            let session = state.sessions.entry(session_id.clone()).or_insert_with(|| {
                crate::session::SessionRecord::new(
                    session_id.clone(),
                    tenant_id.clone(),
                    project_id.clone(),
                    agent_id.clone(),
                    now,
                )
            });
            let mut turn_count = 0u32;
            for (role, masked) in &masked_turns {
                // The digest is always over the masked text; when unmasked the
                // masked text is the raw text, so this matches the digest a
                // plaintext retry would compute.
                let digest = crate::session::digest_of(masked);
                session.append(None, role, masked, digest, now)?;
                turn_count += 1;
            }
            let episode_id = format!("mem:{}:{}:{}", tenant_id, project_id, state.next_sequence());
            let summary = format!(
                "Imported history {} / {}: {} turns",
                request.import_key, log_session_id, turn_count
            );
            let evidence = vec![crate::domain::Evidence {
                evidence_id: format!("ev-import:{}:{log_session_id}", request.import_key),
                source_ref: format!("import:{}:{log_session_id}", request.import_key),
                confidence: 1.0,
                source_group: "import".to_string(),
            }];
            for entry in &evidence {
                entry.validate()?;
            }
            let task_id = ctx
                .scope
                .workspace_id
                .clone()
                .unwrap_or_else(|| "task-unspecified".to_string());
            let episode = crate::episodic::Episode {
                id: episode_id.clone(),
                session_id: session_id.clone(),
                task_id,
                agent_id: agent_id.clone(),
                depth: 0,
                created_at: now,
                episode_type: crate::domain::EpisodeType::ConversationTurn,
                summary: summary.clone(),
                full_text_ref: None,
                key_facts: Vec::new(),
                outcome: crate::domain::EpisodeOutcome::Success,
                importance_score: 0.5,
                fold_level: 0,
                parent_episode_id: None,
                source_refs: vec![
                    format!("import:{}", request.import_key),
                    format!("log_session:{log_session_id}"),
                ],
                trust: Trust::default(),
                state: crate::domain::EpisodeState::Active,
                held_from: None,
                active_until: fsrs::effective_active_until(now, None, 0),
                purge_after: now + ROOT_PURGE_AFTER_DAYS * 86_400,
                fsrs: FsrsState::default(),
                last_review: now,
                last_referenced_at: None,
                legal_hold: false,
                pinned: false,
                pending_review: false,
                active_job: false,
                protected_refs: Vec::new(),
                language: "en".to_string(),
            };
            episode.validate()?;
            // The imported (masked) turn text is kept on the record so the
            // import is searchable and retrievable, like any other memory.
            let body = masked_turns
                .iter()
                .map(|(role, text)| format!("[{role}] {text}"))
                .collect::<Vec<_>>()
                .join("\n");
            state.items.insert(
                episode_id.clone(),
                MemoryItem {
                    kind: MemoryKind::Episodic,
                    scope: requested.clone(),
                    revisions: MemoryRecord::new(
                        episode_id.clone(),
                        summary,
                        body,
                        evidence,
                        now,
                        agent_id.clone(),
                    ),
                    episode: Some(episode),
                    windows: Vec::new(),
                    tombstoned: false,
                    verification: VerificationState::Unverified,
                    fold_level: 0,
                    translations: Vec::new(),
                    user_signals: Vec::new(),
                },
            );
            session_refs.push(ImportedSessionRef {
                log_session_id: log_session_id.clone(),
                session_id: session_id.clone(),
                episode_id,
                turn_count,
            });
            session_ids.push(session_id);
            total_turns += turn_count;
        }
        let provenance = ImportProvenance {
            import_key: request.import_key.clone(),
            tenant_id: tenant_id.clone(),
            project_id: project_id.clone(),
            content_hash: content_hash.clone(),
            format,
            session_count: session_refs.len() as u32,
            turn_count: total_turns,
            sessions: session_refs.clone(),
            created_at: now,
        };
        state
            .imports
            .insert(request.import_key.clone(), provenance.clone());
        drop(state);

        self.record_event(
            "memory.history.imported",
            &request.import_key,
            self.now() as u64,
            ctx.idempotency_key.clone(),
            serde_json::json!({
                "import_key": request.import_key,
                "tenant_id": provenance.tenant_id,
                "project_id": provenance.project_id,
                "content_hash": provenance.content_hash,
                "format": format!("{:?}", provenance.format).to_lowercase(),
                "session_count": provenance.session_count,
                "turn_count": provenance.turn_count,
            }),
        );

        Ok(HistoryImportReceipt {
            import_key: request.import_key.clone(),
            changed: true,
            idempotent_replay: false,
            format: provenance.format.clone(),
            session_count: provenance.session_count,
            turn_count: provenance.turn_count,
            session_ids,
            content_hash,
            provenance: Some(provenance),
        })
    }
}

/// Parse history content into groups keyed by log-session id. The format is
/// detected: a JSON document (array or object of turns) is `json` when the
/// turns carry a `role`/`content` shape and `claude_code` when it is a plain
/// array of that shape; JSONL (one object per line) is `generic_jsonl`.
/// Anything that is neither is an invalid argument (surfaced as
/// `INVALID_SCHEMA` by the gateway for this operation).
fn parse_history(
    content: &str,
) -> Result<(crate::domain::HistoryFormat, BTreeMap<String, Vec<Turn>>)> {
    use crate::domain::HistoryFormat;

    let trimmed = content.trim();
    if trimmed.is_empty() {
        return Err(MemoryError::InvalidArgument {
            field: "content".to_string(),
            reason: "must be non-empty history content".to_string(),
        });
    }
    // A whole-document parse is `json`/`claude_code`; when that fails the
    // content is JSONL: one JSON object per line.
    let (documents, is_jsonl, is_array) = match serde_json::from_str::<serde_json::Value>(trimmed) {
        Ok(value) => {
            let documents: Vec<serde_json::Value> = match &value {
                serde_json::Value::Array(items) => items.clone(),
                serde_json::Value::Object(_) => vec![value.clone()],
                _ => {
                    return Err(MemoryError::InvalidArgument {
                        field: "content".to_string(),
                        reason: "content must be a JSON array or object of turns".to_string(),
                    })
                }
            };
            (documents, false, value.is_array())
        }
        Err(_) => {
            let mut lines = Vec::new();
            for line in trimmed.lines() {
                let line = line.trim();
                if line.is_empty() {
                    continue;
                }
                lines.push(
                    serde_json::from_str::<serde_json::Value>(line).map_err(|_| {
                        MemoryError::InvalidArgument {
                            field: "content".to_string(),
                            reason: format!("line is not a JSON object: {line}"),
                        }
                    })?,
                );
            }
            if lines.is_empty() {
                return Err(MemoryError::InvalidArgument {
                    field: "content".to_string(),
                    reason: "content is neither a JSON document nor JSONL".to_string(),
                });
            }
            (lines, true, false)
        }
    };
    let mut groups: BTreeMap<String, Vec<Turn>> = BTreeMap::new();
    for document in &documents {
        let object = document
            .as_object()
            .ok_or_else(|| MemoryError::InvalidArgument {
                field: "content".to_string(),
                reason: "every entry must be a turn object".to_string(),
            })?;
        let role = object
            .get("role")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| MemoryError::InvalidArgument {
                field: "content".to_string(),
                reason: "every turn needs a `role`".to_string(),
            })?;
        let text = turn_text(object);
        let group = object
            .get("session_id")
            .or_else(|| object.get("sessionId"))
            .and_then(serde_json::Value::as_str)
            .unwrap_or(DEFAULT_GROUP)
            .to_string();
        if group.trim().is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "content".to_string(),
                reason: "`session_id` must be non-empty when present".to_string(),
            });
        }
        groups.entry(group).or_default().push(Turn {
            role: role.to_string(),
            text,
        });
    }
    if groups.is_empty() {
        return Err(MemoryError::InvalidArgument {
            field: "content".to_string(),
            reason: "content has no turns".to_string(),
        });
    }
    let format = if is_jsonl {
        HistoryFormat::GenericJsonl
    } else if is_array {
        HistoryFormat::ClaudeCode
    } else {
        HistoryFormat::Json
    };
    Ok((format, groups))
}

/// The text of a turn: `content` may be a string or a list of
/// `{type: "text", text}` parts (Claude-Code); `text` is the fallback.
fn turn_text(object: &serde_json::Map<String, serde_json::Value>) -> String {
    let content = object.get("content").or_else(|| object.get("text"));
    match content {
        Some(serde_json::Value::String(text)) => text.clone(),
        Some(serde_json::Value::Array(parts)) => parts
            .iter()
            .filter_map(|part| {
                part.get("text")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_string)
            })
            .collect::<Vec<_>>()
            .join("\n"),
        Some(serde_json::Value::Object(_)) => String::new(),
        _ => String::new(),
    }
}

/// sha256 of the content, hex (the import idempotency identity).
fn sha256_hex(text: &str) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(text.as_bytes());
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::HistoryFormat;
    use storage_ports::testing::InMemoryArtifact;
    use ukma_contracts::Consistency;

    const TENANT: &str = "tenant-import";
    const PROJECT: &str = "project-import";

    fn ctx(scopes: &[&str]) -> RequestContext {
        RequestContext {
            request_id: "req-import".into(),
            trace_id: "trace-import".into(),
            scope: ScopeRef {
                tenant_id: TENANT.into(),
                project_id: PROJECT.into(),
                repo_id: None,
                workspace_id: None,
                agent_id: Some("agent-import".into()),
                session_id: Some("session-import".into()),
            },
            principal_id: "principal-import".into(),
            scopes: scopes.iter().map(|s| s.to_string()).collect(),
            deadline_at: None,
            consistency: Consistency::ReadYourWrites,
            required_generation: None,
            snapshot_id: None,
            idempotency_key: Some("idem-import".into()),
            expected_etag: None,
            delegation_token: None,
        }
    }

    fn claude_code() -> String {
        serde_json::json!([
            { "role": "user", "content": "build the gateway" },
            { "role": "assistant", "content": "done" },
            {
                "role": "user",
                "sessionId": "log-b",
                "content": [{ "type": "text", "text": "deploy it" }]
            }
        ])
        .to_string()
    }

    /// Happy path: a Claude-Code file imports into the caller's sandbox and
    /// the content is findable through `memory.search`.
    #[test]
    fn a_claude_code_file_imports_and_is_searchable() {
        let service = MemoryService::new();
        let service = service.with_artifacts(Arc::new(InMemoryArtifact::new()));
        let receipt = service
            .import_history(
                &ctx(&["memory:write"]),
                &crate::domain::HistoryImport {
                    import_key: "key-1".into(),
                    content: claude_code(),
                    preview: false,
                },
            )
            .expect("import");
        assert_eq!(receipt.format, HistoryFormat::ClaudeCode);
        assert_eq!(receipt.session_count, 2);
        assert_eq!(receipt.turn_count, 3);
        assert!(receipt.changed);
        assert!(!receipt.idempotent_replay);
        assert_eq!(
            receipt.session_ids,
            vec![
                "import:key-1:default".to_string(),
                "import:key-1:log-b".to_string()
            ]
        );
        let state = service.lock();
        assert_eq!(state.sessions.len(), 2);
        assert_eq!(state.items.len(), 2);
        assert!(state.imports.contains_key("key-1"));
        // The imported episode is visible to the caller (same sandbox).
        let item = state.items.values().next().expect("an episode");
        assert!(
            item.scope
                .same_sandbox(&ItemScope::from_context(&ctx(&["memory:write"]))),
            "the imported episode must be visible to the importing caller"
        );
        // The imported turn text is searchable.
        drop(state);
        let page = service
            .search(
                &ctx(&["memory:read"]),
                &crate::domain::SearchMemory {
                    query: crate::domain::MemoryQuery {
                        query: "build the gateway".into(),
                        kinds: Vec::new(),
                        language: None,
                        after: None,
                        before: None,
                        min_trust: None,
                        max_results: 10,
                        detail: crate::domain::DetailLevel::Full,
                        max_tokens: 400,
                        rerank: None,
                        namespaces: Vec::new(),
                        plan: false,
                        tenant_wide: false,
                    },
                },
            )
            .expect("search");
        let joined: String = page
            .items
            .iter()
            .filter_map(|view| view.content.clone())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(
            joined.contains("build the gateway"),
            "the imported content must be findable through memory.search: {joined}"
        );
    }

    /// An idempotent replay: the same key + the same content is a no-op.
    #[test]
    fn a_reimport_with_the_same_key_and_content_is_a_noop() {
        let service = MemoryService::new();
        let first = service
            .import_history(
                &ctx(&["memory:write"]),
                &crate::domain::HistoryImport {
                    import_key: "key-1".into(),
                    content: claude_code(),
                    preview: false,
                },
            )
            .expect("first import");
        assert!(first.changed);
        let second = service
            .import_history(
                &ctx(&["memory:write"]),
                &crate::domain::HistoryImport {
                    import_key: "key-1".into(),
                    content: claude_code(),
                    preview: false,
                },
            )
            .expect("replay");
        assert!(!second.changed);
        assert!(second.idempotent_replay);
        assert_eq!(second.turn_count, first.turn_count);
        let state = service.lock();
        assert_eq!(state.sessions.len(), 2, "a replay must not duplicate");
        assert_eq!(state.items.len(), 2, "a replay must not duplicate");
    }

    /// The same key with different content conflicts.
    #[test]
    fn the_same_key_with_different_content_conflicts() {
        let service = MemoryService::new();
        service
            .import_history(
                &ctx(&["memory:write"]),
                &crate::domain::HistoryImport {
                    import_key: "key-1".into(),
                    content: claude_code(),
                    preview: false,
                },
            )
            .expect("first import");
        let error = service
            .import_history(
                &ctx(&["memory:write"]),
                &crate::domain::HistoryImport {
                    import_key: "key-1".into(),
                    content: serde_json::json!([
                        { "role": "user", "content": "different" }
                    ])
                    .to_string(),
                    preview: false,
                },
            )
            .expect_err("different content under the same key");
        assert!(
            matches!(error, MemoryError::IdempotencyConflict { .. }),
            "expected an idempotency conflict, got {error:?}"
        );
    }

    /// `preview: true` parses only: no writes, the key is not consumed.
    #[test]
    fn a_preview_writes_nothing_and_does_not_consume_the_key() {
        let service = MemoryService::new();
        let preview = service
            .import_history(
                &ctx(&["memory:write"]),
                &crate::domain::HistoryImport {
                    import_key: "key-1".into(),
                    content: claude_code(),
                    preview: true,
                },
            )
            .expect("preview");
        assert!(!preview.changed);
        assert!(preview.provenance.is_none());
        assert_eq!(preview.session_count, 2);
        let state = service.lock();
        assert!(
            state.sessions.is_empty(),
            "a preview must not write sessions"
        );
        assert!(state.items.is_empty(), "a preview must not write episodes");
        assert!(
            !state.imports.contains_key("key-1"),
            "a preview must not consume the key"
        );
        drop(state);
        // The real import can follow the preview.
        let real = service
            .import_history(
                &ctx(&["memory:write"]),
                &crate::domain::HistoryImport {
                    import_key: "key-1".into(),
                    content: claude_code(),
                    preview: false,
                },
            )
            .expect("real import after preview");
        assert!(real.changed);
    }

    /// JSONL is detected and grouped; a missing `session_id` is one group.
    #[test]
    fn jsonl_is_detected_and_grouped_by_session_id() {
        let service = MemoryService::new();
        let content = "\
            {\"role\":\"user\",\"content\":\"line one\"}
            {\"role\":\"assistant\",\"content\":\"line two\",\"session_id\":\"log-x\"}
        ";
        let receipt = service
            .import_history(
                &ctx(&["memory:write"]),
                &crate::domain::HistoryImport {
                    import_key: "key-2".into(),
                    content: content.to_string(),
                    preview: false,
                },
            )
            .expect("import");
        assert_eq!(receipt.format, HistoryFormat::GenericJsonl);
        assert_eq!(receipt.session_count, 2);
        assert_eq!(receipt.turn_count, 2);
    }

    /// Malformed content is an invalid argument (INVALID_SCHEMA on the wire).
    #[test]
    fn malformed_content_is_an_invalid_argument() {
        let service = MemoryService::new();
        for (name, content) in [
            ("garbage", "definitely not json at all {"),
            ("wrong shape", "{\"no\": \"role\"}"),
            ("wrong element", "42"),
            ("empty", "   "),
            ("bad jsonl line", "{\"role\":\"user\"}\nnot json"),
        ] {
            let error = service
                .import_history(
                    &ctx(&["memory:write"]),
                    &crate::domain::HistoryImport {
                        import_key: "key-bad".into(),
                        content: content.to_string(),
                        preview: false,
                    },
                )
                .expect_err("an error is expected");
            assert!(
                matches!(error, MemoryError::InvalidArgument { .. }),
                "{name}: expected an invalid argument, got {error:?}"
            );
        }
        // The empty key is also an invalid argument, before the content.
        let error = service
            .import_history(
                &ctx(&["memory:write"]),
                &crate::domain::HistoryImport {
                    import_key: "  ".into(),
                    content: claude_code(),
                    preview: false,
                },
            )
            .expect_err("empty key");
        assert!(matches!(error, MemoryError::InvalidArgument { .. }));
    }

    /// Oversized content is a resource limit.
    #[test]
    fn oversized_content_is_a_resource_limit() {
        let service = MemoryService::new();
        let content = "a".repeat(MAX_IMPORT_BYTES + 1);
        let error = service
            .import_history(
                &ctx(&["memory:write"]),
                &crate::domain::HistoryImport {
                    import_key: "key-big".into(),
                    content,
                    preview: false,
                },
            )
            .expect_err("oversized");
        assert!(
            matches!(error, MemoryError::ResourceLimit { .. }),
            "got {error:?}"
        );
    }

    /// Without `memory:write` the import is forbidden.
    #[test]
    fn without_the_write_scope_the_import_is_forbidden() {
        let service = MemoryService::new();
        let error = service
            .import_history(
                &ctx(&["memory:read"]),
                &crate::domain::HistoryImport {
                    import_key: "key-1".into(),
                    content: claude_code(),
                    preview: false,
                },
            )
            .expect_err("no write scope");
        assert!(
            matches!(error, MemoryError::Forbidden { .. }),
            "expected forbidden, got {error:?}"
        );
    }
}

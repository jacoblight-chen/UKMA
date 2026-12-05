//! Agent-to-agent sharing (S11-S09, ADR-097).
//!
//! `peers.share` / `peers.list` / `peers.revoke` / `peers.status` manage the
//! grant lifecycle for sharing a writable `ukma://` namespace path across
//! agents in the same tenant. A grant is an ACL entry (`read` / `read_write`)
//! on a path: the owning agent shares, revokes, and inspects it; a grantee
//! reads (or reads+writes) the shared path through the namespace ops, where
//! the ACL filter in [`namespaces`] enforces it. All are own-tenant only,
//! idempotent, and audited (`peers.share.granted` / `peers.share.revoked`).
//!
//! Split out of `service/mod.rs`. A child module may read its parent's private
//! names, so nothing here is more public than it was before.

use super::*;
use crate::domain::{
    PeerGrant, PeerGrantList, PeerGrantState, PeerList, PeerRevoke, PeerRevokeReceipt, PeerShare,
    PeerShareReceipt, PeerStatus, PeerStatusView,
};

fn ns_key(ctx: &RequestContext, path: &str) -> String {
    format!("{}|{}|{}", ctx.scope.tenant_id, ctx.scope.project_id, path)
}

/// Format a Unix-seconds instant as an RFC3339 UTC string
/// (`YYYY-MM-DDTHH:MM:SSZ`).
fn rfc3339(secs: i64) -> String {
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let hour = rem / 3600;
    let min = (rem / 60) % 60;
    let sec = rem % 60;
    // civil_from_days (Howard Hinnant): 0 == 1970-01-01.
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        y, m, d, hour, min, sec
    )
}

/// A deterministic grant identifier: one grant per (path, grantee) in a
/// (tenant, project). Re-sharing the same pair is a no-op or an upgrade.
fn grant_id(ctx: &RequestContext, path: &str, grantee: &str) -> String {
    format!(
        "grant-{}|{}|{}|{}",
        ctx.scope.tenant_id, ctx.scope.project_id, path, grantee
    )
}

impl MemoryService {
    /// `peers.share`: share `request.resource` with `request.grantee_agent_id`
    /// at `request.permission`. The calling agent must be the resource's owner;
    /// a self-grant is refused. Idempotent: re-sharing an active grant with the
    /// same permission is a no-op; with a different permission it is a conflict
    /// (revoke first). Records `peers.share.granted`.
    pub fn peer_share(
        &self,
        ctx: &RequestContext,
        request: &PeerShare,
    ) -> Result<PeerShareReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_PEERS_SHARE)?;
        let caller = ctx.scope.agent_id.clone();
        // A self-grant is meaningless: the owner already has full access.
        if Some(request.grantee_agent_id.as_str()) == caller.as_deref() {
            return Err(MemoryError::InvalidArgument {
                field: "grantee_agent_id".to_string(),
                reason: "self-grant is refused (the owner already has full access)".to_string(),
            });
        }
        let fingerprint = request_fingerprint(
            "peers.share",
            &format!(
                "{}|{}|{:?}",
                request.resource.path, request.grantee_agent_id, request.permission
            ),
        );
        let mut state = self.lock();
        let key = ns_key(ctx, &request.resource.path);
        // Idempotency: same key + different fingerprint is a conflict; the same
        // fingerprint replays the stored grant (idempotent_replay).
        if let Some(key) = &ctx.idempotency_key {
            if let Some(previous) = state.idempotency.get(key) {
                if previous.fingerprint != fingerprint {
                    return Err(MemoryError::IdempotencyConflict { key: key.clone() });
                }
                let stored = state
                    .peer_grants
                    .get(&previous.resource_id)
                    .ok_or_else(|| MemoryError::NotFound {
                        resource: previous.resource_id.clone(),
                    })?;
                return Ok(PeerShareReceipt {
                    grant: stored.clone(),
                    idempotent_replay: true,
                });
            }
        }
        // The resource must exist and be owned by the calling agent; a
        // tenant-shared resource (no owner) cannot be shared as a grant.
        let resource = state
            .namespaces
            .get(&key)
            .ok_or_else(|| MemoryError::NotFound {
                resource: request.resource.path.clone(),
            })?;
        let caller = caller.ok_or_else(|| MemoryError::InvalidArgument {
            field: "agent_id".to_string(),
            reason: "the caller must be an agent to share a resource".to_string(),
        })?;
        let owner =
            resource
                .owner_agent_id
                .clone()
                .ok_or_else(|| MemoryError::InvalidArgument {
                    field: "resource".to_string(),
                    reason: format!(
                        "{} is tenant-shared (no owner); only an owned resource can be shared",
                        request.resource.path
                    ),
                })?;
        if owner != caller {
            return Err(MemoryError::Forbidden {
                required_scope: format!(
                    "peers:share on {} (owned by {})",
                    request.resource.path, owner
                ),
            });
        }
        let id = grant_id(ctx, &request.resource.path, &request.grantee_agent_id);
        // Natural dedup: an existing grant for this (path, grantee).
        if let Some(grant) = state.peer_grants.get(&id) {
            if grant.revoked_at.is_none() {
                if grant.permission == request.permission {
                    // No-op: the grant is already in force at this permission.
                    return Ok(PeerShareReceipt {
                        grant: grant.clone(),
                        idempotent_replay: false,
                    });
                }
                // A different permission on an active grant requires a revoke
                // first (an in-place upgrade would blur the audit trail).
                return Err(MemoryError::StateConflict {
                    resource: id.clone(),
                    state: format!("active at {:?}", grant.permission),
                    operation: format!("peers.share at {:?}", request.permission),
                });
            }
        }
        // Create (or re-create after a revoke) the grant.
        let grant = PeerGrant {
            grant_id: id.clone(),
            tenant_id: ctx.scope.tenant_id.clone(),
            project_id: ctx.scope.project_id.clone(),
            path: request.resource.path.clone(),
            owner_agent_id: owner.clone(),
            grantee_agent_id: request.grantee_agent_id.clone(),
            permission: request.permission,
            created_at: rfc3339(self.now()),
            revoked_at: None,
        };
        state.peer_grants.insert(id.clone(), grant.clone());
        if let Some(key) = &ctx.idempotency_key {
            state.idempotency.insert(
                key.clone(),
                IdempotentOutcome {
                    fingerprint,
                    resource_id: id.clone(),
                    etag: id.clone(),
                },
            );
        }
        self.record_event(
            "peers.share.granted",
            &request.resource.path,
            self.now() as u64,
            ctx.idempotency_key.clone(),
            serde_json::json!({
                "grant_id": id,
                "grantee": request.grantee_agent_id,
                "permission": format!("{:?}", request.permission),
            }),
        );
        Ok(PeerShareReceipt {
            grant,
            idempotent_replay: false,
        })
    }

    /// `peers.list`: list the grants where `request.agent_id` (default: the
    /// calling agent) is a party — the owner or the grantee. Sorted by
    /// `grant_id` for a stable, deterministic order.
    pub fn peer_list(&self, ctx: &RequestContext, request: &PeerList) -> Result<PeerGrantList> {
        self.authorizer.require_scope(ctx, SCOPE_PEERS_LIST)?;
        let state = self.lock();
        let agent = request
            .agent_id
            .clone()
            .or_else(|| ctx.scope.agent_id.clone())
            .ok_or_else(|| MemoryError::InvalidArgument {
                field: "agent_id".to_string(),
                reason: "no agent to list grants for".to_string(),
            })?;
        let mut grants: Vec<PeerGrant> = state
            .peer_grants
            .values()
            .filter(|grant| grant.owner_agent_id == agent || grant.grantee_agent_id == agent)
            .cloned()
            .collect();
        grants.sort_by(|a, b| a.grant_id.cmp(&b.grant_id));
        Ok(PeerGrantList { grants })
    }

    /// `peers.revoke`: the owner revokes a grant. A revoke of an already
    /// revoked grant is an idempotent no-op. Records `peers.share.revoked`.
    pub fn peer_revoke(
        &self,
        ctx: &RequestContext,
        request: &PeerRevoke,
    ) -> Result<PeerRevokeReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_PEERS_REVOKE)?;
        let mut state = self.lock();
        let grant =
            state
                .peer_grants
                .get(&request.grant_id)
                .ok_or_else(|| MemoryError::NotFound {
                    resource: request.grant_id.clone(),
                })?;
        // Only the owner may revoke a grant.
        if ctx.scope.agent_id.as_deref() != Some(grant.owner_agent_id.as_str()) {
            return Err(MemoryError::Forbidden {
                required_scope: format!("peers:revoke on {}", request.grant_id),
            });
        }
        // Idempotent no-op: the grant is already revoked.
        if grant.revoked_at.is_some() {
            return Ok(PeerRevokeReceipt {
                grant: grant.clone(),
                idempotent_replay: true,
            });
        }
        let mut revoked = grant.clone();
        revoked.revoked_at = Some(rfc3339(self.now()));
        state
            .peer_grants
            .insert(request.grant_id.clone(), revoked.clone());
        self.record_event(
            "peers.share.revoked",
            &revoked.path,
            self.now() as u64,
            ctx.idempotency_key.clone(),
            serde_json::json!({
                "grant_id": request.grant_id,
                "grantee": revoked.grantee_agent_id,
            }),
        );
        Ok(PeerRevokeReceipt {
            grant: revoked,
            idempotent_replay: false,
        })
    }

    /// `peers.status`: inspect a grant's state (`Active` / `Revoked`). Only a
    /// party (the owner or the grantee) may inspect it.
    pub fn peer_status(
        &self,
        ctx: &RequestContext,
        request: &PeerStatus,
    ) -> Result<PeerStatusView> {
        self.authorizer.require_scope(ctx, SCOPE_PEERS_STATUS)?;
        let state = self.lock();
        let grant =
            state
                .peer_grants
                .get(&request.grant_id)
                .ok_or_else(|| MemoryError::NotFound {
                    resource: request.grant_id.clone(),
                })?;
        // Only a party (owner or grantee) may inspect a grant.
        let requesting = ctx.scope.agent_id.as_deref();
        let is_party = requesting == Some(grant.owner_agent_id.as_str())
            || requesting == Some(grant.grantee_agent_id.as_str());
        if !is_party {
            return Err(MemoryError::Forbidden {
                required_scope: format!("peers:status on {}", request.grant_id),
            });
        }
        let grant_state = if grant.revoked_at.is_none() {
            PeerGrantState::Active
        } else {
            PeerGrantState::Revoked
        };
        Ok(PeerStatusView {
            grant: grant.clone(),
            state: grant_state,
        })
    }
}

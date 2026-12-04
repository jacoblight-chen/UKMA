//! S11-S09 (ADR-097): peer / agent-to-agent namespace sharing types.
//!
//! Extracted from [`crate::domain`] to bound that file's size (architecture
//! `mc_debt_01`). Re-exported by `domain` so the canonical path
//! `memory_domain::domain::Peer*` is unchanged.

use serde::{Deserialize, Serialize};

use crate::domain::NamespaceRef;

/// The permission level of a peer share (ADR-097).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PeerPermission {
    /// The grantee may read the shared path (not write it).
    Read,
    /// The grantee may read and write the shared path.
    ReadWrite,
}

/// A peer share grant: agent `owner_agent_id` shares the canonical `path` with
/// agent `grantee_agent_id` (same tenant, ADR-097). A grant is `active` while
/// `revoked_at` is absent.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerGrant {
    /// Deterministic grant id (idempotent on re-share).
    pub grant_id: String,
    /// The tenant the grant lives in (a grant is never cross-tenant, INV-12).
    pub tenant_id: String,
    /// The project the grant lives in.
    pub project_id: String,
    /// The canonical `ukma://` path shared.
    pub path: String,
    /// The agent that shared the path (the owner).
    pub owner_agent_id: String,
    /// The agent the path is shared with (the grantee).
    pub grantee_agent_id: String,
    /// The permission granted.
    pub permission: PeerPermission,
    /// RFC3339 creation instant.
    pub created_at: String,
    /// RFC3339 revocation instant (absent while the grant is active).
    pub revoked_at: Option<String>,
}

/// The lifecycle state of a peer grant.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PeerGrantState {
    /// The grant is in force (not revoked).
    Active,
    /// The grant has been revoked.
    Revoked,
}

/// Request for `peers.share` (ADR-097): the calling agent shares a namespace
/// path with another agent in the same tenant.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerShare {
    /// The namespace reference to share.
    pub resource: NamespaceRef,
    /// The grantee agent (same tenant; a cross-tenant grantee is refused).
    pub grantee_agent_id: String,
    /// The permission granted.
    pub permission: PeerPermission,
}

/// Receipt of `peers.share`: the created (or already existing) grant.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerShareReceipt {
    /// The grant.
    pub grant: PeerGrant,
    /// True when this was an idempotent re-share of an existing grant.
    pub idempotent_replay: bool,
}

/// Request for `peers.revoke` (ADR-097).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerRevoke {
    /// The grant to revoke.
    pub grant_id: String,
}

/// Receipt of `peers.revoke`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerRevokeReceipt {
    /// The revoked grant.
    pub grant: PeerGrant,
    /// True when the grant was already revoked (an idempotent no-op).
    pub idempotent_replay: bool,
}

/// Request for `peers.status` (ADR-097).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerStatus {
    /// The grant to inspect.
    pub grant_id: String,
}

/// The view of a peer grant and its state.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerStatusView {
    /// The grant.
    pub grant: PeerGrant,
    /// Its lifecycle state.
    pub state: PeerGrantState,
}

/// Request for `peers.list` (ADR-097): list the grants an agent is a party to.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerList {
    /// The agent to list grants for (defaults to the calling agent).
    pub agent_id: Option<String>,
}

/// Result of `peers.list`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerGrantList {
    /// The grants, ordered by grant id.
    pub grants: Vec<PeerGrant>,
}

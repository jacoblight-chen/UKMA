//! Roles: the wire tokens and the capability each one carries.
//!
//! Split out of `lib.rs` (the architecture gate caps one file at 2000 lines);
//! re-exported from the crate root, so `ukma_security::Role` is unchanged.

use serde::{Deserialize, Serialize};

/// A principal's role.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Owns the deployment; may do anything.
    Root,
    /// Manages accounts, users, keys and grants inside its tenant.
    Admin,
    /// Uses the API within its scopes and grants.
    User,
}

impl Role {
    /// Stable token.
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Root => "root",
            Role::Admin => "admin",
            Role::User => "user",
        }
    }

    /// Parse a wire token.
    pub fn parse(token: &str) -> Option<Self> {
        match token {
            "root" => Some(Role::Root),
            "admin" => Some(Role::Admin),
            "user" => Some(Role::User),
            _ => None,
        }
    }

    /// Whether this role may manage the directory.
    pub fn can_manage(self) -> bool {
        matches!(self, Role::Root | Role::Admin)
    }
}

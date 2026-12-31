//! Key-scope policy: a key never out-ranks its user's role.
//!
//! Split out of `lib.rs` (the architecture gate caps one file at 2000 lines)
//! and kept as one named rule so the check reads the same wherever a key is
//! issued or inspected.

use crate::{DirectoryError, Role};

/// Scopes that only a directory-managing role may hold.
const ADMINISTRATIVE_SCOPES: &[&str] = &["*", "system:key_admin", "system:manage", "system:admin"];

/// Refuse to issue a key whose scopes out-rank the user's role.
///
/// A [`Role::User`] cannot hold the directory-administration scopes however
/// the caller spells them: issuing one would make [`Role::can_manage`] a
/// decoration instead of a rule.
pub fn check_key_scopes(role: Role, scopes: &[String]) -> Result<(), DirectoryError> {
    if role.can_manage() {
        return Ok(());
    }
    let administrative = scopes
        .iter()
        .find(|scope| ADMINISTRATIVE_SCOPES.contains(&scope.as_str()));
    match administrative {
        Some(scope) => Err(DirectoryError::Invalid(format!(
            "the {} role cannot hold the administrative scope `{scope}`",
            role.as_str()
        ))),
        None => Ok(()),
    }
}

//! Entropy for issued credentials (RM-A1 of the 2026-12 L0–L5 audit).
//!
//! An issued API key is a credential. Its clear text is drawn from the OS
//! CSPRNG (`OsRng`) and is never derived from the directory's sequence counter
//! or the wall clock: a key that anybody can recompute from public state is a
//! key everybody holds.
//!
//! The failure path is an error, never a degraded fallback. When the OS refuses
//! to produce bytes, [`Directory::issue_key`](crate::Directory::issue_key)
//! issues nothing — a predictable credential is worse than no credential.

use rand_core::{OsRng, RngCore};

use crate::DirectoryError;

/// Bytes of OS entropy in an issued API key (256 bits).
pub const API_KEY_ENTROPY_BYTES: usize = 32;

/// Fill `bytes` from the OS CSPRNG.
///
/// A refusal from the OS is surfaced as [`DirectoryError::EntropyUnavailable`];
/// nothing here retries into a weaker source.
pub fn fill(bytes: &mut [u8]) -> Result<(), DirectoryError> {
    OsRng
        .try_fill_bytes(bytes)
        .map_err(|error| DirectoryError::EntropyUnavailable(error.to_string()))
}

/// Lower-case hex, two characters per byte.
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// A credential body from an explicit entropy source.
///
/// The seam exists so the refusal path can be *proven*: a `fill` that refuses
/// must produce an error and no credential. Production always passes [`fill`].
pub fn credential_from(
    len: usize,
    fill: impl FnOnce(&mut [u8]) -> Result<(), DirectoryError>,
) -> Result<String, DirectoryError> {
    let mut bytes = vec![0u8; len];
    fill(&mut bytes)?;
    Ok(hex(&bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Directory, Role, KEY_PREFIX};

    const NOW: i64 = 300;

    fn directory_with_user() -> Directory {
        let mut directory = Directory::new();
        assert!(directory
            .bootstrap_root(Some("root-secret"), "acme", 100)
            .is_some());
        let root = directory.root_account().expect("root").to_string();
        directory
            .create_user(&root, "user-1", "dev", Role::User, 200)
            .expect("user");
        directory
    }

    fn refused(bytes: &mut [u8]) -> Result<(), DirectoryError> {
        bytes.fill(0);
        Err(DirectoryError::EntropyUnavailable("no entropy".to_string()))
    }

    #[test]
    fn hex_is_lower_case_and_two_digits_per_byte() {
        assert_eq!(hex(&[0x00, 0x0f, 0xff, 0xa5]), "000fffa5");
        assert_eq!(hex(&[]), "");
    }

    #[test]
    fn a_credential_body_is_two_hex_digits_per_byte() {
        let body = credential_from(32, fill).expect("entropy");
        assert_eq!(body.len(), 64);
        assert!(
            body.chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()),
            "not lower-case hex: {body}"
        );
        // The exported length is the declared constant, not a call-site choice.
        assert_eq!(
            credential_from(API_KEY_ENTROPY_BYTES, fill)
                .expect("entropy")
                .len(),
            2 * API_KEY_ENTROPY_BYTES
        );
    }

    #[test]
    fn a_refused_entropy_read_is_an_error_and_not_a_credential() {
        assert_eq!(
            credential_from(32, refused).expect_err("refused"),
            DirectoryError::EntropyUnavailable("no entropy".to_string())
        );
    }

    /// Positive: an issued key is recognisable, long enough, and unique.
    #[test]
    fn issued_keys_are_drawn_from_the_os_entropy_source() {
        let mut directory = directory_with_user();
        let mut issued = std::collections::BTreeSet::new();
        for index in 0..200 {
            let (_, clear) = directory
                .issue_key(
                    "user-1",
                    &format!("key-{index}"),
                    vec!["memory:read".to_string()],
                    NOW,
                )
                .expect("issue");
            let body = clear.strip_prefix(KEY_PREFIX).expect("key prefix");
            assert_eq!(body.len(), 2 * API_KEY_ENTROPY_BYTES, "{clear}");
            assert!(body.chars().all(|c| c.is_ascii_hexdigit()), "{clear}");
            assert!(issued.insert(clear), "two issued keys collided");
        }
    }

    /// Negative: no issued key reproduces the old (sequence, clock) formula,
    /// even for the exact second and sequence numbers that produced them.
    #[test]
    fn no_key_matches_the_sequence_and_clock_formula() {
        let mut directory = directory_with_user();
        for sequence in 1..=50u64 {
            let (_, clear) = directory
                .issue_key(
                    "user-1",
                    &format!("key-{sequence}"),
                    vec!["memory:read".to_string()],
                    NOW,
                )
                .expect("issue");
            let legacy = format!("{KEY_PREFIX}{sequence:016x}{NOW:x}");
            assert_ne!(clear, legacy, "the clear text is still predictable");
            assert!(
                !clear.contains(&format!("{sequence:016x}")),
                "the sequence leaks into the credential: {clear}"
            );
        }
    }

    /// Version / compatibility: the verification path is digest-only, so the
    /// new clear-text shape resolves exactly like the old one did.
    #[test]
    fn an_issued_key_still_resolves_to_its_owner() {
        let mut directory = directory_with_user();
        let (key, clear) = directory
            .issue_key("user-1", "key-1", vec!["memory:read".to_string()], NOW)
            .expect("issue");
        let principal = directory.resolve(Some(&clear)).expect("resolves");
        assert_eq!(principal.principal_id, format!("user:{}", key.user_id));
        assert_eq!(principal.tenant_id, "acme");
    }

    /// Failure: a refused entropy read issues nothing and writes no audit row.
    #[test]
    fn a_refused_entropy_read_issues_no_key_and_no_audit_record() {
        let mut directory = directory_with_user();
        let audit_before = directory.audit_log().len();
        let issued = directory.issue_key_from(
            "user-1",
            "key-1",
            vec!["memory:read".to_string()],
            NOW,
            refused,
        );
        assert_eq!(
            issued.expect_err("refused"),
            DirectoryError::EntropyUnavailable("no entropy".to_string())
        );
        assert!(
            directory.key("key-1").is_none(),
            "a refused issue must not leave a key behind"
        );
        assert_eq!(
            directory.audit_log().len(),
            audit_before,
            "a refused issue must not be audited as an issue"
        );
        // The id is still free: the failure did not consume it.
        assert!(directory
            .issue_key("user-1", "key-1", vec!["memory:read".to_string()], NOW)
            .is_ok());
    }

    /// Authorization: the role policy runs *before* entropy is drawn, so a
    /// refused scope set reports the policy code and never an entropy failure.
    #[test]
    fn the_role_policy_is_checked_before_entropy_is_drawn() {
        let mut directory = directory_with_user();
        let wide =
            directory.issue_key_from("user-1", "key-wide", vec!["*".to_string()], NOW, refused);
        assert!(
            matches!(&wide, Err(DirectoryError::Invalid(detail)) if detail.contains("administrative scope")),
            "expected the role policy refusal, got {wide:?}"
        );
        assert!(directory.key("key-wide").is_none());
    }
}

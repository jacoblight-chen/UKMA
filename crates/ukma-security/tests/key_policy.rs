//! Key-scope policy: a key never out-ranks its user's role.
//!
//! Kept as an integration test (public API only) so `lib.rs` stays under the
//! architecture gate's 2000-line ceiling.

use ukma_security::{Directory, Role};

fn directory() -> Directory {
    let mut directory = Directory::new();
    directory
        .create_account("account-1", "acme", "Acme", 10)
        .expect("account");
    directory
        .create_user("account-1", "user-1", "Ada", Role::User, 20)
        .expect("user");
    directory
}

#[test]
fn a_user_role_key_cannot_hold_administrative_scopes() {
    let mut directory = directory();
    let refused = directory
        .issue_key("user-1", "key-admin", vec!["system:key_admin".into()], 70)
        .expect_err("a user role cannot hold key_admin");
    assert_eq!(refused.code(), "INVALID_ARGUMENT");
    assert!(refused.to_string().contains("system:key_admin"));

    let refused = directory
        .issue_key("user-1", "key-star", vec!["*".into()], 70)
        .expect_err("a user role cannot hold the wildcard");
    assert!(refused.to_string().contains('*'));

    // A plain data scope is still issuable.
    assert!(directory
        .issue_key("user-1", "key-read", vec!["memory:read".into()], 70)
        .is_ok());
    // And an admin role may hold the administrative scope.
    directory
        .create_user("account-1", "user-admin", "Grace", Role::Admin, 80)
        .expect("admin user");
    assert!(directory
        .issue_key(
            "user-admin",
            "key-admin-2",
            vec!["system:key_admin".into()],
            90
        )
        .is_ok());
}

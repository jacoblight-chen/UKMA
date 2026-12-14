//! W-3.17 acceptance goldens — `full_body` bound + `split_identifiers` rule
//! (ADR-INT-006, §3.9).
//!
//! Acceptance (plan row W-3.17):
//! - the `full_body` bound is `FULL_BODY_MAX_CHARS = 2048`;
//! - a body at or under the bound is returned whole; a body over the bound
//!   is truncated to 2048 characters at a char boundary (boundary golden,
//!   above / below 2048);
//! - `split_identifiers` splits an identifier **only when it has no
//!   `_`/`-` remaining after trim** (the two states: with / without a
//!   separator).

use embedding_engine::{bound_full_body, split_identifier, FULL_BODY_MAX_CHARS};

#[test]
fn the_full_body_bound_is_2048() {
    assert_eq!(FULL_BODY_MAX_CHARS, 2048);
}

#[test]
fn a_body_at_or_under_the_bound_is_returned_whole() {
    let at_bound = "a".repeat(FULL_BODY_MAX_CHARS);
    let under = "b".repeat(FULL_BODY_MAX_CHARS - 1);
    assert_eq!(bound_full_body(&at_bound), at_bound.as_str());
    assert_eq!(bound_full_body(&under), under.as_str());
    assert_eq!(bound_full_body(""), "");
}

#[test]
fn a_body_over_the_bound_is_truncated_to_2048_chars() {
    let over = "c".repeat(3000);
    let bounded = bound_full_body(&over);
    assert_eq!(bounded.chars().count(), FULL_BODY_MAX_CHARS);
    assert_eq!(bounded, "c".repeat(FULL_BODY_MAX_CHARS));
}

#[test]
fn the_bound_truncates_at_a_char_boundary_not_a_byte() {
    // 3000 multi-byte chars; truncation must land on a char boundary and the
    // result must be valid UTF-8.
    let over = "漢".repeat(3000);
    let bounded = bound_full_body(&over);
    assert_eq!(bounded.chars().count(), FULL_BODY_MAX_CHARS);
    assert_eq!(bounded, "漢".repeat(FULL_BODY_MAX_CHARS));
}

#[test]
fn a_delimiter_free_identifier_is_camel_case_split() {
    assert_eq!(split_identifier("getUserById"), "get user by id");
    assert_eq!(split_identifier("  getUserById  "), "get user by id");
    assert_eq!(split_identifier("a"), "a");
}

#[test]
fn an_identifier_with_a_separator_is_split_on_the_separator_alone() {
    assert_eq!(split_identifier("get_user_by_id"), "get user by id");
    assert_eq!(split_identifier("get-user-by-id"), "get user by id");
    // The parts are NOT camelCase split: `userById` stays whole.
    assert_eq!(split_identifier("get_userById"), "get userById");
    assert_eq!(split_identifier(""), "");
    assert_eq!(split_identifier("   "), "");
}

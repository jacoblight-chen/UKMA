//! Embed-text preparation (W-3.17, ADR-INT-006, §3.9): the `full_body`
//! bound and the `split_identifiers` rule.
//!
//! The `full_body` embed is bounded by [`FULL_BODY_MAX_CHARS`] (~40–50
//! lines of source). The `split_identifiers` rule splits an identifier into
//! word parts **only when it has no `_`/`-` remaining after trim**: a
//! delimiter-free identifier is camelCase split (`getUserById` →
//! `get user by id`), while an identifier that still carries a `_` or `-`
//! is split on those separators alone (the parts are *not* camelCase
//! split).

/// The upper bound of a `full_body` embed text (W-3.17): 2048 characters,
/// ~40–50 lines of source.
pub const FULL_BODY_MAX_CHARS: usize = 2048;

/// Bound a `full_body` embed text to [`FULL_BODY_MAX_CHARS`] (W-3.17).
///
/// A body of 2048 characters (or fewer) is returned unchanged; a longer
/// body is truncated to exactly 2048 characters at a char boundary (never
/// in the middle of a code point, so the result is always valid UTF-8).
pub fn bound_full_body(body: &str) -> &str {
    if body.chars().count() <= FULL_BODY_MAX_CHARS {
        return body;
    }
    let end = body
        .char_indices()
        .nth(FULL_BODY_MAX_CHARS)
        .map(|(index, _)| index)
        .unwrap_or(body.len());
    body.get(..end)
        .expect("a char boundary is a valid slice point")
}

/// Split an identifier into its word parts (W-3.17).
///
/// The plan rule: split **only when the trimmed identifier has no `_`/`-`
/// remaining**.
/// - **No separator** (state 2): a delimiter-free identifier is camelCase
///   split (`getUserById` → `get user by id`).
/// - **With a separator** (state 1): the trimmed identifier still carries a
///   `_` or `-`; it is split on those separators alone and the parts are
///   *not* camelCase split (`get_user_by_id` → `get user by id`,
///   `get_userById` → `get userById`).
///
/// The identifier is trimmed first; an empty (or all-whitespace) identifier
/// yields an empty string.
pub fn split_identifier(identifier: &str) -> String {
    let trimmed = identifier.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed.contains('_') || trimmed.contains('-') {
        // State 1: a separator remains after trim — split on the separators
        // alone (no camelCase split of the parts).
        trimmed
            .split(|c| ['_', '-'].contains(&c))
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    } else {
        // State 2: no separator remains — camelCase split.
        camel_case_words(trimmed).join(" ")
    }
}

/// Split a (separator-free) identifier into lowercase word parts on
/// camelCase boundaries (`getUserById` → `get user by id`). Mirrors the
/// existing `code_intelligence::search::tokenize` camelCase boundary logic.
fn camel_case_words(identifier: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut prev_alpha = false;
    let mut prev_lower = false;
    for ch in identifier.chars() {
        if ch.is_alphanumeric() {
            if prev_alpha && prev_lower && ch.is_ascii_uppercase() && !current.is_empty() {
                words.push(std::mem::take(&mut current));
            }
            current.extend(ch.to_lowercase());
            prev_alpha = true;
            prev_lower = !ch.is_ascii_uppercase();
        } else if prev_alpha && !current.is_empty() {
            words.push(std::mem::take(&mut current));
            prev_alpha = false;
        }
    }
    if !current.is_empty() {
        words.push(current);
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_full_body_bound_is_2048_chars() {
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
        // 3000 multi-byte chars; truncation must land on a char boundary.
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
}

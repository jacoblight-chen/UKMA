//! Conservative diacritic folding for search (ML-B7, `docs/UKMA_L0-L5_Multilingual_Plan.md`).
//!
//! The gap this closes: Latin-script queries and indexes do not match when one
//! side carries diacritics and the other does not (`café` indexed, `cafe`
//! searched). Folding normalises diacritics so the two meet.
//!
//! **The table is deliberately conservative** — only characters whose folded
//! form is the natural base letter AND that are not a distinct letter (or a
//! distinct sound) in another language. Folding a character that is a separate
//! letter elsewhere would merge words that differ in meaning, which is exactly
//! what this fold must never do:
//!
//! - **Excluded — distinct letters / distinct sounds:** `å æ ø` (the Danish
//!   triangle — `ål` "eel" ≠ `al` "all"), `đ` (Croatian "dz", also written for
//!   Vietnamese "d" — the cross-language conflict is why `đ` stays), `ł ŧ ħ`
//!   (stroke letters), `ð þ` (eth/thorn), `ß` (a 1→2 fold `ss` does not fit a
//!   char→char table).
//! - **Excluded — nasal vowels:** the ogonek letters `ą ę į ų` are nasal in
//!   Polish/Lithuanian/Latvian; folding them to the oral base loses a real
//!   distinction.
//! - **Excluded — Turkish `ı` (U+0131) and `İ` (U+0130):** the plan requires
//!   these to follow the Unicode lowercase rules, not an invented fold. The
//!   tokenizer's existing `to_lowercase` already applies the Unicode rule; this
//!   table must not second-guess it.
//!
//! CJK and every other script pass through untouched (no combining marks to
//! remove). The function is pure and idempotent, and folding is **off by
//! default** — the `[language] folding` setting (ML-E1) opts a deployment in.

/// Fold one character to its diacritic-free base when it is in the conservative
/// table; otherwise return it unchanged. Characters excluded above (distinct
/// letters, nasal vowels, Turkish `ı`/`İ`) are never folded.
pub fn fold_char(c: char) -> char {
    match c {
        // Latin-1 Supplement — the German/French/Spanish/Portuguese diacritics.
        'à' | 'á' | 'â' | 'ã' | 'ä' => 'a',
        'À' | 'Á' | 'Â' | 'Ã' | 'Ä' => 'A',
        'ç' => 'c',
        'Ç' => 'C',
        'è' | 'é' | 'ê' | 'ë' => 'e',
        'È' | 'É' | 'Ê' | 'Ë' => 'E',
        'ì' | 'í' | 'î' | 'ï' => 'i',
        'Ì' | 'Í' | 'Î' | 'Ï' => 'I',
        'ñ' => 'n',
        'Ñ' => 'N',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' => 'o',
        'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ö' => 'O',
        'ù' | 'ú' | 'û' | 'ü' => 'u',
        'Ù' | 'Ú' | 'Û' | 'Ü' => 'U',
        'ý' | 'ÿ' => 'y',
        'Ý' | 'Ÿ' => 'Y',
        // Latin Extended-A — Vietnamese vowels, Turkish ğ/ş, and the common
        // Central-European caron letters (safe: none is a distinct letter in the
        // plan's target languages, and folding them is standard search practice).
        'ă' => 'a',
        'Ă' => 'A',
        'č' | 'ć' | 'ĉ' => 'c',
        'Č' | 'Ć' | 'Ĉ' => 'C',
        'ď' => 'd',
        'Ď' => 'D',
        'ğ' => 'g',
        'Ğ' => 'G',
        'ě' | 'ē' | 'ė' => 'e',
        'Ě' | 'Ē' | 'Ė' => 'E',
        'ń' | 'ň' | 'ņ' => 'n',
        'Ń' | 'Ň' | 'Ņ' => 'N',
        'ō' | 'ŏ' | 'ő' => 'o',
        'Ō' | 'Ŏ' | 'Ő' => 'O',
        'ř' => 'r',
        'Ř' => 'R',
        'ś' | 'ŝ' | 'š' | 'ş' => 's',
        'Ś' | 'Ŝ' | 'Š' | 'Ş' => 'S',
        'ť' | 'ţ' => 't',
        'Ť' | 'Ţ' => 'T',
        'ū' | 'ŭ' | 'ů' | 'ű' => 'u',
        'Ū' | 'Ŭ' | 'Ů' | 'Ű' => 'U',
        'ź' | 'ż' | 'ž' => 'z',
        'Ź' | 'Ż' | 'Ž' => 'Z',
        // Latin Extended-B — Vietnamese ơ/ư (â ê ô are already in Latin-1).
        'ơ' => 'o',
        'Ơ' => 'O',
        'ư' => 'u',
        'Ư' => 'U',
        _ => c,
    }
}

/// Fold the diacritics in `text` using the conservative table. Characters that
/// are not folded (distinct letters, CJK, Turkish `ı`/`İ`, …) pass through
/// unchanged. Pure and idempotent.
pub fn fold_diacritics(text: &str) -> String {
    text.chars().map(fold_char).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folding_makes_an_accented_word_meet_its_plain_query() {
        // The positive case the card asks to measure: `café` must meet `cafe`.
        assert_eq!(fold_diacritics("café"), "cafe");
        // German / French / Spanish / Portuguese / Turkish samples.
        assert_eq!(fold_diacritics("schön"), "schon");
        assert_eq!(fold_diacritics("Über"), "Uber");
        assert_eq!(fold_diacritics("mañana"), "manana");
        assert_eq!(fold_diacritics("ação"), "acao");
        assert_eq!(fold_diacritics("ğ ş"), "g s");
        // Vietnamese vowels fold; the stroke-letter đ is deliberately NOT folded.
        assert_eq!(fold_char('ư'), 'u');
        assert_eq!(fold_char('ơ'), 'o');
        assert_eq!(fold_char('ă'), 'a');
        assert_eq!(fold_char('đ'), 'đ');
        assert_eq!(fold_diacritics("lê"), "le");
    }

    #[test]
    fn distinct_letters_are_never_folded_so_no_meaning_merges() {
        // The negative case: folding these would merge words that differ.
        assert_eq!(fold_diacritics("ål"), "ål"); // Danish: eel, not "al" = all
        assert_eq!(fold_diacritics("æøå"), "æøå");
        assert_eq!(fold_diacritics("đ"), "đ"); // Croatian dz / Vietnamese d conflict
        assert_eq!(fold_diacritics("ł"), "ł");
        assert_eq!(fold_diacritics("ß"), "ß"); // the 1→2 fold is out of scope
        assert_eq!(fold_diacritics("ðþ"), "ðþ");
    }

    #[test]
    fn nasal_vowels_are_not_folded() {
        // ogonek letters are distinct nasal vowels in Polish/Lithuanian.
        assert_eq!(fold_diacritics("ą ę į ų"), "ą ę į ų");
    }

    #[test]
    fn turkish_special_i_is_left_to_the_unicode_lowercase_rule() {
        // The plan: İ/i follow the Unicode lowercase rule, not an invented fold.
        assert_eq!(fold_diacritics("ı"), "ı"); // dotless i: a base letter, not folded
        assert_eq!(fold_diacritics("İ"), "İ"); // U+0130: tokenizer's to_lowercase handles it
    }

    #[test]
    fn other_scripts_and_marks_pass_through_untouched() {
        assert_eq!(fold_diacritics("訂單 Order"), "訂單 Order");
        assert_eq!(fold_diacritics("αβγ"), "αβγ");
        // A precomposed character is folded; a bare combining mark is not a
        // character this table knows, so it stays (callers normalise separately).
        assert_eq!(fold_diacritics("e\u{301}"), "e\u{301}");
    }

    #[test]
    fn folding_is_pure_and_idempotent() {
        let samples = ["café", "schön", "订单", "å l", "ğş", ""];
        for s in samples {
            let once = fold_diacritics(s);
            assert_eq!(
                fold_diacritics(&once),
                once,
                "folding must be idempotent for {s:?}"
            );
        }
    }
}

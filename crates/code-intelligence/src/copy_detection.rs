//! C6-d (P5) — code-copy detection gate.
//!
//! D6 C-a (clean-room design port) mandates that no landed B/C source
//! contains a **verbatim block** (above a token threshold) copied from the
//! pinned upstream checkouts. This gate is the enforcement: it normalizes
//! both the landed and the upstream source (strip comments, lowercase,
//! collapse to a token sequence), and flags any run of
//! `>= COPY_THRESHOLD` consecutive identical tokens — a verbatim block. A
//! clean-room re-implementation shares *design* (names of concepts, invariants)
//! but never a long run of identical tokens, so a clean port passes; a copied
//! block fails.
//!
//! The gate is a **design** (clean-room, D6 C-a): it detects copies, it does
//! not itself contain upstream code. The threshold is token-based (a run of
//! `>= 24` consecutive identical normalized tokens ≈ a copied statement block),
//! so short shared idioms (a `for` loop header, a common field name) never
//! trip it.

/// The verbatim-block threshold: a run of `>= COPY_THRESHOLD` consecutive
/// identical normalized tokens is a code-copy violation. 24 tokens ≈ a small
/// copied block; short shared idioms never reach it.
pub const COPY_THRESHOLD: usize = 24;

/// Whether `c` is an identifier character (for the raw-string opener check).
fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Normalize source text to a token sequence: strip `//` and `/* */`
/// comments, **skip string-literal contents** (string data is not code logic —
/// a SQL DDL / template string is data, not a copied function body),
/// lowercase, keep only alphanumeric + `_` runs as tokens.
pub fn normalize_source(text: &str) -> Vec<String> {
    let no_block = strip_block_comments(text);
    let chars: Vec<char> = no_block.chars().collect();
    let n = chars.len();
    let mut out: Vec<String> = Vec::new();
    let mut token = String::new();
    let mut i = 0usize;
    // The string-literal state (data regions are skipped, not tokenized).
    #[derive(Clone, Copy, PartialEq)]
    enum Mode {
        Code,
        /// A `"`-delimited string (single- or multi-line; closes on the next
        /// unescaped `"`).
        Str,
        /// A backtick template literal (multi-line; closes on the next
        /// unescaped backtick).
        Template,
        /// A Rust raw string `r#...# "..." #...#` (closes on `"` + `#`*n).
        Raw(usize),
    }
    let mut mode = Mode::Code;
    while i < n {
        let c = chars[i];
        match mode {
            Mode::Code => {
                // A raw string opener: `r` (as a standalone token) + `#*` + `"`.
                if c == 'r'
                    && (i == 0 || !is_ident_char(chars[i - 1]))
                    && i + 1 < n
                    && chars[i + 1] == '#'
                {
                    let mut hashes = 1usize;
                    let mut j = i + 2;
                    while j < n && chars[j] == '#' {
                        hashes += 1;
                        j += 1;
                    }
                    if j < n && chars[j] == '"' {
                        mode = Mode::Raw(hashes);
                        i = j + 1;
                        continue;
                    }
                }
                if c == '"' {
                    mode = Mode::Str;
                    i += 1;
                    continue;
                }
                if c == '`' {
                    mode = Mode::Template;
                    i += 1;
                    continue;
                }
                // Otherwise: a code character.
                let lower = c.to_ascii_lowercase();
                if lower.is_ascii_alphanumeric() || lower == '_' {
                    token.push(lower);
                } else if !token.is_empty() {
                    out.push(std::mem::take(&mut token));
                }
                i += 1;
            }
            Mode::Str => {
                if c == '\\' && i + 1 < n {
                    i += 2; // skip an escaped char
                    continue;
                }
                if c == '"' {
                    mode = Mode::Code;
                }
                i += 1;
            }
            Mode::Template => {
                if c == '\\' && i + 1 < n {
                    i += 2; // skip an escaped char
                    continue;
                }
                if c == '`' {
                    mode = Mode::Code;
                }
                i += 1;
            }
            Mode::Raw(hashes) => {
                // Close on `"` followed by `hashes` `#`.
                if c == '"' && i + 1 + hashes <= n {
                    let mut ok = true;
                    for k in 1..=hashes {
                        if chars[i + k] != '#' {
                            ok = false;
                            break;
                        }
                    }
                    if ok {
                        mode = Mode::Code;
                        i += 1 + hashes;
                        continue;
                    }
                }
                i += 1;
            }
        }
    }
    if !token.is_empty() {
        out.push(token);
    }
    out
}

/// Remove `/* ... */` block comments (non-greedy, multi-line).
fn strip_block_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '/' {
            if chars.peek() == Some(&'/') {
                // A line comment: drop to end of line.
                chars.next();
                while let Some(n) = chars.next() {
                    if n == '\n' {
                        out.push('\n');
                        break;
                    }
                }
                continue;
            }
            if chars.peek() == Some(&'*') {
                // A block comment: drop until the closing `*/`.
                chars.next();
                while let Some(n) = chars.next() {
                    if n == '*' && chars.peek() == Some(&'/') {
                        chars.next();
                        break;
                    }
                }
                continue;
            }
        }
        out.push(c);
    }
    out
}

/// The longest run of consecutive identical tokens shared by `a` and `b`
/// (a verbatim block is a run, not a subsequence — a reordered file is not a
/// copy).
pub fn longest_common_run(a: &[String], b: &[String]) -> usize {
    let n = b.len();
    let mut best = 0usize;
    let mut prev = vec![0u32; n + 1];
    let mut curr = vec![0u32; n + 1];
    for i in 1..=a.len() {
        for j in 1..=n {
            curr[j] = if a[i - 1] == b[j - 1] {
                prev[j - 1] + 1
            } else {
                0
            };
            if curr[j] as usize > best {
                best = curr[j] as usize;
            }
        }
        std::mem::swap(&mut prev, &mut curr);
        for v in curr.iter_mut() {
            *v = 0;
        }
    }
    best
}

/// Whether `landed` contains a verbatim block (a run of
/// `>= COPY_THRESHOLD` identical normalized tokens) that also appears in any
/// `upstream` text. A `true` result is a code-copy violation.
pub fn has_verbatim_copy(landed: &str, upstream: &[&str], threshold: usize) -> bool {
    let l = normalize_source(landed);
    if l.len() < threshold {
        return false;
    }
    for up in upstream {
        let u = normalize_source(up);
        if u.len() < threshold {
            continue;
        }
        if longest_common_run(&l, &u) >= threshold {
            return true;
        }
    }
    false
}

/// The gate over one landed file and a set of upstream texts: `true` when the
/// landed file is clean (no verbatim block above the threshold).
pub fn is_clean(landed: &str, upstream: &[&str]) -> bool {
    !has_verbatim_copy(landed, upstream, COPY_THRESHOLD)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A synthetic 30-token verbatim block (shared verbatim).
    const SHARED_BLOCK: &str = "fn shared_block() { let alpha = 1; let beta = 2; let gamma = 3; let delta = 4; let epsilon = 5; let zeta = 6; let eta = 7; let theta = 8; let iota = 9; let kappa = 10; }";

    #[test]
    fn c6_d_a_verbatim_block_above_threshold_is_detected() {
        let landed = format!("fn other() {{}}\n{SHARED_BLOCK}\nfn end() {{}}");
        let upstream = vec![format!("fn upstream_other() {{}}\n{SHARED_BLOCK}\nfn upstream_end() {{}}")];
        let upstream_refs: Vec<&str> = upstream.iter().map(|s| s.as_str()).collect();
        assert!(
            has_verbatim_copy(&landed, &upstream_refs, COPY_THRESHOLD),
            "a verbatim block >= threshold is a copy"
        );
    }

    #[test]
    fn c6_d_a_clean_room_reimplementation_is_not_a_copy() {
        // A clean-room re-implementation: it shares the *concept* (a function
        // that sums a few named values) but writes different code — no run of
        // >= 24 identical tokens.
        let landed = "fn clean_room() -> u32 { let a = 10; let b = 20; let c = 30; a + b + c }";
        let upstream: Vec<&str> =
            vec!["fn upstream() -> u32 { let x = 1; let y = 2; let z = 3; x * y * z }"];
        assert!(
            is_clean(landed, &upstream),
            "a clean-room re-implementation is not a copy"
        );
    }

    #[test]
    fn c6_d_string_data_such_as_sql_ddl_is_not_a_code_copy() {
        // A standard SQL FTS5 DDL + triggers (data definition, inside a string
        // constant) shared verbatim with upstream is *design parity*, not a
        // copied code body: string-literal contents are data, not code logic,
        // so the gate does not flag them.
        let ddl = "CREATE VIRTUAL TABLE IF NOT EXISTS object_members_fts USING fts5(names, content='object_members', content_rowid='id', detail=none, columnsize=0); CREATE TRIGGER IF NOT EXISTS object_members_ai AFTER INSERT ON object_members BEGIN INSERT INTO object_members_fts(rowid, names) VALUES (NEW.id, NEW.names); END;";
        let landed = format!("const X: &str = \"{}\";\nfn body() -> u32 {{ 1 }}", ddl);
        let upstream = format!("db.exec(`\n  {}\n`);\n", ddl);
        let upstream_refs: Vec<&str> = vec![upstream.as_str()];
        assert!(
            is_clean(&landed, &upstream_refs),
            "shared SQL DDL (string data / design parity) is not a code copy"
        );
        // But a real code body (not in a string) shared verbatim IS still a copy.
        let code = "fn real_logic() { let a = 1; let b = 2; let c = 3; let d = 4; let e = 5; let f = 6; let g = 7; let h = 8; let i = 9; let j = 10; a + b + c + d + e + f + g + h + i + j }";
        let landed2 = format!("fn other() {{}}\n{code}\nfn end() {{}}");
        let upstream2 = format!("fn up_other() {{}}\n{code}\nfn up_end() {{}}");
        let upstream2_refs: Vec<&str> = vec![upstream2.as_str()];
        assert!(
            !is_clean(&landed2, &upstream2_refs),
            "a shared code body (not in a string) is still a copy"
        );
    }

    #[test]
    fn c6_d_comments_and_case_do_not_create_false_copies() {
        // Different casing + comments must not create a false positive: the
        // token sequences differ (fewer than threshold shared tokens).
        let landed = "// a note\nfn Foo() { let a = 1; let b = 2; }";
        let upstream: Vec<&str> =
            vec!["/* another note */ fn bar() { let p = 9; let q = 8; }"];
        assert!(is_clean(landed, &upstream));
    }
}

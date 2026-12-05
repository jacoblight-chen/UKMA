//! Unigram (SentencePiece/Viterbi) pre-tokenizer, ported from the CodeGraph
//! `tokenize` module.
//!
//! Metaspace and byte-level chunking (with `add_prefix_space`), and the
//! Viterbi segmentation used by `Unigram` tokenizers.

use super::bpe::{byte_encode, QWEN3_BYTE_TABLE};
use serde_json::Value;
use std::collections::HashMap;

/// Pre-tokenization mode for the Unigram family.
#[derive(Debug)]
pub(super) enum UnigramPreTok {
    /// SentencePiece Metaspace: each word run becomes `{replacement}word`.
    /// The replacement string is per-tokenizer (BGE-M3 uses `▁`, the
    /// classic SentencePiece default is `Ġ`).
    Metaspace {
        /// The metaspace replacement string (e.g. `Ġ` or `▁`).
        replacement: String,
    },
    /// HF `ByteLevel`: whitespace-separated words, optional `?` (space-byte)
    /// prefix on non-initial words, every code point UTF-8-encoded through the
    /// byte table.
    ByteLevel {
        /// Prepend a space to words that do not start the sequence.
        add_prefix_space: bool,
        /// Byte -> char table (classic GPT-2, or `decoder.byte_encoder`).
        table: Box<[u32; 256]>,
    },
}

/// Metaspace pre-tokenization (always prepend, split on `Ġ`): each word run
/// becomes `Ġword`; a trailing space (or all-whitespace text) yields a final
/// single `Ġ` chunk.
fn metaspace_chunks(text: &str, replacement: &str) -> Vec<String> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut s = String::with_capacity(text.len() + replacement.len());
    s.push_str(replacement);
    for c in text.chars() {
        if c == ' ' {
            s.push_str(replacement);
        } else {
            s.push(c);
        }
    }
    let parts: Vec<&str> = s.split(replacement).collect();
    let mut out = Vec::new();
    for (idx, p) in parts.iter().enumerate().skip(1) {
        if p.is_empty() {
            if idx == parts.len() - 1 {
                out.push(replacement.to_string());
            }
        } else {
            out.push(format!("{replacement}{p}"));
        }
    }
    out
}

/// The pre-tokenizer declared for the Unigram family. A `ByteLevel`
/// pre-tokenizer (directly, or as the sole step of a `Sequence`) selects the
/// GPT-2 byte-table path (model2vec family); anything else —Metaspace,
/// absent —keeps the SentencePiece behaviour (BGE-M3 family).
pub(super) fn parse_unigram_pre_tokenizer(v: &Value) -> UnigramPreTok {
    fn byte_level_of(node: &Value) -> Option<bool> {
        match node.get("type").and_then(|t| t.as_str())? {
            "ByteLevel" => Some(
                node.get("add_prefix_space")
                    .and_then(|b| b.as_bool())
                    .unwrap_or(true),
            ),
            "Sequence" => {
                let steps = node
                    .get("pretokenizers")
                    .and_then(|s| s.as_array())
                    .cloned()
                    .unwrap_or_default();
                let bl: Vec<&Value> = steps
                    .iter()
                    .filter(|s| s.get("type").and_then(|t| t.as_str()) == Some("ByteLevel"))
                    .collect();
                if bl.len() == 1 {
                    Some(
                        bl[0]
                            .get("add_prefix_space")
                            .and_then(|b| b.as_bool())
                            .unwrap_or(true),
                    )
                } else {
                    None
                }
            }
            _ => None,
        }
    }
    match v.get("pre_tokenizer").and_then(byte_level_of) {
        Some(add_prefix_space) => {
            let table = match v
                .get("decoder")
                .and_then(|d| d.get("byte_encoder"))
                .and_then(|b| b.as_object())
            {
                Some(enc) => {
                    let mut t = QWEN3_BYTE_TABLE;
                    for (ch, id) in enc
                        .iter()
                        .filter_map(|(k, x)| k.chars().next().map(|c| (c, x)))
                    {
                        if let Some(b) = id.as_i64().filter(|b| (0..=255).contains(b)) {
                            t[b as usize] = ch as u32;
                        }
                    }
                    Box::new(t)
                }
                None => Box::new(QWEN3_BYTE_TABLE),
            };
            UnigramPreTok::ByteLevel {
                add_prefix_space,
                table,
            }
        }
        None => {
            // The metaspace replacement is per-tokenizer; default to the
            // classic SentenceSpace `Ġ` when the file omits it.
            let replacement = v
                .get("pre_tokenizer")
                .and_then(|p| p.get("replacement"))
                .and_then(|r| r.as_str())
                .map(str::to_string)
                .unwrap_or_else(|| "\u{120}".to_string());
            UnigramPreTok::Metaspace { replacement }
        }
    }
}

/// Pre-tokenize for the Unigram family per the declared pre-tokenizer.
pub(super) fn unigram_chunks(text: &str, pre: &UnigramPreTok) -> Vec<String> {
    match pre {
        UnigramPreTok::Metaspace { replacement } => metaspace_chunks(text, replacement),
        UnigramPreTok::ByteLevel {
            add_prefix_space,
            table,
        } => bytelevel_chunks(text, *add_prefix_space, &**table),
    }
}

/// HF `ByteLevel` pre-tokenizer (non-regex mode): whitespace-separated
/// words; a word that does not start the sequence gets a space prefix
/// (`?`) when `add_prefix_space` is set; every code point is UTF-8-encoded
/// through the byte table (classic GPT-2 table by default).
fn bytelevel_chunks(text: &str, add_prefix_space: bool, table: &[u32]) -> Vec<String> {
    let mut out = Vec::new();
    let mut word = String::new();
    let mut first_word = true;
    let flush = |word: &str, first: bool, table: &[u32], out: &mut Vec<String>| {
        if word.is_empty() {
            return;
        }
        let prefixed = add_prefix_space && !first;
        let s = if prefixed {
            format!(" {word}")
        } else {
            word.to_string()
        };
        out.push(byte_encode(&s, table).into_iter().collect());
    };
    for c in text.chars() {
        if c.is_whitespace() {
            flush(&word, first_word, table, &mut out);
            word.clear();
            first_word = false;
        } else {
            word.push(c);
        }
    }
    flush(&word, first_word, table, &mut out);
    out
}

/// Viterbi segmentation of one metaspace chunk using the unigram log-score
/// table. Strict `>` with ascending `l` keeps the shortest segmentation on
/// exact ties; a fully unreachable chunk degrades to one `<unk>` per code
/// point. Token ids come from `content_ids` (tokens absent there —only
/// possible with a score-object vocab —degrade to `<unk>`).
pub(super) fn unigram_segment(
    chunk: &str,
    vocab: &HashMap<String, f32>,
    content_ids: &HashMap<String, i64>,
    unk_id: i64,
    max_token_len: usize,
) -> Vec<i64> {
    let v: Vec<char> = chunk.chars().collect();
    let n = v.len();
    if n == 0 {
        return Vec::new();
    }
    // dp[i] = (best score, chosen token length) for the first i code points.
    let mut dp: Vec<Option<(f32, usize)>> = vec![None; n + 1];
    dp[0] = Some((0.0f32, 0));
    for i in 1..=n {
        let mut best: Option<(f32, usize)> = None;
        for l in 1..=max_token_len.min(i) {
            let Some(prev) = dp[i - l] else {
                continue;
            };
            let sub: String = v[i - l..i].iter().collect();
            let Some(&score) = vocab.get(&sub) else {
                continue;
            };
            let cand = prev.0 + score;
            if best.is_none_or(|b| cand > b.0) {
                best = Some((cand, l));
            }
        }
        dp[i] = best;
    }
    if dp[n].is_none() {
        return vec![unk_id; n];
    }
    let mut tokens = Vec::new();
    let mut i = n;
    while i > 0 {
        let l = dp[i].unwrap().1;
        tokens.push(v[i - l..i].iter().collect::<String>());
        i -= l;
    }
    tokens.reverse();
    tokens
        .into_iter()
        .map(|t| content_ids.get(&t).copied().unwrap_or(unk_id))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::{HfTokenizer, Tokenizer};
    use super::*;

    /// Metaspace chunking: prepend, word chunks, trailing-space chunk.
    #[test]
    fn metaspace_chunking_edge_cases() {
        const AT: &str = "\u{120}"; // classic SentenceSpace replacement
        assert!(metaspace_chunks("", AT).is_empty());
        assert_eq!(metaspace_chunks(" ", AT), vec![AT]);
        assert_eq!(metaspace_chunks("abc", AT), vec!["\u{120}abc"]);
        assert_eq!(
            metaspace_chunks("abc def", AT),
            vec!["\u{120}abc", "\u{120}def"]
        );
        assert_eq!(metaspace_chunks("abc ", AT), vec!["\u{120}abc", "\u{120}"]);
        assert_eq!(
            metaspace_chunks("a b ", AT),
            vec!["\u{120}a", "\u{120}b", "\u{120}"]
        );
        // A different per-tokenizer replacement (BGE-M3 uses U+2581).
        const BGE: &str = "\u{2581}";
        assert_eq!(
            metaspace_chunks("hello world", BGE),
            vec!["\u{2581}hello", "\u{2581}world"]
        );
    }

    /// Viterbi segmentation prefers higher-total-score segmentations, breaks
    /// exact ties toward the shorter (first-found) segmentation, and degrades
    /// to `<unk>` per code point when a chunk is unreachable.
    #[test]
    fn unigram_segmentation_behavior() {
        use std::collections::HashMap as Hm;
        let mut vocab = Hm::new();
        vocab.insert("ab".to_string(), -1.0f32); // whole word is cheap
        vocab.insert("a".to_string(), -1.5f32);
        vocab.insert("b".to_string(), -1.5f32); // split is more expensive
        let mut ids = Hm::new();
        ids.insert("ab".to_string(), 7i64);
        ids.insert("a".to_string(), 1i64);
        ids.insert("b".to_string(), 2i64);
        assert_eq!(unigram_segment("ab", &vocab, &ids, 9, 16), vec![7]);

        // Exact tie: -1.0 == -0.5 + -0.5. The DP relaxes end positions in
        // ascending order (token lengths ascending) with a strict `>`
        // update, so the two-token path ("a", "b", relaxed for end
        // position 1 before position 2's l=1 candidate is compared)
        // wins the tie over the single token "ab". Real Unigram
        // vocabularies carry distinct log-probabilities, so this only
        // documents the implemented tie behavior.
        vocab.insert("a".to_string(), -0.5f32);
        vocab.insert("b".to_string(), -0.5f32);
        assert_eq!(unigram_segment("ab", &vocab, &ids, 9, 16), vec![1, 2]);

        // Unreachable chunk degrades to <unk> per code point.
        let empty: Hm<String, f32> = Hm::new();
        assert_eq!(unigram_segment("xy", &empty, &ids, 9, 16), vec![9, 9]);
    }

    /// Failure path: the unigram tokenizer wraps `<s>`/`</s>` and degrades a
    /// minuscule `max_len` to the special tokens only.
    #[test]
    fn hf_tokenizer_unigram_wraps_special_tokens() {
        let tok = HfTokenizer::from_json(
            r#"{"model":{"type":"Unigram","unk_id":3,"vocab":[["<s>",-0.1],["</s>",-0.1],["<unk>",-10.0],["Ġhi",-0.5]]},"special_tokens_map":{"bos_token":{"content":"<s>","id":0},"eos_token":{"content":"</s>","id":2}}}"#,
        )
        .expect("valid unigram json must parse");
        assert_eq!(tok.tokenize("hi", 16), vec![0, 3, 2]);
        // Truncation keeps the special-token frame even at tiny max_len.
        assert_eq!(tok.tokenize("hi", 2), vec![0, 2]);
        assert_eq!(tok.tokenize("hi", 1), vec![0, 2]);
    }
}

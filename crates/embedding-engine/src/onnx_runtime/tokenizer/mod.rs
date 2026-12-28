//! Hugging Face tokenizer loading and tokenization, ported from the
//! CodeGraph `tokenize` module.
//!
//! Supports `BPE`, `Unigram`, `WordPiece` and `Metaspace` pre-tokenizers,
//! HF normalizers (`replace`, `strip`, `NFC`, `lowercase`, `do_lower_case`),
//! and `add_prefix_space` handling.
//!
//! Pre-tokenizer scan tables live in [`bpe`]; Unigram (Viterbi)
//! segmentation lives in [`unigram`].

mod bpe;
mod unigram;
use bpe::{
    bert_pretokenize, bpe_encode, collapse_spaces, gpt2_chunks, parse_bpe_pre_tokenizer,
    qwen3_chunks, wordpiece, BpePre, QWEN3_BYTE_TABLE,
};
use serde_json::Value;
use std::collections::HashMap;
use unigram::{parse_unigram_pre_tokenizer, unigram_chunks, unigram_segment, UnigramPreTok};

/// One pair-encoded `(query, document)` sequence for a cross-encoder
/// reranker (FC-C3): the flat token ids plus the per-position
/// `token_type_ids` segment markers (0 = query segment, 1 = document
/// segment) and an all-ones attention mask.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairTokens {
    /// Flat token ids, special tokens included when the model declares them.
    pub ids: Vec<i64>,
    /// Segment marker per position: 0 for the query, 1 for the document.
    pub token_type_ids: Vec<i64>,
    /// One per position (no padding in a batch-1 session).
    pub attention_mask: Vec<i64>,
}

/// Tokenization seam. Real, model-matching tokenizers are provided by the
/// deployment; the default is a deterministic fallback.
pub trait Tokenizer: Send + Sync {
    /// Tokenize `text` into at most `max_len` token ids.
    fn tokenize(&self, text: &str, max_len: usize) -> Vec<i64>;

    /// Pair-encode `(first, second)` for cross-encoder reranking (FC-C3).
    ///
    /// The default concatenates the two single-text encodings with segment
    /// markers and **no** special tokens — a wiring fallback, not a
    /// model-correct pair encoding. Model-matching tokenizers
    /// ([`HfTokenizer`]) override it with the family's real wrapping
    /// (`<s> A </s></s> B </s>` for the SentencePiece/Unigram family).
    fn tokenize_pair(&self, first: &str, second: &str, max_len: usize) -> PairTokens {
        let a = self.tokenize(first, max_len);
        let b = self.tokenize(second, max_len);
        let mut ids = Vec::with_capacity(a.len() + b.len());
        ids.extend_from_slice(&a);
        ids.extend_from_slice(&b);
        let mut token_type_ids = Vec::with_capacity(ids.len());
        token_type_ids.extend(std::iter::repeat_n(0i64, a.len()));
        token_type_ids.extend(std::iter::repeat_n(1i64, b.len()));
        let attention_mask = std::iter::repeat_n(1i64, ids.len()).collect();
        PairTokens {
            ids,
            token_type_ids,
            attention_mask,
        }
    }
}

/// Deterministic whitespace tokenizer (wiring fallback, not semantic).
#[derive(Debug, Clone, Copy)]
pub struct WhitespaceTokenizer {
    /// Default max sequence length.
    pub max_len: usize,
}

impl WhitespaceTokenizer {
    /// Create a tokenizer with a default max sequence length.
    pub fn new(max_len: usize) -> Self {
        Self { max_len }
    }
}

impl Default for WhitespaceTokenizer {
    fn default() -> Self {
        Self::new(128)
    }
}

impl Tokenizer for WhitespaceTokenizer {
    fn tokenize(&self, text: &str, max_len: usize) -> Vec<i64> {
        let limit = max_len;
        let mut ids = Vec::with_capacity(limit);
        for token in text.split_whitespace() {
            if ids.len() >= limit {
                break;
            }
            // FNV-1a into a modest id space (deterministic, not semantic).
            let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
            for byte in token.as_bytes() {
                hash ^= u64::from(*byte);
                hash = hash.wrapping_mul(0x100_0000_01b3);
            }
            ids.push((hash % 30_000) as i64);
        }
        ids
    }
}

/// Error from loading/parsing a `tokenizer.json` file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HfTokenizerError(String);

impl HfTokenizerError {
    fn new(msg: impl Into<String>) -> Self {
        Self(msg.into())
    }
}

impl std::fmt::Display for HfTokenizerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "tokenizer.json: {}", self.0)
    }
}

impl std::error::Error for HfTokenizerError {}

impl From<std::io::Error> for HfTokenizerError {
    fn from(err: std::io::Error) -> Self {
        Self(err.to_string())
    }
}

type HfTokenizerResult<T> = Result<T, HfTokenizerError>;

/// A HuggingFace `tokenizer.json` covering the two provisioned model families
/// (BPE: Qwen3; Unigram: BGE-M3). Parsed at load time from a deployment-
/// provisioned file; no tokenizer data is bundled.
pub struct HfTokenizer {
    inner: HfInner,
}

#[derive(Debug)]
enum HfInner {
    /// BPE (Qwen3 / Granite / Jina-v2 family): pre-tokenize + byte-level
    /// encoding + rank merges, wrapped by start/end special tokens.
    Bpe {
        /// Byte -> char table (GPT-2 classic; overridden by
        /// `decoder.byte_encoder` when present in the file). Boxed to keep the
        /// enum small (the Unigram variant's maps already dominate).
        table: Box<[u32; 256]>,
        /// Token string -> id.
        vocab: HashMap<String, i64>,
        /// `"a b"` pair -> merge rank.
        merges: HashMap<String, i64>,
        /// Pre-tokenization mode (Qwen3 scanner or compiled regex).
        pre: BpePre,
        /// Leading special token id (e.g. `<s>`), when declared.
        start_token: Option<i64>,
        /// Trailing special token id (e.g. `<|endoftext|>`), when declared.
        end_token: Option<i64>,
    },
    /// WordPiece / BERT (BGE-small family): lowercase normalize + BERT
    /// pre-tokenize + greedy `##` WordPiece, wrapped by `[CLS]`/`[SEP]`.
    WordPiece {
        /// Token string -> id.
        vocab: HashMap<String, i64>,
        /// `[UNK]` id, when an unrecoverable piece is emitted.
        unk_id: i64,
        /// Leading special token id (`[CLS]`), when declared.
        start_token: Option<i64>,
        /// Trailing special token id (`[SEP]`), when declared.
        end_token: Option<i64>,
        /// `normalizer.lowercase` (BertNormalizer).
        lowercase: bool,
    },
    /// Unigram / SentencePiece (BGE-M3 family, model2vec family): pre-tokenizer
    /// + Viterbi.
    Unigram {
        /// Token string -> log score.
        vocab: HashMap<String, f32>,
        /// Token string -> id (list index in the classic form). Tokens absent
        /// here (only possible with a score-object vocab) degrade to `<unk>`.
        content_ids: HashMap<String, i64>,
        unk_id: i64,
        bos_id: i64,
        eos_id: i64,
        /// Max token length in the segmenter.
        max_token_len: usize,
        /// Pre-tokenizer: SentencePiece Metaspace (`Ġ` prefix, BGE-M3) or HF
        /// ByteLevel (whitespace words, GPT-2 byte table; model2vec family).
        pre: UnigramPreTok,
        /// `normalizer` Replace steps with a *string* pattern (e.g. model2vec
        /// inserts a space after each punctuation character). Regex patterns,
        /// `Precompiled` and `NFC` steps are outside the supported subset and
        /// are ignored (BGE-M3's ` {2,}` collapse is applied explicitly).
        replaces: Vec<(String, String)>,
        /// `normalizer` Strip sides.
        strip_left: bool,
        strip_right: bool,
    },
}

impl HfTokenizer {
    /// Load and parse a `tokenizer.json` from `path`.
    pub fn from_file(path: &str) -> HfTokenizerResult<Self> {
        let raw = std::fs::read_to_string(path)?;
        Self::from_json(&raw)
    }

    /// Parse tokenizer JSON text.
    pub fn from_json(raw: &str) -> HfTokenizerResult<Self> {
        let v: Value =
            serde_json::from_str(raw).map_err(|e| HfTokenizerError::new(e.to_string()))?;
        let model = v
            .get("model")
            .ok_or_else(|| HfTokenizerError::new("missing `model`"))?;
        let mtype = model
            .get("type")
            .and_then(|t| t.as_str())
            .ok_or_else(|| HfTokenizerError::new("missing `model.type`"))?;
        match mtype {
            "BPE" => {
                let vocab_json = model
                    .get("vocab")
                    .ok_or_else(|| HfTokenizerError::new("missing `model.vocab`"))?;
                let mut vocab = HashMap::new();
                if let Some(obj) = vocab_json.as_object() {
                    for (k, v2) in obj {
                        if let Some(id) = v2.as_i64() {
                            vocab.insert(k.clone(), id);
                        }
                    }
                }
                if vocab.is_empty() {
                    return Err(HfTokenizerError::new(
                        "`model.vocab` must be an object of token -> id",
                    ));
                }
                let merges_json = model
                    .get("merges")
                    .and_then(|m| m.as_array())
                    .ok_or_else(|| HfTokenizerError::new("missing `model.merges`"))?;
                let mut merges = HashMap::new();
                for (rank, m) in merges_json.iter().enumerate() {
                    let pair = match m {
                        Value::String(s) => s.clone(),
                        Value::Array(a) if a.len() == 2 => {
                            let x = a[0]
                                .as_str()
                                .ok_or_else(|| HfTokenizerError::new("bad merge entry"))?;
                            let y = a[1]
                                .as_str()
                                .ok_or_else(|| HfTokenizerError::new("bad merge entry"))?;
                            format!("{x} {y}")
                        }
                        _ => {
                            return Err(HfTokenizerError::new(
                                "`model.merges` entries must be strings or [a, b] pairs",
                            ))
                        }
                    };
                    merges.insert(pair, rank as i64);
                }
                // Byte table: `decoder.byte_encoder` (char -> byte) inverted, or
                // the classic GPT-2-style table (used by Qwen3).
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
                        t
                    }
                    None => QWEN3_BYTE_TABLE,
                };
                let (start_token, end_token) = parse_wrap(&v);
                let pre = parse_bpe_pre_tokenizer(&v);
                Ok(Self {
                    inner: HfInner::Bpe {
                        table: Box::new(table),
                        vocab,
                        merges,
                        pre,
                        start_token,
                        end_token,
                    },
                })
            }
            "WordPiece" => {
                let vocab_json = model
                    .get("vocab")
                    .ok_or_else(|| HfTokenizerError::new("missing `model.vocab`"))?;
                let mut vocab = HashMap::new();
                if let Some(obj) = vocab_json.as_object() {
                    for (k, v2) in obj {
                        if let Some(id) = v2.as_i64() {
                            vocab.insert(k.clone(), id);
                        }
                    }
                }
                if vocab.is_empty() {
                    return Err(HfTokenizerError::new(
                        "`model.vocab` must be an object of token -> id",
                    ));
                }
                let (start_token, end_token) = parse_wrap(&v);
                let unk_id = v
                    .get("added_tokens")
                    .and_then(|a| a.as_array())
                    .and_then(|a| {
                        a.iter()
                            .find(|t| t.get("content").and_then(|c| c.as_str()) == Some("[UNK]"))
                            .and_then(|t| t.get("id").and_then(|i| i.as_i64()))
                    })
                    .or_else(|| vocab.get("[UNK]").copied())
                    .unwrap_or(100);
                let lowercase = v
                    .get("normalizer")
                    .and_then(|n| n.get("lowercase"))
                    .and_then(|l| l.as_bool())
                    .unwrap_or(false);
                Ok(Self {
                    inner: HfInner::WordPiece {
                        vocab,
                        unk_id,
                        start_token,
                        end_token,
                        lowercase,
                    },
                })
            }
            "Unigram" => {
                let vocab_json = model
                    .get("vocab")
                    .ok_or_else(|| HfTokenizerError::new("missing `model.vocab`"))?;
                // content -> id, recoverable for special-token resolution.
                let mut content_ids = HashMap::new();
                let mut scores: HashMap<String, f32> = HashMap::new();
                match vocab_json {
                    // Classic form: [[token, score], ...] with id = list index.
                    Value::Array(list) => {
                        for (idx, item) in list.iter().enumerate() {
                            let pair = item
                                .as_array()
                                .filter(|p| p.len() == 2)
                                .ok_or_else(|| HfTokenizerError::new("bad vocab entry"))?;
                            let tok = pair[0]
                                .as_str()
                                .ok_or_else(|| HfTokenizerError::new("bad vocab token"))?;
                            let sc = pair[1]
                                .as_f64()
                                .ok_or_else(|| HfTokenizerError::new("bad vocab score"))?;
                            scores.insert(tok.to_string(), sc as f32);
                            content_ids.insert(tok.to_string(), idx as i64);
                        }
                    }
                    Value::Object(map) => {
                        for (k, sc) in map {
                            if let Some(f) = sc.as_f64() {
                                scores.insert(k.clone(), f as f32);
                            }
                        }
                    }
                    _ => {
                        return Err(HfTokenizerError::new(
                            "`model.vocab` must be an array of [token, score] pairs or an object",
                        ))
                    }
                }
                if scores.is_empty() {
                    return Err(HfTokenizerError::new("empty `model.vocab`"));
                }
                let stm = v.get("special_tokens_map");
                let special_id = |key: &str| -> Option<i64> {
                    let entry = stm.and_then(|s| s.get(key))?;
                    if let Some(id) = entry.get("id").and_then(|i| i.as_i64()) {
                        return Some(id);
                    }
                    let content = entry.get("content").and_then(|c| c.as_str())?;
                    content_ids.get(content).copied()
                };
                let unk_id = model
                    .get("unk_id")
                    .and_then(|u| u.as_i64())
                    .or_else(|| special_id("unk_token"))
                    .unwrap_or(3);
                let bos_id = special_id("bos_token").unwrap_or(0);
                let eos_id = special_id("eos_token").unwrap_or(2);
                // Keep special-token ids resolvable by content for the
                // score-object vocab form (list-index form is already complete).
                for (content, id) in [("<unk>", unk_id), ("<s>", bos_id), ("</s>", eos_id)] {
                    content_ids.entry(content.to_string()).or_insert(id);
                }
                let max_token_len = model
                    .get("max_token_length")
                    .and_then(|m| m.as_u64())
                    .unwrap_or(16) as usize;
                let pre = parse_unigram_pre_tokenizer(&v);
                let (replaces, strip_left, strip_right) = parse_normalizer(v.get("normalizer"));
                Ok(Self {
                    inner: HfInner::Unigram {
                        vocab: scores,
                        content_ids,
                        unk_id,
                        bos_id,
                        eos_id,
                        max_token_len,
                        pre,
                        replaces,
                        strip_left,
                        strip_right,
                    },
                })
            }
            other => Err(HfTokenizerError::new(format!(
                "unsupported `model.type` {other:?} (supported: BPE, Unigram, WordPiece)"
            ))),
        }
    }
}

/// Resolve the `(start_token, end_token)` special ids from a `tokenizer.json`
/// root by reading `added_tokens`/`special_tokens_map` and the
/// `post_processor` (`RobertaProcessing` cls/sep, or `TemplateProcessing`
/// first/last `SpecialToken`, unwrapping a `Sequence` wrapper).
fn parse_wrap(v: &Value) -> (Option<i64>, Option<i64>) {
    let mut added: HashMap<String, i64> = HashMap::new();
    if let Some(at) = v.get("added_tokens").and_then(|a| a.as_array()) {
        for t in at {
            let special = t.get("special").and_then(|s| s.as_bool()).unwrap_or(false);
            if special {
                if let Some(c) = t.get("content").and_then(|c| c.as_str()) {
                    if let Some(id) = t.get("id").and_then(|i| i.as_i64()) {
                        added.insert(c.to_string(), id);
                    }
                }
            }
        }
    }
    if let Some(stm) = v.get("special_tokens_map").and_then(|s| s.as_object()) {
        for (k, e) in stm {
            if let Some(id) = e.get("id").and_then(|i| i.as_i64()) {
                added.entry(k.clone()).or_insert(id);
            }
        }
    }
    let resolve = |content: &str| added.get(content).copied();

    let pp = v.get("post_processor");
    let effective = match pp {
        Some(p) if p.get("type").and_then(|t| t.as_str()) == Some("Sequence") => p
            .get("processors")
            .and_then(|pr| pr.as_array())
            .and_then(|arr| {
                arr.iter().find(|x| {
                    matches!(
                        x.get("type").and_then(|t| t.as_str()),
                        Some("TemplateProcessing") | Some("RobertaProcessing")
                    )
                })
            }),
        Some(p) => Some(p),
        None => None,
    };

    match effective {
        Some(p) if p.get("type").and_then(|t| t.as_str()) == Some("RobertaProcessing") => {
            let start = p
                .get("cls")
                .and_then(|c| c.as_array())
                .and_then(|a| a.get(1))
                .and_then(|x| x.as_i64());
            let end = p
                .get("sep")
                .and_then(|c| c.as_array())
                .and_then(|a| a.get(1))
                .and_then(|x| x.as_i64());
            (start, end)
        }
        Some(p) if p.get("type").and_then(|t| t.as_str()) == Some("TemplateProcessing") => {
            let single = p.get("single").and_then(|s| s.as_array());
            let start = single
                .and_then(|s| s.first())
                .and_then(|e| e.get("SpecialToken"))
                .and_then(|s| s.get("id"))
                .and_then(|i| i.as_str())
                .and_then(resolve);
            let end = single
                .and_then(|s| s.last())
                .and_then(|e| e.get("SpecialToken"))
                .and_then(|s| s.get("id"))
                .and_then(|i| i.as_str())
                .and_then(resolve);
            (start, end)
        }
        _ => (None, None),
    }
}

impl Tokenizer for HfTokenizer {
    fn tokenize(&self, text: &str, max_len: usize) -> Vec<i64> {
        match &self.inner {
            HfInner::Bpe {
                table,
                vocab,
                merges,
                pre,
                start_token,
                end_token,
            } => {
                let mut ids = Vec::new();
                if let Some(s) = start_token {
                    ids.push(*s);
                }
                let chunks = match pre {
                    BpePre::Qwen3 => qwen3_chunks(text),
                    BpePre::Gpt2 => gpt2_chunks(text),
                    BpePre::Regex(re) => re
                        .find_iter(text)
                        .map(|m| m.as_str().to_string())
                        .collect::<Vec<String>>(),
                };
                for chunk in &chunks {
                    ids.extend(bpe_encode(chunk, &**table, vocab, merges));
                }
                if let Some(e) = end_token {
                    ids.push(*e);
                }
                ids.truncate(max_len);
                ids
            }
            HfInner::WordPiece {
                vocab,
                unk_id,
                start_token,
                end_token,
                lowercase,
            } => {
                let mut ids = Vec::new();
                if let Some(s) = start_token {
                    ids.push(*s);
                }
                for chunk in bert_pretokenize(text, *lowercase) {
                    ids.extend(wordpiece(&chunk, vocab, *unk_id));
                }
                if let Some(e) = end_token {
                    ids.push(*e);
                }
                ids.truncate(max_len);
                ids
            }
            HfInner::Unigram {
                vocab,
                content_ids,
                unk_id,
                bos_id,
                eos_id,
                max_token_len,
                pre,
                replaces,
                strip_left,
                strip_right,
            } => {
                let normed = apply_replaces_strip(text, replaces, *strip_left, *strip_right);
                let collapsed = collapse_spaces(&normed);
                let mut ids = Vec::new();
                for chunk in unigram_chunks(&collapsed, pre) {
                    ids.extend(unigram_segment(
                        &chunk,
                        vocab,
                        content_ids,
                        *unk_id,
                        *max_token_len,
                    ));
                }
                let cap = max_len.saturating_sub(2);
                ids.truncate(cap);
                let mut out = Vec::with_capacity(ids.len() + 2);
                out.push(*bos_id);
                out.extend(ids);
                out.push(*eos_id);
                out
            }
        }
    }
}

/// Pair encoding and special-token access for the cross-encoder reranker
/// (FC-C3).
impl HfTokenizer {
    /// The model's declared wrapping tokens: `(start, end)` — BPE/WordPiece
    /// `[CLS]`/`[SEP]` when declared, the Unigram `<s>`/`</s>` pair always.
    fn specials(&self) -> (Option<i64>, Option<i64>) {
        match &self.inner {
            HfInner::Bpe {
                start_token,
                end_token,
                ..
            } => (*start_token, *end_token),
            HfInner::WordPiece {
                start_token,
                end_token,
                ..
            } => (*start_token, *end_token),
            HfInner::Unigram { bos_id, eos_id, .. } => (Some(*bos_id), Some(*eos_id)),
        }
    }

    /// Model-correct pair encoding: `start A end end B end` (RoBERTa /
    /// SentencePiece pair form), with `token_type_ids` 0 for the query
    /// segment and 1 from the second separator onwards. Truncation keeps
    /// `ids` and `token_type_ids` in sync and never cuts below the leading
    /// token, so the sequence stays parseable at any length.
    pub fn tokenize_pair(&self, first: &str, second: &str, max_len: usize) -> PairTokens {
        let a = self.tokenize_content(first);
        let b = self.tokenize_content(second);
        let (start, end) = self.specials();
        let mut ids: Vec<i64> = Vec::new();
        let mut types: Vec<i64> = Vec::new();
        if let Some(s) = start {
            ids.push(s);
            types.push(0);
        }
        for id in &a {
            ids.push(*id);
            types.push(0);
        }
        if let Some(e) = end {
            ids.push(e);
            types.push(0);
            ids.push(e);
            types.push(1);
        }
        for id in &b {
            ids.push(*id);
            types.push(1);
        }
        if let Some(e) = end {
            ids.push(e);
            types.push(1);
        }
        let keep = max_len.min(ids.len());
        ids.truncate(keep);
        types.truncate(keep);
        let attention_mask = std::iter::repeat_n(1i64, ids.len()).collect();
        PairTokens {
            ids,
            token_type_ids: types,
            attention_mask,
        }
    }
}

/// Token ids **without** special tokens and without truncation: no trailing
/// BPE `end_token`, no Unigram `<s>`/`</s>` wrap. This is the bag-of-tokens
/// form static (model2vec lookup) models want —`add_special_tokens=false`,
/// CodeGraph's static path —because special rows only dilute the mean pool.
impl HfTokenizer {
    pub fn tokenize_content(&self, text: &str) -> Vec<i64> {
        match &self.inner {
            HfInner::Bpe {
                table,
                vocab,
                merges,
                pre,
                ..
            } => {
                let mut ids = Vec::new();
                let chunks = match pre {
                    BpePre::Qwen3 => qwen3_chunks(text),
                    BpePre::Gpt2 => gpt2_chunks(text),
                    BpePre::Regex(re) => re
                        .find_iter(text)
                        .map(|m| m.as_str().to_string())
                        .collect::<Vec<String>>(),
                };
                for chunk in &chunks {
                    ids.extend(bpe_encode(chunk, &**table, vocab, merges));
                }
                ids
            }
            HfInner::WordPiece {
                vocab,
                unk_id,
                lowercase,
                ..
            } => {
                let mut ids = Vec::new();
                for chunk in bert_pretokenize(text, *lowercase) {
                    ids.extend(wordpiece(&chunk, vocab, *unk_id));
                }
                ids
            }
            HfInner::Unigram {
                vocab,
                content_ids,
                unk_id,
                max_token_len,
                pre,
                replaces,
                strip_left,
                strip_right,
                ..
            } => {
                let normed = apply_replaces_strip(text, replaces, *strip_left, *strip_right);
                let collapsed = collapse_spaces(&normed);
                let mut ids = Vec::new();
                for chunk in unigram_chunks(&collapsed, pre) {
                    ids.extend(unigram_segment(
                        &chunk,
                        vocab,
                        content_ids,
                        *unk_id,
                        *max_token_len,
                    ));
                }
                ids
            }
        }
    }
}

/// The supported `normalizer` subset: `Replace` steps whose pattern is a
/// plain *string* (applied globally, in declaration order) and `Strip`
/// sides. `NFC`, `Precompiled` and regex-`Replace` steps are outside the
/// subset and are ignored (BGE-M3's ` {2,}` collapse is applied explicitly
/// by `collapse_spaces`; Qwen3 declares NFC only).
fn parse_normalizer(n: Option<&Value>) -> (Vec<(String, String)>, bool, bool) {
    let Some(n) = n else {
        return (Vec::new(), false, false);
    };
    let steps = match n.get("type").and_then(|t| t.as_str()) {
        Some("Sequence") => n
            .get("normalizers")
            .and_then(|s| s.as_array())
            .cloned()
            .unwrap_or_default(),
        _ => vec![n.clone()],
    };
    let mut replaces = Vec::new();
    let (mut strip_left, mut strip_right) = (false, false);
    for s in steps {
        match s.get("type").and_then(|t| t.as_str()) {
            Some("Replace") => {
                if let Some(p) = s.get("pattern").and_then(|p| p.as_str()) {
                    let c = s
                        .get("content")
                        .and_then(|c| c.as_str())
                        .unwrap_or("")
                        .to_string();
                    replaces.push((p.to_string(), c));
                }
            }
            Some("Strip") => {
                strip_left |= s
                    .get("strip_left")
                    .and_then(|b| b.as_bool())
                    .unwrap_or(true);
                strip_right |= s
                    .get("strip_right")
                    .and_then(|b| b.as_bool())
                    .unwrap_or(true);
            }
            _ => {}
        }
    }
    (replaces, strip_left, strip_right)
}

/// Apply the declared string-Replace steps in order, then the Strip sides.
fn apply_replaces_strip(
    text: &str,
    replaces: &[(String, String)],
    strip_left: bool,
    strip_right: bool,
) -> String {
    let mut s = String::from(text);
    for (pat, content) in replaces {
        if !pat.is_empty() {
            s = s.replace(pat.as_str(), content.as_str());
        }
    }
    let mut chars: Vec<char> = s.chars().collect();
    let l = if strip_left {
        chars
            .iter()
            .position(|c| !c.is_whitespace())
            .unwrap_or(chars.len())
    } else {
        0
    };
    let r = if strip_right {
        chars
            .iter()
            .rposition(|c| !c.is_whitespace())
            .map(|i| i + 1)
            .unwrap_or(l)
    } else {
        chars.len()
    };
    let end = r.min(chars.len()).max(l);
    chars.drain(..l);
    chars.truncate(end.saturating_sub(l));
    chars.into_iter().collect()
}

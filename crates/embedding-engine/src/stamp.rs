//! Model stamping for embed text (W-3.16, ADR-INT-006, §3.9).
//!
//! The identity of an embed text is *stamped* with the schema version, the
//! model stamp and the two embed flags (`full_body`, `split_identifiers`).
//! The stamp is the only thing that makes a stored vector comparable to the
//! current profile: when any of the three stamp parameters
//! (`model`, `full_body`, `split_identifiers`) changes, a previously stored
//! vector is [`VectorLoad::Mismatched`] and a background re-embed is
//! triggered — unless a live `--watch` is occupying the slug, in which case
//! the re-embed is refused.
//!
//! The stamp is **model-agnostic**: it operates on the model stamp string and
//! the two flags, not on the vector dimension, so it is independent of which
//! of the four registered profiles (W-1.12 registry extension) is in use.

use serde::{Deserialize, Serialize};

/// The embed-text schema version (W-3.16).
pub const EMBED_TEXT_SCHEMA: u32 = 3;

/// The background re-embed checkpoint stride (W-3.16): a checkpoint is recorded
/// every 20,000 items so an interrupted re-embed can resume from the last
/// durable checkpoint.
pub const REEMBED_CHECKPOINT_INTERVAL: u32 = 20_000;

/// The four states of a vector load (W-3.16).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VectorLoad {
    /// The vector was loaded and its stamp matches the current profile.
    Loaded,
    /// No vector is stored for the slug.
    Absent,
    /// A vector is stored but its stamp does not match the current profile.
    Mismatched,
    /// A vector is stored but is unreadable (corrupt / bad format).
    Unreadable,
}

/// The three stamp parameters that identify an embed text (W-3.16).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct EmbedStamp {
    /// The model stamp (the `model` field of the embed-text id).
    pub model: String,
    /// Whether the full body was embedded.
    pub full_body: bool,
    /// Whether identifiers were split.
    pub split_identifiers: bool,
}

/// The `on`/`off` spelling of a boolean flag in the embed-text id.
fn flag(on: bool) -> &'static str {
    if on {
        "on"
    } else {
        "off"
    }
}

impl EmbedStamp {
    /// Build the embed-text id:
    /// `{schema}-model={model}-body={on|off}-split={on|off}` (W-3.16).
    pub fn embed_text_id(&self) -> String {
        format!(
            "{}-model={}-body={}-split={}",
            EMBED_TEXT_SCHEMA,
            self.model,
            flag(self.full_body),
            flag(self.split_identifiers)
        )
    }

    /// Whether this stamp matches `other` (all three parameters equal).
    pub fn matches(&self, other: &EmbedStamp) -> bool {
        self.model == other.model
            && self.full_body == other.full_body
            && self.split_identifiers == other.split_identifiers
    }
}

/// A stored vector with the stamp that produced it (W-3.16).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredVector {
    /// The stamp that produced this vector.
    pub stamp: EmbedStamp,
    /// Whether the stored bytes are well-formed (corrupt →
    /// [`VectorLoad::Unreadable`]).
    pub readable: bool,
}

/// Classify a vector load against the current profile's stamp (W-3.16).
///
/// The precedence is: absent (nothing stored) → unreadable (stored but corrupt)
/// → loaded (stored and stamp matches) → mismatched (stored, readable, but the
/// stamp does not match).
pub fn classify_load(stored: Option<&StoredVector>, current: &EmbedStamp) -> VectorLoad {
    match stored {
        None => VectorLoad::Absent,
        Some(vector) if !vector.readable => VectorLoad::Unreadable,
        Some(vector) if vector.stamp.matches(current) => VectorLoad::Loaded,
        Some(_) => VectorLoad::Mismatched,
    }
}

/// The outcome of a background re-embed request (W-3.16).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReembedDecision {
    /// A background re-embed is triggered.
    Reembed,
    /// The re-embed is refused because a live `--watch` occupies the slug.
    RefusedWatchHeld,
    /// No re-embed is needed.
    NoAction,
}

/// Decide whether a vector load triggers a background re-embed (W-3.16).
///
/// Any state that requires (re)producing the vector (`Absent`, `Mismatched`,
/// `Unreadable`) triggers a background re-embed. A live `--watch` occupying the
/// slug refuses the re-embed (the watcher owns the slug and it must not be
/// rewritten underneath it). `Loaded` needs no action.
///
/// In particular, a change of any of the three stamp parameters produces
/// `Mismatched` → `Reembed` (or `RefusedWatchHeld` when the watch holds the
/// slug) — the W-3.16 acceptance rule.
pub fn reembed_decision(load: VectorLoad, watch_held: bool) -> ReembedDecision {
    match load {
        VectorLoad::Loaded => ReembedDecision::NoAction,
        VectorLoad::Absent | VectorLoad::Mismatched | VectorLoad::Unreadable => {
            if watch_held {
                ReembedDecision::RefusedWatchHeld
            } else {
                ReembedDecision::Reembed
            }
        }
    }
}

/// A background re-embed job with checkpoint resume (W-3.16).
///
/// A checkpoint is durably recorded every [`REEMBED_CHECKPOINT_INTERVAL`]
/// (20,000) items; an interrupted re-embed resumes from the last durable
/// checkpoint (a multiple of 20,000).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReembedJobState {
    /// The slug the re-embed is for.
    pub slug: String,
    /// The total number of items to re-embed.
    pub total: u32,
    /// The actual progress (0..=total).
    pub done: u32,
    /// The last durable checkpoint (a multiple of 20,000; 0..=done).
    pub last_checkpoint: u32,
}

impl ReembedJobState {
    /// A fresh job (no progress, checkpoint 0).
    pub fn new(slug: impl Into<String>, total: u32) -> Self {
        Self {
            slug: slug.into(),
            total,
            done: 0,
            last_checkpoint: 0,
        }
    }

    /// The durable checkpoint to resume from (always a multiple of 20,000).
    pub fn resume_offset(&self) -> u32 {
        self.last_checkpoint
    }

    /// Record progress; durably checkpoints each 20,000 boundary passed.
    /// Returns the checkpoint boundary if a new checkpoint was recorded.
    pub fn record(&mut self, progress: u32) -> Option<u32> {
        self.done = progress.min(self.total);
        let boundary = (self.done / REEMBED_CHECKPOINT_INTERVAL) * REEMBED_CHECKPOINT_INTERVAL;
        if boundary > self.last_checkpoint {
            self.last_checkpoint = boundary;
            Some(boundary)
        } else {
            None
        }
    }

    /// Whether the re-embed is complete.
    pub fn is_done(&self) -> bool {
        self.done >= self.total
    }
}

/// The operations that may touch the vector store (W-3.16).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DestructiveOp {
    /// Claim the project (the only destructive path).
    ClaimProject,
    /// A non-destructive mutation (insert, re-embed, …).
    NonDestructive,
}

/// Whether `op` is allowed to destroy (reset/claim) the vector store.
///
/// `claim_project` is the **single** destructive path (W-3.16); every other
/// mutation is non-destructive.
pub fn allows_destruction(op: DestructiveOp) -> bool {
    matches!(op, DestructiveOp::ClaimProject)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stamp(model: &str, body: bool, split: bool) -> EmbedStamp {
        EmbedStamp {
            model: model.to_string(),
            full_body: body,
            split_identifiers: split,
        }
    }

    #[test]
    fn the_embed_text_id_spells_schema_model_and_both_flags() {
        let id = stamp("bge-small", true, true).embed_text_id();
        assert_eq!(id, "3-model=bge-small-body=on-split=on");
    }

    #[test]
    fn the_four_load_states_are_classified() {
        let current = stamp("bge-small", true, true);
        let loaded = StoredVector {
            stamp: current.clone(),
            readable: true,
        };
        let corrupt = StoredVector {
            stamp: current.clone(),
            readable: false,
        };
        let mismatched = StoredVector {
            stamp: stamp("jina-code-v2", true, true),
            readable: true,
        };
        assert_eq!(classify_load(None, &current), VectorLoad::Absent);
        assert_eq!(
            classify_load(Some(&corrupt), &current),
            VectorLoad::Unreadable
        );
        assert_eq!(classify_load(Some(&loaded), &current), VectorLoad::Loaded);
        assert_eq!(
            classify_load(Some(&mismatched), &current),
            VectorLoad::Mismatched
        );
    }

    #[test]
    fn a_change_of_any_stamp_parameter_triggers_a_reembed() {
        let current = stamp("bge-small", true, true);
        let cases = [
            (stamp("jina-code-v2", true, true), "model changed"),
            (stamp("bge-small", false, true), "full_body changed"),
            (stamp("bge-small", true, false), "split_identifiers changed"),
        ];
        for (changed, _label) in cases {
            // The stored vector was produced under `changed`; the *current*
            // profile is `current`, so the load is mismatched.
            let stored = StoredVector {
                stamp: changed,
                readable: true,
            };
            assert_eq!(
                classify_load(Some(&stored), &current),
                VectorLoad::Mismatched
            );
            assert_eq!(
                reembed_decision(classify_load(Some(&stored), &current), false),
                ReembedDecision::Reembed
            );
        }
    }

    #[test]
    fn a_watch_holding_the_slug_refuses_the_reembed() {
        let current = stamp("bge-small", true, true);
        let mismatched = StoredVector {
            stamp: stamp("jina-code-v2", true, true),
            readable: true,
        };
        assert_eq!(
            classify_load(Some(&mismatched), &current),
            VectorLoad::Mismatched
        );
        assert_eq!(
            reembed_decision(classify_load(Some(&mismatched), &current), true),
            ReembedDecision::RefusedWatchHeld
        );
    }

    #[test]
    fn a_loaded_vector_needs_no_action() {
        let current = stamp("bge-small", true, true);
        let loaded = StoredVector {
            stamp: current.clone(),
            readable: true,
        };
        assert_eq!(
            reembed_decision(classify_load(Some(&loaded), &current), false),
            ReembedDecision::NoAction
        );
    }

    #[test]
    fn the_checkpoint_recovers_at_the_20000_stride() {
        let mut job = ReembedJobState::new("slug", 60_000);
        assert_eq!(job.resume_offset(), 0);
        assert_eq!(job.record(20_000), Some(20_000));
        // 35,000 does not cross a new boundary → no new checkpoint.
        assert_eq!(job.record(35_000), None);
        assert_eq!(job.resume_offset(), 20_000);
        assert!(!job.is_done());
        job.record(40_000);
        assert_eq!(job.resume_offset(), 40_000);
        job.record(60_000);
        assert!(job.is_done());
    }
}

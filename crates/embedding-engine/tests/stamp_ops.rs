//! W-3.16 acceptance goldens — embedding model stamping (ADR-INT-006, §3.9).
//!
//! Acceptance (plan row W-3.16):
//! - the four `VectorLoad` states are distinguished (four-state golden);
//! - a change of any of the three stamp parameters (`model`, `full_body`,
//!   `split_identifiers`) triggers a background re-embed;
//! - a live `--watch` occupying the slug refuses the re-embed;
//! - the 20,000 re-embed checkpoint recovers (resume from the last durable
//!   checkpoint);
//! - `claim_project` is the single destructive path.

use embedding_engine::{
    allows_destruction, classify_load, reembed_decision, DestructiveOp, EmbedStamp,
    ReembedDecision, ReembedJobState, StoredVector, VectorLoad, EMBED_TEXT_SCHEMA,
    REEMBED_CHECKPOINT_INTERVAL,
};

fn stamp(model: &str, body: bool, split: bool) -> EmbedStamp {
    EmbedStamp {
        model: model.to_string(),
        full_body: body,
        split_identifiers: split,
    }
}

#[test]
fn the_vector_load_has_exactly_four_states() {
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
fn the_embed_text_id_is_schema_model_and_both_flags() {
    let id = stamp("granite-97m", true, false).embed_text_id();
    assert_eq!(
        id,
        format!("{}-model=granite-97m-body=on-split=off", EMBED_TEXT_SCHEMA)
    );
    assert_eq!(EMBED_TEXT_SCHEMA, 3);
}

#[test]
fn a_change_of_any_of_the_three_stamp_parameters_triggers_a_background_reembed() {
    let current = stamp("bge-small", true, true);
    let cases = [
        (stamp("jina-code-v2", true, true), "model changed"),
        (stamp("bge-small", false, true), "full_body changed"),
        (stamp("bge-small", true, false), "split_identifiers changed"),
    ];
    for (changed, _label) in cases {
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
fn a_watch_holding_the_slug_refuses_the_background_reembed() {
    let current = stamp("bge-small", true, true);
    let mismatched = StoredVector {
        stamp: stamp("jina-code-v2", true, true),
        readable: true,
    };
    let load = classify_load(Some(&mismatched), &current);
    assert_eq!(load, VectorLoad::Mismatched);
    assert_eq!(
        reembed_decision(load, true),
        ReembedDecision::RefusedWatchHeld
    );
    assert_eq!(reembed_decision(load, false), ReembedDecision::Reembed);
}

#[test]
fn the_reembed_checkpoint_recovers_at_the_20000_stride() {
    assert_eq!(REEMBED_CHECKPOINT_INTERVAL, 20_000);
    let mut job = ReembedJobState::new("slug", 60_000);
    assert_eq!(job.resume_offset(), 0);
    assert_eq!(job.record(20_000), Some(20_000));
    // 35,000 crosses no new boundary → no new checkpoint (recovers at 20,000).
    assert_eq!(job.record(35_000), None);
    assert_eq!(job.resume_offset(), 20_000);
    assert!(!job.is_done());
    assert_eq!(job.record(40_000), Some(40_000));
    assert_eq!(job.resume_offset(), 40_000);
    job.record(60_000);
    assert!(job.is_done());
}

#[test]
fn claim_project_is_the_only_destructive_path() {
    assert!(allows_destruction(DestructiveOp::ClaimProject));
    assert!(!allows_destruction(DestructiveOp::NonDestructive));
}

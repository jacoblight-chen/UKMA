//! RM-B4: `memory.store_episode`'s key facts are user text like the summary,
//! so the privacy masking policy applies to them too.
//!
//! Split out of `service/mod.rs` by the file-size ceiling (the domain file
//! carries a whole service; a child module may read its parent's private
//! names, so nothing here is more public than it was before).

use super::*;

fn context() -> RequestContext {
    RequestContext {
        request_id: "req-priv-key-facts".into(),
        trace_id: "trace-priv-key-facts".into(),
        scope: ukma_contracts::ScopeRef {
            tenant_id: "tenant-priv".into(),
            project_id: "project-priv".into(),
            repo_id: None,
            workspace_id: None,
            agent_id: Some("agent".into()),
            session_id: Some("s1".into()),
        },
        principal_id: "tester".into(),
        scopes: vec!["memory:read".into(), "memory:write".into()],
        deadline_at: None,
        consistency: ukma_contracts::Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: None,
        expected_etag: None,
        delegation_token: None,
    }
}

fn episode_input(summary: &str, key_facts: Vec<String>) -> crate::domain::StoreEpisode {
    crate::domain::StoreEpisode {
        input: crate::domain::EpisodeInput {
            session_id: "s1".into(),
            agent_id: "agent".into(),
            agent_depth: 0,
            episode_type: crate::domain::EpisodeType::ConversationTurn,
            summary: summary.into(),
            full_text_ref: None,
            key_facts,
            outcome: crate::domain::EpisodeOutcome::Success,
            importance_score: 0.5,
            evidence: Vec::new(),
            source_refs: Vec::new(),
            language: String::new(),
        },
    }
}

/// Positive + negative: a sensitive key fact is masked exactly like the
/// summary, a clean one is kept verbatim, and the plaintext reaches no
/// stored field.
#[test]
fn episode_key_facts_are_masked_on_write() {
    let service = MemoryService::new();
    let ctx = context();
    service
        .privacy_activate(
            &ctx,
            &crate::domain::PrivacyActivate {
                enabled: true,
                config: None,
            },
        )
        .expect("privacy on");
    let receipt = service
        .store_episode(
            &ctx,
            &episode_input(
                "a clean summary",
                vec![
                    "reach a.person@example.com".into(),
                    "no sensitive value here".into(),
                ],
            ),
        )
        .expect("stored");
    let state = service.lock();
    let item = &state.items[&receipt.resource_id];
    let episode = item.episode.as_ref().expect("episode record");
    assert_eq!(episode.key_facts.len(), 2);
    assert!(
        !episode.key_facts[0].contains("a.person@example.com"),
        "the raw value must not reach the episode: {}",
        episode.key_facts[0]
    );
    assert!(episode.key_facts[0].contains("{{ukma:privacy:email:"));
    assert_eq!(
        episode.key_facts[1], "no sensitive value here",
        "a clean key fact is kept verbatim"
    );
    // No stored field of the item (episode or its revision history) carries
    // the plaintext.
    let serialised = serde_json::to_string(item).expect("serialise");
    assert!(!serialised.contains("a.person@example.com"));
}

/// Failure: a masking failure refuses the whole write — it never falls back
/// to storing the plaintext key fact.
#[test]
fn a_masking_failure_refuses_the_episode_instead_of_storing_plaintext() {
    let service = MemoryService::new();
    let ctx = context();
    // Phase 1: the value is catalogued as a `custom` literal (email
    // classification disabled, so the literal rule is the only rule that
    // matches it).
    service
        .privacy_activate(
            &ctx,
            &crate::domain::PrivacyActivate {
                enabled: true,
                config: Some(crate::domain::PrivacyConfigView {
                    categories: Some(vec!["phone".into()]),
                    literals: Some(vec!["a.person@example.com".into()]),
                    ..Default::default()
                }),
            },
        )
        .expect("privacy on");
    service
        .store_episode(&ctx, &episode_input("a.person@example.com", Vec::new()))
        .expect("the literal is catalogued as custom");
    // Phase 2: the same value is now classified as an email — the catalog
    // already holds it under another category, so masking fails.
    service
        .privacy_activate(
            &ctx,
            &crate::domain::PrivacyActivate {
                enabled: true,
                config: Some(crate::domain::PrivacyConfigView {
                    categories: Some(vec!["phone".into(), "email".into()]),
                    literals: Some(Vec::new()),
                    ..Default::default()
                }),
            },
        )
        .expect("privacy reconfigured");

    let before = service.lock().items.len();
    let error = service
        .store_episode(
            &ctx,
            &episode_input("a clean summary", vec!["a.person@example.com".into()]),
        )
        .expect_err("the masking failure refuses the write");
    assert_eq!(error.code(), "PRIVACY_CONFIG_INVALID");
    assert_eq!(
        service.lock().items.len(),
        before,
        "no half-written episode with the plaintext key fact"
    );
}

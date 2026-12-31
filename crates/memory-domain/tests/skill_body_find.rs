//! RM-E12: a skill is found by what its body says, not only by its name and
//! description.
//!
//! - positive: a word that appears **only** in the body of a registered skill
//!   is a `memory.skill_find` hit;
//! - negative: a body value masked on write (M9-S08-T8) is not searchable in
//!   plaintext — the projection carries the masked form;
//! - failure: a skill that does not carry the word is not returned, and a query
//!   that matches nothing comes back as an empty list with its mode labelled
//!   (never a fabricated hit).

use memory_domain::domain::{RegisterSkill, SkillFind};
use memory_domain::service::MemoryService;
use ukma_contracts::{Consistency, RequestContext, ScopeRef};

const TENANT: &str = "tenant-e12";
const PROJECT: &str = "project-e12";
const SESSION: &str = "session-e12";
const AGENT: &str = "agent-e12";

const ALL: &[&str] = &[
    "memory:read",
    "memory:write",
    "memory:procedure_write",
    "memory:manage",
];

fn context(scopes: &[&str]) -> RequestContext {
    RequestContext {
        request_id: "req-e12".into(),
        trace_id: "trace-e12".into(),
        scope: ScopeRef {
            tenant_id: TENANT.into(),
            project_id: PROJECT.into(),
            repo_id: None,
            workspace_id: None,
            agent_id: Some(AGENT.into()),
            session_id: Some(SESSION.into()),
        },
        principal_id: "tester".into(),
        scopes: scopes.iter().map(|scope| (*scope).to_string()).collect(),
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: None,
        expected_etag: None,
        delegation_token: None,
    }
}

fn skill(name: &str, description: &str, body: &str) -> RegisterSkill {
    RegisterSkill {
        name: name.into(),
        description: description.into(),
        body: body.into(),
        body_ref: None,
        requires: vec!["memory:read".into()],
    }
}

fn find(service: &MemoryService, query: &str) -> Vec<String> {
    service
        .skill_find(
            &context(ALL),
            &SkillFind {
                query: query.into(),
                max_results: 10,
            },
        )
        .expect("skill_find")
        .hits
        .into_iter()
        .map(|hit| hit.name)
        .collect()
}

/// Positive: the word lives only in the body, so the pre-RM-E12 projection
/// (`name + description`) could not reach it.
#[test]
fn a_word_only_the_body_carries_is_findable() {
    let service = MemoryService::new();
    service
        .skill_register(
            &context(ALL),
            &skill(
                "triage",
                "Handle an incoming bug report",
                "# Steps\nRun the zygomorphic sweep before writing the summary.\n",
            ),
        )
        .expect("registered");

    assert_eq!(
        find(&service, "zygomorphic"),
        vec!["triage".to_string()],
        "the body is part of the projection"
    );
    // The name/description path still works, unchanged.
    assert_eq!(
        find(&service, "incoming bug report"),
        vec!["triage".to_string()]
    );
}

/// Negative: the body is masked on write, so the plaintext of a masked value is
/// not what the projection carries (and therefore not what a search sees).
#[test]
fn a_masked_body_value_is_not_searchable_in_plaintext() {
    let service = MemoryService::new();
    let ctx = context(ALL);
    service
        .privacy_activate(
            &ctx,
            &memory_domain::domain::PrivacyActivate {
                enabled: true,
                config: None,
            },
        )
        .expect("privacy on");
    service
        .skill_register(
            &ctx,
            &skill(
                "escalate",
                "Escalate a ticket",
                "# Steps\nMail kv9q2@zx84w.example and run the flibbertigibbet check.\n",
            ),
        )
        .expect("registered");

    // The clean word in the same body is still findable …
    assert_eq!(
        find(&service, "flibbertigibbet"),
        vec!["escalate".to_string()]
    );
    // … while the masked address is not a searchable plaintext: the tokens the
    // address would contribute (`kv9q2`, `zx84w`, `example`) are not in the
    // projection, so the query finds nothing at all.
    assert!(
        find(&service, "kv9q2@zx84w.example").is_empty(),
        "a masked value must not be searchable by its plaintext"
    );
    assert!(find(&service, "kv9q2").is_empty());
    // The projection itself carries the masked form, not the address.
    let stored = service
        .skill_body(&ctx, "escalate")
        .expect("canonical body");
    assert!(!stored.contains("kv9q2@zx84w.example"), "{stored}");
    assert!(stored.contains("{{ukma:privacy:email:"), "{stored}");
}

/// Failure: a query that matches nothing is an empty list with its mode
/// labelled — an unprojected skill never appears, and an empty answer is not
/// dressed up as a hit.
#[test]
fn a_skill_without_the_word_is_not_returned() {
    let service = MemoryService::new();
    service
        .skill_register(
            &context(ALL),
            &skill(
                "triage",
                "Handle an incoming bug report",
                "# Steps\nzip the logs\n",
            ),
        )
        .expect("registered");

    let result = service
        .skill_find(
            &context(ALL),
            &SkillFind {
                query: "quixotic".into(),
                max_results: 10,
            },
        )
        .expect("skill_find");
    assert!(result.hits.is_empty(), "{:?}", result.hits);
    assert_eq!(result.mode, "lexical", "the arm that answered is labelled");

    // A partial overlap still only returns the skill that carries the word.
    assert_eq!(find(&service, "quixotic logs").len(), 1);
    assert_eq!(find(&service, "quixotic logs"), vec!["triage".to_string()]);
}

//! S11-S01 fix: the gateway's `system.capabilities` llm block must be the
//! process-wide runtime's HONEST block, not the hardcoded `in_memory`
//! default. Unconfigured (no env vars, no config file) the block says
//! `unwired` and NAMES the missing variables — never their values
//! (log hygiene, INV-18).
//!
//! The pre-fix bug: `with_llm_from_env` was never called by any gateway
//! construction path, so the block stayed the hardcoded
//! `{"status":"unwired"}` (no note) no matter the configuration.

#[cfg(feature = "profiles")]
mod honest_unwired {
    use ukma_mcp::Services;

    /// The LLM env surface this test owns: saved, cleared (the config path
    /// pointed at a missing file), and restored on drop.
    const OWNED_VARS: &[&str] = &[
        "UKMA_LLM_BASE_URL",
        "UKMA_LLM_API_KEY",
        "UKMA_LLM_MODEL",
        "UKMA_LLM_TIMEOUT_SECS",
        "UKMA_LLM_CONFIG",
        "UKMA_LLM_VIA_GATEWAY",
        "UKMA_GATEWAY_KEY",
    ];

    struct UnconfiguredGuard {
        saved: Vec<(&'static str, Option<String>)>,
    }

    impl UnconfiguredGuard {
        fn new() -> Self {
            let saved = OWNED_VARS
                .iter()
                .map(|name| {
                    (
                        *name,
                        std::env::var(name)
                            .ok()
                            .filter(|value| !value.trim().is_empty()),
                    )
                })
                .collect();
            for name in OWNED_VARS {
                if *name == "UKMA_LLM_CONFIG" {
                    std::env::set_var(name, "C:\\does-not-exist-ukma-test.json");
                } else {
                    std::env::remove_var(name);
                }
            }
            Self { saved }
        }
    }

    impl Drop for UnconfiguredGuard {
        fn drop(&mut self) {
            for (name, value) in self.saved.iter() {
                match value {
                    Some(value) => std::env::set_var(name, value),
                    None => std::env::remove_var(name),
                }
            }
        }
    }

    #[test]
    fn the_source_bound_profile_llm_block_is_honest_unwired_with_missing_note() {
        // The pre-fix gap: `with_embedding_backend_and_parser` (the daemon's
        // warm-gateway constructor) never called `with_llm_from_env`, so its
        // block stayed the bare `in_memory` default while every other gateway
        // reported the honest one — a delegated and a local call diverged.
        let _guard = UnconfiguredGuard::new();
        let block = Services::with_embedding_backend_and_parser(
            std::sync::Arc::new(code_intelligence::service::InMemorySources::new()),
            code_intelligence::search::SearchPolicy::default(),
            None,
            ukma_mcp::BackendMode::GraphOnly,
            None,
        )
        .llm;
        assert_eq!(block.get("status"), Some(&serde_json::json!("unwired")));
        let note = block
            .get("note")
            .and_then(serde_json::Value::as_str)
            .expect("an unwired block names what is missing");
        for name in ["UKMA_LLM_BASE_URL", "UKMA_LLM_API_KEY", "UKMA_LLM_MODEL"] {
            assert!(note.contains(name), "the note must name `{name}`: `{note}`");
        }
        assert!(
            !note.contains('='),
            "the note must not carry values: `{note}`"
        );
    }

    #[test]
    fn the_gateway_llm_block_is_honest_unwired_with_missing_note() {
        let _guard = UnconfiguredGuard::new();
        let block = Services::in_memory().with_llm_from_env().llm;
        // The status is the honest runtime state.
        assert_eq!(block.get("status"), Some(&serde_json::json!("unwired")));
        // The note NAMES the missing variables (never their values).
        let note = block
            .get("note")
            .and_then(serde_json::Value::as_str)
            .expect("an unwired block names what is missing");
        for name in ["UKMA_LLM_BASE_URL", "UKMA_LLM_API_KEY", "UKMA_LLM_MODEL"] {
            assert!(note.contains(name), "the note must name `{name}`: `{note}`");
        }
        // INV-18: no value is ever rendered — the note contains only the
        // variable names (no `=`, no key material).
        assert!(
            !note.contains('='),
            "the note must not carry values: `{note}`"
        );
    }
}

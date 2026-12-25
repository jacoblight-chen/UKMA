//! S11-S01 fix (positive path): when the LLM is configured through the
//! environment (which wins per field over the config file), the gateway's
//! `system.capabilities` llm block reports `wired` with the provider id —
//! the honest state an operator needs to know the deployment can serve
//! model-backed operations.
//!
//! Gated on the `openai` feature: a build without the adapter cannot
//! serve a provider (the fail-closed paths stay intact, ADR-065), so the
//! positive path is a property of that build only.

#[cfg(all(feature = "profiles", feature = "openai"))]
mod wired {
    use ukma_mcp::Services;

    const OWNED_VARS: &[&str] = &[
        "UKMA_LLM_BASE_URL",
        "UKMA_LLM_API_KEY",
        "UKMA_LLM_MODEL",
        "UKMA_LLM_TIMEOUT_SECS",
        "UKMA_LLM_CONFIG",
        "UKMA_LLM_VIA_GATEWAY",
        "UKMA_GATEWAY_KEY",
    ];

    struct ConfiguredGuard {
        saved: Vec<(&'static str, Option<String>)>,
    }

    impl ConfiguredGuard {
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
            // A complete configuration from the environment alone (the
            // endpoint is never probed by `from_env`; a non-routable
            // address is fine and keeps the test hermetic).
            std::env::set_var("UKMA_LLM_BASE_URL", "http://127.0.0.1:1/v1");
            std::env::set_var("UKMA_LLM_API_KEY", "test-key-never-rendered");
            std::env::set_var("UKMA_LLM_MODEL", "test-model");
            std::env::remove_var("UKMA_LLM_TIMEOUT_SECS");
            // The result must depend on the environment, not on a
            // deployment config file that happens to exist.
            std::env::set_var("UKMA_LLM_CONFIG", "C:\\does-not-exist-ukma-test.json");
            std::env::remove_var("UKMA_LLM_VIA_GATEWAY");
            std::env::remove_var("UKMA_GATEWAY_KEY");
            Self { saved }
        }
    }

    impl Drop for ConfiguredGuard {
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
    fn the_gateway_llm_block_reports_wired_with_provider_when_configured() {
        let _guard = ConfiguredGuard::new();
        let block = Services::in_memory().with_llm_from_env().llm;
        assert_eq!(
            block.get("status"),
            Some(&serde_json::json!("wired")),
            "a configured openai build must report `wired`"
        );
        // The provider id is present and non-empty (the stable id of the
        // OpenAI-compatible adapter).
        let provider = block
            .get("provider")
            .and_then(serde_json::Value::as_str)
            .expect("a wired block carries the provider id");
        assert!(!provider.is_empty(), "the provider id must be non-empty");
        // The model the runtime was configured with is reported.
        assert_eq!(
            block.get("model"),
            Some(&serde_json::json!("test-model")),
            "the configured model must be reported"
        );
        // INV-18: the key is never rendered anywhere in the block.
        let rendered = block.to_string();
        assert!(
            !rendered.contains("test-key-never-rendered"),
            "the api key must not appear in the capabilities block"
        );
    }
}

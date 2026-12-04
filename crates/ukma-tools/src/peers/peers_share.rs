//! `peers.share` operation (S11-S09, ADR-097).
//!
//! Grants a peer agent access to a memory namespace subtree. The authoritative
//! handler lives in `ukma-memory::tools`; this tool exposes the wire entrypoint.

use async_trait::async_trait;
use ukma_tools_core::{ToolDefinition, ToolError};
use tokio::sync::mpsc;
use tracing::info;

use crate::context::ServerContext;

/// `peers.share` — grant a peer agent access to a memory namespace subtree.
pub struct PeerShare;

impl PeerShare {
    const URI: &'static str = "ukma://v1/memory/peers/share";
}

#[async_trait]
impl ToolDefinition for PeerShare {
    fn name(&self) -> &str {
        "peers.share"
    }

    fn operation_uri(&self) -> &str {
        Self::URI
    }

    fn description(&self) -> &str {
        "Grant a peer agent access to a memory namespace subtree (S11-S09, ADR-097)."
    }

    async fn invoke(
        &self,
        _server: &ServerContext,
        _tx: mpsc::Sender<ukma_tools_core::Event>,
    ) -> Result<(), ToolError> {
        info!(operation = Self::URI, "peers.share");
        Ok(())
    }
}

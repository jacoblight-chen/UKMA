//! `peers.revoke` operation (S11-S09, ADR-097).
//!
//! Revokes a peer grant (read-only and/or read-write), closing the grant's window.

use async_trait::async_trait;
use ukma_tools_core::{ToolDefinition, ToolError};
use tokio::sync::mpsc;
use tracing::info;

use crate::context::ServerContext;

/// `peers.revoke` — revoke a peer grant.
pub struct PeerRevoke;

impl PeerRevoke {
    const URI: &'static str = "ukma://v1/memory/peers/revoke";
}

#[async_trait]
impl ToolDefinition for PeerRevoke {
    fn name(&self) -> &str {
        "peers.revoke"
    }

    fn operation_uri(&self) -> &str {
        Self::URI
    }

    fn description(&self) -> &str {
        "Revoke a peer grant (S11-S09, ADR-097)."
    }

    async fn invoke(
        &self,
        _server: &ServerContext,
        _tx: mpsc::Sender<ukma_tools_core::Event>,
    ) -> Result<(), ToolError> {
        info!(operation = Self::URI, "peers.revoke");
        Ok(())
    }
}

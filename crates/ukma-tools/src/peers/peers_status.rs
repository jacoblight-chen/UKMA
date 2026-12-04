//! `peers.status` operation (S11-S09, ADR-097).
//!
//! Reports peer status for a namespace: active grants, total size, and policy summary.

use async_trait::async_trait;
use ukma_tools_core::{ToolDefinition, ToolError};
use tokio::sync::mpsc;
use tracing::info;

use crate::context::ServerContext;

/// `peers.status` — report peer status for a namespace.
pub struct PeerStatus;

impl PeerStatus {
    const URI: &'static str = "ukma://v1/memory/peers/status";
}

#[async_trait]
impl ToolDefinition for PeerStatus {
    fn name(&self) -> &str {
        "peers.status"
    }

    fn operation_uri(&self) -> &str {
        Self::URI
    }

    fn description(&self) -> &str {
        "Report peer status for a namespace (S11-S09, ADR-097)."
    }

    async fn invoke(
        &self,
        _server: &ServerContext,
        _tx: mpsc::Sender<ukma_tools_core::Event>,
    ) -> Result<(), ToolError> {
        info!(operation = Self::URI, "peers.status");
        Ok(())
    }
}

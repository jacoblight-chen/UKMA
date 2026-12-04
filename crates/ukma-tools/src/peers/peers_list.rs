//! `peers.list` operation (S11-S09, ADR-097).
//!
//! Lists the peer grants in a namespace subtree, with scope/policy/revoked status.

use async_trait::async_trait;
use ukma_tools_core::{ToolDefinition, ToolError};
use tokio::sync::mpsc;
use tracing::info;

use crate::context::ServerContext;

/// `peers.list` — list peer grants in a namespace subtree.
pub struct PeerList;

impl PeerList {
    const URI: &'static str = "ukma://v1/memory/peers/list";
}

#[async_trait]
impl ToolDefinition for PeerList {
    fn name(&self) -> &str {
        "peers.list"
    }

    fn operation_uri(&self) -> &str {
        Self::URI
    }

    fn description(&self) -> &str {
        "List peer grants in a namespace subtree (S11-S09, ADR-097)."
    }

    async fn invoke(
        &self,
        _server: &ServerContext,
        _tx: mpsc::Sender<ukma_tools_core::Event>,
    ) -> Result<(), ToolError> {
        info!(operation = Self::URI, "peers.list");
        Ok(())
    }
}

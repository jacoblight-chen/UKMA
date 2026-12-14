//! W-6.5 — bot channel adapters (feature-gated, non-default; INV-13 held).
//!
//! Honest boundary: the chat harness (`apps/ukma-bot`, the `Bot` in
//! `ukma-mcp`'s client surface) is confirmed present and already holds
//! INV-13 (one turn = one context assembly + one LLM call, nothing
//! else); it is a client of the published envelope and composes only
//! existing operations. What this slice adds is the **pure policy** the
//! plan row names: the 9 registered channel set, the feature-gated /
//! non-default gate (a channel is active only when it is explicitly
//! configured — an empty configuration enables nothing), and the INV-13
//! assertion (a channel adapter mounts onto the harness as a transport;
//! it never introduces a multi-step agent). Implemented as a pure,
//! deterministic policy module; nothing is copied from upstream.

/// The number of registered bot channels (arch: 9 kinds).
pub const REGISTERED_CHANNEL_COUNT: usize = 9;

/// The 9 registered bot channels (adapters that mount onto the harness).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    /// Feishu (Lark).
    Feishu,
    /// Slack.
    Slack,
    /// Telegram.
    Telegram,
    /// Discord.
    Discord,
    /// Matrix.
    Matrix,
    /// WhatsApp.
    WhatsApp,
    /// WeChat.
    WeChat,
    /// DingTalk.
    DingTalk,
    /// Signal.
    Signal,
}

impl Channel {
    /// The nine registered channels, in a stable order.
    pub const ALL: [Self; 9] = [
        Self::Feishu,
        Self::Slack,
        Self::Telegram,
        Self::Discord,
        Self::Matrix,
        Self::WhatsApp,
        Self::WeChat,
        Self::DingTalk,
        Self::Signal,
    ];

    /// Wire token.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Feishu => "feishu",
            Self::Slack => "slack",
            Self::Telegram => "telegram",
            Self::Discord => "discord",
            Self::Matrix => "matrix",
            Self::WhatsApp => "whatsapp",
            Self::WeChat => "wechat",
            Self::DingTalk => "dingtalk",
            Self::Signal => "signal",
        }
    }

    /// Parse a wire token.
    pub fn from_token(token: &str) -> Option<Self> {
        Self::ALL.iter().find(|c| c.as_str() == token).copied()
    }
}

/// The feature-gated / non-default gate: a channel is active **only**
/// when it is explicitly present in the configured channel set. An empty
/// configuration enables nothing (non-default).
pub fn channel_active(configured: &[&str], channel: Channel) -> bool {
    configured.iter().any(|c| *c == channel.as_str())
}

/// How many of the nine registered channels are active for a given
/// configuration (0 when the configuration is empty).
pub fn active_channel_count(configured: &[&str]) -> usize {
    Channel::ALL
        .iter()
        .copied()
        .filter(|c| channel_active(configured, *c))
        .count()
}

/// INV-13: one turn is exactly one context assembly plus one LLM call,
/// nothing else. A channel adapter is a transport onto the harness — it
/// never turns a turn into a multi-step agent.
pub fn inv13_holds(context_assemblies: u64, llm_calls: u64) -> bool {
    context_assemblies == 1 && llm_calls == 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_nine_registered_channels_round_trip() {
        assert_eq!(REGISTERED_CHANNEL_COUNT, 9);
        for channel in Channel::ALL {
            assert_eq!(Channel::from_token(channel.as_str()), Some(channel));
        }
        assert_eq!(Channel::from_token("bogus"), None);
        // A distinct wire token for each channel.
        let tokens: Vec<&str> = Channel::ALL.iter().map(|c| c.as_str()).collect();
        let unique: std::collections::HashSet<&str> = tokens.iter().copied().collect();
        assert_eq!(tokens.len(), unique.len());
    }

    #[test]
    fn channels_are_feature_gated_and_off_by_default() {
        // Non-default: an empty configuration enables nothing.
        assert_eq!(active_channel_count(&[] as &[&str]), 0);
        assert!(!channel_active(&[] as &[&str], Channel::Slack));
        // Feature-gated: only an explicitly configured channel is active.
        let configured = ["slack", "telegram"];
        assert!(channel_active(&configured, Channel::Slack));
        assert!(channel_active(&configured, Channel::Telegram));
        assert!(!channel_active(&configured, Channel::Discord));
        assert_eq!(active_channel_count(&configured), 2);
    }

    #[test]
    fn inv13_is_one_context_and_one_llm_call_per_turn() {
        assert!(inv13_holds(1, 1));
        // Two LLM calls in one turn breaks INV-13.
        assert!(!inv13_holds(1, 2));
        // Two context assemblies in one turn breaks INV-13.
        assert!(!inv13_holds(2, 1));
        // Neither (a no-op turn) is not a valid turn.
        assert!(!inv13_holds(0, 0));
    }
}

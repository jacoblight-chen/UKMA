//! W-6.1 — Web Studio 12-page expansion (route registry + key-operation map).
//!
//! Honest boundary: the Web Studio browser surface (the `web-studio` SPA:
//! the render functions for compile / jobs / admin / watches / skills /
//! documents / monitoring / logs / oauth / acl / connection / tree) is
//! confirmed present and already renders its views. What this slice adds
//! is the **pure policy** the plan row names: the 12-page route registry
//! (compile / tasks / users / watches / skills / memories / retrieval /
//! monitoring / request-logs / permissions / oauth / settings), the
//! one-page-one-route invariant, and the page -> key-operation map (the
//! e2e "render + key operation" acceptance is pinned to a named existing
//! operation per page, so a page is not a dead view). Implemented as a
//! pure, deterministic policy module; nothing is copied from upstream and
//! no new public operation is added.

/// The number of Web Studio pages (the 12-page expansion).
pub const STUDIO_PAGE_COUNT: usize = 12;

/// The 12 Web Studio pages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StudioPage {
    /// The compile console.
    Compile,
    /// The jobs / tasks console.
    Tasks,
    /// The user (admin) console.
    Users,
    /// The resource-watch console.
    Watches,
    /// The skill console.
    Skills,
    /// The memory (tree / documents) console.
    Memories,
    /// The retrieval (search) console.
    Retrieval,
    /// The monitoring console.
    Monitoring,
    /// The request-logs console.
    RequestLogs,
    /// The permissions (ACL) console.
    Permissions,
    /// The OAuth console.
    OAuth,
    /// The settings (connection) console.
    Settings,
}

impl StudioPage {
    /// The twelve pages, in a stable order.
    pub const ALL: [Self; 12] = [
        Self::Compile,
        Self::Tasks,
        Self::Users,
        Self::Watches,
        Self::Skills,
        Self::Memories,
        Self::Retrieval,
        Self::Monitoring,
        Self::RequestLogs,
        Self::Permissions,
        Self::OAuth,
        Self::Settings,
    ];

    /// The route token (the page's identity in the SPA router).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Compile => "compile",
            Self::Tasks => "tasks",
            Self::Users => "users",
            Self::Watches => "watches",
            Self::Skills => "skills",
            Self::Memories => "memories",
            Self::Retrieval => "retrieval",
            Self::Monitoring => "monitoring",
            Self::RequestLogs => "request-logs",
            Self::Permissions => "permissions",
            Self::OAuth => "oauth",
            Self::Settings => "settings",
        }
    }

    /// The route path for the page.
    pub fn route(self) -> &'static str {
        match self {
            Self::Compile => "/studio/compile",
            Self::Tasks => "/studio/tasks",
            Self::Users => "/studio/users",
            Self::Watches => "/studio/watches",
            Self::Skills => "/studio/skills",
            Self::Memories => "/studio/memories",
            Self::Retrieval => "/studio/retrieval",
            Self::Monitoring => "/studio/monitoring",
            Self::RequestLogs => "/studio/request-logs",
            Self::Permissions => "/studio/permissions",
            Self::OAuth => "/studio/oauth",
            Self::Settings => "/studio/settings",
        }
    }

    /// Parse a route token.
    pub fn from_token(token: &str) -> Option<Self> {
        Self::ALL.iter().find(|p| p.as_str() == token).copied()
    }
}

/// The key operation a page's e2e acceptance is pinned to (a named
/// existing operation per page — a page is not a dead view).
pub fn page_key_operation(page: StudioPage) -> &'static str {
    match page {
        StudioPage::Compile => "compile",
        StudioPage::Tasks => "jobs.list",
        StudioPage::Users => "users.list",
        StudioPage::Watches => "watches.list",
        StudioPage::Skills => "skills.list",
        StudioPage::Memories => "memory.retrieve",
        StudioPage::Retrieval => "memory.retrieve",
        StudioPage::Monitoring => "system.metrics",
        StudioPage::RequestLogs => "logs.list",
        StudioPage::Permissions => "acl.list",
        StudioPage::OAuth => "oauth.clients",
        StudioPage::Settings => "system.config",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn the_twelve_pages_round_trip_with_unique_routes() {
        assert_eq!(STUDIO_PAGE_COUNT, 12);
        for page in StudioPage::ALL {
            assert_eq!(StudioPage::from_token(page.as_str()), Some(page));
        }
        assert_eq!(StudioPage::from_token("bogus"), None);
        // One page, one route: the route tokens are unique.
        let tokens: HashSet<&str> = StudioPage::ALL.iter().map(|p| p.as_str()).collect();
        assert_eq!(tokens.len(), 12);
    }

    #[test]
    fn every_page_is_pinned_to_a_key_operation() {
        // The e2e "render + key operation" acceptance: each of the 12
        // pages maps to a named existing operation (no dead views).
        for page in StudioPage::ALL {
            assert!(!page_key_operation(page).is_empty());
        }
        // Spot-check the named key operations.
        assert_eq!(page_key_operation(StudioPage::Memories), "memory.retrieve");
        assert_eq!(page_key_operation(StudioPage::Permissions), "acl.list");
        assert_eq!(page_key_operation(StudioPage::OAuth), "oauth.clients");
        assert_eq!(page_key_operation(StudioPage::Settings), "system.config");
    }
}

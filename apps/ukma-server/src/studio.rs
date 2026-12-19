//! The studio's static assets, compiled in (ADR-025, M9-S12).
//!
//! Serving the studio from the same process as the API means there is no second
//! deployment, no second origin and therefore no CORS policy to get wrong. The
//! files are embedded with `include_str!`, so a release binary cannot ship a page
//! whose modules are missing.
//!
//! The asset list is a closed allow-list: an unknown path is a 404, never a file
//! read. That is what keeps `/studio/` from becoming a directory traversal.

/// One served asset.
pub struct Asset {
    /// Response content type.
    pub content_type: &'static str,
    /// Body.
    pub body: &'static str,
}

const INDEX: &str = include_str!("../../../web-studio/public/index.html");
const STYLES: &str = include_str!("../../../web-studio/public/styles.css");
const MAIN: &str = include_str!("../../../web-studio/src/main.js");
const APP: &str = include_str!("../../../web-studio/src/app.js");
const API: &str = include_str!("../../../web-studio/src/api.js");
const DIFF: &str = include_str!("../../../web-studio/src/diff.js");
const ESCAPE: &str = include_str!("../../../web-studio/src/escape.js");
const PERMISSIONS: &str = include_str!("../../../web-studio/src/permissions.js");
const RENDER: &str = include_str!("../../../web-studio/src/render.js");
const REVIEW: &str = include_str!("../../../web-studio/src/review.js");
const STATE: &str = include_str!("../../../web-studio/src/state.js");
const DOMAINS: &str = include_str!("../../../web-studio/src/domains.js");
const ADMIN: &str = include_str!("../../../web-studio/src/admin.js");
const WORKBENCH: &str = include_str!("../../../web-studio/src/workbench.js");
const CONSENT: &str = include_str!("../../../web-studio/src/consent.js");
const ASSETS: &str = include_str!("../../../web-studio/src/assets.js");
const NAV: &str = include_str!("../../../web-studio/src/nav.js");

/// Path prefix the studio is served under.
pub const STUDIO_PREFIX: &str = "/studio";

/// Resolve a path to an asset, or `None` when it is not part of the studio.
///
/// `path` is the request path without a query string.
pub fn asset(path: &str) -> Option<Asset> {
    let relative = path
        .strip_prefix(STUDIO_PREFIX)
        .unwrap_or(path)
        .trim_start_matches('/');
    let (content_type, body) = match relative {
        "" | "index.html" => ("text/html; charset=utf-8", INDEX),
        "styles.css" => ("text/css; charset=utf-8", STYLES),
        "src/main.js" => ("text/javascript; charset=utf-8", MAIN),
        "src/app.js" => ("text/javascript; charset=utf-8", APP),
        "src/api.js" => ("text/javascript; charset=utf-8", API),
        "src/diff.js" => ("text/javascript; charset=utf-8", DIFF),
        "src/escape.js" => ("text/javascript; charset=utf-8", ESCAPE),
        "src/permissions.js" => ("text/javascript; charset=utf-8", PERMISSIONS),
        "src/render.js" => ("text/javascript; charset=utf-8", RENDER),
        "src/review.js" => ("text/javascript; charset=utf-8", REVIEW),
        "src/state.js" => ("text/javascript; charset=utf-8", STATE),
        "src/domains.js" => ("text/javascript; charset=utf-8", DOMAINS),
        "src/admin.js" => ("text/javascript; charset=utf-8", ADMIN),
        "src/workbench.js" => ("text/javascript; charset=utf-8", WORKBENCH),
        "src/consent.js" => ("text/javascript; charset=utf-8", CONSENT),
        "src/assets.js" => ("text/javascript; charset=utf-8", ASSETS),
        "src/nav.js" => ("text/javascript; charset=utf-8", NAV),
        _ => return None,
    };
    Some(Asset { content_type, body })
}

/// Every asset path the studio serves, for the route table and for tests.
///
/// The bare prefix `/studio` is not listed: it redirects to `/studio/` (so the
/// page's relative asset URLs resolve), and is covered by `the_studio_is_served_as_html_over_get`.
pub const ASSET_PATHS: [&str; 16] = [
    "/studio/index.html",
    "/studio/styles.css",
    "/studio/src/main.js",
    "/studio/src/app.js",
    "/studio/src/api.js",
    "/studio/src/diff.js",
    "/studio/src/escape.js",
    "/studio/src/permissions.js",
    "/studio/src/render.js",
    "/studio/src/state.js",
    "/studio/src/domains.js",
    "/studio/src/admin.js",
    "/studio/src/workbench.js",
    "/studio/src/consent.js",
    "/studio/src/assets.js",
    "/studio/src/nav.js",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_advertised_path_resolves() {
        for path in ASSET_PATHS {
            assert!(asset(path).is_some(), "{path} is advertised but missing");
        }
    }

    #[test]
    fn the_index_is_served_at_the_bare_prefix() {
        let bare = asset("/studio").expect("bare prefix");
        let index = asset("/studio/").expect("trailing slash");
        assert_eq!(bare.body, index.body);
        assert!(bare.content_type.starts_with("text/html"));
    }

    #[test]
    fn an_unknown_path_is_not_a_file_read() {
        assert!(asset("/studio/../../Cargo.toml").is_none());
        assert!(asset("/studio/etc/passwd").is_none());
        assert!(asset("/studio/package.json").is_none());
    }

    #[test]
    fn the_page_carries_a_content_security_policy() {
        let index = asset("/studio/index.html").expect("index");
        assert!(index.body.contains("Content-Security-Policy"));
        assert!(index.body.contains("script-src 'self'"));
        // Both a bare and a module inline script are blocked by `script-src
        // 'self'` (an inline block needs 'unsafe-inline'). The entry must be
        // an external module so the page carries no inline script at all.
        assert!(
            !index.body.contains("<script>"),
            "no inline script: an inline block would need 'unsafe-inline'"
        );
        assert!(
            !index.body.contains("<script type=\"module\">"),
            "no inline module script: an inline block would need 'unsafe-inline'"
        );
        assert!(
            index.body.contains("<script type=\"module\" src="),
            "the studio entry is an external module script"
        );
    }
}

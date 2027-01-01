//! B3 (P3, W-3.1) ??framework navigation / link synthesizers (clean-room design
//! port of upstream Track B's router link passes: `nextLinkEdges`,
//! `reactRouterLinkEdges`, `tanstackLinkEdges`, `vueRouterLinkEdges`,
//! `svelteKitLinkEdges`).
//!
//! These synthesizers are strictly additive and level-labeled (INV-11): they
//! emit `SynthesizedEdge`s that are never `static_exact`. A navigation /
//! markup link (`<Link>`, `<a>`, `<router-link>`) lowers to a `References`
//! edge (a `navigates` hop ??the graph edge-kind set has no dedicated
//! `navigates`), carrying the `BridgeStatic` level label.
//!
//! Design invariants preserved (verbatim behaviour from the existing Track B
//! bridge passes):
//! 1. **A tie links nothing** ??a route path that resolves to more than one
//!    candidate symbol yields no edge (an edge onto the wrong page is worse
//!    than none); a single candidate resolves; no candidate leaves the edge
//!    `unresolved` (never guessed).
//! 2. **Only literal destinations** ??a computed `href`/`to` (identifier,
//!    template hole, `?` query) is never read; only a quoted literal path is
//!    bridged.
//! 3. **Internal only** ??an external link (`http://`, `https://`, `//`,
//!    `mailto:`) is not a navigation into the app graph; it is skipped.
//! 4. **Framework disambiguation by import** ??`<Link to>` is shared by React
//!    Router and TanStack Router; the file's import names which one, and a
//!    file that imports neither leaves the link ambiguous (no edge).
//!
//! Gate: each synthesizer runs only on files whose language + framework import
//! (or SFC extension) indicates the framework, mirroring the upstream per-pass
//! `gate` (a pass whose input is provably empty is skipped).

use super::{LanguageSynthesizer, SynthesisContext, SynthesisLevel, SynthesizedEdge};
use crate::{CodeEdgeKind, Symbol, SymbolKind};

// OP-D4: the file that held all of this (12,944 lines) is split into the
// modules below; every public synthesizer is re-exported so `tb3::X` still
// resolves.
mod common;
mod part1;
mod part2;
mod part3;
mod part4;
mod part5;
mod part6;

pub use part1::*;
pub use part2::*;
pub use part3::*;
pub use part4::*;
pub use part5::*;
pub use part6::*;

#[cfg(test)]
mod tests;

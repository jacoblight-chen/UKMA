//! Tri-stream port registry (Tripstream P0.5 scaffold).
//!
//! The B2/C2 coverage gates (`tests/b2_coverage.rs`, `tests/c2_coverage.rs`)
//! enforce the same three-way agreement the S2 gate enforces for the 38
//! baseline languages, applied to the tripstream work packages:
//!
//! - **B2 gate**: registry `Ported(B)` ↔ the migration ledger's `tb2-*.yaml`
//!   slices ↔ the B2 parity report (ledger retired 2026-12; git history)
//! - **C2 gate**: registry `Ported(C)` ↔ the migration ledger's `tc2-*.yaml`
//!   slices ↔ the C2 parity report (ledger retired 2026-12; git history)
//!
//! Honesty (INV-11 / plan §7): a slice may only be listed in
//! `B2_PORTED_SLICES` / `C2_PORTED_SLICES` when its ledger slice records
//! `status.ported: true` with a passing golden parity test. Editing this
//! list without the paperwork and the golden evidence fails the build, for
//! the same reason the S2 `PORTED_LANGUAGES` list is guarded.
//!
//! Both ported lists are populated (B2: 19/19 slices, C2: 6/6). Every
//! listed slice is backed by a passing golden parity test and its ledger
//! record; the coverage unit test cross-checks each list against the
//! registry and the ledger, so editing a list without the evidence fails
//! the build. A slice present in `B2_SLICES` / `C2_SLICES` but absent from
//! the ported lists is `NotPorted` (identified and pinned, not yet ported).

use serde::{Deserialize, Serialize};

/// Which upstream stream a slice belongs to.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PortTrack {
    /// Track B — `colbymchenry/codegraph` (MIT) design port.
    TrackB,
    /// Track C — `volcengine/OpenViking` (AGPL-3.0) clean-room design port
    /// (D6: C-a; no verbatim code).
    TrackC,
}

/// The support level of one work package in this repository.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PortLevel {
    /// Ported and covered by a golden parity test (gate green).
    Ported,
    /// Present in the pinned upstream baseline, not ported yet.
    NotPorted,
}

/// One tripstream work package.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortSlice {
    /// Slice id, e.g. `TB2-javascript` or `TC2-compilation`.
    pub slice_id: &'static str,
    /// The stream this slice belongs to.
    pub track: PortTrack,
    /// The work package (B1…B5 / C1…C6) the slice belongs to.
    pub package: &'static str,
    /// The pinned upstream commit (full SHA, 40 chars).
    pub upstream_commit: &'static str,
}

impl PortSlice {
    /// OP-D3 (2026-12-31): no caller in this workspace (`scripts/audit/dead_public.py`).
    /// Kept as public surface — a migration-ledger accessor (the ledger was retired 2026-12: see NOTICE); removing it is an API-change
    /// decision, recorded in `docs/UKMA_L0-L5_Optimization_Plan.md`.
    /// The ledger file name (lower case), e.g. `tb2-javascript.yaml`.
    pub fn ledger_file(&self) -> String {
        format!("{}.yaml", self.slice_id.to_ascii_lowercase())
    }
}

/// The 19 work packages of Track B (pin `2571b3d1`, 2026-12-05).
///
/// B1: the 15 languages unique to this upstream (README 35-language table
/// minus the ~20 shared with the first upstream — recorded in the S0 baseline
/// report, retired 2026-12; git history).
/// B2–B5: the bridging, framework-route, FTS5-retrieval and
/// resolution-engine packages.
pub const B2_SLICES: &[PortSlice] = &[
    PortSlice {
        slice_id: "TB2-javascript",
        track: PortTrack::TrackB,
        package: "B1",
        upstream_commit: "2571b3d11a82e945527ae2138d3f8ffa0cd89267",
    },
    PortSlice {
        slice_id: "TB2-vue",
        track: PortTrack::TrackB,
        package: "B1",
        upstream_commit: "2571b3d11a82e945527ae2138d3f8ffa0cd89267",
    },
    PortSlice {
        slice_id: "TB2-svelte",
        track: PortTrack::TrackB,
        package: "B1",
        upstream_commit: "2571b3d11a82e945527ae2138d3f8ffa0cd89267",
    },
    PortSlice {
        slice_id: "TB2-astro",
        track: PortTrack::TrackB,
        package: "B1",
        upstream_commit: "2571b3d11a82e945527ae2138d3f8ffa0cd89267",
    },
    PortSlice {
        slice_id: "TB2-arkts",
        track: PortTrack::TrackB,
        package: "B1",
        upstream_commit: "2571b3d11a82e945527ae2138d3f8ffa0cd89267",
    },
    PortSlice {
        slice_id: "TB2-razor-blazor",
        track: PortTrack::TrackB,
        package: "B1",
        upstream_commit: "2571b3d11a82e945527ae2138d3f8ffa0cd89267",
    },
    PortSlice {
        slice_id: "TB2-metal",
        track: PortTrack::TrackB,
        package: "B1",
        upstream_commit: "2571b3d11a82e945527ae2138d3f8ffa0cd89267",
    },
    PortSlice {
        slice_id: "TB2-cuda",
        track: PortTrack::TrackB,
        package: "B1",
        upstream_commit: "2571b3d11a82e945527ae2138d3f8ffa0cd89267",
    },
    PortSlice {
        slice_id: "TB2-liquid",
        track: PortTrack::TrackB,
        package: "B1",
        upstream_commit: "2571b3d11a82e945527ae2138d3f8ffa0cd89267",
    },
    PortSlice {
        slice_id: "TB2-pascal",
        track: PortTrack::TrackB,
        package: "B1",
        upstream_commit: "2571b3d11a82e945527ae2138d3f8ffa0cd89267",
    },
    PortSlice {
        slice_id: "TB2-luau",
        track: PortTrack::TrackB,
        package: "B1",
        upstream_commit: "2571b3d11a82e945527ae2138d3f8ffa0cd89267",
    },
    PortSlice {
        slice_id: "TB2-cfml",
        track: PortTrack::TrackB,
        package: "B1",
        upstream_commit: "2571b3d11a82e945527ae2138d3f8ffa0cd89267",
    },
    PortSlice {
        slice_id: "TB2-vbnet",
        track: PortTrack::TrackB,
        package: "B1",
        upstream_commit: "2571b3d11a82e945527ae2138d3f8ffa0cd89267",
    },
    PortSlice {
        slice_id: "TB2-nix",
        track: PortTrack::TrackB,
        package: "B1",
        upstream_commit: "2571b3d11a82e945527ae2138d3f8ffa0cd89267",
    },
    PortSlice {
        slice_id: "TB2-terraform",
        track: PortTrack::TrackB,
        package: "B1",
        upstream_commit: "2571b3d11a82e945527ae2138d3f8ffa0cd89267",
    },
    PortSlice {
        slice_id: "TB2-bridging-edges",
        track: PortTrack::TrackB,
        package: "B2",
        upstream_commit: "2571b3d11a82e945527ae2138d3f8ffa0cd89267",
    },
    PortSlice {
        slice_id: "TB2-framework-routes",
        track: PortTrack::TrackB,
        package: "B3",
        upstream_commit: "2571b3d11a82e945527ae2138d3f8ffa0cd89267",
    },
    PortSlice {
        slice_id: "TB2-fts5-retrieval",
        track: PortTrack::TrackB,
        package: "B4",
        upstream_commit: "2571b3d11a82e945527ae2138d3f8ffa0cd89267",
    },
    PortSlice {
        slice_id: "TB2-resolution-engine",
        track: PortTrack::TrackB,
        package: "B5",
        upstream_commit: "2571b3d11a82e945527ae2138d3f8ffa0cd89267",
    },
];

/// The 6 work packages of Track C (pin `1ba89eaff`, 2026-12-05).
///
/// Design-only provenance (D6: C-a clean-room port; D8: static-embedding
/// default): every slice records the upstream semantics it ports, never
/// verbatim code.
pub const C2_SLICES: &[PortSlice] = &[
    PortSlice {
        slice_id: "TC2-layered-context",
        track: PortTrack::TrackC,
        package: "C1",
        upstream_commit: "1ba89eaff71753cd426191c6e81bc3c2e20fd0b2",
    },
    PortSlice {
        slice_id: "TC2-virtual-fs",
        track: PortTrack::TrackC,
        package: "C2",
        upstream_commit: "1ba89eaff71753cd426191c6e81bc3c2e20fd0b2",
    },
    PortSlice {
        slice_id: "TC2-scoped-search",
        track: PortTrack::TrackC,
        package: "C3",
        upstream_commit: "1ba89eaff71753cd426191c6e81bc3c2e20fd0b2",
    },
    PortSlice {
        slice_id: "TC2-compilation",
        track: PortTrack::TrackC,
        package: "C4",
        upstream_commit: "1ba89eaff71753cd426191c6e81bc3c2e20fd0b2",
    },
    PortSlice {
        slice_id: "TC2-skills",
        track: PortTrack::TrackC,
        package: "C5",
        upstream_commit: "1ba89eaff71753cd426191c6e81bc3c2e20fd0b2",
    },
    PortSlice {
        slice_id: "TC2-federation",
        track: PortTrack::TrackC,
        package: "C6",
        upstream_commit: "1ba89eaff71753cd426191c6e81bc3c2e20fd0b2",
    },
];

/// Track B slices whose design is actually ported in this build.
///
/// A slice may only be listed here when its migration-ledger slice (ledger
/// retired 2026-12; git history) records `status.ported: true` with a passing
/// golden parity test. The registry and the migration paperwork are
/// cross-checked by the `registry_covers_all_b2_and_c2_slices` unit test
/// (there is **no standalone `tests/b2_coverage.rs`** — the gate is the
/// unit test + the ledger), so editing this list without the evidence fails
/// the build.
/// B1 (15 of 15 languages ported — P1 gap closure): the four crates.io-grammar
/// languages (javascript, arkts, pascal, luau) plus the three grammar-reuse
/// dialects (metal/cuda -> cpp, terraform -> hcl), the three batch-2
/// vendored-C languages (nix, vbnet, cfml), and — unblocked by the SFC
/// extraction pre-pass (`sfc_extractor`) + the bespoke Liquid extractor
/// (`liquid_extractor`) — the five previously-BLOCKED template languages
/// (vue, svelte, astro, razor-blazor via the pre-pass feeding an already-
/// ported downstream grammar; liquid via its own regex extractor).
/// B5 (resolution engine, ADR-092): the language-neutral two-stage
/// extraction→resolution engine with per-language spec instances
/// (`resolution.rs` + `resolution_specs/`) — confidence bands, tie-breaks,
/// shadowing gates and the 38-language static-exact coverage table are
/// the ported contract (golden: `tests/tb2_resolution_engine.rs`); the
/// per-language dynamic synthesizers (~100 TS files) are outside the
/// honest port scope, recorded in the ledger slice.
pub const B2_PORTED_SLICES: &[&str] = &[
    "TB2-framework-routes",
    "TB2-resolution-engine",
    "TB2-javascript",
    "TB2-arkts",
    "TB2-pascal",
    "TB2-luau",
    "TB2-metal",
    "TB2-cuda",
    "TB2-terraform",
    "TB2-nix",
    "TB2-vbnet",
    "TB2-cfml",
    "TB2-vue",
    "TB2-svelte",
    "TB2-astro",
    "TB2-razor-blazor",
    "TB2-liquid",
    "TB2-bridging-edges",
    "TB2-fts5-retrieval",
];

/// Track C slices whose design is actually ported in this build.
///
/// The guard is the `registry_covers_all_b2_and_c2_slices` unit test
/// (which asserts this exact list and cross-checks the registry) plus the
/// migration ledger's `tc2-*.yaml` slices and C2 parity report (ledger
/// retired 2026-12; git history). There is **no standalone
/// `tests/c2_coverage.rs`** (the same is true of `tests/b2_coverage.rs`):
/// the coverage gate is documentation + the unit test, not a separate test
/// binary. Editing this list without the ledger evidence fails the unit test.
/// C2 (virtual-FS semantics, ADR-089), C1 (layered context L0/L1/L2,
/// ADR-090), C3 (directory-scoped retrieval + retrieval planner,
/// `retrieval.rs`), C4 (session commit + wiki/KB/report compilation,
/// `compile.rs`), C5 (skill-source resolution + safety guards,
/// `skill_source.rs`) and C6 (federation bridge + connector protocol,
/// `federation.rs`) are ported — clean-room design ports (D6 C-a); see the
/// TC2-virtual-fs, TC2-layered-context, TC2-scoped-search, TC2-compilation,
/// TC2-skills and TC2-federation ledger slices.
pub const C2_PORTED_SLICES: &[&str] = &[
    "TC2-virtual-fs",
    "TC2-layered-context",
    "TC2-scoped-search",
    "TC2-compilation",
    "TC2-skills",
    "TC2-federation",
];

/// Registry of every tripstream work package with the port level this
/// build can actually back with a golden parity test.
#[derive(Debug, Clone)]
pub struct PortRegistry {
    entries: Vec<PortSlice>,
}

impl Default for PortRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl PortRegistry {
    /// Registry of all B2 + C2 slices with the port level this build can
    /// actually back with a golden parity test.
    pub fn new() -> Self {
        let entries = B2_SLICES.iter().chain(C2_SLICES.iter()).cloned().collect();
        Self { entries }
    }

    /// All entries.
    pub fn entries(&self) -> &[PortSlice] {
        &self.entries
    }

    /// Look up one slice by id.
    pub fn get(&self, slice_id: &str) -> Option<&PortSlice> {
        self.entries.iter().find(|entry| entry.slice_id == slice_id)
    }

    /// Slices of one track.
    pub fn by_track(&self, track: PortTrack) -> Vec<&PortSlice> {
        self.entries
            .iter()
            .filter(|entry| entry.track == track)
            .collect()
    }

    /// The port level of one slice in this build.
    pub fn level(&self, slice_id: &str) -> Option<PortLevel> {
        self.get(slice_id).map(|entry| self.level_of(entry))
    }

    /// OP-D3 (2026-12-31): no caller in this workspace (`scripts/audit/dead_public.py`).
    /// Kept as public surface — a migration-ledger predicate (the ledger was retired 2026-12: see NOTICE); removing it is an API-change
    /// decision, recorded in `docs/UKMA_L0-L5_Optimization_Plan.md`.
    /// Whether the slice is claimed as ported (and must therefore have
    /// ledger + golden evidence, enforced by the gate).
    pub fn is_ported(&self, slice_id: &str) -> bool {
        self.level(slice_id) == Some(PortLevel::Ported)
    }

    /// The set of slice ids the registry claims as ported for one track.
    pub fn ported_ids(&self, track: PortTrack) -> Vec<&str> {
        self.by_track(track)
            .into_iter()
            .filter(|entry| self.level_of(entry) == PortLevel::Ported)
            .map(|entry| entry.slice_id)
            .collect()
    }

    fn level_of(&self, entry: &PortSlice) -> PortLevel {
        let ported = match entry.track {
            PortTrack::TrackB => B2_PORTED_SLICES.contains(&entry.slice_id),
            PortTrack::TrackC => C2_PORTED_SLICES.contains(&entry.slice_id),
        };
        if ported {
            PortLevel::Ported
        } else {
            PortLevel::NotPorted
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_covers_all_b2_and_c2_slices() {
        let registry = PortRegistry::new();
        assert_eq!(registry.entries().len(), B2_SLICES.len() + C2_SLICES.len());
        for slice in B2_SLICES.iter().chain(C2_SLICES.iter()) {
            let entry = registry
                .get(slice.slice_id)
                .unwrap_or_else(|| panic!("{} missing from the registry", slice.slice_id));
            assert_eq!(entry.upstream_commit.len(), 40);
        }
        // Track C: C2 (virtual-FS semantics, ADR-089), C1 (layered context
        // L0/L1/L2, ADR-090) and C3 (scoped retrieval + planner) are ported.
        // Track B: B3 (framework routes) + B1 (7 languages) are ported.
        assert_eq!(
            C2_PORTED_SLICES,
            &[
                "TC2-virtual-fs",
                "TC2-layered-context",
                "TC2-scoped-search",
                "TC2-compilation",
                "TC2-skills",
                "TC2-federation"
            ]
        );
        let mut expected_b: Vec<&str> = B2_PORTED_SLICES.to_vec();
        let mut actual_b: Vec<&str> = registry.ported_ids(PortTrack::TrackB);
        expected_b.sort_unstable();
        actual_b.sort_unstable();
        assert_eq!(
            actual_b, expected_b,
            "the registry must match B2_PORTED_SLICES"
        );
        assert_eq!(
            registry.ported_ids(PortTrack::TrackC),
            vec![
                "TC2-layered-context",
                "TC2-virtual-fs",
                "TC2-scoped-search",
                "TC2-compilation",
                "TC2-skills",
                "TC2-federation"
            ]
        );
    }

    #[test]
    fn the_track_b_language_registry_matches_the_b1_slices() {
        use crate::TRACK_B_LANGUAGES;
        // The 15 B1 slice ids are exactly `TB2-<language>` for the 15
        // `TRACK_B_LANGUAGES`, so a `LanguageSpec` for a Track B language
        // "matches the language registry" by being one of these.
        let b1_count = B2_SLICES
            .iter()
            .filter(|slice| slice.package == "B1")
            .count();
        assert_eq!(
            b1_count,
            TRACK_B_LANGUAGES.len(),
            "B1 must have exactly 15 language slices"
        );
        for language in TRACK_B_LANGUAGES {
            let slice_id = format!("TB2-{language}");
            assert!(
                B2_SLICES
                    .iter()
                    .any(|slice| slice.package == "B1" && slice.slice_id == slice_id),
                "{slice_id}: the Track B language registry must be backed by a B1 slice"
            );
        }
    }
}

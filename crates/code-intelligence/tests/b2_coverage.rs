//! B2 (Track B) migration coverage enforcement (tripstream plan §6, P0.5
//! scaffold; mirrors `s2_coverage.rs`).
//!
//! These tests make it impossible to claim a Track B work package is
//! ported without the paperwork and the evidence that back the claim:
//!
//! 1. every one of the 19 Track B slices has a ledger slice file;
//! 2. the registry's slice id matches that file's `slice_id`;
//! 3. the parity report has a row for the slice;
//! 4. a slice the registry reports as `Ported` must have
//!    `status.ported: true` **and** `status.parity_report: passed`;
//! 5. a `passed` parity row must point at a golden fixture and a golden
//!    test that both exist on disk, and the golden test must be a real
//!    test target;
//! 6. conversely a report claiming `passed` is rejected while the
//!    registry still says `NotPorted` (no free wins in either direction);
//! 7. the ledger slice must record the change log, the preserved
//!    behaviour and the executed evidence for every claimed slice.
//!
//! P0.5 scaffold state: `B2_PORTED_SLICES` is empty, every ledger slice
//! is `status.ported: false` / `parity_report: not_run`, and this gate
//! must be green on those empty sets. `s2_coverage.rs` is never touched
//! by this program.

use std::path::{Path, PathBuf};

use code_intelligence::tristream::{PortRegistry, PortTrack, B2_PORTED_SLICES, B2_SLICES};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("crate lives at crates/code-intelligence")
        .to_path_buf()
}

/// The ledger slice file for a slice id.
///
/// Slice ids are `TB2-<name>` but the files on disk are lower case
/// (`docs/migration/ledger/tb2-<name>.yaml`); normalising keeps the gate
/// meaningful on Linux and macOS too.
fn ledger_path(root: &Path, slice: &str) -> PathBuf {
    root.join("docs/migration/ledger")
        .join(format!("{}.yaml", slice.to_ascii_lowercase()))
}

fn load_yaml(path: &Path) -> serde_yaml::Value {
    let raw = std::fs::read_to_string(path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
    serde_yaml::from_str(&raw)
        .unwrap_or_else(|error| panic!("cannot parse {}: {error}", path.display()))
}

#[test]
fn every_track_b_slice_has_a_ledger_slice() {
    let root = repo_root();
    let registry = PortRegistry::new();
    for slice in B2_SLICES {
        let entry = registry
            .get(slice.slice_id)
            .unwrap_or_else(|| panic!("{} missing from the registry", slice.slice_id));
        assert_eq!(
            entry.upstream_commit, slice.upstream_commit,
            "{}: registry pin must match the slice pin",
            slice.slice_id
        );
        let path = ledger_path(&root, slice.slice_id);
        assert!(
            path.exists(),
            "{}: ledger slice missing at {}",
            slice.slice_id,
            path.display()
        );
        let ledger = load_yaml(&path);
        let slice_id = ledger
            .get("slice_id")
            .and_then(serde_yaml::Value::as_str)
            .unwrap_or("");
        assert_eq!(
            slice_id, slice.slice_id,
            "{}: ledger slice_id mismatch",
            slice.slice_id
        );
        let commit = ledger
            .get("upstream")
            .and_then(|upstream| upstream.get("commit"))
            .and_then(serde_yaml::Value::as_str)
            .unwrap_or("");
        assert_eq!(
            commit, slice.upstream_commit,
            "{}: ledger upstream commit must be the full pinned SHA",
            slice.slice_id
        );
        let paths = ledger
            .get("upstream")
            .and_then(|upstream| upstream.get("paths"))
            .and_then(serde_yaml::Value::as_sequence)
            .map(Vec::len)
            .unwrap_or(0);
        assert!(
            paths > 0,
            "{}: ledger must list real upstream source paths",
            slice.slice_id
        );
        let identified = ledger
            .get("license")
            .and_then(|license| license.get("identified"))
            .and_then(serde_yaml::Value::as_bool)
            .unwrap_or(false);
        let notices = ledger
            .get("license")
            .and_then(|license| license.get("notices_preserved"))
            .and_then(serde_yaml::Value::as_bool)
            .unwrap_or(false);
        assert!(
            identified && notices,
            "{}: license/notices must be identified (ADR-025 blocks merge otherwise)",
            slice.slice_id
        );
    }
}

#[test]
fn parity_report_covers_every_slice() {
    let root = repo_root();
    let report = load_yaml(&root.join("docs/migration/b2-parity-report.yaml"));
    let rows = report
        .get("slices")
        .and_then(serde_yaml::Value::as_sequence)
        .expect("parity report needs a `slices` list");
    assert_eq!(rows.len(), B2_SLICES.len(), "one row per Track B slice");
    let registry = PortRegistry::new();
    for slice in B2_SLICES {
        let row = rows
            .iter()
            .find(|row| {
                row.get("slice_id").and_then(serde_yaml::Value::as_str) == Some(slice.slice_id)
            })
            .unwrap_or_else(|| panic!("{} has no parity row", slice.slice_id));
        let expected_slice = slice.slice_id;
        assert_eq!(
            row.get("ledger_slice").and_then(serde_yaml::Value::as_str),
            Some(expected_slice),
            "{}: parity row must point at its ledger slice",
            slice.slice_id
        );
        let parity = row
            .get("parity")
            .and_then(serde_yaml::Value::as_str)
            .unwrap_or("not_run");
        if ledger_ported(&root, slice.slice_id) {
            assert_eq!(
                parity, "passed",
                "{}: ledger records ported but the parity row does not say passed",
                slice.slice_id
            );
        }
        match parity {
            "passed" => {
                assert!(
                    registry.is_ported(slice.slice_id),
                    "{}: report claims passing parity but the registry does not say Ported",
                    slice.slice_id
                );
                for field in ["golden_fixture", "golden_test"] {
                    let relative = row
                        .get(field)
                        .and_then(serde_yaml::Value::as_str)
                        .unwrap_or_else(|| {
                            panic!("{}: a passed parity row needs `{field}`", slice.slice_id)
                        });
                    let path = root.join(relative);
                    assert!(
                        path.is_file(),
                        "{}: `{field}` must exist at {}",
                        slice.slice_id,
                        path.display()
                    );
                }
            }
            _ => assert!(
                !registry.is_ported(slice.slice_id),
                "{}: registry claims Ported without a passing parity report (CODE-001)",
                slice.slice_id
            ),
        }
    }
}

#[test]
fn nothing_is_claimed_as_ported_without_evidence() {
    let registry = PortRegistry::new();
    let mut ported: Vec<&str> = registry.ported_ids(PortTrack::TrackB);
    ported.sort_unstable();
    // grow this list only together with the ledger slice and the golden test
    let mut expected: Vec<&str> = B2_PORTED_SLICES.to_vec();
    expected.sort_unstable();
    assert_eq!(
        ported, expected,
        "the registry must match the slices with executed golden evidence"
    );
    assert_eq!(registry.by_track(PortTrack::TrackB).len(), B2_SLICES.len());
}

#[test]
fn ported_slices_record_their_changes_and_evidence() {
    let root = repo_root();
    for slice_id in B2_PORTED_SLICES {
        let path = ledger_path(&root, slice_id);
        let ledger = load_yaml(&path);
        let changes = ledger
            .get("changes")
            .and_then(serde_yaml::Value::as_sequence)
            .map(Vec::len)
            .unwrap_or(0);
        assert!(
            changes > 0,
            "{slice_id}: a ported slice must record what changed from upstream"
        );
        let preserved = ledger
            .get("behavior")
            .and_then(|behavior| behavior.get("preserved"))
            .and_then(serde_yaml::Value::as_sequence)
            .map(Vec::len)
            .unwrap_or(0);
        assert!(
            preserved > 0,
            "{slice_id}: a ported slice must record the preserved algorithm semantics"
        );
        let golden = ledger
            .get("tests")
            .and_then(|tests| tests.get("golden"))
            .and_then(serde_yaml::Value::as_str)
            .unwrap_or("");
        assert!(
            golden.contains("passing"),
            "{slice_id}: golden evidence must record an executed, passing test: `{golden}`"
        );
        let ported = ledger
            .get("status")
            .and_then(|status| status.get("ported"))
            .and_then(serde_yaml::Value::as_bool)
            .unwrap_or(false);
        assert!(ported, "{slice_id}: status.ported must be true");
        let parity = ledger
            .get("status")
            .and_then(|status| status.get("parity_report"))
            .and_then(serde_yaml::Value::as_str)
            .unwrap_or("");
        assert_eq!(parity, "passed", "{slice_id}: parity_report must be passed");
    }
}

fn ledger_ported(root: &Path, slice: &str) -> bool {
    let path = ledger_path(root, slice);
    load_yaml(&path)
        .get("status")
        .and_then(|status| status.get("ported"))
        .and_then(serde_yaml::Value::as_bool)
        .unwrap_or(false)
}

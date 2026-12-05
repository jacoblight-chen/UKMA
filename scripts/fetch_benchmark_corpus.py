#!/usr/bin/env python3
"""License-gated, SHA-256-pinned fetch of the public benchmark corpora (ADR-087).

This is the *post-license* mechanism for LoCoMo / LongMemEval. Before the
licensing decision (M9-S16-T8) is granted, it **refuses** to fetch and points
at the committed sample fixture, which is the pre-license state (labelled
``corpus: sample`` by the eval harness).

Guarantees (INV-14, no vendoring):

- **License-gated.** Without a non-empty ``--license-file`` the script refuses.
  The license evidence file is the operator's record that the corpus terms
  were granted; the script never fetches on an unlicensed run.
- **SHA-256-pinned.** The corpus is pinned by a SHA-256 in the manifest below
  (overridable with ``--expected-sha256``). A digest mismatch aborts *before*
  anything is moved into the cache, so an accidental (or malicious) change is
  visible immediately instead of silently starting something unknown.
- **Local cache only, never vendored.** Output goes to ``--cache-dir``
  (default ``target/benchmark-cache``), which is git-ignored. This script never
  writes into ``benchmark/`` (the repo). The public corpus bytes are therefore
  never committed.

The two offline-verifiable paths are exercised without a network or a license:
``--verify <file>`` checks a local file's digest against a pin (a mismatch is a
named refusal), and ``--dry-run`` prints exactly what a fetch would do.
"""

import argparse
import hashlib
import sys
import tempfile
from pathlib import Path
from urllib.request import urlopen

# The pinned corpus manifest. The full-corpus URL and SHA-256 are filled in
# when the license is granted (M9-S16-T8); until then the pre-license state is
# the committed sample fixture (benchmark/<corpus>/sample.json).
#
# Post-grant (2026-12-05): the LongMemEval grant (MIT) is recorded, so its
# URL + SHA-256 are pinned here. LoCoMo remains deferred (CC BY-NC 4.0, no
# grant for commercial use), so its entry stays None and the fetch is a named
# refusal that the CI driver degrades to `corpus: sample`. See
# docs/benchmarks/corpus-licensing.md.
CORPUS_MANIFEST = {
    "locomo": {
        "sample": "benchmark/locomo/sample.json",
        "url": None,  # deferred: CC BY-NC 4.0, no commercial grant
        "sha256": None,  # deferred: CC BY-NC 4.0, no commercial grant
    },
    "longmemeval": {
        "sample": "benchmark/longmemeval/sample.json",
        "url": (
            "https://huggingface.co/datasets/xiaowu0162/longmemeval-cleaned/"
            "resolve/main/longmemeval_oracle.json"
        ),
        "sha256": "821a2034d219ab45846873dd14c14f12cfe7776e73527a483f9dac095d38620c",
    },
}


def sha256_of(path: Path) -> str:
    """The lowercase hex SHA-256 of a file (streamed, so large corpora fit)."""
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def refuse(message: str) -> None:
    """A named refusal: the operator can see exactly why the run did not fetch."""
    print(f"REFUSED: {message}", file=sys.stderr)
    raise SystemExit(2)


def verify_file(file_path: Path, expected: str, label: str) -> None:
    """Verify a local file's digest against a pin; a mismatch is a named refusal."""
    if not file_path.is_file():
        refuse(f"{label}: the file {file_path} does not exist")
    actual = sha256_of(file_path)
    if actual.lower() != expected.lower():
        refuse(
            f"{label}: SHA-256 mismatch (expected {expected}, got {actual}); "
            "the corpus was not moved into the cache"
        )
    print(f"VERIFIED {label}: {actual}")


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--corpus", choices=sorted(CORPUS_MANIFEST), default="locomo")
    parser.add_argument("--license-file", type=Path, default=None,
                       help="a non-empty license-grant evidence file; required to fetch")
    parser.add_argument("--expected-sha256", default=None,
                       help="override the manifest pin for the corpus")
    parser.add_argument("--cache-dir", type=Path, default=Path("target/benchmark-cache"),
                       help="the git-ignored local cache (default target/benchmark-cache)")
    parser.add_argument("--dry-run", action="store_true",
                       help="print what a fetch would do, without fetching")
    parser.add_argument("--verify", type=Path, default=None,
                       help="verify a local file's digest against a pin, then stop")
    args = parser.parse_args(argv)

    corpus = CORPUS_MANIFEST[args.corpus]
    pin = (args.expected_sha256 or corpus["sha256"]).lower() if (args.expected_sha256 or corpus["sha256"]) else None

    # The offline-verifiable path: check a local file against a pin.
    if args.verify is not None:
        if pin is None:
            refuse("verify: a pin is required (--expected-sha256 or a manifest sha256)")
        verify_file(args.verify, pin, args.corpus)
        return 0

    # The license gate: a non-empty license evidence file is required to fetch.
    if args.license_file is None:
        refuse(
            f"{args.corpus}: no --license-file given; the pre-license state is the "
            f"committed sample fixture ({corpus['sample']}, labelled 'corpus: sample') "
            "until M9-S16-T8 is granted"
        )
    if not args.license_file.is_file() or args.license_file.stat().st_size == 0:
        refuse(f"{args.corpus}: the license evidence file {args.license_file} is missing or empty")
    if not corpus["url"] or pin is None:
        refuse(
            f"{args.corpus}: the license is recorded but the manifest has no URL/pin yet "
            "(fill CORPUS_MANIFEST when M9-S16-T8 grants it)"
        )

    dest = args.cache_dir / f"{args.corpus}.json"
    if args.dry_run:
        print(f"WOULD fetch {corpus['url']} into {dest} (pin {pin}) — not fetching")
        return 0

    args.cache_dir.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(dir=args.cache_dir, suffix=".part", delete=False) as tmp:
        tmp_path = Path(tmp.name)
        with urlopen(corpus["url"], timeout=60) as response, tmp_path.open("wb") as out:
            for chunk in iter(lambda: response.read(1 << 20), b""):
                out.write(chunk)
    # Verify the digest BEFORE moving into the cache (a mismatch aborts here).
    verify_file(tmp_path, pin, args.corpus)
    tmp_path.replace(dest)
    print(f"Fetched {args.corpus} into {dest} (pin {pin})")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))

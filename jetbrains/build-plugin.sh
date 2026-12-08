#!/usr/bin/env bash
# UKMA JetBrains plugin — build script (ADR-099, S11-S11 T3).
#
# Produces the distributable `.zip` on a machine with the IntelliJ Platform
# SDK, then runs the smoke check. Mirrors the `jetbrains-ci.yml` gate G-111:
#
#   * The target IntelliJ Platform version is pinned in `build.gradle.kts`
#     (`intellij { version.set("2024.1"); type.set("IC") }`). This script
#     reports that pin and honours an `UKMA_JETBRAINS_PLATFORM` override.
#   * The build is gated by `UKMA_JETBRAINS_SDK`. Without the SDK the script
#     reports `sdk: skipped` and makes NO parity claim (it does not fail).
#
# Usage:
#   export UKMA_JETBRAINS_SDK=1        # mark a machine that has the SDK
#   bash build-plugin.sh
#
# The IntelliJ Platform Gradle Plugin (`org.jetbrains.intellij`) downloads the
# platform SDK on first build (multi-GB). Set `UKMA_SERVER_URL` to also run
# the REST-client loopback check in `smoke.sh`.

set -euo pipefail
cd "$(dirname "$0")"

# ---- 1. report the pinned IntelliJ Platform version ------------------------
platform="$(grep -oE 'version\.set\("[^"]+"\)' build.gradle.kts | head -n1 | sed -E 's/version\.set\("([^"]+)"\)/\1/' || true)"
if [ -n "${UKMA_JETBRAINS_PLATFORM:-}" ]; then
    platform="$UKMA_JETBRAINS_PLATFORM"
elif [ -z "$platform" ]; then
    platform="2024.1 IC (default)"
else
    platform="$platform IC"
fi
echo "build: target IntelliJ Platform: $platform (pinned in build.gradle.kts)"

# ---- 2. SDK gate (parity with G-111) --------------------------------------
if [ -z "${UKMA_JETBRAINS_SDK:-}" ]; then
    echo "build: sdk: skipped — UKMA_JETBRAINS_SDK is not set (no IntelliJ Platform SDK)"
    echo "build: NO parity claim. Set UKMA_JETBRAINS_SDK on a machine with the SDK, then re-run."
    exit 0
fi
echo "build: sdk present — building + smok"

# ---- 3. gradle buildPlugin -> build/distributions/ukma-jetbrains-*.zip ----
gradle buildPlugin --no-daemon

zip="$(ls build/distributions/ukma-jetbrains-*.zip 2>/dev/null | head -n1 || true)"
if [ -z "$zip" ]; then
    echo "build: FAIL — no ukma-jetbrains-*.zip in build/distributions"
    exit 1
fi
echo "build: plugin archive: $zip"

# ---- 4. smoke: plugin load / REST client loopback / tool window -----------
bash smoke.sh

echo "build: OK — distributable .zip produced at $zip"
echo "build: next: install into an IDE (Settings -> Plugins -> Install from disk -> $(basename "$zip")), or run `gradle runPlugin` for a sandbox IDE"

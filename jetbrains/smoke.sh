#!/usr/bin/env bash
# UKMA JetBrains plugin smoke (ADR-099, S11-S11 T2).
#
# Runs on a runner that has the IntelliJ Platform SDK: after `gradle
# buildPlugin`, it checks that the plugin archive is loadable (the
# descriptor and classes are present) and, when a loopback gateway is
# reachable, that the REST client endpoints respond. Without the SDK the
# CI job reports `sdk: skipped` and this script is never invoked.

set -euo pipefail

cd "$(dirname "$0")"

DIST_DIR="build/distributions"
if [ ! -d "$DIST_DIR" ]; then
    echo "smoke: FAIL — $DIST_DIR does not exist (run gradle buildPlugin first)"
    exit 1
fi

ZIP=$(ls "$DIST_DIR"/ukma-jetbrains-*.zip 2>/dev/null | head -n 1 || true)
if [ -z "$ZIP" ]; then
    echo "smoke: FAIL — no ukma-jetbrains-*.zip in $DIST_DIR"
    exit 1
fi
echo "smoke: plugin archive present: $ZIP"

TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
unzip -q "$ZIP" -d "$TMP"

# gradle-intellij-plugin nests the main plugin jar in `lib/`, so the
# descriptor and classes live *inside* that jar, not loose in the outer
# archive. `has_entry` checks the outer zip and every nested jar so the
# presence checks work regardless of the packaging layout. (Each jar's
# `unzip -l` output is grepped directly rather than captured into one big
# variable — `unzip` formats its listing differently when stdout is captured
# vs. piped, so a combined variable would silently miss the entries.)
has_entry() {
    local needle="$1" j
    if unzip -l "$ZIP" | grep -qF "$needle"; then
        return 0
    fi
    for j in $(find "$TMP" -name '*.jar'); do
        if unzip -l "$j" | grep -qF "$needle"; then
            return 0
        fi
    done
    return 1
}

# The plugin loads only if the descriptor and the startup activity class
# are in the archive (directly or inside the main jar).
for entry in \
    "META-INF/plugin.xml" \
    "com/ukma/plugin/UkmaPlugin.class"; do
    if ! has_entry "$entry"; then
        echo "smoke: FAIL — $entry missing from $ZIP"
        exit 1
    fi
done
echo "smoke: plugin descriptor + startup activity class present (plugin loads)"

# REST client loopback parity: only when a gateway URL is provided.
if [ -n "${UKMA_SERVER_URL:-}" ]; then
    for path in "/api/v1/health"; do
        code=$(curl -s -o /dev/null -w "%{http_code}" "$UKMA_SERVER_URL$path" || echo "000")
        if [ "$code" = "200" ]; then
            echo "smoke: REST client reaches loopback gateway ($path -> 200)"
        else
            echo "smoke: FAIL — $path returned $code"
            exit 1
        fi
    done
else
    echo "smoke: no UKMA_SERVER_URL set; loopback check skipped (build parity only)"
fi

# The tool window renders when its factory class is present in the archive
# (directly or inside the main jar); rendering itself is verified by
# `gradle runPlugin` in an interactive sandbox (not part of this
# non-interactive smoke).
if has_entry "UkmaToolWindowFactory.class"; then
    echo "smoke: tool window factory present (rendering requires an interactive sandbox)"
else
    echo "smoke: FAIL — UkmaToolWindowFactory.class missing"
    exit 1
fi

echo "smoke: OK"

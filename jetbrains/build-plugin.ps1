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
#   $env:UKMA_JETBRAINS_SDK = "1"   # mark a machine that has the SDK
#   .\build-plugin.ps1
#
# The IntelliJ Platform Gradle Plugin (`org.jetbrains.intellij`) downloads the
# platform SDK on first build (multi-GB). Set `UKMA_SERVER_URL` to also run
# the REST-client loopback check in `smoke.sh`.

$ErrorActionPreference = "Stop"
Set-Location $PSScriptRoot

# ---- 1. report the pinned IntelliJ Platform version -------------------------
# The source of truth is `build.gradle.kts`; this is a convenience echo.
$Platform = if ($env:UKMA_JETBRAINS_PLATFORM) {
    $env:UKMA_JETBRAINS_PLATFORM
} else {
    $line = (Get-Content "build.gradle.kts" |
        Select-String -Pattern 'version\.set\("([^"]+)"\)' |
        Select-Object -First 1)
    if ($line) {
        "$($line.Matches[0].Groups[1].Value) IC"
    } else {
        "2024.1 IC (default)"
    }
}
Write-Host "build: target IntelliJ Platform: $Platform (pinned in build.gradle.kts)"

# ---- 2. SDK gate (parity with G-111) ---------------------------------------
if (-not $env:UKMA_JETBRAINS_SDK) {
    Write-Host "build: sdk: skipped — UKMA_JETBRAINS_SDK is not set (no IntelliJ Platform SDK)"
    Write-Host "build: NO parity claim. Set UKMA_JETBRAINS_SDK on a machine with the SDK, then re-run."
    exit 0
}
Write-Host "build: sdk present — building + smok"

# ---- 3. gradle buildPlugin -> build/distributions/ukma-jetbrains-*.zip -----
& gradle buildPlugin --no-daemon
if ($LASTEXITCODE -ne 0) {
    Write-Host "build: FAIL — `gradle buildPlugin` exited $LASTEXITCODE"
    exit 1
}

$dist = Join-Path $PSScriptRoot "build/distributions"
$zip = Get-ChildItem $dist -Filter "ukma-jetbrains-*.zip" -ErrorAction SilentlyContinue |
    Select-Object -First 1
if (-not $zip) {
    Write-Host "build: FAIL — no ukma-jetbrains-*.zip in $dist"
    exit 1
}
Write-Host "build: plugin archive: $($zip.FullName)"

# ---- 4. smoke: plugin load / REST client loopback / tool window -----------
$bash = Get-Command bash -ErrorAction SilentlyContinue
if ($bash) {
    & bash "smoke.sh"
    if ($LASTEXITCODE -ne 0) {
        Write-Host "build: FAIL — smoke.sh exited $LASTEXITCODE"
        exit 1
    }
} else {
    Write-Host "build: smoke: skipped — no `bash` on PATH; run `bash smoke.sh` to check plugin load / REST loopback / tool window"
}

Write-Host "build: OK — distributable .zip produced at $($zip.FullName)"
Write-Host "build: next: install into an IDE (Settings -> Plugins -> Install from disk -> $($zip.Name)), or run `gradle runPlugin` for a sandbox IDE"

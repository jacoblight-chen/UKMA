# Distributing the UKMA JetBrains plugin

Two channels, with different owners:

| Channel                                 | What it is                                                        | Who decides                                                                        | Status                                   |
| --------------------------------------- | ----------------------------------------------------------------- | ---------------------------------------------------------------------------------- | ---------------------------------------- |
| **Self-distribution** (GitHub Releases) | Publish the `.zip` here; users install it via _Install from disk_ | This repo (the code)                                                               | Doable in-repo (below)                   |
| **JetBrains Marketplace**               | A listed, auto-updating plugin                                    | A business / brand decision (JetBrains account, review, naming, versioning policy) | **Operations decision — not a code gap** |

> **Honest boundary (ADR-099).** The `.zip` is produced by `gradle buildPlugin`
> (IntelliJ Platform SDK required). In CI the build is gated by
> `UKMA_JETBRAINS_SDK`; without the SDK the job reports `sdk: skipped` and makes
> **no parity claim**. The distributable `.zip` claim holds **only while a green
> runner exists**. A Marketplace _listing_ is an operations/brand decision and is
> **not** part of the parity denominator.

---

## 1. Self-distribution (GitHub Releases)

Mirrors `release.yml` (the `ukma-<target-triple>.zip` + `.sha256` + `latest.json`
pattern). The plugin archive is a single, platform-independent artifact (the
IntelliJ Platform Gradle Plugin bakes the target into the zip).

### Produce the artifact

On a machine with the IntelliJ Platform SDK (see `build-plugin.ps1` /
`build-plugin.sh`):

```
export UKMA_JETBRAINS_SDK=1          # PowerShell: $env:UKMA_JETBRAINS_SDK=1
bash jetbrains/build-plugin.sh       # -> jetbrains/build/distributions/ukma-jetbrains-<ver>.zip
```

The script reports the pinned IntelliJ Platform version (`build.gradle.kts`:
`version.set("2024.1")`, `type.set("IC")`), builds the zip, and runs `smoke.sh`
(plugin load / REST-client loopback / tool-window check).

**Build record (local, 2026-12-11).** The build was executed on this machine
with the provisioned toolchain (JDK 17.0.21.1, Gradle 8.10.2, `ideaIC-2024.1`)
and succeeded: `gradle buildPlugin` produced
`build/distributions/ukma-jetbrains-0.2.0.zip` (1.64 MB) and `smoke.sh` reported
**OK** (descriptor + all plugin classes present in the packaged jar). The
`smoke.sh` REST-client loopback is optional (skipped when `UKMA_SERVER_URL` is
unset — this run was _build parity only_), and tool-window **rendering** is
verified by `gradle runPlugin` in an interactive sandbox (outside the
non-interactive smoke). This is a green _local_ run; the ADR-099 CI boundary
(the `.zip` claim holds only while a green _CI_ runner exists) is unchanged.

### Publish to a GitHub Release

```
cd jetbrains/build/distributions
zip=ukma-jetbrains-0.2.0.zip        # the produced archive (version from gradle.properties)
sha256sum "$zip" > "$zip.sha256"    # `sha256  <file>`

# Attach both files to the release (the `gh` CLI, or the GitHub web UI):
gh release create v0.2.0-jetbrains \
    "$zip" "$zip.sha256" \
    --title "UKMA JetBrains plugin v0.2.0" \
    --notes "Install via Settings -> Plugins -> Install from disk."
```

The release carries the `.zip` and its `.sha256` (the same trust model as the
binary release: download, verify the digest, then install).

### End-user install (self-distributed)

1. Download `ukma-jetbrains-<ver>.zip` (and `.sha256`) from the release.
2. Verify: `sha256sum -c ukma-jetbrains-<ver>.zip.sha256`.
3. In the IDE: **Settings → Plugins → ⚙ → Install plugin from disk… →** pick the zip.
4. Restart the IDE. The **UKMA** tool window appears (reachability, the `ukma_*`
   tool list grouped by domain, and per-tool result rendering).
5. Put the `ukma` binary on PATH — the plugin spawns its own `ukma --mcp`
   gateway per project (no separately-running server needed; `UKMA_BASE_URL`
   targets an existing gateway instead); the window shows _reachable_ once
   the gateway binds its port.

---

## 2. JetBrains Marketplace (operations decision)

Listing on the Marketplace is a **business/brand decision**, not a code task:
it requires a JetBrains Marketplace account, an application through the
[Marketplace submission](https://plugins.jetbrains.com/docs/marketplace/marketplace_submission.html)
process, plugin naming/ID, and a versioning policy. The code-side _materials_ are
staged here so the listing is a pure operations step:

| Material                     | Location                                 | Purpose                                                 |
| ---------------------------- | ---------------------------------------- | ------------------------------------------------------- |
| Marketplace description page | `marketplace/README.md`                  | The plugin page copy                                    |
| Changelog                    | `marketplace/CHANGELOG.md`               | Per-release notes (the upload UI requires one)          |
| Screenshots                  | `marketplace/screenshots/`               | Required for the listing (placeholders + capture guide) |
| Descriptor metadata          | `src/main/resources/META-INF/plugin.xml` | id, name, version, `sinceBuild`/`untilBuild`            |

### Marketplace build note

The Marketplace upload expects the same `ukma-jetbrains-<ver>.zip`. The
`plugin.xml` already carries the stable `id` (`com.ukma.plugin`), display
`name` (`UKMA Code Intelligence`), `version`, and the required
`<idea-version since-build="241"/>` bound (2024.1 target). Review the
`since-build` bound before the first upload if the target platform changes.
Then upload the zip through the
[Marketplace plugin manager](https://plugins.jetbrains.com/docs/marketplace/managing_your_plugins.html)
with the `CHANGELOG.md` entry attached.

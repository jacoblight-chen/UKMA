<#
.SYNOPSIS
    Rerun the memory evaluation over the selected corpus, prove the
    retrieval-only reports are reproducible, and (when the LLM runtime is
    configured) run the judge arm.

.DESCRIPTION
    Three properties, all cheap and all easy to lose:

    - the harness runs at all (a compile break in `tools/memory-eval` is
      otherwise only noticed when someone tries to quote a number);
    - the same dataset produces the same retrieval-only report twice (the
      report carries no timestamp or wall-clock value, so a diff must be
      empty);
    - when the judge arm is enabled, the disclosure names the judge model
      + version (S11-S07 / ADR-087), so a quoted judge number travels with
      the statement of which model produced it.

    Corpus selection (ADR-087 / INV-14):
    By default the committed sample fixtures are run and labelled
    `corpus: sample`. With -LicenseFile (or the UKMA_CORPUS_LICENSE_FILE
    environment variable), the license-gated, SHA-256-pinned
    `scripts/fetch_benchmark_corpus.py` fetches the full corpus into the
    git-ignored local cache and the run uses it, labelled `corpus: full`.
    A refusal (no grant recorded, or the manifest pin not filled yet)
    degrades to the committed sample fixture — the state is recorded, never
    silently. The published corpus is never vendored.

    Judge arm (S11-S07 / S11-S01 wiring): enabled iff `UKMA_LLM_BASE_URL`
    is set (the S11-S01 process-wide LLM runtime). An unconfigured runtime
    never substitutes a fallback model: the run stays retrieval-only and
    the state line says so. -NoJudge forces the retrieval-only caliber.

.EXAMPLE
    pwsh scripts/run_memory_eval.ps1

.EXAMPLE
    pwsh scripts/run_memory_eval.ps1 -LicenseFile ./license-grant.txt
#>
[CmdletBinding()]
param(
    [string]$OutputDirectory = "target/memory-eval",
    [string]$LicenseFile = "",
    [switch]$NoJudge
)

$ErrorActionPreference = "Stop"
if ([string]::IsNullOrWhiteSpace($LicenseFile)) {
    $LicenseFile = $env:UKMA_CORPUS_LICENSE_FILE
}
$repoRoot = Split-Path -Parent $PSScriptRoot
Push-Location $repoRoot
try {
    New-Item -ItemType Directory -Force -Path $OutputDirectory | Out-Null

    # The judge arm (S11-S07 / S11-S01 wiring): enabled iff the process-wide
    # LLM runtime is configured via the environment. Never a fallback model:
    # when unset, the run stays retrieval-only and the state line says so.
    $judgeEnabled =
        (-not $NoJudge) -and
        (-not [string]::IsNullOrWhiteSpace($env:UKMA_LLM_BASE_URL))

    $pythonCommand = Get-Command python -ErrorAction SilentlyContinue
    if (-not $pythonCommand) {
        $pythonCommand = Get-Command python3 -ErrorAction SilentlyContinue
    }

    $cases = @(
        @{ Format = "locomo"; Input = "benchmark/locomo/sample.json" },
        @{ Format = "longmemeval"; Input = "benchmark/longmemeval/sample.json" },
        @{ Format = "tau2"; Input = "benchmark/tau2/sample.json" }
    )
    foreach ($case in $cases) {
        # Corpus selection (T2 / ADR-087): a license-gated, SHA-256-pinned
        # fetch into the git-ignored local cache; a refusal degrades to the
        # committed sample fixture and the state is recorded, never silent.
        $corpusLabel = "sample"
        $input = $case.Input
        if (-not [string]::IsNullOrWhiteSpace($LicenseFile)) {
            if (-not $pythonCommand) {
                throw "the license-gated corpus fetch needs python (or python3) on PATH"
            }
            # A fetch refusal is a normal control flow (degrade to sample), so
            # keep the native stderr from becoming a terminating error under
            # $ErrorActionPreference = "Stop".
            $prevEap = $ErrorActionPreference
            try {
                $ErrorActionPreference = "Continue"
                $fetchOutput =
                    & $pythonCommand.Source `
                        "scripts/fetch_benchmark_corpus.py" `
                        --corpus $case.Format `
                        --license-file $LicenseFile 2>&1 | Out-String
            } finally {
                $ErrorActionPreference = $prevEap
            }
            if ($LASTEXITCODE -eq 0) {
                $input = "target/benchmark-cache/$($case.Format).json"
                $corpusLabel = "full"
            } else {
                Write-Host ("corpus {0}: fetch refused, degrading to the committed sample fixture: {1}" -f $case.Format, ($fetchOutput.Trim()))
            }
        }

        $firstName = "$($case.Format)-run-a.json"
        $secondName = "$($case.Format)-run-b.json"
        $first = Join-Path $OutputDirectory $firstName
        $second = Join-Path $OutputDirectory $secondName

        cargo run -q -p ukma-memory-eval -- --format $case.Format --input $input --output $first
        if (-not (Test-Path $first)) { throw "$($case.Format): the harness wrote no report" }

        cargo run -q -p ukma-memory-eval -- --format $case.Format --input $input --output $second
        $firstBytes = Get-Content -Raw -Path $first
        $secondBytes = Get-Content -Raw -Path $second
        if ($firstBytes -ne $secondBytes) {
            throw "$($case.Format): the report is not reproducible ($firstName vs $secondName)"
        }

        $report = $firstBytes | ConvertFrom-Json
        if ($report.disclosure.reader -ne "none (retrieval-only)") {
            throw "$($case.Format): the report does not disclose that it is retrieval-only"
        }
        Write-Host ("{0}: {1} samples, hit_rate {2}, mrr {3}, reproducible (corpus: {4})" -f `
            $case.Format, $report.aggregate.samples, $report.aggregate.hit_rate, $report.aggregate.mrr, $corpusLabel)

        # The judge arm (if enabled): one run, the disclosure must name the
        # judge model + version. A non-deterministic judge makes the full
        # report non-reproducible, so this arm is not byte-diffed; with a
        # deterministic judge the unit tests prove byte-stability.
        if ($judgeEnabled) {
            $judgeReport = Join-Path $OutputDirectory "$($case.Format)-judge.json"
            $prevEap = $ErrorActionPreference
            try {
                $ErrorActionPreference = "Continue"
                cargo run -q -p ukma-memory-eval -- --format $case.Format --input $input --output $judgeReport --judge 2>&1 | Out-Null
            } finally {
                $ErrorActionPreference = $prevEap
            }
            if (-not (Test-Path $judgeReport)) {
                throw "$($case.Format): the judge arm wrote no report (the runtime refused the run; it never substitutes a fallback model)"
            }
            $judge = Get-Content -Raw -Path $judgeReport | ConvertFrom-Json
            if ($judge.disclosure.judge.enabled -ne $true) {
                throw "$($case.Format): the judge disclosure does not say the judge was enabled"
            }
            if ([string]::IsNullOrWhiteSpace($judge.disclosure.judge.model)) {
                throw "$($case.Format): the judge disclosure does not name the judge model"
            }
            if ([string]::IsNullOrWhiteSpace($judge.disclosure.judge.version)) {
                throw "$($case.Format): the judge disclosure does not name the judge model version"
            }
            Write-Host ("{0}: judge arm enabled (model {1}, version {2}, scored {3}, errors {4})" -f `
                $case.Format, $judge.disclosure.judge.model, $judge.disclosure.judge.version, `
                $judge.disclosure.judge.scored, $judge.disclosure.judge.errors)
        }

        $judgeState = "not-enabled (the LLM runtime is unwired; no fallback model is substituted)"
        if ($judgeEnabled) { $judgeState = "enabled (S11-S01 wiring)" }
        Write-Host ("corpus-state {0} corpus={1} judge={2}" -f $case.Format, $corpusLabel, $judgeState)
    }

    # The corpus state for CI to record (no timestamp: the state is a property
    # of this commit + configuration, not of wall-clock time).
    $stateFile = Join-Path $OutputDirectory "corpus-state.txt"
    if ([string]::IsNullOrWhiteSpace($LicenseFile)) {
        $licenseState =
            "license=none (published corpora not vendored; INV-14; pre-license state: corpus: sample)"
    } else {
        $licenseState =
            "license=evidence file provided (license-gated, SHA-256-pinned fetch; INV-14)"
    }
    if ($judgeEnabled) {
        $judgeStateLine = "judge=enabled (S11-S01 wiring)"
    } else {
        $judgeStateLine =
            "judge=not-enabled (UKMA_LLM_BASE_URL unset; no fallback model is substituted)"
    }
    $stateLines = @(
        "harness=ukma-memory-eval (tools/memory-eval)",
        $licenseState,
        $judgeStateLine
    )
    Set-Content -Path $stateFile -Value $stateLines -Encoding utf8
    Write-Host "memory evaluation: OK"
}
finally {
    Pop-Location
}

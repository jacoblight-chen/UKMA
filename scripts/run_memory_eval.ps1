<#
.SYNOPSIS
    Rerun the memory evaluation over both committed benchmark fixtures and prove
    the reports are reproducible.

.DESCRIPTION
    Two properties, both cheap and both easy to lose:

    - the harness runs at all (a compile break in `tools/memory-eval` is otherwise
      only noticed when someone tries to quote a number);
    - the same dataset produces the same report twice (the report carries no
      timestamp or wall-clock value, so a diff must be empty).

.EXAMPLE
    pwsh scripts/run_memory_eval.ps1
#>
[CmdletBinding()]
param(
    [string]$OutputDirectory = "target/memory-eval"
)

$ErrorActionPreference = "Stop"
$repoRoot = Split-Path -Parent $PSScriptRoot
Push-Location $repoRoot
try {
    New-Item -ItemType Directory -Force -Path $OutputDirectory | Out-Null
    $cases = @(
        @{ Format = "locomo"; Input = "benchmark/locomo/sample.json" },
        @{ Format = "longmemeval"; Input = "benchmark/longmemeval/sample.json" }
    )
    foreach ($case in $cases) {
        $firstName = "$($case.Format)-run-a.json"
        $secondName = "$($case.Format)-run-b.json"
        $first = Join-Path $OutputDirectory $firstName
        $second = Join-Path $OutputDirectory $secondName

        cargo run -q -p ukma-memory-eval -- --format $case.Format --input $case.Input --output $first
        if (-not (Test-Path $first)) { throw "$($case.Format): the harness wrote no report" }

        cargo run -q -p ukma-memory-eval -- --format $case.Format --input $case.Input --output $second
        $firstBytes = Get-Content -Raw -Path $first
        $secondBytes = Get-Content -Raw -Path $second
        if ($firstBytes -ne $secondBytes) {
            throw "$($case.Format): the report is not reproducible ($firstName vs $secondName)"
        }

        $report = $firstBytes | ConvertFrom-Json
        if ($report.disclosure.reader -ne "none (retrieval-only)") {
            throw "$($case.Format): the report does not disclose that it is retrieval-only"
        }
        Write-Host ("{0}: {1} samples, hit_rate {2}, mrr {3}, reproducible" -f `
            $case.Format, $report.aggregate.samples, $report.aggregate.hit_rate, $report.aggregate.mrr)
    }
    Write-Host "memory evaluation: OK"
}
finally {
    Pop-Location
}

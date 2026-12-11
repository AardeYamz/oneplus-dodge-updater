<#
.SYNOPSIS
    Files one GitHub issue per open finding in docs/review-2026-12-01-perf-quality.md.

.DESCRIPTION
    Reads the review document and takes every '### <id>. <title>' section whose checkbox is still
    open as one issue body; the heading becomes the issue title. Sections marked '- [x]' were
    fixed in the review PR and are skipped, so this can be re-run as more items are ticked.

    Dry run by default: it lists what it would file. Pass -Apply to create the issues.
    Needs the GitHub CLI, authenticated: gh auth login.

.EXAMPLE
    pwsh scripts\file-review-issues.ps1

.EXAMPLE
    pwsh scripts\file-review-issues.ps1 -Apply -Label audit
#>
[CmdletBinding()]
param(
    [string]$Doc = (Join-Path $PSScriptRoot '..\docs\review-2026-12-01-perf-quality.md'),
    [string]$Label = 'audit',
    [switch]$Apply
)

$ErrorActionPreference = 'Stop'

if ($Apply -and -not (Get-Command gh -ErrorAction SilentlyContinue)) {
    throw 'gh is not installed. Install the GitHub CLI from https://cli.github.com, then run: gh auth login'
}

# Split the document on '### P1. ...' style headings; the text under each one is its issue body.
$sections = New-Object System.Collections.Generic.List[object]
$current = $null
foreach ($line in Get-Content -LiteralPath $Doc -Encoding UTF8) {
    if ($line -match '^### (?<title>[A-Z]\d+\.\s+.+)$') {
        if ($null -ne $current) { $sections.Add($current) }
        $current = [pscustomobject]@{
            Title = $Matches.title.Trim()
            Body  = New-Object System.Collections.Generic.List[string]
        }
    }
    elseif ($null -ne $current) {
        $current.Body.Add($line)
    }
}
if ($null -ne $current) { $sections.Add($current) }
if ($sections.Count -eq 0) { throw "No '### <id>. <title>' sections found in $Doc" }

foreach ($s in $sections) {
    $body = ($s.Body -join "`n").Trim()
    if ($body -match '(?m)^- \[x\]') {
        Write-Host "fixed, skipped:  $($s.Title)"
        continue
    }
    if (-not $Apply) {
        Write-Host "would file:      $($s.Title)"
        continue
    }
    $tmp = [System.IO.Path]::GetTempFileName()
    try {
        # UTF-8 without a BOM, so the first line of the issue is the first line of the section.
        [System.IO.File]::WriteAllText($tmp, $body)
        $ghArgs = @('issue', 'create', '--title', $s.Title, '--body-file', $tmp)
        if ($Label) { $ghArgs += @('--label', $Label) }
        & gh @ghArgs
        if ($LASTEXITCODE -ne 0) { throw "gh issue create failed for '$($s.Title)'" }
    }
    finally {
        Remove-Item -LiteralPath $tmp -ErrorAction SilentlyContinue
    }
}

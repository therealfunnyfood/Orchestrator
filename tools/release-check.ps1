# Release check (playbook stage 4). Run by release.ps1 before building.
#  1. Lists the commits since the last v* tag.
#  2. Every non-release commit must have its short hash on a PASS or PASS-WITH-NITS line in docs/review-log-*.md.
#     Docs-only commits (only docs/** changed) need no review, but are listed.
#  3. Runs `cargo test` on a clean `git archive` export of HEAD in a temp dir, 20 minute timeout.
# Exit 0 = ok, 1 = failed. -ReportOnly does steps 1 and 2 only (no cargo test) and always exits 0.
param(
    [switch]$ReportOnly,
    [int]$TimeoutMinutes = 20
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Push-Location $root
try {
    $tag = (git describe --tags --abbrev=0 --match 'v*' 2>$null)
    if (-not $tag) { throw "no v* tag found" }
    $head = (git rev-parse HEAD)
    Write-Host "Release check: $tag..HEAD ($($head.Substring(0,7)))"

    # Passing lines of the review logs: `- date | id | hashes | PASS or PASS-WITH-NITS | notes`. Only the hashes field
    # counts; a hash mentioned in the notes ("no review of its own") must not clear a commit.
    $passTokens = @(Get-ChildItem (Join-Path $root 'docs') -Filter 'review-log-*.md' |
        ForEach-Object { Get-Content $_.FullName } |
        ForEach-Object {
            if ($_ -cmatch '^\s*-\s[^|]*\|[^|]*\|([^|]*)\|\s*PASS(-WITH-NITS)?\s*\|') {
                [regex]::Matches($Matches[1], '\b[0-9a-f]{7,40}\b') | ForEach-Object { $_.Value }
            }
        })

    $rows = @(git log "$tag..HEAD" --reverse --format='%H|%h|%s')
    $unreviewed = @()
    foreach ($row in $rows) {
        $full, $short, $subject = $row -split '\|', 3
        $files = @(git diff-tree --no-commit-id --name-only -r $full)
        if ($subject -match '^Release \d') {
            $status = 'release commit'
        } elseif ($files.Count -gt 0 -and -not @($files | Where-Object { $_ -notlike 'docs/*' })) {
            $status = 'docs-only, no review needed'
        } elseif ($passTokens | Where-Object { $full.StartsWith($_) }) {
            $status = 'reviewed'
        } else {
            $status = 'NOT REVIEWED'
            $unreviewed += "$short $subject"
        }
        Write-Host ("  {0}  {1,-28} {2}" -f $short, $status, $subject)
    }
    Write-Host "$($rows.Count) commit(s) since $tag."

    if ($unreviewed.Count -gt 0) {
        Write-Host "FAIL: $($unreviewed.Count) commit(s) have no PASS or PASS-WITH-NITS line in docs/review-log-*.md:"
        $unreviewed | ForEach-Object { Write-Host "  $_" }
        if (-not $ReportOnly) { exit 1 }
    } else {
        Write-Host "Review check: ok."
    }

    if ($ReportOnly) { Write-Host "Report-only: cargo test skipped, exit 0."; exit 0 }

    # cargo test on a clean export of HEAD (never the working tree, which may hold unreviewed edits).
    $tmp = Join-Path ([IO.Path]::GetTempPath()) ("release-check-" + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory $tmp | Out-Null
    try {
        $src = Join-Path $tmp 'src'
        New-Item -ItemType Directory $src | Out-Null
        git archive --format=tar -o (Join-Path $tmp 'src.tar') HEAD
        if ($LASTEXITCODE -ne 0) { throw "git archive failed" }
        # Relative paths only: GNU tar (first on PATH under Git Bash) reads "C:" in an absolute path as a remote host.
        Push-Location $tmp
        try { tar -xf src.tar -C src } finally { Pop-Location }
        if ($LASTEXITCODE -ne 0) { throw "tar extract failed" }
        $log = Join-Path $tmp 'cargo-test.log'
        Write-Host "cargo test on a clean export (timeout $TimeoutMinutes min)..."
        $p = Start-Process cmd -ArgumentList "/c cargo test > `"$log`" 2>&1" -WorkingDirectory $src -PassThru -WindowStyle Hidden
        if (-not $p.WaitForExit($TimeoutMinutes * 60 * 1000)) {
            taskkill /T /F /PID $p.Id | Out-Null
            Write-Host "FAIL: cargo test timed out after $TimeoutMinutes minutes."
            exit 1
        }
        $summary = @(Get-Content $log | Where-Object { $_ -match '^test result:' })
        if ($p.ExitCode -ne 0) {
            Write-Host "FAIL: cargo test exited $($p.ExitCode). Last lines:"
            Get-Content $log -Tail 25 | ForEach-Object { Write-Host "  $_" }
            exit 1
        }
        $summary | ForEach-Object { Write-Host "  $_" }
        Write-Host "cargo test: ok on clean export."
    } finally {
        Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
    }
    Write-Host "Release check PASSED."
    exit 0
} finally { Pop-Location }

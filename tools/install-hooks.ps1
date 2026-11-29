# Installs tools/hooks/* into the shared git hooks dir of the current repo/worktree
# (or of each path passed). Worktrees share one hooks dir, so one install covers all.
#   install-hooks.ps1 [-Repo <path>,...]   copy the hooks in
#   install-hooks.ps1 -Check [-Repo ...]   install nothing; exit 1 if any hook is missing or differs
param([string[]]$Repo = @('.'), [switch]$Check)
$src = Join-Path $PSScriptRoot 'hooks'
# source file -> installed name(s). pre-commit also runs for merge commits.
$map = [ordered]@{
    'pre-commit' = @('pre-commit', 'pre-merge-commit'); 'pre-push' = @('pre-push')
    'privacy-scan' = @('privacy-scan'); 'reference-transaction' = @('reference-transaction')
}
function Get-Lf($path) { ((Get-Content -Raw $path) -replace "`r`n", "`n") }
$bad = 0
foreach ($r in $Repo) {
    $dir = git -C $r rev-parse --path-format=absolute --git-common-dir
    if ($LASTEXITCODE -ne 0) { throw "not a git repo: $r" }
    $words = Join-Path $dir 'privacy-words.txt'
    if ($Check -and -not (Test-Path $words)) {
        Write-Host "NOTE     $words is missing: the privacy scan checks only its built-in words (not a failure)"
    }
    $dir = Join-Path $dir 'hooks'
    foreach ($f in $map.Keys) {
        $want = Get-Lf (Join-Path $src $f)
        foreach ($name in $map[$f]) {
            $dest = Join-Path $dir $name
            if ($Check) {
                if (-not (Test-Path $dest)) { Write-Host "MISSING  $dest"; $bad++ }
                elseif ((Get-Lf $dest) -ne $want) { Write-Host "DIFFERS  $dest"; $bad++ }
            } else {
                New-Item -ItemType Directory -Force $dir | Out-Null
                [IO.File]::WriteAllText($dest, $want, (New-Object Text.UTF8Encoding $false))
            }
        }
    }
    if ($Check) { if (-not $bad) { Write-Host "hooks ok in $dir" } } else { Write-Host "hooks installed in $dir" }
}
if ($Check -and $bad) { exit 1 }

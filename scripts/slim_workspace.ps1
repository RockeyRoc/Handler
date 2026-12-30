param(
    [switch]$IncludeReleaseCache
)

$ErrorActionPreference = "Stop"
$RepoRoot = Resolve-Path (Join-Path $PSScriptRoot "..")

function Remove-DirIfExists([string]$Path) {
    if (Test-Path -LiteralPath $Path) {
        $bytes = (Get-ChildItem -LiteralPath $Path -Recurse -Force -ErrorAction SilentlyContinue | Measure-Object -Property Length -Sum).Sum
        $gb = [math]::Round(($bytes / 1GB), 2)
        Write-Host "Removing $Path ($gb GB)..."
        Remove-Item -LiteralPath $Path -Recurse -Force -ErrorAction SilentlyContinue
    }
}

Remove-DirIfExists (Join-Path $RepoRoot "target\debug")
Remove-DirIfExists (Join-Path $RepoRoot "apps\handler-desktop\src-tauri\target\debug")

if ($IncludeReleaseCache) {
    Remove-DirIfExists (Join-Path $RepoRoot "target\release\incremental")
    Remove-DirIfExists (Join-Path $RepoRoot "apps\handler-desktop\src-tauri\target\release\incremental")
}

Write-Host "Workspace slimming complete."

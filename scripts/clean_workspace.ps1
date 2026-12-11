param(
    [switch]$IncludeNpmCache
)

$ErrorActionPreference = "Stop"

$RepoRoot = Resolve-Path (Join-Path $PSScriptRoot "..")

function Get-FolderSizeBytes {
    param([string]$Path)
    if (-not (Test-Path $Path)) { return [int64]0 }
    $sum = (Get-ChildItem -LiteralPath $Path -Recurse -Force -ErrorAction SilentlyContinue | Measure-Object -Property Length -Sum).Sum
    if ($null -eq $sum) { return [int64]0 }
    return [int64]$sum
}

function Format-Bytes {
    param([int64]$Bytes)
    if ($Bytes -ge 1GB) { return ("{0:N2} GB" -f ($Bytes / 1GB)) }
    if ($Bytes -ge 1MB) { return ("{0:N2} MB" -f ($Bytes / 1MB)) }
    if ($Bytes -ge 1KB) { return ("{0:N2} KB" -f ($Bytes / 1KB)) }
    return "$Bytes B"
}

$before = Get-FolderSizeBytes -Path $RepoRoot
Write-Host ("Before cleanup: {0} ({1})" -f $RepoRoot, (Format-Bytes $before))

$targets = @(
    (Join-Path $RepoRoot "target"),
    (Join-Path $RepoRoot "apps\handler-desktop\src-tauri\target"),
    (Join-Path $RepoRoot "apps\handler-desktop\dist")
)

if ($IncludeNpmCache) {
    $targets += (Join-Path $RepoRoot "apps\handler-desktop\node_modules")
}

foreach ($dir in $targets) {
    if (Test-Path $dir) {
        $sz = Get-FolderSizeBytes -Path $dir
        Write-Host ("Removing {0} ({1})..." -f $dir, (Format-Bytes $sz))
        Remove-Item -LiteralPath $dir -Recurse -Force
    } else {
        Write-Host ("Skip (not present): {0}" -f $dir)
    }
}

$after = Get-FolderSizeBytes -Path $RepoRoot
$freed = [Math]::Max([int64]0, $before - $after)
Write-Host ("After cleanup:  {0} ({1}), freed {2}" -f $RepoRoot, (Format-Bytes $after), (Format-Bytes $freed))

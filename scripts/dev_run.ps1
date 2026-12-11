param(
    [ValidateSet("tauri", "cli", "test")]
    [string]$Mode = "tauri",
    [Parameter(ValueFromRemainingArguments = $true)]
    [string[]]$ExtraArgs
)

$ErrorActionPreference = "Stop"

$RepoRoot = Resolve-Path (Join-Path $PSScriptRoot "..")
$WorkspaceParent = Split-Path $RepoRoot -Parent
$DevHome = Join-Path $WorkspaceParent ".handler-dev"
New-Item -ItemType Directory -Force -Path $DevHome | Out-Null
New-Item -ItemType Directory -Force -Path (Join-Path $DevHome "workspaces") | Out-Null
New-Item -ItemType Directory -Force -Path (Join-Path $DevHome "skills") | Out-Null

$env:HANDLER_HOME = $DevHome
$env:HANDLER_CONFIG_PATH = Join-Path $RepoRoot "handler.toml"

Write-Host "Isolated Dev Mode: HANDLER_HOME=$env:HANDLER_HOME"
Write-Host "Config Path:       $env:HANDLER_CONFIG_PATH"

switch ($Mode) {
    "tauri" {
        Set-Location (Join-Path $RepoRoot "apps\handler-desktop")
        npm run tauri dev @ExtraArgs
    }
    "cli" {
        Set-Location $RepoRoot
        cargo run -p handler-cli -- @ExtraArgs
    }
    "test" {
        Set-Location $RepoRoot
        cargo test --workspace @ExtraArgs
        cargo test --manifest-path apps/handler-desktop/src-tauri/Cargo.toml @ExtraArgs
    }
}

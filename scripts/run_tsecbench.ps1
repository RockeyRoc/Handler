param(
    [string]$BaseUrl = "https://tsecbench.zc.tencent.com",
    [string]$Token = $env:BENCHMARK_TOKEN,
    [string]$Group = "",
    [ValidateSet("fast", "solo", "master-worker", "swarm")]
    [string]$Mode = "solo",
    [int]$Concurrency = 3,
    [switch]$DryRun
)

$ErrorActionPreference = "Stop"
$RepoRoot = Split-Path -Parent $PSScriptRoot
Set-Location $RepoRoot

if (-not $Token) {
    Write-Host "[ERROR] BENCHMARK_TOKEN is not set. Pass -Token <token> or set `$env:BENCHMARK_TOKEN." -ForegroundColor Red
    exit 2
}

$env:BENCHMARK_BASE_URL = $BaseUrl
$env:BENCHMARK_TOKEN = $Token

Write-Host "[1/3] Checking TSecBench VPN (http://10.0.100.58)..." -ForegroundColor Cyan
try {
    $vpn = Invoke-RestMethod -Uri "http://10.0.100.58" -TimeoutSec 5
    if ($vpn.status -ne "ok") {
        throw "Unexpected status: $($vpn | ConvertTo-Json -Compress)"
    }
    Write-Host "  VPN OK: $($vpn.client_ip) ($($vpn.time))" -ForegroundColor Green
} catch {
    Write-Host "[ERROR] VPN check failed: $_" -ForegroundColor Red
    Write-Host "Please connect your OpenVPN config (.ovpn) first, then re-run this script." -ForegroundColor Yellow
    exit 1
}

$ConfigPath = Join-Path $env:USERPROFILE ".handler\handler.toml"
if (-not (Test-Path $ConfigPath)) {
    $ConfigPath = Join-Path $RepoRoot "handler.toml"
}

if (-not $Group) {
    $groups = @()
    if (Test-Path $ConfigPath) {
        $matches = Select-String -Path $ConfigPath -Pattern "^\[agent_groups\.([^\]]+)\]"
        foreach ($m in $matches) {
            $g = $m.Matches[0].Groups[1].Value
            if ($g -notin $groups) { $groups += $g }
        }
    }
    $preferred = $groups | Where-Object { $_ -match "deepseek|magpie|legion" } | Select-Object -First 1
    if ($preferred) {
        $Group = $preferred
    } elseif ($groups.Count -gt 0) {
        $Group = $groups[0]
    } else {
        $Group = "offline_solo"
    }
}

Write-Host "[2/3] Using config=$ConfigPath, group=$Group, mode=$Mode, concurrency=$Concurrency" -ForegroundColor Cyan

$pyArgs = @(
    "scripts\tsecbench_runner.py",
    "--base-url", $BaseUrl,
    "--token", $Token,
    "--config", $ConfigPath,
    "--group", $Group,
    "--mode", $Mode,
    "--concurrency", "$Concurrency",
    "--cleanup-stale"
)

if ($DryRun) {
    $pyArgs += "--dry-run"
}

Write-Host "[3/3] Launching TSecBench runner..." -ForegroundColor Cyan
python @pyArgs

param(
    [string]$Tag = "handler-tsecbench:v0.8.0",
    [double]$MaxSizeGb = 3.0,
    [switch]$SkipSmokeRun
)

$ErrorActionPreference = "Stop"
$RepoRoot = Resolve-Path (Join-Path $PSScriptRoot "..")
$Dockerfile = Join-Path $RepoRoot "docker\tsecbench\Dockerfile"

if (-not (Test-Path $Dockerfile)) {
    throw "Dockerfile not found at $Dockerfile"
}

Write-Host "[1/3] Building Handler v0.8.0 TSecBench hosted container ($Tag)..." -ForegroundColor Cyan
Push-Location $RepoRoot
try {
    docker build -f $Dockerfile -t $Tag .
    if ($LASTEXITCODE -ne 0) {
        throw "docker build failed with exit code $LASTEXITCODE"
    }
} finally {
    Pop-Location
}

Write-Host "[2/3] Verifying hard image size gate (< $MaxSizeGb GB)..." -ForegroundColor Cyan
$sizeBytesRaw = docker image inspect $Tag --format "{{.Size}}"
if ($LASTEXITCODE -ne 0 -or -not $sizeBytesRaw) {
    throw "Failed to inspect image size for $Tag"
}
$sizeBytes = [int64]$sizeBytesRaw.Trim()
$sizeGb = [Math]::Round($sizeBytes / 1GB, 3)
Write-Host "  Image Size: $sizeGb GB ($sizeBytes bytes)" -ForegroundColor Green

if ($sizeGb -ge $MaxSizeGb) {
    throw "GATE FAILED (T33): Image size $sizeGb GB exceeds hard limit of $MaxSizeGb GB!"
}

if (-not $SkipSmokeRun) {
    Write-Host "[3/3] Running container gateway env override smoke verification..." -ForegroundColor Cyan
    $smokeOut = docker run --rm `
        -e HANDLER_LLM_BASE_URL="http://127.0.0.1:18080/v1" `
        -e HANDLER_LLM_API_KEY="smoke-key" `
        -e HANDLER_LLM_MODEL="smoke-model" `
        $Tag --smoke-check
    if ($LASTEXITCODE -ne 0) {
        throw "Container smoke check failed with exit code $LASTEXITCODE"
    }
    Write-Host $smokeOut
}

Write-Host "TSecBench Docker image $Tag passed size (< $MaxSizeGb GB) and smoke verification!" -ForegroundColor Green

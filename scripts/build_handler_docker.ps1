param(
    [string]$Tag = "handler-docker:v0.7.0",
    [string]$LatestTag = "handler-docker:latest",
    [double]$MaxSizeGb = 3.0,
    [switch]$SkipSmokeRun
)

$ErrorActionPreference = "Stop"
$RepoRoot = Resolve-Path (Join-Path $PSScriptRoot "..")
$Dockerfile = Join-Path $RepoRoot "docker\handler-docker\Dockerfile"

if (-not (Test-Path $Dockerfile)) {
    throw "Dockerfile not found at $Dockerfile"
}

Write-Host "[1/4] Building Handler v0.7.0 unified container ($Tag + $LatestTag)..." -ForegroundColor Cyan
Push-Location $RepoRoot
try {
    docker build -f $Dockerfile -t $Tag -t $LatestTag .
    if ($LASTEXITCODE -ne 0) {
        throw "docker build failed with exit code $LASTEXITCODE"
    }
} finally {
    Pop-Location
}

Write-Host "[2/4] Verifying image size gate (< $MaxSizeGb GB)..." -ForegroundColor Cyan
$sizeBytesRaw = docker image inspect $Tag --format "{{.Size}}"
if ($LASTEXITCODE -ne 0 -or -not $sizeBytesRaw) {
    throw "Failed to inspect image size for $Tag"
}
$sizeBytes = [int64]$sizeBytesRaw.Trim()
$sizeGb = [Math]::Round($sizeBytes / 1GB, 3)
Write-Host "  Image Size: $sizeGb GB ($sizeBytes bytes)" -ForegroundColor Green

if ($sizeGb -ge $MaxSizeGb) {
    throw "Image size $sizeGb GB exceeds limit of $MaxSizeGb GB!"
}

if (-not $SkipSmokeRun) {
    Write-Host "[3/4] Running container doctor + TSecBench smoke verification..." -ForegroundColor Cyan
    docker run --rm $Tag doctor
    if ($LASTEXITCODE -ne 0) {
        throw "Container doctor check failed with exit code $LASTEXITCODE"
    }

    $smokeOut = docker run --rm `
        -e HANDLER_LLM_BASE_URL="http://127.0.0.1:18080/v1" `
        -e HANDLER_LLM_API_KEY="smoke-key" `
        -e HANDLER_LLM_MODEL="smoke-model" `
        $Tag --smoke-check
    if ($LASTEXITCODE -ne 0) {
        throw "Container smoke check failed with exit code $LASTEXITCODE"
    }
    Write-Host $smokeOut

    Write-Host "[4/4] Running in-container 100x performance benchmark..." -ForegroundColor Cyan
    docker run --rm $Tag bench --iterations 15
    if ($LASTEXITCODE -ne 0) {
        throw "Container bench failed with exit code $LASTEXITCODE"
    }
}

Write-Host "Unified Docker image $Tag ($LatestTag) built & verified successfully!" -ForegroundColor Green

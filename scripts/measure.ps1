# Builds the release binary and reports its size and idle memory use.
#
# Usage (from the repo root):
#   .\scripts\measure.ps1                       # default renderer
#   .\scripts\measure.ps1 -Backend winit-software
#   .\scripts\measure.ps1 -Backend winit-femtovg -IdleSeconds 8 -NoBuild

param(
    [string]$Backend = "",
    [int]$IdleSeconds = 5,
    [switch]$NoBuild
)

$ErrorActionPreference = "Stop"

if (-not $NoBuild) {
    cargo build --release -p music-app
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
}

$targetDir = (cargo metadata --format-version 1 --no-deps | ConvertFrom-Json).target_directory
$exe = Join-Path $targetDir "release\savepoint.exe"
if (-not (Test-Path $exe)) { throw "binary not found: $exe" }

$sizeMb = (Get-Item $exe).Length / 1MB
Write-Output ("Binary: {0}  ({1:N2} MB)" -f $exe, $sizeMb)

if ($Backend -ne "") { $env:SLINT_BACKEND = $Backend } else { Remove-Item Env:SLINT_BACKEND -ErrorAction SilentlyContinue }

$process = Start-Process -FilePath $exe -PassThru
try {
    Start-Sleep -Seconds $IdleSeconds
    $process.Refresh()
    if ($process.HasExited) { throw "app exited early with code $($process.ExitCode)" }
    $label = if ($Backend -ne "") { $Backend } else { "default" }
    Write-Output ("Backend: {0}" -f $label)
    Write-Output ("Working set:   {0:N1} MB" -f ($process.WorkingSet64 / 1MB))
    Write-Output ("Private bytes: {0:N1} MB" -f ($process.PrivateMemorySize64 / 1MB))
}
finally {
    if (-not $process.HasExited) { Stop-Process -Id $process.Id -Force }
    Remove-Item Env:SLINT_BACKEND -ErrorAction SilentlyContinue
}

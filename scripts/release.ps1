# Builds the Windows installer, optionally bumping the version first.
#
# Usage (from the repo root):
#   .\scripts\release.ps1                  # package the current version
#   .\scripts\release.ps1 -Version 0.2.0   # set the version, then package
#
# The installer lands in .\dist\SavePoint-<version>-setup.exe.
# Running a newer installer over an existing installation upgrades it in
# place; library, favorites, settings and the saved session are kept.

param(
    [string]$Version = ""
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$manifest = Join-Path $root "Cargo.toml"

if ($Version -ne "") {
    if ($Version -notmatch '^\d+\.\d+\.\d+$') { throw "version must look like 1.2.3" }
    $text = [IO.File]::ReadAllText($manifest)
    # Only the [workspace.package] version line (the first `version = "..."`).
    $updated = [regex]::new('(?m)^version = "[^"]*"').Replace($text, "version = `"$Version`"", 1)
    if ($updated -eq $text) { throw "could not find the workspace version in Cargo.toml" }
    [IO.File]::WriteAllText($manifest, $updated, (New-Object Text.UTF8Encoding($false)))
    Write-Output "version set to $Version"
}

$current = ([regex]::Match([IO.File]::ReadAllText($manifest), '(?m)^version = "([^"]*)"')).Groups[1].Value

Push-Location (Join-Path $root "crates\app")
try {
    cargo packager --release
    if ($LASTEXITCODE -ne 0) { throw "cargo packager failed" }
}
finally {
    Pop-Location
}

$targetDir = (cargo metadata --format-version 1 --no-deps --manifest-path $manifest | ConvertFrom-Json).target_directory
# cargo-packager names the installer after the binary.
$built = Join-Path $targetDir "release\savepoint_${current}_x64-setup.exe"
if (-not (Test-Path $built)) { throw "installer not found: $built" }

$dist = Join-Path $root "dist"
New-Item -ItemType Directory -Force $dist | Out-Null
$final = Join-Path $dist "SavePoint-$current-setup.exe"
Copy-Item $built $final -Force

$exe = Join-Path $targetDir "release\savepoint.exe"
Write-Output ("app:       {0:N2} MB" -f ((Get-Item $exe).Length / 1MB))
Write-Output ("installer: {0:N2} MB  {1}" -f ((Get-Item $final).Length / 1MB), $final)
Write-Output ("sha256:    {0}" -f (Get-FileHash $final -Algorithm SHA256).Hash)

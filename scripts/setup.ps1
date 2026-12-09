# One-time setup of the project-local environment.
# Usage (from the repo root):   .\scripts\setup.ps1
#
# Downloads the portable Node.js pinned in .node-version into .tools\node
# (SHA-256 verified against nodejs.org's SHASUMS256.txt), then installs all
# npm dependencies into this repo's node_modules. Nothing is installed system-wide.
#
# System prerequisites (not managed here): rustup + stable MSVC toolchain,
# Visual Studio Build Tools (C++ workload), WebView2 runtime (built into Windows 11).

param([switch]$Force)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$Root = Split-Path -Parent $PSScriptRoot
$Tools = Join-Path $Root '.tools'
$NodeDir = Join-Path $Tools 'node'
$Downloads = Join-Path $Tools 'downloads'
$Version = (Get-Content (Join-Path $Root '.node-version') -Raw).Trim().TrimStart('v')

New-Item -ItemType Directory -Force $Tools, $Downloads | Out-Null

$current = $null
if (Test-Path (Join-Path $NodeDir 'node.exe')) { $current = (& (Join-Path $NodeDir 'node.exe') --version).TrimStart('v') }

if ($Force -or $current -ne $Version) {
    $name = "node-v$Version-win-x64"
    $base = "https://nodejs.org/dist/v$Version"
    $zip = Join-Path $Downloads "$name.zip"

    Write-Host "Downloading Node.js v$Version ..."
    Invoke-WebRequest "$base/$name.zip" -OutFile $zip -UseBasicParsing
    $sums = (Invoke-WebRequest "$base/SHASUMS256.txt" -UseBasicParsing).Content

    $line = ($sums -split "`n") | Where-Object { $_ -match "\s$([regex]::Escape("$name.zip"))$" }
    if (-not $line) { throw "No checksum for $name.zip in SHASUMS256.txt" }
    $expected = ($line -split '\s+')[0].ToLower()
    $actual = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLower()
    if ($expected -ne $actual) {
        Remove-Item $zip -Force
        throw "SHA-256 mismatch for $name.zip (expected $expected, got $actual)"
    }
    Write-Host "Checksum OK."

    if (Test-Path $NodeDir) { Remove-Item -Recurse -Force $NodeDir }
    Expand-Archive $zip -DestinationPath $Tools -Force
    Rename-Item (Join-Path $Tools $name) $NodeDir
    Remove-Item $zip -Force
} else {
    Write-Host "Node.js v$Version already present."
}

. (Join-Path $PSScriptRoot 'activate.ps1')

Push-Location $Root
try {
    Write-Host "Installing npm dependencies ..."
    & npm install
    if ($LASTEXITCODE -ne 0) { throw "npm install failed" }
} finally {
    Pop-Location
}

Write-Host ""
Write-Host "Done. In a new terminal run:  . .\scripts\activate.ps1" -ForegroundColor Green

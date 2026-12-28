# One-time setup of the project-local environment.
# Usage (from the repo root):   .\scripts\setup.ps1
#
# Downloads the portable Node.js pinned in .node-version into .tools\node
# (SHA-256 verified against nodejs.org's SHASUMS256.txt), then installs all
# npm dependencies into this repo's node_modules. Also fetches portable gitleaks
# and cargo-deny into .tools\bin (SHA-256 verified) and enables the git hooks in
# .githooks. Nothing is installed system-wide.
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

# Portable gitleaks and cargo-deny into .tools\bin, pinned and SHA-256 verified.
# To upgrade: change the version and the hash together (take the hash from the
# release's published checksums and check it against the downloaded file).
$BinDir = Join-Path $Tools 'bin'
New-Item -ItemType Directory -Force $BinDir | Out-Null

function Install-PortableTool {
    param([string]$Name, [string]$Version, [string]$Url, [string]$Sha256, [string]$Exe)
    $target = Join-Path $BinDir $Exe
    $stamp = "$target.version"
    if (-not $Force -and (Test-Path $target) -and (Test-Path $stamp) -and
        (Get-Content $stamp -Raw).Trim() -eq $Version) {
        Write-Host "$Name $Version already present."
        return
    }
    Write-Host "Downloading $Name $Version ..."
    $file = Join-Path $Downloads (Split-Path $Url -Leaf)
    Invoke-WebRequest $Url -OutFile $file -UseBasicParsing
    $actual = (Get-FileHash $file -Algorithm SHA256).Hash.ToLower()
    if ($actual -ne $Sha256) {
        Remove-Item $file -Force
        throw "SHA-256 mismatch for $Name (expected $Sha256, got $actual)"
    }
    $unpack = Join-Path $Downloads "$Name-unpack"
    if (Test-Path $unpack) { Remove-Item -Recurse -Force $unpack }
    New-Item -ItemType Directory $unpack | Out-Null
    if ($file -like '*.zip') { Expand-Archive $file -DestinationPath $unpack -Force }
    else { & tar -xzf $file -C $unpack; if ($LASTEXITCODE -ne 0) { throw "Could not unpack $Name" } }
    $exePath = Get-ChildItem $unpack -Recurse -Filter $Exe | Select-Object -First 1
    if (-not $exePath) { throw "$Exe not found in the $Name download" }
    Copy-Item $exePath.FullName $target -Force
    Set-Content $stamp $Version -Encoding ascii
    Remove-Item -Recurse -Force $unpack, $file
    Write-Host "Checksum OK."
}

Install-PortableTool -Name 'gitleaks' -Version '8.30.1' -Exe 'gitleaks.exe' `
    -Url 'https://github.com/gitleaks/gitleaks/releases/download/v8.30.1/gitleaks_8.30.1_windows_x64.zip' `
    -Sha256 'd29144deff3a68aa93ced33dddf84b7fdc26070add4aa0f4513094c8332afc4e'
Install-PortableTool -Name 'cargo-deny' -Version '0.22.3' -Exe 'cargo-deny.exe' `
    -Url 'https://github.com/EmbarkStudios/cargo-deny/releases/download/0.22.3/cargo-deny-0.22.3-x86_64-pc-windows-msvc.tar.gz' `
    -Sha256 '244ce1116e926a0c16dec32fffcaac92f6580c14768c8609c3be6861291d724c'
# Third-party licence texts for the release (about.toml). The release workflow
# pins the same version.
Install-PortableTool -Name 'cargo-about' -Version '0.9.3' -Exe 'cargo-about.exe' `
    -Url 'https://github.com/EmbarkStudios/cargo-about/releases/download/0.9.3/cargo-about-0.9.3-x86_64-pc-windows-msvc.tar.gz' `
    -Sha256 '9e2942533ef1c592c4a70bdb384cae1550a3f5fc9ae40379b6662e3d2f16fe02'

. (Join-Path $PSScriptRoot 'activate.ps1')

# Formatting and leaked-secret checks before each commit (.githooks/pre-commit).
& git -C $Root config core.hooksPath .githooks
if ($LASTEXITCODE -ne 0) { throw "Could not enable the git hooks" }
Write-Host "Git hooks enabled (.githooks)."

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

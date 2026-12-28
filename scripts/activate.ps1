# Project-local environment, similar to a Python venv.
# Usage (from the repo root):   . .\scripts\activate.ps1
# Leave the environment with:    deactivate
#
# Everything lives under .tools/ inside the repo (git-ignored):
#   .tools/node        portable Node.js (version from .node-version)
#   .tools/bin         portable gitleaks, cargo-deny and cargo-about (SHA-256 verified by setup.ps1)
#   .tools/npm-cache   npm download cache
#   .tools/npm-global  target of any "npm install -g" (never touches the system)
#   .tools/cargo       Cargo registry / git cache and "cargo install" binaries
# The Rust toolchain itself (rustup) and MSVC Build Tools stay system-wide.

$StudyRoot = Split-Path -Parent $PSScriptRoot
$Tools = Join-Path $StudyRoot '.tools'
$NodeDir = Join-Path $Tools 'node'

if (-not (Test-Path (Join-Path $NodeDir 'node.exe'))) {
    Write-Warning "Node.js not found in .tools\node. Run .\scripts\setup.ps1 first."
    return
}

if ($env:STUDY_ENV) { deactivate }

$global:_STUDY_OLD = @{
    PATH              = $env:PATH
    CARGO_HOME        = $env:CARGO_HOME
    npm_config_cache  = $env:npm_config_cache
    npm_config_prefix = $env:npm_config_prefix
}

$env:STUDY_ENV         = $StudyRoot
$env:npm_config_cache  = Join-Path $Tools 'npm-cache'
$env:npm_config_prefix = Join-Path $Tools 'npm-global'
$env:CARGO_HOME        = Join-Path $Tools 'cargo'

# rustup proxies (cargo.exe, rustc.exe) are found via the user's normal PATH;
# with CARGO_HOME redirected, downloaded crates go to .tools\cargo instead of ~\.cargo.
$env:PATH = @(
    $NodeDir,
    $env:npm_config_prefix,
    (Join-Path $Tools 'bin'),
    (Join-Path $env:CARGO_HOME 'bin'),
    (Join-Path $StudyRoot 'node_modules\.bin'),
    $env:PATH
) -join ';'

if (-not (Test-Path function:global:_study_old_prompt)) {
    Copy-Item function:prompt function:global:_study_old_prompt
}
function global:prompt {
    Write-Host '(study) ' -NoNewline -ForegroundColor Green
    _study_old_prompt
}

function global:deactivate {
    if (-not $env:STUDY_ENV) { return }
    foreach ($k in $global:_STUDY_OLD.Keys) {
        Set-Item "env:$k" -Value $global:_STUDY_OLD[$k] -ErrorAction SilentlyContinue
        if ($null -eq $global:_STUDY_OLD[$k]) { Remove-Item "env:$k" -ErrorAction SilentlyContinue }
    }
    Remove-Item env:STUDY_ENV -ErrorAction SilentlyContinue
    Copy-Item function:global:_study_old_prompt function:global:prompt
    Remove-Item function:global:_study_old_prompt
    Remove-Variable -Name _STUDY_OLD -Scope Global
    Remove-Item function:global:deactivate
}

Write-Host "study env active: node $(& node --version), npm $(& npm --version)" -ForegroundColor Green

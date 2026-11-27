# ./scripts/Run-Tests.ps1
<#
Purpose: Runs the full local quality gate for Switch SD Manager.
How to run: pwsh -File ./scripts/Run-Tests.ps1 [-FullClean]
Outputs: lint, frontend coverage, temp-only packaging tests, Rust checks, audits, and smoke.
Notes: fails closed on every native command error; builds never delete existing packages.
#>

param(
    [Alias('h')]
    [switch]$Help,
    [switch]$FullClean
)

$ErrorActionPreference = 'Stop'

function Convert-ToNativePath {
    param([Parameter(Mandatory = $true)][string]$PathText)

    $normalized = $PathText -replace '^Microsoft\.PowerShell\.Core\\FileSystem::', ''
    if ($normalized -like '\\?\*') {
        $normalized = $normalized.Substring(4)
    }
    return $normalized
}

function Get-ScriptDirectory {
    if ($PSScriptRoot) {
        return Convert-ToNativePath $PSScriptRoot
    }
    if ($MyInvocation.MyCommand.Path) {
        return Convert-ToNativePath (Split-Path -Parent $MyInvocation.MyCommand.Path)
    }
    return Convert-ToNativePath ((Get-Location).Path)
}

function Get-HostShellExecutable {
    if ($PSVersionTable.PSEdition -eq 'Core') {
        $pwsh = Get-Command pwsh -ErrorAction SilentlyContinue
        if ($pwsh) {
            return $pwsh.Source
        }
    }
    $powershell = Get-Command powershell -ErrorAction SilentlyContinue
    if ($powershell) {
        return $powershell.Source
    }
    throw 'Could not locate a PowerShell executable for nested script invocation.'
}

$ScriptRoot = Get-ScriptDirectory
$ProjectRoot = (Resolve-Path -Path (Join-Path -Path $ScriptRoot -ChildPath '..')).Path
$ShellExecutable = Get-HostShellExecutable
$ClearScript = Join-Path $ScriptRoot 'Clear-Cache.ps1'
$BuildScript = Join-Path $ScriptRoot 'build.ps1'

if ($Help) {
    Write-Host 'Switch SD Manager quality gate script' -ForegroundColor Cyan
    Write-Host 'Usage:' -ForegroundColor Gray
    Write-Host '  powershell -ExecutionPolicy Bypass -File .\scripts\Run-Tests.ps1' -ForegroundColor Gray
    Write-Host '  powershell -ExecutionPolicy Bypass -File .\scripts\Run-Tests.ps1 -FullClean' -ForegroundColor Gray
    exit 0
}

function Assert-LastExitCode {
    param([string]$Message)
    if ($LASTEXITCODE -ne 0) {
        throw "!!! $Message (Exit Code: $LASTEXITCODE) !!!"
    }
}

Write-Host "--- Switch SD Manager Quality Gate ---" -ForegroundColor Cyan

Push-Location -LiteralPath $ProjectRoot
try {
    if ($FullClean) {
        Write-Host "[1/11] Performing exhaustive environment clean..." -ForegroundColor Gray
        & $ShellExecutable -ExecutionPolicy Bypass -File $ClearScript -Deep
        Assert-LastExitCode -Message 'Exhaustive clean FAILED'
    } else {
        Write-Host "[1/11] Skipping clean (use -FullClean for a pristine state)..." -ForegroundColor DarkGray
    }

    # Restoring dependencies if cleaned
    if ($FullClean -or !(Test-Path (Join-Path $ProjectRoot 'node_modules'))) {
        Write-Host " Restoring Node dependencies..."
        npm ci
        Assert-LastExitCode -Message 'Node dependency installation FAILED'
    }

    Write-Host "[2/11] Checking Rust formatting..." -ForegroundColor Cyan
    cargo fmt --manifest-path (Join-Path $ProjectRoot 'src-tauri\Cargo.toml') --all -- --check
    Assert-LastExitCode -Message 'Rust formatting check FAILED'

    Write-Host "[3/11] Running Rust compile checks..." -ForegroundColor Cyan
    cargo check --manifest-path (Join-Path $ProjectRoot 'src-tauri\Cargo.toml') --all-targets --locked
    Assert-LastExitCode -Message 'Rust compile check FAILED'

    Write-Host "[4/11] Running strict Rust Clippy..." -ForegroundColor Cyan
    cargo clippy --manifest-path (Join-Path $ProjectRoot 'src-tauri\Cargo.toml') --all-targets --locked -- -W clippy::pedantic -D warnings
    Assert-LastExitCode -Message 'Rust Clippy FAILED'

    Write-Host "[5/11] Running Rust core unit tests and the repository policy guard (no Python, no unlisted scripts)..." -ForegroundColor Cyan
    cargo test --manifest-path (Join-Path $ProjectRoot 'src-tauri\Cargo.toml') --all-targets --locked
    Assert-LastExitCode -Message 'Rust Logic Tests FAILED'

    Write-Host "[6/11] Running Frontend lint and type-check suite..." -ForegroundColor Cyan
    npm run lint
    Assert-LastExitCode -Message 'Frontend Lint FAILED'

    Write-Host "[7/11] Running stylesheet architecture check..." -ForegroundColor Cyan
    npm run styles:check
    Assert-LastExitCode -Message 'Stylesheet architecture check FAILED'

    Write-Host "[8/11] Running frontend coverage and temp-only packaging tests..." -ForegroundColor Cyan
    npm run test:frontend:coverage
    Assert-LastExitCode -Message 'Frontend Coverage FAILED'
    node --test 'scripts/tests/*.test.mjs'
    Assert-LastExitCode -Message 'Packaging Tests FAILED'

    Write-Host "[9/11] Running dependency security scans..." -ForegroundColor Cyan
    if (-not (Get-Command cargo-audit -ErrorAction SilentlyContinue)) {
        throw 'cargo-audit is required for the quality gate. Install cargo-audit 0.22.2 with cargo install cargo-audit --version 0.22.2 --locked.'
    }
    npm run security
    Assert-LastExitCode -Message 'Dependency security scan FAILED'

    Write-Host "[10/11] Checking release metadata consistency..." -ForegroundColor Cyan
    node (Join-Path $ProjectRoot 'scripts\check-release-metadata.mjs')
    Assert-LastExitCode -Message 'Release metadata consistency check FAILED'

    Write-Host "[11/11] Executing production build smoke test..." -ForegroundColor Cyan
    & $ShellExecutable -ExecutionPolicy Bypass -File $BuildScript -Mode Smoke
    Assert-LastExitCode -Message 'Build Smoke Test FAILED'

    Write-Host "`n========================================" -ForegroundColor Green
    Write-Host "  ALL QUALITY GATES PASSED SUCCESSFULLY" -ForegroundColor Green
    Write-Host "========================================`n" -ForegroundColor Green
}
catch {
    Write-Host "`n[FATAL] $($_.Exception.Message)" -ForegroundColor Red
    exit 1
}
finally { Pop-Location }

# ./scripts/Clear-Cache.ps1
<#
Purpose: Clean Rust/Vite/Tauri build caches with three modes:
  Normal  - Clears dist/, build_portable/, src-tauri/target/, and .vite/ transform cache.
  Deep    - Adds node_modules/ and package-lock.json removal for a fully pristine state.
  BuildOnly - Only removes dist/ and build_portable/ output — does NOT touch Rust target/ or Vite cache.

How to run:
  pwsh -ExecutionPolicy Bypass -File ./scripts/Clear-Cache.ps1              # Normal
  pwsh -ExecutionPolicy Bypass -File ./scripts/Clear-Cache.ps1 -Deep        # Full nuclear
  pwsh -ExecutionPolicy Bypass -File ./scripts/Clear-Cache.ps1 -BuildOnly   # Output only
Key outputs: Reclaims disk space and resets build caches without forcing node_modules removal unless -Deep is specified.
#>

[CmdletBinding()]
param(
    [Alias('h')]
    [switch]$Help,
    [switch]$Deep,
    [switch]$BuildOnly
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

$ScriptDirectory = Get-ScriptDirectory
$ProjectRoot = (Resolve-Path -Path (Join-Path -Path $ScriptDirectory -ChildPath '..')).Path

if ($Help) {
    Write-Host 'Switch SD Manager cache cleanup script' -ForegroundColor Cyan
    Write-Host ''
    Write-Host 'Modes:' -ForegroundColor Gray
    Write-Host '  (default) Normal   - dist/, build_portable/, src-tauri/target/, .vite/' -ForegroundColor Gray
    Write-Host '  -Deep              - Normal + node_modules/ + package-lock.json' -ForegroundColor Gray
    Write-Host '  -BuildOnly         - dist/ and build_portable/ only (no Rust or Vite cache touch)' -ForegroundColor Gray
    Write-Host ''
    Write-Host 'Usage:' -ForegroundColor Gray
    Write-Host '  pwsh -ExecutionPolicy Bypass -File .\scripts\Clear-Cache.ps1' -ForegroundColor Gray
    Write-Host '  pwsh -ExecutionPolicy Bypass -File .\scripts\Clear-Cache.ps1 -Deep' -ForegroundColor Gray
    Write-Host '  pwsh -ExecutionPolicy Bypass -File .\scripts\Clear-Cache.ps1 -BuildOnly' -ForegroundColor Gray
    exit 0
}

# ---- Target selection -------------------------------------------------------

if ($BuildOnly) {
    Write-Host '--- SD Manager Build Output Clean (BuildOnly) ---' -ForegroundColor Cyan
    $Targets = @('dist', 'build_portable')
} else {
    Write-Host '--- SD Manager Cache Cleanup ---' -ForegroundColor Cyan

    # Run cargo clean first when we're doing a full cache wipe (not BuildOnly)
    if (Get-Command cargo -ErrorAction SilentlyContinue) {
        Write-Host 'Running cargo clean...' -ForegroundColor Gray
        cargo clean --manifest-path (Join-Path $ProjectRoot 'src-tauri\Cargo.toml')
    }

    $Targets = @(
        'dist',           # Vite frontend build output
        'build_portable', # Portable bundle output
        '.vite',          # Vite transform cache (explicit cacheDir in vite.config.ts)
        'data\temp',      # Temporary runtime data
        'src-tauri\target'
    )

    if ($Deep) {
        Write-Host '(Deep mode — node_modules and lockfile will also be removed)' -ForegroundColor Yellow
        $Targets += @(
            'node_modules',
            'package-lock.json'
        )
    }
}

# ---- Removal loop -----------------------------------------------------------

foreach ($target in $Targets) {
    $path = Join-Path $ProjectRoot $target
    if (Test-Path $path) {
        Write-Host "Removing: $path" -ForegroundColor Gray
        Remove-Item -Path $path -Recurse -Force -ErrorAction SilentlyContinue
    }
}

# ---- Junk file sweep (skipped in BuildOnly for speed) -----------------------

if (-not $BuildOnly) {
    $junkFiles = Get-ChildItem -Path $ProjectRoot -Recurse -Force -ErrorAction SilentlyContinue |
        Where-Object {
            $_.Name -in @('Thumbs.db', '.DS_Store', 'clippy_errors.txt') -or
            $_.Name -like '*.pdb' -or
            $_.Name -like '*.log' -or
            $_.Name -eq '__pycache__'
        }

    foreach ($item in $junkFiles) {
        Write-Host "Removing junk: $($item.FullName)" -ForegroundColor Gray
        Remove-Item -Path $item.FullName -Recurse -Force -ErrorAction SilentlyContinue
    }
}

Write-Host '--- Cleanup complete ---' -ForegroundColor Green

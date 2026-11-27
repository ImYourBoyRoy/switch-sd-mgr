# ./scripts/publish.ps1
<#
Purpose: Synchronize version metadata, run the local quality gate, and publish an annotated release tag.
How to run: powershell -File ./scripts/publish.ps1 -Version 7.0.1 -Description "Improved SSH stability" [-DryRun]
Inputs: a semantic version, release description, and optional dry-run flag.
Outputs: an explicit allowlist-staged commit, annotated tag, and pushed branch/tag; no ignored or unreviewed files are staged.
Operational notes: run from a reviewable working tree; the script refuses paths outside the project allowlist.
#>

param(
    [Parameter(Mandatory = $true)] [string]$Version,
    [Parameter(Mandatory = $true)] [string]$Description,
    [switch]$DryRun
)

$ErrorActionPreference = 'Stop'
$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$Tag = "v$Version"

function Get-HostShellExecutable {
    if ($PSVersionTable.PSEdition -eq 'Core') {
        $pwsh = Get-Command pwsh -ErrorAction SilentlyContinue
        if ($pwsh) { return $pwsh.Source }
    }
    $powershell = Get-Command powershell -ErrorAction SilentlyContinue
    if ($powershell) { return $powershell.Source }
    throw 'Could not locate a PowerShell executable for nested release scripts.'
}

function Assert-LastExitCode {
    param([Parameter(Mandatory = $true)][string]$Message)
    if ($LASTEXITCODE -ne 0) { throw "$Message (Exit Code: $LASTEXITCODE)" }
}

$ShellExecutable = Get-HostShellExecutable

$AllowedRoots = @(
    '.github/', '.gitignore', '.gitattributes', '9-3-2026_tasklist.md', 'AGENT.md', 'AGENTS.md', 'README.md', 'build.md',
    'LICENSE', 'package.json', 'package-lock.json', 'tsconfig.json', 'tsconfig.node.json', 'vite.config.ts',
    'eslint.config.js', 'rust-toolchain.toml', 'vitest.config.ts', 'scripts/', 'src/', 'src-tauri/',
    'index.html', 'Build.bat', 'icons/', 'public/', 'docs/',
    'configs/README.md', 'configs/config.json', 'configs/sources.json', 'configs/sources.defaults.json',
    'configs/switch_configs.json', 'configs/hosts_config.json', 'configs/web_config.json'
)

function Test-AllowlistedPath {
    param([Parameter(Mandatory = $true)][string]$PathText)
    $normalized = $PathText.Replace('\', '/')
    if ($normalized.StartsWith('./', [System.StringComparison]::Ordinal)) {
        $normalized = $normalized.Substring(2)
    }
    foreach ($root in $AllowedRoots) {
        if ($root.EndsWith('/')) {
            if ($normalized.StartsWith($root, [System.StringComparison]::OrdinalIgnoreCase)) { return $true }
        } elseif ($normalized.Equals($root, [System.StringComparison]::OrdinalIgnoreCase)) {
            return $true
        }
    }
    return $false
}

function Get-ReviewablePaths {
    $paths = @()
    $paths += @(git diff --name-only)
    $paths += @(git diff --cached --name-only)
    $paths += @(git ls-files --others --exclude-standard)
    $paths | Where-Object { $_ -and (Test-AllowlistedPath $_) } | Sort-Object -Unique
}

function Assert-ReviewableTree {
    $allPaths = @()
    $allPaths += @(git diff --name-only)
    $allPaths += @(git diff --cached --name-only)
    $allPaths += @(git ls-files --others --exclude-standard)
    $outside = $allPaths | Where-Object { $_ -and !(Test-AllowlistedPath $_) } | Sort-Object -Unique
    if ($outside) {
        throw "Unreviewed paths are outside the release allowlist: $($outside -join ', ')"
    }
    if ((git diff --check) -or (git diff --cached --check)) {
        throw 'Whitespace errors detected; fix git diff --check before publishing.'
    }
}

function Stage-AllowlistedChanges {
    Assert-ReviewableTree
    $paths = @(Get-ReviewablePaths)
    if ($paths.Count -eq 0) { throw 'No reviewable changes found to stage.' }
    git add -- $paths
    if ($LASTEXITCODE -ne 0) { throw 'Failed to stage the explicit release allowlist.' }
}

# 0. Basic Validation
if ($Version -notmatch '^\d+\.\d+\.\d+$') {
    throw "Version must be in MAJOR.MINOR.PATCH format, got: $Version"
}

$CurrentBranch = (& git branch --show-current 2>$null).Trim()
if (!$CurrentBranch) { throw "Not in a git branch." }

$ExistingTag = (& git tag -l $Tag)
if ($ExistingTag) { throw "Tag '$Tag' already exists." }

Write-Host "--- Switch SD Manager Publish [Expert Mode] ---" -ForegroundColor Cyan
Write-Host " Version     : $Version"
Write-Host " Tag         : $Tag"
Write-Host " Branch      : $CurrentBranch"
Write-Host " Description : $Description"
Write-Host ""

if ($DryRun) {
    Write-Host "[DRY RUN] Would sync version to $Version" -ForegroundColor Yellow
    Assert-ReviewableTree
    $reviewablePaths = @(Get-ReviewablePaths)
    Write-Host "[DRY RUN] Would stage $($reviewablePaths.Count) allowlisted path(s):" -ForegroundColor Yellow
    $reviewablePaths | Select-Object -First 20 | ForEach-Object { Write-Host "  $_" -ForegroundColor DarkGray }
    if ($reviewablePaths.Count -gt 20) {
        Write-Host "  ... and $($reviewablePaths.Count - 20) more" -ForegroundColor DarkGray
    }
    Write-Host "[DRY RUN] Would run local quality gate (Run-Tests.ps1)" -ForegroundColor Yellow
    Write-Host "[DRY RUN] Would commit and create annotated tag" -ForegroundColor Yellow
    Write-Host "[DRY RUN] Would push to origin --follow-tags" -ForegroundColor Yellow
    return
}

# 1. Sync Version
Write-Host "[1/6] Synchronizing project version metadata..." -ForegroundColor Cyan
& $ShellExecutable -ExecutionPolicy Bypass -File "$PSScriptRoot/set-version.ps1" -Version $Version
Assert-LastExitCode -Message 'Version synchronization failed.'

# 2. Stage Changes
Write-Host "[2/6] Staging reviewed allowlisted changes..." -ForegroundColor Cyan
Stage-AllowlistedChanges

# 3. Renormalize (Critical for cross-platform files)
Write-Host "[3/6] Renormalizing line endings..." -ForegroundColor Cyan
git add --renormalize -- $((Get-ReviewablePaths))
Assert-LastExitCode -Message 'Line-ending normalization failed.'

# 4. Quality Gate
Write-Host "[4/6] Running local quality gate..." -ForegroundColor Cyan
& $ShellExecutable -ExecutionPolicy Bypass -File "$PSScriptRoot/Run-Tests.ps1" -FullClean
Assert-LastExitCode -Message 'Local quality gate failed.'

# 5. Commit & Tag
Write-Host "[5/6] Committing and Tagging..." -ForegroundColor Cyan
Stage-AllowlistedChanges
git commit -m "release: $Tag`n`n$Description"
Assert-LastExitCode -Message 'Release commit failed.'
git tag -a $Tag -m "$Description"
Assert-LastExitCode -Message 'Annotated release tag failed.'

# 6. Push
Write-Host "[6/6] Pushing to origin..." -ForegroundColor Cyan
git push origin $CurrentBranch --follow-tags
Assert-LastExitCode -Message 'Release push failed.'

Write-Host "`n[SUCCESS] Published $Tag. Monitor GitHub Actions for build status." -ForegroundColor Green

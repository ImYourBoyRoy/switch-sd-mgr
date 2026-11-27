# ./scripts/Sync-Dependencies.ps1
<#
Purpose: Report direct Cargo dependency versions and optionally refresh only compatible lockfile entries.
How to run: powershell -File ./scripts/Sync-Dependencies.ps1 [-CheckLatest] [-Fix] [-DryRun] [-Exclude name,...]
Inputs: the workspace Cargo manifest plus optional registry lookup and package exclusions.
Outputs: a reviewable dependency table; -Fix updates Cargo.lock only and never rewrites Cargo.toml versions.
Operational notes: run from any working directory; registry failures are reported, and no dependency mutation is
performed unless -Fix is supplied. Use a dedicated reviewed change for direct-version or feature migrations.
#>

[CmdletBinding()]
param(
    [switch]$Fix,
    [switch]$DryRun,
    [switch]$CheckLatest,
    [string[]]$Exclude = @(),
    [switch]$ExcludeBeta
)

$ErrorActionPreference = 'Stop'
$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$manifestPath = Join-Path $repoRoot 'src-tauri\Cargo.toml'

function Assert-LastExitCode {
    param([Parameter(Mandatory = $true)][string]$Message)
    if ($LASTEXITCODE -ne 0) {
        throw "$Message (Exit Code: $LASTEXITCODE)"
    }
}

function Get-DirectDependencies {
    $metadata = cargo metadata --format-version 1 --manifest-path $manifestPath | ConvertFrom-Json
    Assert-LastExitCode -Message 'cargo metadata failed.'
    $rootId = $metadata.resolve.root
    if (-not $rootId) {
        throw 'Cargo metadata did not expose a workspace root package.'
    }
    $packagesById = @{}
    foreach ($package in $metadata.packages) {
        $packagesById[$package.id] = $package
    }
    $rootNode = $metadata.resolve.nodes | Where-Object id -eq $rootId | Select-Object -First 1
    if (-not $rootNode) {
        throw 'Cargo metadata did not expose the root dependency graph node.'
    }
    $direct = foreach ($dependency in $rootNode.deps) {
        $package = $packagesById[$dependency.pkg]
        if ($package -and $package.source) {
            [pscustomobject]@{
                Name = $package.name
                Resolved = $package.version
                Source = $package.source
            }
        }
    }
    $direct | Sort-Object Name -Unique
}

function Get-LatestRegistryVersion {
    param([Parameter(Mandatory = $true)][string]$Name)
    $line = cargo search $Name --limit 1 2>$null | Select-Object -First 1
    Assert-LastExitCode -Message "cargo search failed for $Name."
    if ($line -match '^\s*' + [regex]::Escape($Name) + '\s*=\s*"([^"]+)"') {
        return $Matches[1]
    }
    return $null
}

Write-Host '--- Switch SD Manager Cargo Dependency Report ---' -ForegroundColor Cyan
$dependencies = @(Get-DirectDependencies)
if ($dependencies.Count -eq 0) {
    throw 'No direct registry dependencies were found.'
}

$rows = foreach ($dependency in $dependencies) {
    $excluded = $Exclude -contains $dependency.Name
    $latest = $null
    $lookupStatus = 'not requested'
    if ($CheckLatest -and -not $excluded) {
        try {
            $latest = Get-LatestRegistryVersion -Name $dependency.Name
            $lookupStatus = if ($latest) { 'ok' } else { 'not found' }
        } catch {
            $lookupStatus = "failed: $($_.Exception.Message)"
        }
    } elseif ($excluded) {
        $lookupStatus = 'excluded'
    }
    [pscustomobject]@{
        Name = $dependency.Name
        Resolved = $dependency.Resolved
        Latest = if ($latest) { $latest } else { '-' }
        Lookup = $lookupStatus
    }
}

$rows | Format-Table -AutoSize

if ($Fix) {
    $candidates = @($rows | Where-Object {
        $_.Lookup -eq 'ok' -and $_.Latest -ne $_.Resolved -and
        ($Exclude -notcontains $_.Name) -and
        (-not $ExcludeBeta -or $_.Latest -notmatch '(?i)(alpha|beta|rc|preview)')
    })
    if ($candidates.Count -eq 0) {
        Write-Host 'No compatible direct lockfile updates selected.' -ForegroundColor Green
    } else {
        foreach ($candidate in $candidates) {
            if ($DryRun) {
                Write-Host "[DRY RUN] Would refresh compatible lockfile entries for $($candidate.Name) ($($candidate.Resolved) -> $($candidate.Latest))." -ForegroundColor Yellow
                continue
            }
            Write-Host "Refreshing compatible lockfile entries for $($candidate.Name)..." -ForegroundColor Cyan
            cargo update --manifest-path $manifestPath --package $candidate.Name
            Assert-LastExitCode -Message "cargo update failed for $($candidate.Name)."
        }
    }
} elseif ($CheckLatest) {
    Write-Host 'Report only. Supply -Fix for compatible Cargo.lock refreshes; direct Cargo.toml upgrades require review.' -ForegroundColor Gray
} else {
    Write-Host 'Resolved versions shown from the current Cargo.lock graph. Supply -CheckLatest for registry comparisons.' -ForegroundColor Gray
}

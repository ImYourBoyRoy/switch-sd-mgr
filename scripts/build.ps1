# ./scripts/build.ps1
<#
Build a public-defaults portable workspace using the canonical assembler; run with pwsh
-File scripts/build.ps1 [-Mode Build|Clean|Smoke|Purge]. Outputs ./build_portable.
Existing output is never deleted; move it aside explicitly first. Purge is disabled.
Uses the active Rust host, Cargo metadata target_directory, and a locked Tauri build.
#>
[CmdletBinding()]
param(
    [Alias('h')][switch]$Help,
    [ValidateSet('Build', 'Clean', 'Smoke', 'Purge')][string]$Mode = 'Build'
)
$ErrorActionPreference = 'Stop'
$repoRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$buildDir = Join-Path $repoRoot 'build_portable'

if ($Help) {
    Write-Host 'Usage: pwsh -File scripts/build.ps1 [-Mode Build|Clean|Smoke|Purge]'
    Write-Host 'Move existing build_portable aside explicitly; recursive purge is disabled.'
    return
}
if ($Mode -eq 'Purge') { throw "Automatic purge is disabled. Review and remove '$buildDir' manually." }
if (Test-Path -LiteralPath $buildDir) { throw "Refusing existing output; move '$buildDir' aside explicitly." }

Push-Location -LiteralPath $repoRoot
try {
    $manifest = Join-Path $repoRoot 'src-tauri/Cargo.toml'
    $metadataText = & cargo metadata --manifest-path $manifest --format-version 1 --no-deps --locked
    if ($LASTEXITCODE -ne 0) { throw 'Cargo metadata failed.' }
    $targetDirectory = ($metadataText | ConvertFrom-Json).target_directory
    $rustVersion = & rustc -vV
    if ($LASTEXITCODE -ne 0) { throw 'Rust host detection failed.' }
    $target = ($rustVersion | Select-String '^host: (.+)$').Matches.Groups[1].Value
    if (-not $target) { throw 'Rust host triple was not reported.' }
    $binaryName = if ($IsWindows) { 'switch-sd-mgr.exe' } else { 'switch-sd-mgr' }
    $binary = Join-Path $targetDirectory "$target/release/$binaryName"

    if ($Mode -eq 'Clean') {
        cargo clean --manifest-path $manifest
        if ($LASTEXITCODE -ne 0) { throw 'Cargo clean failed.' }
    }
    npm run tauri -- build --target $target --no-bundle -- --locked
    if ($LASTEXITCODE -ne 0) { throw 'Tauri release build failed.' }
    if (-not (Test-Path -LiteralPath $binary -PathType Leaf)) { throw "Exact target binary missing: $binary" }
    node (Join-Path $PSScriptRoot 'package-portable.mjs') --repo-root $repoRoot --binary $binary --build-dir $buildDir
    if ($LASTEXITCODE -ne 0) { throw 'Portable assembly failed.' }
    if ($Mode -eq 'Smoke') {
        node (Join-Path $PSScriptRoot 'verify-portable.mjs') --build-dir $buildDir --binary $binary
        if ($LASTEXITCODE -ne 0) { throw 'Portable smoke test failed.' }
    }
    Write-Host "[SUCCESS] Public-defaults portable workspace created at $buildDir"
} finally { Pop-Location }

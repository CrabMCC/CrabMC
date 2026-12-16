param(
    [Parameter(Mandatory = $true)]
    [string]$Version,
    [string]$BinaryPath = "target\release\crabmc.exe",
    [string]$OutputDir = "dist"
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..\..")).Path
$ResolvedBinary = (Resolve-Path (Join-Path $RepoRoot $BinaryPath)).Path
$ResolvedOutDir = Join-Path $RepoRoot $OutputDir
$PackageName = "Crab-$Version-windows-x64-portable"
$StageRoot = Join-Path $ResolvedOutDir "windows-portable-stage"
$PackageDir = Join-Path $StageRoot $PackageName
$ZipPath = Join-Path $ResolvedOutDir "$PackageName.zip"

if (-not (Test-Path $ResolvedBinary)) {
    throw "Release binary not found: $ResolvedBinary"
}

New-Item -ItemType Directory -Force -Path $ResolvedOutDir | Out-Null
if (Test-Path $StageRoot) {
    Remove-Item -Recurse -Force $StageRoot
}
if (Test-Path $ZipPath) {
    Remove-Item -Force $ZipPath
}
New-Item -ItemType Directory -Force -Path $PackageDir | Out-Null

. (Join-Path $PSScriptRoot "deploy-qt.ps1")

Copy-Item -Path $ResolvedBinary -Destination (Join-Path $PackageDir "CrabMC.exe") -Force
Deploy-QtRuntime -ExePath (Join-Path $PackageDir "CrabMC.exe") -DestDir $PackageDir
Copy-VcRuntimeDlls -DestDir $PackageDir

$LegacyFixJar = Join-Path $RepoRoot "app\resources\legacy-fix\crab-legacy-fix.jar"
if (Test-Path $LegacyFixJar) {
    Copy-Item -Path $LegacyFixJar -Destination (Join-Path $PackageDir "crab-legacy-fix.jar") -Force
}

$LocalSkinsJar = Join-Path $RepoRoot "app\resources\local-skins\crab-local-skins.jar"
if (Test-Path $LocalSkinsJar) {
    Copy-Item -Path $LocalSkinsJar -Destination (Join-Path $PackageDir "crab-local-skins.jar") -Force
}

@(
    "CrabMC Portable Mode"
    ""
    "Because this file exists next to crabmc.exe, CrabMC stores all"
    "configuration, instances, accounts metadata, themes, and caches inside .\data\."
    ""
    "Remove this file if you prefer using standard Windows AppData folders."
) | Set-Content -Path (Join-Path $PackageDir "portable.txt") -Encoding UTF8

Copy-Item -Path (Join-Path $PSScriptRoot "README-PORTABLE.txt") -Destination (Join-Path $PackageDir "README-PORTABLE.txt") -Force

foreach ($doc in @("LICENSE", "TERMS.md", "PRIVACY.md", "THIRD_PARTY_NOTICES.md")) {
    $src = Join-Path $RepoRoot $doc
    if (-not (Test-Path $src)) {
        throw "Missing required legal document: $src"
    }
    Copy-Item -Path $src -Destination (Join-Path $PackageDir $doc) -Force
}

Compress-Archive -Path $PackageDir -DestinationPath $ZipPath -CompressionLevel Optimal
Remove-Item -Recurse -Force $StageRoot

if (-not (Test-Path $ZipPath)) {
    throw "Expected portable ZIP was not generated: $ZipPath"
}

Write-Host "Successfully built portable archive: $ZipPath"

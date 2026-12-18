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
$StageDir = Join-Path $ResolvedOutDir "windows-installer-stage"

if (-not (Test-Path $ResolvedBinary)) {
    throw "Release binary not found: $ResolvedBinary"
}

New-Item -ItemType Directory -Force -Path $ResolvedOutDir | Out-Null
if (Test-Path $StageDir) {
    Remove-Item -Recurse -Force $StageDir
}
New-Item -ItemType Directory -Force -Path $StageDir | Out-Null

. (Join-Path $PSScriptRoot "deploy-qt.ps1")

Copy-Item -Path $ResolvedBinary -Destination (Join-Path $StageDir "CrabMC.exe") -Force
Deploy-QtRuntime -ExePath (Join-Path $StageDir "CrabMC.exe") -DestDir $StageDir
Copy-VcRuntimeDlls -DestDir $StageDir

$LegacyFixJar = Join-Path $RepoRoot "app\resources\legacy-fix\crab-legacy-fix.jar"
if (Test-Path $LegacyFixJar) {
    Copy-Item -Path $LegacyFixJar -Destination (Join-Path $StageDir "crab-legacy-fix.jar") -Force
}

$LocalSkinsJar = Join-Path $RepoRoot "app\resources\local-skins\crab-local-skins.jar"
if (Test-Path $LocalSkinsJar) {
    Copy-Item -Path $LocalSkinsJar -Destination (Join-Path $StageDir "crab-local-skins.jar") -Force
}

foreach ($doc in @("LICENSE", "TERMS.md", "PRIVACY.md", "THIRD_PARTY_NOTICES.md")) {
    $src = Join-Path $RepoRoot $doc
    if (-not (Test-Path $src)) {
        throw "Missing required legal document: $src"
    }
    Copy-Item -Path $src -Destination (Join-Path $StageDir $doc) -Force
}

$iscc = Get-Command ISCC.exe -ErrorAction SilentlyContinue
if ($iscc) {
    $isccPath = $iscc.Source
} else {
    $candidates = @(
        "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
        "$env:ProgramFiles\Inno Setup 6\ISCC.exe",
        "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
    )
    $isccPath = $candidates | Where-Object { Test-Path $_ } | Select-Object -First 1
}

if (-not $isccPath) {
    throw "Inno Setup 6 compiler (ISCC.exe) was not found."
}

$baseName = "Crab-$Version-windows-x64-setup"
$issPath = Join-Path $PSScriptRoot "crab-setup.iss"

# Normalize CalVer/SemVer strings (e.g. "26.12", "26.12_01", "27.01") into a
# 4-part numeric Windows PE VersionInfoVersion (e.g. "26.12.0.0", "26.12.1.0", "27.1.0.0").
$coreVersion = ($Version -split '[-+]')[0]
$verParts = @($coreVersion.Split(@('.', '_')) | ForEach-Object { [int]$_ })
while ($verParts.Count -lt 3) {
    $verParts += 0
}
$numericVersion = "$($verParts[0]).$($verParts[1]).$($verParts[2]).0"

Write-Host "Building Inno Setup installer with $isccPath (Version=$Version, Numeric=$numericVersion)..."
& $isccPath `
    "/DAppVersion=$Version" `
    "/DAppNumericVersion=$numericVersion" `
    "/DStageDir=$StageDir" `
    "/DRepoRoot=$RepoRoot" `
    "/DOutputDir=$ResolvedOutDir" `
    "/DOutputBaseFilename=$baseName" `
    $issPath

if ($LASTEXITCODE -ne 0) {
    throw "ISCC.exe failed with exit code $LASTEXITCODE"
}

$installerPath = Join-Path $ResolvedOutDir "$baseName.exe"
if (-not (Test-Path $installerPath)) {
    throw "Expected installer was not generated: $installerPath"
}

Remove-Item -Recurse -Force $StageDir
Write-Host "Successfully built installer: $installerPath"

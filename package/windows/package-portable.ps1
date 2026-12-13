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

function Copy-VcRuntimeDlls {
    param(
        [string]$ExePath,
        [string]$DestDir
    )

    $needed = @()
    $dumpbin = Get-Command dumpbin.exe -ErrorAction SilentlyContinue
    if (-not $dumpbin) {
        $vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
        if (Test-Path $vswhere) {
            $vsPath = @(& $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath) | Select-Object -First 1
            if ($vsPath) {
                $candidate = Get-ChildItem -Path (Join-Path $vsPath "VC\Tools\MSVC") -Filter "dumpbin.exe" -Recurse -ErrorAction SilentlyContinue |
                    Where-Object { $_.FullName -match "Hostx64\\x64\\dumpbin\.exe$" } |
                    Select-Object -First 1
                if ($candidate) {
                    $dumpbin = $candidate.FullName
                }
            }
        }
    } else {
        $dumpbin = $dumpbin.Source
    }

    if ($dumpbin) {
        $deps = & $dumpbin /dependents $ExePath
        $deps | ForEach-Object {
            if ($_ -match "^\s+([A-Za-z0-9._-]+\.dll)\s*$") {
                $dll = $Matches[1]
                if ($dll -match "^(vcruntime140|vcruntime140_1|msvcp140|concrt140).*\.dll$") {
                    $needed += $dll.ToLowerInvariant()
                }
            }
        }
    } else {
        $needed = @("vcruntime140.dll", "vcruntime140_1.dll")
    }

    $needed = @($needed | Sort-Object -Unique)
    if ($needed.Count -eq 0) {
        return
    }

    $searchRoots = @()
    $vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
    if (Test-Path $vswhere) {
        $vsPath = @(& $vswhere -latest -products * -property installationPath) | Select-Object -First 1
        if ($vsPath) {
            $redistRoot = Join-Path $vsPath "VC\Redist\MSVC"
            if (Test-Path $redistRoot) {
                $searchRoots += $redistRoot
            }
        }
    }
    $searchRoots += "$env:SystemRoot\System32"

    foreach ($dll in $needed) {
        $found = $null
        foreach ($root in $searchRoots) {
            if ($root -like "*System32") {
                $candidate = Join-Path $root $dll
                if (Test-Path $candidate) {
                    $found = $candidate
                    break
                }
            } else {
                $candidate = Get-ChildItem -Path $root -Filter $dll -Recurse -ErrorAction SilentlyContinue |
                    Where-Object { $_.FullName -match "\\x64\\Microsoft\.VC\d+\.CRT\\" -and $_.FullName -notmatch "onecore" } |
                    Sort-Object FullName -Descending |
                    Select-Object -First 1
                if ($candidate) {
                    $found = $candidate.FullName
                    break
                }
            }
        }
        if (-not $found) {
            throw "Required VC++ runtime DLL not found: $dll"
        }
        Write-Host "Bundling runtime DLL for portable archive: $found"
        Copy-Item -Path $found -Destination (Join-Path $DestDir $dll) -Force
    }
}

Copy-Item -Path $ResolvedBinary -Destination (Join-Path $PackageDir "crabmc.exe") -Force
Copy-VcRuntimeDlls -ExePath $ResolvedBinary -DestDir $PackageDir
. (Join-Path $PSScriptRoot "deploy-qt.ps1")
Deploy-QtRuntime -ExePath (Join-Path $PackageDir "crabmc.exe") -DestDir $PackageDir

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

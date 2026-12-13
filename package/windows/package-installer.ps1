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
        Write-Host "Inspecting DLL dependencies with $dumpbin..."
        $deps = & $dumpbin /dependents $ExePath
        $deps | ForEach-Object {
            if ($_ -match "^\s+([A-Za-z0-9._-]+\.dll)\s*$") {
                $dll = $Matches[1]
                Write-Host "  Dependent DLL: $dll"
                if ($dll -match "^(vcruntime140|vcruntime140_1|msvcp140|concrt140).*\.dll$") {
                    $needed += $dll.ToLowerInvariant()
                }
            }
        }
    } else {
        Write-Warning "dumpbin.exe not found; defaulting to standard VC++ runtime DLLs."
        $needed = @("vcruntime140.dll", "vcruntime140_1.dll")
    }

    $needed = @($needed | Sort-Object -Unique)
    if ($needed.Count -eq 0) {
        Write-Host "No redistributable VC++ runtime DLLs required."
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
        Write-Host "Bundling runtime DLL: $found"
        Copy-Item -Path $found -Destination (Join-Path $DestDir $dll) -Force
    }
}

Copy-Item -Path $ResolvedBinary -Destination (Join-Path $StageDir "crabmc.exe") -Force
Copy-VcRuntimeDlls -ExePath $ResolvedBinary -DestDir $StageDir
. (Join-Path $PSScriptRoot "deploy-qt.ps1")
Deploy-QtRuntime -ExePath (Join-Path $StageDir "crabmc.exe") -DestDir $StageDir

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

Write-Host "Building Inno Setup installer with $isccPath..."
& $isccPath `
    "/DAppVersion=$Version" `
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

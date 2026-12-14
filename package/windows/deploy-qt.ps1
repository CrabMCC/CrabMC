<#
.SYNOPSIS
    Deploys minimal required Qt runtime DLLs and plugins next to crabmc.exe for
    Windows installer and portable packages.
#>

function Test-BinaryLinksQt {
    param([Parameter(Mandatory = $true)][string]$ExePath)

    $bytes = [System.IO.File]::ReadAllBytes($ExePath)
    $ascii = [System.Text.Encoding]::ASCII.GetString($bytes)
    return ($ascii -match 'Qt[56]Core\.dll')
}

function Find-Windeployqt {
    $candidates = New-Object System.Collections.Generic.List[string]

    if ($env:QMAKE -and (Test-Path -LiteralPath $env:QMAKE)) {
        $candidates.Add((Join-Path (Split-Path -Parent $env:QMAKE) "windeployqt.exe"))
    }

    $cmd = Get-Command "windeployqt.exe" -ErrorAction SilentlyContinue
    if ($cmd -and $cmd.Source) {
        $candidates.Add($cmd.Source)
    }

    foreach ($envDir in @($env:Qt6_DIR, $env:QTDIR)) {
        if ($envDir) {
            foreach ($rel in @("bin\windeployqt.exe", "..\bin\windeployqt.exe", "..\..\bin\windeployqt.exe", "..\..\..\bin\windeployqt.exe")) {
                $p = Join-Path $envDir $rel
                if (Test-Path -LiteralPath $p) {
                    $candidates.Add($p)
                }
            }
        }
    }

    $roots = @(
        "$env:SystemDrive\Qt",
        (Join-Path $env:USERPROFILE "Qt"),
        (Join-Path $env:LOCALAPPDATA "Qt"),
        (Join-Path $env:ProgramFiles "Qt")
    ) | Where-Object { $_ -and (Test-Path -LiteralPath $_) }

    foreach ($root in $roots) {
        $found = Get-ChildItem -Path $root -Filter "windeployqt.exe" -Recurse -Depth 4 -ErrorAction SilentlyContinue |
            Where-Object { $_.FullName -match '\\(6\.\d+\.\d+|5\.15\.\d+)\\msvc\d*_64\\bin\\windeployqt\.exe$' } |
            Sort-Object FullName -Descending
        foreach ($item in $found) {
            $candidates.Add($item.FullName)
        }
    }

    foreach ($c in $candidates) {
        if ($c -and (Test-Path -LiteralPath $c -PathType Leaf)) {
            return (Resolve-Path -LiteralPath $c).Path
        }
    }
    return $null
}

function Deploy-QtRuntime {
    param(
        [Parameter(Mandatory = $true)][string]$ExePath,
        [Parameter(Mandatory = $true)][string]$DestDir
    )

    $requireQt = ($env:CRAB_REQUIRE_QT -eq "1" -or $env:CRAB_REQUIRE_QT -eq "true")
    $linksQt = Test-BinaryLinksQt -ExePath $ExePath

    if (-not $linksQt) {
        if ($requireQt) {
            throw "CRAB_REQUIRE_QT is enabled, but '$ExePath' does not link Qt6Core.dll/Qt5Core.dll (Qt backend was compiled in no_qt mode)."
        }
        Write-Host "Binary does not link Qt runtime DLLs; skipping windeployqt."
        return
    }

    $windeployqt = Find-Windeployqt
    if (-not $windeployqt) {
        throw "crabmc.exe links Qt, but windeployqt.exe could not be found. Set QMAKE or add Qt's bin directory to PATH."
    }

    Write-Host "Deploying Qt runtime DLLs and plugins via $windeployqt..."
    $args = @(
        "--release",
        "--no-translations",
        "--no-compiler-runtime",
        "--no-opengl-sw",
        "--no-system-d3d-compiler",
        "--no-quick-import",
        "--dir", $DestDir,
        $ExePath
    )
    & $windeployqt @args
    if ($LASTEXITCODE -ne 0) {
        throw "windeployqt failed with exit code $LASTEXITCODE"
    }

    # Write qt.conf so Qt always resolves bundled plugins from the app directory
    # rather than any host Qt installation or external QT_PLUGIN_PATH.
    $qtConfPath = Join-Path $DestDir "qt.conf"
    @(
        "[Paths]"
        "Prefix = ."
        "Plugins = ."
    ) | Set-Content -Path $qtConfPath -Encoding ASCII

    # Verify core Qt runtime DLLs, platform plugin, and qt.conf were bundled
    $qtPlatformPlugin = Join-Path $DestDir "platforms\qwindows.dll"
    if (-not (Test-Path -LiteralPath $qtPlatformPlugin)) {
        throw "Qt deployment incomplete: missing $qtPlatformPlugin"
    }
    $hasQt6 = (Test-Path -LiteralPath (Join-Path $DestDir "Qt6Core.dll")) -and
              (Test-Path -LiteralPath (Join-Path $DestDir "Qt6Gui.dll")) -and
              (Test-Path -LiteralPath (Join-Path $DestDir "Qt6Widgets.dll"))
    $hasQt5 = (Test-Path -LiteralPath (Join-Path $DestDir "Qt5Core.dll")) -and
              (Test-Path -LiteralPath (Join-Path $DestDir "Qt5Gui.dll")) -and
              (Test-Path -LiteralPath (Join-Path $DestDir "Qt5Widgets.dll"))
    if (-not ($hasQt6 -or $hasQt5)) {
        throw "Qt deployment incomplete: expected Qt6Core/Gui/Widgets DLLs in $DestDir"
    }
    if (-not (Test-Path -LiteralPath $qtConfPath)) {
        throw "Qt deployment incomplete: missing $qtConfPath"
    }

    Write-Host "Verified bundled Qt runtime DLLs, platforms\qwindows.dll, and qt.conf in $DestDir"
}

function Copy-VcRuntimeDlls {
    param(
        [Parameter(Mandatory = $true)][string]$DestDir
    )

    $needed = New-Object System.Collections.Generic.HashSet[string]([System.StringComparer]::OrdinalIgnoreCase)

    $dumpbin = Get-Command dumpbin.exe -ErrorAction SilentlyContinue
    if (-not $dumpbin) {
        $vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
        if (Test-Path -LiteralPath $vswhere) {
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

    # Inspect crabmc.exe AND all bundled Qt DLLs/plugins so C++ runtime DLLs
    # required by Qt (e.g. msvcp140.dll, msvcp140_1.dll, vcruntime140_1.dll)
    # are always discovered and bundled.
    if ($dumpbin) {
        Write-Host "Inspecting VC++ runtime dependencies across $DestDir with $dumpbin..."
        $binaries = Get-ChildItem -Path $DestDir -Recurse -File -Include *.exe, *.dll
        foreach ($bin in $binaries) {
            $deps = & $dumpbin /dependents $bin.FullName
            foreach ($line in $deps) {
                if ($line -match "^\s+([A-Za-z0-9._-]+\.dll)\s*$") {
                    $dll = $Matches[1]
                    if ($dll -match "^(vcruntime140|vcruntime140_1|msvcp140|concrt140).*\.dll$") {
                        [void]$needed.Add($dll.ToLowerInvariant())
                    }
                }
            }
        }
    } else {
        Write-Warning "dumpbin.exe not found; bundling standard MSVC C++ runtime DLL set."
        foreach ($dll in @("vcruntime140.dll", "vcruntime140_1.dll", "msvcp140.dll", "msvcp140_1.dll", "msvcp140_2.dll")) {
            [void]$needed.Add($dll)
        }
    }

    if ($needed.Count -eq 0) {
        Write-Host "No redistributable VC++ runtime DLLs required."
        return
    }

    $searchRoots = @()
    $vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
    if (Test-Path -LiteralPath $vswhere) {
        $vsPath = @(& $vswhere -latest -products * -property installationPath) | Select-Object -First 1
        if ($vsPath) {
            $redistRoot = Join-Path $vsPath "VC\Redist\MSVC"
            if (Test-Path -LiteralPath $redistRoot) {
                $searchRoots += $redistRoot
            }
        }
    }
    $searchRoots += "$env:SystemRoot\System32"

    foreach ($dll in ($needed | Sort-Object)) {
        $found = $null
        foreach ($root in $searchRoots) {
            if ($root -like "*System32") {
                $candidate = Join-Path $root $dll
                if (Test-Path -LiteralPath $candidate) {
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
        Write-Host "Bundling VC++ runtime DLL: $found"
        Copy-Item -LiteralPath $found -Destination (Join-Path $DestDir $dll) -Force
    }
}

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

    # Verify core Qt runtime DLLs and Windows platform plugin were bundled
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

    Write-Host "Verified bundled Qt runtime DLLs and platforms\qwindows.dll in $DestDir"
}

<#
.SYNOPSIS
    Discovers a compatible 64-bit MSVC Qt 6 installation on Windows and exports
    QMAKE, PATH, and CRAB_REQUIRE_QT=1 for Cargo builds.

.DESCRIPTION
    `qttypes`'s build script does not emit `cargo:rerun-if-env-changed=PATH`, so
    adding Qt's bin directory to PATH after a failed build still reuses the cached
    `DEP_QT_FOUND=0` result. Setting `QMAKE` explicitly forces Cargo to re-run
    `qttypes` without requiring `cargo clean`.

.EXAMPLE
    # Configure the current PowerShell session:
    . .\tools\windows-qt-env.ps1
    cargo build --profile fast-release

.EXAMPLE
    # Or run a command directly with Qt configured:
    .\tools\windows-qt-env.ps1 cargo build --profile fast-release
#>

param(
    [Parameter(ValueFromRemainingArguments = $true)]
    [string[]]$Command
)

$ErrorActionPreference = "Stop"

function Test-CompatibleQtQmake {
    param([string]$QmakePath)
    if (-not $QmakePath -or -not (Test-Path -LiteralPath $QmakePath -PathType Leaf)) {
        return $null
    }
    try {
        $ver = (& $QmakePath -query QT_VERSION 2>$null | Out-String).Trim()
        $spec = (& $QmakePath -query QMAKE_SPEC 2>$null | Out-String).Trim()
        $libs = (& $QmakePath -query QT_INSTALL_LIBS 2>$null | Out-String).Trim()
        $bins = (& $QmakePath -query QT_INSTALL_BINS 2>$null | Out-String).Trim()
    } catch {
        return $null
    }
    if (-not ($ver -match '^(6\.|5\.15\.)')) {
        return $null
    }
    if ($spec -notmatch 'msvc') {
        Write-Warning "Skipping incompatible non-MSVC Qt kit at '$QmakePath' (QMAKE_SPEC=$spec). CrabMC on Windows requires an MSVC 64-bit Qt kit."
        return $null
    }
    $major = $ver.Split('.')[0]
    $coreLib = Join-Path $libs "Qt${major}Core.lib"
    if (-not (Test-Path -LiteralPath $coreLib)) {
        return $null
    }
    return [pscustomobject]@{
        Qmake       = (Resolve-Path -LiteralPath $QmakePath).Path
        Version     = $ver
        Spec        = $spec
        BinDir      = $bins
        LibDir      = $libs
        Windeployqt = (Join-Path $bins "windeployqt.exe")
    }
}

function Find-CompatibleWindowsQt {
    $candidates = New-Object System.Collections.Generic.List[string]

    # 1. Explicit QMAKE environment variable
    if ($env:QMAKE) {
        $candidates.Add($env:QMAKE)
    }

    # 2. qmake6 / qmake on PATH
    foreach ($cmdName in @("qmake6.exe", "qmake.exe")) {
        $cmd = Get-Command $cmdName -ErrorAction SilentlyContinue
        if ($cmd -and $cmd.Source) {
            $candidates.Add($cmd.Source)
        }
    }

    # 3. Qt6_DIR / QTDIR environment variables (e.g. set by install-qt-action or Qt installer)
    foreach ($envDir in @($env:Qt6_DIR, $env:QTDIR)) {
        if ($envDir) {
            foreach ($rel in @("bin\qmake.exe", "..\bin\qmake.exe", "..\..\bin\qmake.exe", "..\..\..\bin\qmake.exe")) {
                $p = Join-Path $envDir $rel
                if (Test-Path -LiteralPath $p) {
                    $candidates.Add($p)
                }
            }
        }
    }

    # 4. Standard Windows Qt installation roots (newest 6.x msvc*_64 kit first)
    $roots = @(
        "$env:SystemDrive\Qt",
        (Join-Path $env:USERPROFILE "Qt"),
        (Join-Path $env:LOCALAPPDATA "Qt"),
        (Join-Path $env:ProgramFiles "Qt")
    ) | Where-Object { $_ -and (Test-Path -LiteralPath $_) }

    foreach ($root in $roots) {
        $found = Get-ChildItem -Path $root -Filter "qmake.exe" -Recurse -Depth 4 -ErrorAction SilentlyContinue |
            Where-Object { $_.FullName -match '\\(6\.\d+\.\d+|5\.15\.\d+)\\msvc\d*_64\\bin\\qmake\.exe$' } |
            Sort-Object FullName -Descending
        foreach ($item in $found) {
            $candidates.Add($item.FullName)
        }
    }

    $seen = New-Object System.Collections.Generic.HashSet[string]([System.StringComparer]::OrdinalIgnoreCase)
    foreach ($c in $candidates) {
        if (-not $c -or -not $seen.Add($c)) {
            continue
        }
        $info = Test-CompatibleQtQmake -QmakePath $c
        if ($info) {
            return $info
        }
    }
    return $null
}

$qt = Find-CompatibleWindowsQt
if (-not $qt) {
    throw @"
No compatible 64-bit MSVC Qt 6 installation was found on this machine.
Install Qt 6 (MSVC 2022 64-bit kit, e.g. via Qt Online Installer or aqtinstall) and ensure
either QMAKE points to <qt>\msvc2022_64\bin\qmake.exe or Qt is installed under C:\Qt\.
"@
}

$env:QMAKE = $qt.Qmake
$env:CRAB_REQUIRE_QT = "1"
if (-not (($env:PATH -split ';') -contains $qt.BinDir)) {
    $env:PATH = "$($qt.BinDir);$env:PATH"
}

Write-Host "CrabMC Windows Qt configured: Qt $($qt.Version) ($($qt.Spec)) via $($qt.Qmake)"

if ($Command -and $Command.Count -gt 0) {
    $exe = $Command[0]
    $rest = if ($Command.Count -gt 1) { $Command[1..($Command.Count - 1)] } else { @() }
    & $exe @rest
    exit $LASTEXITCODE
}

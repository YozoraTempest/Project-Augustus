# SPDX-License-Identifier: GPL-3.0-only
param(
    [Parameter(Mandatory)][string]$Eu4Directory,
    [string]$Godot = (Join-Path $PSScriptRoot '../../target/tools/godot/Godot_v4.7.2-stable_win64_console.exe')
)

$ErrorActionPreference = 'Stop'
$project = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$source = (Resolve-Path -LiteralPath $Eu4Directory).Path
$scratchParent = [IO.Path]::GetFullPath((Join-Path $project '../target/tmp'))
$scratch = Join-Path $scratchParent ('ui-regression-' + [Guid]::NewGuid().ToString('N'))
$variant = Join-Path $scratch 'variant'
$encoding = [Text.Encoding]::GetEncoding(28591)

function Edit-Layout($File, $Transform) {
    $layout = $encoding.GetString([IO.File]::ReadAllBytes((Join-Path $source "interface/$File")))
    $layout = & $Transform $layout
    [IO.File]::WriteAllBytes((Join-Path $variant "interface/$File"), $encoding.GetBytes($layout))
}

function Set-PositionX($Layout, $Name, $Old, $New) {
    $pattern = '(name\s*=\s*"' + $Name + '"[^{}]*?position\s*=\s*\{\s*x\s*=\s*)' + $Old + '\b'
    if (-not [regex]::IsMatch($Layout, $pattern)) {
        throw "Missing x=$Old for $Name in the stock layout."
    }
    [regex]::Replace($Layout, $pattern, ('${1}' + $New))
}

function Test-Smoke($Name, $Marker) {
    $output = & $Godot --headless --path $project --script "res://tests/$Name.gd" --quit-after 1800 2>&1
    $output | ForEach-Object { Write-Output "$_" }
    if ($LASTEXITCODE -ne 0 -or $output -match 'SCRIPT ERROR:' -or $output -notcontains "[$Marker] PASS") {
        throw "$Name failed."
    }
}

$previous = @{}
foreach ($name in @('APPDATA', 'AUGUSTUS_TEST_EU4_DIR', 'AUGUSTUS_TEST_EU4_LAYOUT_VARIANT', 'AUGUSTUS_TEST_SETTINGS_SCRATCH')) {
    $previous[$name] = [Environment]::GetEnvironmentVariable($name)
}
try {
    New-Item -ItemType Directory -Path "$variant/interface", "$scratch/appdata" -Force | Out-Null
    Copy-Item -Path "$source/interface/*.gfx" -Destination "$variant/interface"
    foreach ($folder in @('gfx', 'localisation')) {
        New-Item -ItemType Junction -Path "$variant/$folder" -Target "$source/$folder" | Out-Null
    }
    Edit-Layout 'provinceview.gui' {
        param($layout)
        $layout = Set-PositionX $layout 'back_button' 160 240
        $layout = Set-PositionX $layout 'mutually_progress' -57 -47
        Set-PositionX $layout 'mutually_cancel' 31 58
    }
    Edit-Layout 'eu3dialog.gui' {
        param($layout)
        $layout = Set-PositionX $layout 'DeclineButton' 77 50
        Set-PositionX $layout 'AgreeButton' 274 350
    }
    $env:APPDATA = "$scratch/appdata"
    $env:AUGUSTUS_TEST_EU4_DIR = $source
    $env:AUGUSTUS_TEST_SETTINGS_SCRATCH = $scratch
    Test-Smoke 'headless_smoke' 'HEADLESS_SMOKE'
    Test-Smoke 'settings_apply_smoke' 'SETTINGS_APPLY'
    Test-Smoke 'army_morale_bar_smoke' 'ARMY_MORALE_BAR'
    Test-Smoke 'province_building_cancel_quote_smoke' 'BUILD_CANCEL_QUOTE'
    Test-Smoke 'province_occupation_smoke' 'PROVINCE_OCCUPATION'
    Test-Smoke 'bookmark_scroll_smoke' 'BOOKMARK_SCROLL'
    $env:AUGUSTUS_TEST_EU4_LAYOUT_VARIANT = $variant
    Test-Smoke 'province_building_flow_smoke' 'PROVINCE_BUILDING_FLOW'
} finally {
    foreach ($name in $previous.Keys) {
        [Environment]::SetEnvironmentVariable($name, $previous[$name])
    }
    if (Test-Path -LiteralPath $scratch) {
        $resolved = (Resolve-Path -LiteralPath $scratch).Path
        if ([IO.Path]::GetDirectoryName($resolved) -ne $scratchParent) {
            throw 'The test output must be inside target/tmp.'
        }
        foreach ($folder in @('gfx', 'localisation')) {
            $link = Join-Path $variant $folder
            if (Test-Path -LiteralPath $link) { Remove-Item -LiteralPath $link -Force }
        }
        Remove-Item -LiteralPath $resolved -Recurse -Force
    }
}

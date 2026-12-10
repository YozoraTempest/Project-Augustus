# SPDX-License-Identifier: GPL-3.0-only
param(
    [Parameter(Mandatory)][string]$Eu4Directory,
    [string]$Godot = (Join-Path $PSScriptRoot '../../target/tools/godot/Godot_v4.7.2-stable_win64_console.exe')
)

$ErrorActionPreference = 'Stop'
$project = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$source = (Resolve-Path -LiteralPath $Eu4Directory).Path
$scratchParent = [IO.Path]::GetFullPath((Join-Path $project '../target/tmp'))
$scratch = Join-Path $scratchParent ('province-economy-layout-' + [Guid]::NewGuid().ToString('N'))
$variant = Join-Path $scratch 'variant'
$encoding = [Text.Encoding]::GetEncoding(28591)

function Update-Layout($File, $Edits) {
    $bytes = [IO.File]::ReadAllBytes((Join-Path $source "interface/$File"))
    $layout = $encoding.GetString($bytes)
    foreach ($edit in $Edits) {
        $pattern, $replacement = $edit
        if ([regex]::Matches($layout, $pattern).Count -ne 1) {
            throw "Expected one matching vanilla declaration in ${File}: $pattern"
        }
        $layout = [regex]::Replace($layout, $pattern, $replacement)
    }
    [IO.File]::WriteAllBytes((Join-Path $variant "interface/$File"), $encoding.GetBytes($layout))
}

try {
    New-Item -ItemType Directory -Path "$variant/interface", "$scratch/appdata" -Force | Out-Null
    Copy-Item -Path "$source/interface/*.gfx" -Destination "$variant/interface"
    foreach ($folder in @('gfx', 'localisation')) {
        New-Item -ItemType Junction -Path "$variant/$folder" -Target "$source/$folder" | Out-Null
    }
    Update-Layout 'provinceview.gui' @(
        @('(name\s*=\s*"top_section_position_big"\s*position\s*=\s*\{\s*x\s*=\s*)42', '${1}57'),
        @('(name\s*=\s*"building_start"\s*position\s*=\s*\{\s*x\s*=\s*)41', '${1}62'),
        @('(name\s*=\s*"buildings_window"[\s\S]{0,130}?size\s*=\s*\{\s*x\s*=\s*475\s*y\s*=\s*480\s*\})', '${1} if_resolution = { min_height = 900 size = { x = 525 } }'),
        @('(name\s*=\s*"select_building_large"\s*backGround\s*=\s*""\s*position\s*=\s*\{\s*x\s*=\s*)7', '${1}19'),
        @('(name\s*=\s*"select_building"\s*backGround\s*=\s*""\s*position\s*=\s*\{\s*x\s*=\s*)7', '${1}11'),
        @('(name\s*=\s*"select_building_large"[\s\S]{0,400}?Orientation\s*=\s*")UPPER_LEFT', '${1}UPPER_RIGHT'),
        @('(min_height\s*=\s*900\s*size\s*=\s*\{\s*x\s*=\s*458\s*y\s*=\s*)246', '${1}271'),
        @('(name\s*=\s*"building_progress_entry"[\s\S]{0,300}?name\s*=\s*"building"\s*)', '${1}size = { x = 51 y = 42 } '),
        @('(name\s*=\s*"building_progress"\s*spriteType\s*=\s*"GFX_building_progress"\s*position\s*=\s*\{\s*x\s*=\s*10\s*y\s*=\s*)10', '${1}19 } size = { x = 31 y = 7 } #')
    )
    Update-Layout 'colonisationpanel.gui' @(
        @('(spriteType\s*=\s*"GFX_colonisation_bg"\s*position\s*=\s*\{\s*x\s*=\s*)-9', '${1}-21'),
        @('(hide_position\s*=\s*\{\s*x\s*=\s*)-500', '${1}-470'),
        @('(name\s*=\s*"aggressiveness_icon"\s*spriteType\s*=\s*"GFX_aggressiveness_icon"\s*position\s*=\s*\{\s*x\s*=\s*)0', '${1}4')
    )
    Update-Layout 'siege.gui' @(
        @('(spriteType\s*=\s*"GFX_siege_attacker_bg"\s*position\s*=\s*\{\s*x\s*=\s*-6\s*y\s*=\s*)-18', '${1}-31'),
        @('(hide_position\s*=\s*\{\s*x\s*=\s*)-500', '${1}-532'),
        @('(name\s*=\s*"open_province_view"[\s\S]{0,400}?shortcut\s*=\s*")v', '${1}k')
    )
    Update-Layout 'countryeconomyview.gui' @(
        @('(name\s*=\s*"value2"\s*position\s*=\s*\{\s*x\s*=\s*)94', '${1}116'),
        @('(name\s*=\s*"value"\s*position\s*=\s*\{\s*x\s*=\s*)170', '${1}191'),
        @('(hide_position\s*=\s*\{\s*x\s*=\s*)-600', '${1}-630'),
        @('(name\s*=\s*"incomes_listbox"\s*backGround\s*=\s*""\s*position\s*=\s*\{[^}]*\}\s*size\s*=\s*\{\s*x\s*=\s*)180', '${1}189'),
        @('(name\s*=\s*"upButton"\s*quadTextureSprite\s*=\s*"GFX_scroll_left"\s*)', '${1}size = { x = 19 y = 12 } '),
        @('(name\s*=\s*"TrackButton"\s*quadTextureSprite\s*=\s*"yearslider_background"\s*position\s*=\s*)\{[^}]*\}', '${1}{ x = 23 y = 3 } size = { x = 156 y = 11 }'),
        @('(name\s*=\s*"TrackButton"\s*quadTextureSprite\s*=\s*")yearslider_background', '${1}slider_background'),
        @('(name\s*=\s*"SliderButton"\s*quadTextureSprite\s*=\s*"GFX_scroll_drager_blue"[\s\S]{0,180}?position\s*=\s*)\{[^}]*\}', '${1}{ x = 7 y = 2 } size = { x = 21 y = 14 }')
    )

    $env:GODOT_EDITOR_CUSTOM_FEATURES = 'augustus_optimized'
    $env:AUGUSTUS_TEST_EU4_DIR = $source
    $env:AUGUSTUS_TEST_EU4_LAYOUT_VARIANT = $variant
    $env:APPDATA = "$scratch/appdata"
    $output = & $Godot --headless --path $project --script 'res://tests/province_economy_layout_smoke.gd' 2>&1
    $output | ForEach-Object { Write-Output "$_" }
    exit [int]($LASTEXITCODE -ne 0 -or $output -match 'SCRIPT ERROR:' -or $output -notcontains '[PROVINCE_ECONOMY_LAYOUT] PASS')
} finally {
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

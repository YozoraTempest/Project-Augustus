# SPDX-License-Identifier: GPL-3.0-only
param(
    [Parameter(Mandatory)][string]$Eu4Directory,
    [string]$Godot = (Join-Path $PSScriptRoot '../../target/tools/godot/Godot_v4.7.2-stable_win64_console.exe')
)

$ErrorActionPreference = 'Stop'
$project = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$source = (Resolve-Path -LiteralPath $Eu4Directory).Path
$scratchParent = [IO.Path]::GetFullPath((Join-Path $project '../target/tmp'))
$scratch = Join-Path $scratchParent ('frontend-layout-' + [Guid]::NewGuid().ToString('N'))
$variant = Join-Path $scratch 'variant'
$encoding = [Text.Encoding]::GetEncoding(28591)

function Edit-Layout($File, $Edits) {
    $text = $encoding.GetString([IO.File]::ReadAllBytes((Join-Path $source "interface/$File")))
    foreach ($edit in $Edits) {
        $pattern, $replacement = $edit
        if ([regex]::Matches($text, $pattern).Count -ne 1) { throw "Expected one declaration in ${File}: $pattern" }
        $text = [regex]::Replace($text, $pattern, $replacement)
    }
    [IO.File]::WriteAllBytes((Join-Path $variant "interface/$File"), $encoding.GetBytes($text))
}

try {
    New-Item -ItemType Directory -Path "$variant/interface", "$scratch/appdata" -Force | Out-Null
    Copy-Item -Path "$source/interface/*.gfx", "$source/interface/eu3dialog.gui" -Destination "$variant/interface"
    foreach ($folder in @('gfx', 'localisation')) {
        New-Item -ItemType Junction -Path "$variant/$folder" -Target "$source/$folder" | Out-Null
    }
    Edit-Layout 'frontend.gui' @(
        @('(name\s*=\s*"settings_button"\s*position\s*=\s*\{\s*x\s*=\s*)553', '${1}526'),
        @('(name\s*=\s*"tooltip_offset_small"\s*position\s*=\s*\{\s*x\s*=\s*)21', '${1}31'),
        @('(name\s*=\s*"tooltip_offset_big"\s*position\s*=\s*\{\s*x\s*=\s*)42', '${1}53')
    )
    Edit-Layout 'core.gui' @(
        @('(name\s*=\s*"ToolTip"[\s\S]*?maxWidth\s*=\s*)400', '${1}235'),
        @('(name\s*=\s*"ToolTip"[\s\S]*?borderSize\s*=\s*\{\s*x\s*=\s*)18', '${1}13')
    )
    Edit-Layout 'countrycourtview.gui' @(
        @('(name\s*=\s*"abilities_listbox"[\s\S]*?spacing\s*=\s*)2\.5', '${1}5.25'),
        @('(name\s*=\s*"abilities_listbox"[\s\S]*?borderSize\s*=\s*)\{[^}]+\}', '${1}{x = 9 y = 7}')
    )
    Edit-Layout 'unitpanel_main.gui' (,@('(name\s*=\s*"unitlist"[\s\S]*?scrollbar_side\s*=\s*LEFT\s*offset\s*=\s*)\{[^}]+\}', '${1}{x = 7 y = 23}'))
    Edit-Layout 'countrydiplomacyview.gui' @(
        @('(name\s*=\s*"topGold"[\s\S]*?position\s*=\s*\{\s*x\s*=\s*)-1', '${1}17'),
        @('(name\s*=\s*"bottomGold"[\s\S]*?position\s*=\s*\{\s*x\s*=\s*)-1', '${1}-24'),
        @('(name\s*=\s*"DeclareWarDialog"[\s\S]*?name\s*=\s*"Background"[\s\S]*?position\s*=\s*\{\s*x\s*=\s*)-12', '${1}-31')
    )
    Edit-Layout 'settings.gui' @(
        @('(name\s*=\s*"gamma_slider"[\s\S]{0,250}?size\s*=\s*\{\s*x\s*=\s*)191', '${1}208'),
        @('(name\s*=\s*"gamma_slider"[\s\S]{0,260}?position\s*=\s*\{\s*x\s*=\s*)-64', '${1}-49')
    )
    $env:GODOT_EDITOR_CUSTOM_FEATURES = 'augustus_optimized'
    $env:AUGUSTUS_TEST_EU4_DIR = $source
    $env:AUGUSTUS_TEST_EU4_LAYOUT_VARIANT = $variant
    $env:APPDATA = "$scratch/appdata"
    $listOutput = & $Godot --headless --path $project --log-file "$scratch/list.log" --script 'res://tests/stock_list_layout_smoke.gd' 2>&1
    $listOutput | ForEach-Object { Write-Output "$_" }
    if ($LASTEXITCODE -ne 0 -or $listOutput -match 'SCRIPT ERROR:' -or $listOutput -notcontains '[STOCK_LIST_LAYOUT] PASS') { exit 1 }
    $output = & $Godot --headless --path $project --log-file "$scratch/godot.log" --script 'res://tests/frontend_hud_layout_smoke.gd' 2>&1
    $output | ForEach-Object { Write-Output "$_" }
    exit [int]($LASTEXITCODE -ne 0 -or $output -match 'SCRIPT ERROR:' -or $output -notcontains '[FRONTEND_HUD_LAYOUT] PASS')
} finally {
    if (Test-Path -LiteralPath $scratch) {
        $resolved = (Resolve-Path -LiteralPath $scratch).Path
        if ([IO.Path]::GetDirectoryName($resolved) -ne $scratchParent) { throw 'The output must be inside target/tmp.' }
        foreach ($folder in @('gfx', 'localisation')) {
            $link = Join-Path $variant $folder
            if (Test-Path -LiteralPath $link) { Remove-Item -LiteralPath $link -Force }
        }
        Remove-Item -LiteralPath $resolved -Recurse -Force
    }
}

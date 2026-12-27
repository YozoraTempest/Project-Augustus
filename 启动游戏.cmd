@echo off
setlocal
cd /d "%~dp0"
set "GODOT=target\tools\godot\Godot_v4.7.2-stable_win64.exe"
set "PROFILE=release"
if /i "%~1"=="--debug" set "PROFILE=debug"
rem The Godot editor executable has the debug feature even when running the game.
set "GODOT_EDITOR_CUSTOM_FEATURES="
if "%PROFILE%"=="release" set "GODOT_EDITOR_CUSTOM_FEATURES=augustus_optimized"
set "DLL=target\%PROFILE%\augustus_godot.dll"
if not exist "%DLL%" goto missing_dll
call "apps\godot-windows\install.cmd"
if errorlevel 1 goto missing_godot
if not exist "godot\.godot\extension_list.cfg" goto import
if exist "godot\.godot\global_script_class_cache.cfg" goto ready
:import
echo Preparing the Godot project for first launch...
rem Register the extension before the first headless import, as in CI.
if not exist "godot\.godot" mkdir "godot\.godot"
if not exist "godot\.godot\extension_list.cfg" echo res://augustus.gdextension>"godot\.godot\extension_list.cfg"
"%GODOT%" --headless --path "%~dp0godot" --import
if errorlevel 1 goto import_failed
if not exist "godot\.godot\extension_list.cfg" goto import_failed
if not exist "godot\.godot\global_script_class_cache.cfg" goto import_failed
:ready
set "RENDER=--render-thread separate"
set "EU4=%AUGUSTUS_EU4_DIR%"
if not defined EU4 set "EU4=D:\Steam\steamapps\common\Europa Universalis IV"
if not exist "%EU4%\map\default.map" goto launcher
start "Project Augustus" "%GODOT%" %RENDER% --path "%~dp0godot" -- --game-dir "%EU4%"
exit /b
:launcher
start "Project Augustus" "%GODOT%" %RENDER% --path "%~dp0godot"
exit /b
:missing_godot
echo Cannot install or verify the bundled Godot. Close Godot and check the archive in apps\godot-windows.
pause
exit /b 1
:missing_dll
echo Missing "%DLL%". Run the game build script in %PROFILE% mode first.
pause
exit /b 1
:import_failed
echo Godot could not import the project. See the error above.
pause
exit /b 1

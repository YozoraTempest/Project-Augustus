@echo off
setlocal
cd /d "%~dp0..\.." || exit /b 1
set "DIR=target\tools\godot"
set "ENGINE=Godot_v4.7.2-stable_win64"
set "VERSION=4.7.2.stable.augustus_126350_cow"
call :check
if not errorlevel 1 exit /b 0

echo Installing Project Augustus Godot 4.7.2 for Windows x64...
if not exist "%DIR%\" mkdir "%DIR%"
if not exist "%DIR%\" exit /b 1
tar.exe -xf "apps\godot-windows\augustus-4.7.2-win64.zip" -C "%DIR%" || exit /b 1

:check
if not exist "%DIR%\%ENGINE%.exe" exit /b 1
if not exist "%DIR%\%ENGINE%_console.exe" exit /b 1
for /f "delims=" %%V in ('%DIR%\%ENGINE%_console.exe --version 2^>nul') do if "%%V"=="%VERSION%" exit /b 0
exit /b 1

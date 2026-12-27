@echo off
setlocal
cd /d "%~dp0"
set "PROFILE=--release"
if /i "%~1"=="--debug" set "PROFILE="
set "CARGO=cargo"
set "OFFLINE="
if exist "target\tools\cargo\bin\cargo.exe" (
    set "CARGO_HOME=%~dp0target\tools\cargo"
    set "RUSTUP_HOME=%~dp0target\tools\rustup"
    set "CARGO=%~dp0target\tools\cargo\bin\cargo.exe"
    set "OFFLINE=--offline"
)
"%CARGO%" build -p augustus-godot --locked %OFFLINE% %PROFILE% --target-dir "%~dp0target"
exit /b %ERRORLEVEL%

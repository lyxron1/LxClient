@echo off
cd /d "%~dp0"
call npm install
if errorlevel 1 goto son
call npm run tauri build
if errorlevel 1 goto son
start "" "src-tauri\target\release\bundle\nsis"
:son
pause

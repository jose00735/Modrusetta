@echo off
rem Double-click to build the installer.
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0build-installer.ps1" -InstallTools %*
pause

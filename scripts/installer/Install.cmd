@echo off
if not exist "%~dp0install.ps1" (
  echo Please extract the whole zip first, then run Install.cmd from the extracted folder.
  pause
  exit /b 1
)
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0install.ps1"
pause

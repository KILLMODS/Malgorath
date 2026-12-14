@echo off
chcp 65001 >nul
setlocal
set "VER=3.3.0"
if exist "%~dp0..\VERSION" set /p VER=<"%~dp0..\VERSION"
echo === Удаление Malgorath v%VER% для Windows ===
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0uninstall.ps1" %*
set "EXIT_CODE=%ERRORLEVEL%"
echo.
if not defined MALGORATH_NO_PAUSE pause
exit /b %EXIT_CODE%

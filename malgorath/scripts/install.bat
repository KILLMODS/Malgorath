@echo off
chcp 65001 >nul
setlocal
set "VER=3.3.0"
if exist "%~dp0..\VERSION" set /p VER=<"%~dp0..\VERSION"
echo === Установщик Malgorath v%VER% для Windows ===
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0install.ps1" %*
set "EXIT_CODE=%ERRORLEVEL%"
echo.
if not "%EXIT_CODE%"=="0" (
    echo [ОШИБКА] Установка завершилась с кодом %EXIT_CODE%. Подробности в install.log.
) else (
    echo Установка Malgorath v%VER% успешно завершена.
)
if not defined MALGORATH_NO_PAUSE pause
exit /b %EXIT_CODE%

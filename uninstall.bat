@echo off
chcp 65001 >nul
setlocal EnableExtensions

set "MALGORATH_VERSION=3.3.0"
set "MALGORATH_SELF=%~f0"
set "MALGORATH_ROOT=%~dp0"
if "%MALGORATH_ROOT:~-1%"=="\" set "MALGORATH_ROOT=%MALGORATH_ROOT:~0,-1%"
if exist "%MALGORATH_ROOT%\VERSION" (
    set /p MALGORATH_VERSION=<"%MALGORATH_ROOT%\VERSION"
) else if exist "%MALGORATH_ROOT%\malgorath\VERSION" (
    set /p MALGORATH_VERSION=<"%MALGORATH_ROOT%\malgorath\VERSION"
)
set "MALGORATH_ARGS=%*"

echo === Полное удаление Malgorath v%MALGORATH_VERSION% ===

where powershell.exe >nul 2>&1
if errorlevel 1 (
    echo [ERR-PS] PowerShell не найден в системе.
    echo Что делать: запустите удаление через PowerShell или удалите папку %%LOCALAPPDATA%%\Malgorath вручную.
    if not defined MALGORATH_NO_PAUSE pause
    exit /b 1
)

powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "$utf8=[System.Text.UTF8Encoding]::new($false); $raw=[System.IO.File]::ReadAllText($env:MALGORATH_SELF, $utf8); $mark='# ===MALGORATH_PS_BEGIN==='; $pos=$raw.IndexOf($mark); if($pos -lt 0){Write-Host '[ERR-BAT] Встроенный сценарий удаления не найден.' -ForegroundColor Red; exit 2}; $code=$raw.Substring($pos + $mark.Length); $tmp=Join-Path ([System.IO.Path]::GetTempPath()) ('mlg_uninstall_'+[guid]::NewGuid().ToString('N').Substring(0,8)+'.ps1'); [System.IO.File]::WriteAllText($tmp, $code, [System.Text.UTF8Encoding]::new($true)); try { if ([string]::IsNullOrWhiteSpace($env:MALGORATH_ARGS)) { & $tmp } else { Invoke-Expression ('& ' + [char]34 + $tmp + [char]34 + ' ' + $env:MALGORATH_ARGS) }; exit $LASTEXITCODE } finally { Remove-Item -LiteralPath $tmp -Force -ErrorAction SilentlyContinue }"
set "EXIT_CODE=%ERRORLEVEL%"

echo.
if not "%EXIT_CODE%"=="0" (
    echo [ОШИБКА] Удаление завершилось с кодом %EXIT_CODE%.
) else (
    echo Удаление Malgorath завершено.
)
if not defined MALGORATH_NO_PAUSE pause
exit /b %EXIT_CODE%

# ===MALGORATH_PS_BEGIN===
param(
    [string]$InstallRoot = "",
    [switch]$Yes
)

$ErrorActionPreference = "Stop"
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
[Console]::InputEncoding = [System.Text.Encoding]::UTF8

Write-Host "=== Полное удаление Malgorath (Windows) ===" -ForegroundColor Cyan

if (-not $Yes) {
    $ans = Read-Host "Вы уверены, что хотите удалить Malgorath, PATH, ассоциации .mlg и расширения IDE? [Д/Н]"
    if ($ans -notmatch "^[ДдYy]") {
        Write-Host "Удаление отменено пользователем." -ForegroundColor Yellow
        exit 0
    }
}

$Candidates = if ([string]::IsNullOrWhiteSpace($InstallRoot)) {
    @(
        (Join-Path $env:LOCALAPPDATA "Malgorath"),
        "C:\Malgorath",
        "D:\Malgorath"
    )
} else {
    @($InstallRoot)
}

foreach ($Dir in $Candidates) {
    if (Test-Path $Dir) {
        $BinDir = Join-Path $Dir "bin"
        $UserPath = [Environment]::GetEnvironmentVariable("Path", "User")
        if (-not [string]::IsNullOrWhiteSpace($UserPath)) {
            $Filtered = ($UserPath.Split(';') | Where-Object { $_ -ne "" -and $_ -ne $BinDir }) -join ";"
            [Environment]::SetEnvironmentVariable("Path", $Filtered, "User")
        }
        try {
            Remove-Item -Path $Dir -Recurse -Force
            Write-Host "Удалён каталог: $Dir" -ForegroundColor Green
        } catch {
            Write-Host "[ОШИБКА] Не удалось полностью удалить ${Dir}: $_" -ForegroundColor Red
            Write-Host "Подсказка: закройте VS Code / терминалы и повторите uninstall.bat." -ForegroundColor Yellow
        }
    }
}

$RegKeys = @(
    "HKCU:\Software\Classes\.mlg",
    "HKCU:\Software\Classes\Malgorath.SourceFile",
    "HKCU:\Software\Classes\MalgorathFile"
)
foreach ($Key in $RegKeys) {
    if (Test-Path $Key) {
        Remove-Item -Path $Key -Recurse -Force -ErrorAction SilentlyContinue
        Write-Host "Удалена запись реестра: $Key" -ForegroundColor Green
    }
}

if (Get-Command code -ErrorAction SilentlyContinue) {
    $out = & code --uninstall-extension malgorath-lang.malgorath-language 2>&1
    $out | ForEach-Object { Write-Host "  $_" }
}

$VsCodeExtPattern = Join-Path $env:USERPROFILE ".vscode\extensions\malgorath-lang.malgorath-language-*"
foreach ($ExtDir in (Get-Item -Path $VsCodeExtPattern -ErrorAction SilentlyContinue)) {
    Remove-Item -Path $ExtDir.FullName -Recurse -Force -ErrorAction SilentlyContinue
    Write-Host "Удалена папка расширения VS Code: $($ExtDir.FullName)" -ForegroundColor Green
}

$VsInstallerCandidates = @(
    "${env:ProgramFiles}\Microsoft Visual Studio\2022\Community\Common7\IDE\VSIXInstaller.exe",
    "${env:ProgramFiles}\Microsoft Visual Studio\2022\Professional\Common7\IDE\VSIXInstaller.exe",
    "${env:ProgramFiles}\Microsoft Visual Studio\2022\Enterprise\Common7\IDE\VSIXInstaller.exe"
)
$VsInstaller = $VsInstallerCandidates | Where-Object { Test-Path $_ } | Select-Object -First 1
if ($VsInstaller) {
    $p = Start-Process -FilePath $VsInstaller -ArgumentList "/quiet /uninstall:Malgorath.VSIX.8f1c9a20-4b3e-4e89-9a01-7c6d4e5a3000" -Wait -PassThru
    if ($p.ExitCode -eq 0) {
        Write-Host "Удалено расширение Visual Studio." -ForegroundColor Green
    }
}

Write-Host "Удаление Malgorath завершено." -ForegroundColor Green

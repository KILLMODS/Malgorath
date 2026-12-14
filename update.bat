@echo off
chcp 65001 >nul
setlocal EnableExtensions

set "MALGORATH_REPO=https://github.com/Malgorath-Lang/malgorath"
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

echo === Обновление Malgorath v%MALGORATH_VERSION% ===

where powershell.exe >nul 2>&1
if errorlevel 1 (
    echo [ERR-PS] PowerShell не найден в системе.
    echo Что делать: установите Windows PowerShell 5.1 или PowerShell 7 и повторите запуск.
    if not defined MALGORATH_NO_PAUSE pause
    exit /b 1
)

powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "$utf8=[System.Text.UTF8Encoding]::new($false); $raw=[System.IO.File]::ReadAllText($env:MALGORATH_SELF, $utf8); $mark='# ===MALGORATH_PS_BEGIN==='; $pos=$raw.IndexOf($mark); if($pos -lt 0){Write-Host '[ERR-BAT] Встроенный сценарий обновления не найден.' -ForegroundColor Red; exit 2}; $code=$raw.Substring($pos + $mark.Length); $tmp=Join-Path ([System.IO.Path]::GetTempPath()) ('mlg_update_'+[guid]::NewGuid().ToString('N').Substring(0,8)+'.ps1'); [System.IO.File]::WriteAllText($tmp, $code, [System.Text.UTF8Encoding]::new($true)); try { if ([string]::IsNullOrWhiteSpace($env:MALGORATH_ARGS)) { & $tmp } else { Invoke-Expression ('& ' + [char]34 + $tmp + [char]34 + ' ' + $env:MALGORATH_ARGS) }; exit $LASTEXITCODE } finally { Remove-Item -LiteralPath $tmp -Force -ErrorAction SilentlyContinue }"
set "EXIT_CODE=%ERRORLEVEL%"

echo.
if not "%EXIT_CODE%"=="0" (
    echo [ОШИБКА] Обновление завершилось с кодом %EXIT_CODE%. Проверьте install.log.
)
if not defined MALGORATH_NO_PAUSE pause
exit /b %EXIT_CODE%

# ===MALGORATH_PS_BEGIN===
param(
    [string]$RepoUrl = $(if ($env:MALGORATH_REPO) { $env:MALGORATH_REPO } else { "https://github.com/Malgorath-Lang/malgorath" }),
    [string]$TargetVersion = $(if ($env:MALGORATH_VERSION) { $env:MALGORATH_VERSION.Trim() } else { "3.3.0" }),
    [string]$WorkspaceRoot = $(if ($env:MALGORATH_ROOT) { $env:MALGORATH_ROOT } else { (Get-Location).Path })
)

$ErrorActionPreference = "Stop"
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
[Console]::InputEncoding = [System.Text.Encoding]::UTF8
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$RepoProjectDir = if (Test-Path (Join-Path $WorkspaceRoot "Cargo.toml")) {
    $WorkspaceRoot
} elseif (Test-Path (Join-Path $WorkspaceRoot "malgorath\Cargo.toml")) {
    Join-Path $WorkspaceRoot "malgorath"
} else {
    $WorkspaceRoot
}

$VerFile = Join-Path $RepoProjectDir "VERSION"
if (Test-Path $VerFile) {
    $v = (Get-Content -Path $VerFile -Raw -Encoding UTF8).Trim()
    if (-not [string]::IsNullOrWhiteSpace($v)) { $TargetVersion = $v }
}

Write-Host "=== Обновление Malgorath ===" -ForegroundColor Cyan

$InstallRoots = @(
    (Join-Path $env:LOCALAPPDATA "Malgorath"),
    "C:\Malgorath",
    "D:\Malgorath"
)
$CurrentRoot = $InstallRoots | Where-Object { Test-Path (Join-Path $_ "bin\malgo-raf.exe") } | Select-Object -First 1

$LocalInstallScript = @(
    (Join-Path $WorkspaceRoot "malgorath\scripts\install.ps1"),
    (Join-Path $WorkspaceRoot "scripts\install.ps1")
) | Where-Object { Test-Path $_ } | Select-Object -First 1

if (-not $CurrentRoot) {
    Write-Host "Установленный Malgorath не найден. Запускаю первичную установку v$TargetVersion..." -ForegroundColor Yellow
    if ($LocalInstallScript) {
        & $LocalInstallScript -RepoUrl $RepoUrl -Version $TargetVersion -WorkspaceRoot $WorkspaceRoot
        exit $LASTEXITCODE
    }
    $RootBat = Join-Path $WorkspaceRoot "install.bat"
    if (Test-Path $RootBat) {
        $env:MALGORATH_NO_PAUSE = "1"
        & cmd.exe /c "`"$RootBat`""
        exit $LASTEXITCODE
    }
    Write-Host "ИТОГ: ошибка. Установленная копия не найдена, а рядом нет install.bat. Скачайте install.bat и запустите его." -ForegroundColor Red
    exit 1
}

$BinDir = Join-Path $CurrentRoot "bin"
$InstalledExe = Join-Path $BinDir "malgo-raf.exe"
$VerOut = & $InstalledExe --version 2>&1 | Out-String
$InstalledVersion = if ($VerOut -match "(\d+\.\d+\.\d+)") { $Matches[1] } else { "0.0.0" }

$LatestRemoteVersion = $null
try {
    $resp = Invoke-WebRequest -Uri ($RepoUrl.TrimEnd('/') + "/releases/latest") -MaximumRedirection 0 -UseBasicParsing -ErrorAction SilentlyContinue
} catch {
    if ($_.Exception.Response -and $_.Exception.Response.Headers["Location"] -match "v?(\d+\.\d+\.\d+)") {
        $LatestRemoteVersion = $Matches[1]
    }
}

Write-Host "Установленная версия : $InstalledVersion ($CurrentRoot)" -ForegroundColor Gray
Write-Host "Версия в проекте     : $TargetVersion" -ForegroundColor Gray
if ($LatestRemoteVersion) {
    Write-Host "Последний релиз      : $LatestRemoteVersion" -ForegroundColor Gray
    if ([version]$LatestRemoteVersion -gt [version]$TargetVersion) {
        $TargetVersion = $LatestRemoteVersion
    }
}

$RequiredFiles = @(
    (Join-Path $BinDir "malgo-raf.exe"),
    (Join-Path $BinDir "mlg.exe"),
    (Join-Path $BinDir "malgorath-lsp.exe"),
    (Join-Path $CurrentRoot "libraries\manifest.toml"),
    (Join-Path $CurrentRoot "libraries\specs\Time.mlg"),
    (Join-Path $CurrentRoot "libraries\specs\OS.mlg"),
    (Join-Path $CurrentRoot "docs\MANUAL_RU.md"),
    (Join-Path $CurrentRoot "docs\manual\00_TOC.md")
)
$Missing = $RequiredFiles | Where-Object { -not (Test-Path $_) }

$OutdatedLocal = $false
if (Test-Path (Join-Path $RepoProjectDir "engine\src\main.rs")) {
    $srcFiles = Get-ChildItem -Path (Join-Path $RepoProjectDir "engine\src") -Recurse -File -ErrorAction SilentlyContinue
    $newestSrc = ($srcFiles | Sort-Object LastWriteTimeUtc -Descending | Select-Object -First 1)
    $binTime = (Get-Item $InstalledExe).LastWriteTimeUtc
    if ($newestSrc -and ($newestSrc.LastWriteTimeUtc -gt $binTime)) {
        $OutdatedLocal = $true
    }
}

$MismatchFiles = @()
if (Test-Path (Join-Path $RepoProjectDir "libraries\manifest.toml")) {
    $installedManifest = Join-Path $CurrentRoot "libraries\manifest.toml"
    $localManifest = Join-Path $RepoProjectDir "libraries\manifest.toml"
    if ((Test-Path $installedManifest) -and ((Get-FileHash $installedManifest -Algorithm SHA256).Hash -ne (Get-FileHash $localManifest -Algorithm SHA256).Hash)) {
        $MismatchFiles += "libraries\manifest.toml"
    }
}

if (($InstalledVersion -eq $TargetVersion) -and ($Missing.Count -eq 0) -and (-not $OutdatedLocal) -and ($MismatchFiles.Count -eq 0)) {
    Write-Host "ИТОГ: уже последняя версия ($InstalledVersion), все ключевые файлы совпадают." -ForegroundColor Green
    exit 0
}

if ($Missing.Count -gt 0) {
    Write-Host "Не хватает файлов: $($Missing -join ', ')" -ForegroundColor Yellow
}
if ($MismatchFiles.Count -gt 0) {
    Write-Host "Файлы не совпадают с проектом: $($MismatchFiles -join ', ')" -ForegroundColor Yellow
}
if ($OutdatedLocal) {
    Write-Host "Исходники обновились, требуется пересборка/обновление." -ForegroundColor Yellow
}

if ($LocalInstallScript) {
    & $LocalInstallScript -RepoUrl $RepoUrl -Version $TargetVersion -CustomDir $CurrentRoot -WorkspaceRoot $WorkspaceRoot
    if ($LASTEXITCODE -ne 0) {
        Write-Host "ИТОГ: ошибка при обновлении (код $LASTEXITCODE). Откройте install.log и проверьте причину." -ForegroundColor Red
        exit $LASTEXITCODE
    }
    Write-Host "ИТОГ: обновлено с $InstalledVersion до $TargetVersion." -ForegroundColor Green
    exit 0
}

$Is64BitOs = [Environment]::Is64BitOperatingSystem
$AssetArch = if ($Is64BitOs) { "windows-x64" } else { "windows-x86" }
$CleanRepo = $RepoUrl.TrimEnd('/')
$ArchiveName = "malgorath-v$TargetVersion-$AssetArch.zip"
$ArchiveUrl = "$CleanRepo/releases/latest/download/$ArchiveName"
$TmpDir = Join-Path $env:TEMP ("malgorath_upd_" + [guid]::NewGuid().ToString("N").Substring(0, 8))
New-Item -ItemType Directory -Force -Path $TmpDir | Out-Null
try {
    $ZipPath = Join-Path $TmpDir $ArchiveName
    Write-Host "Скачивание обновления $ArchiveUrl..." -ForegroundColor Gray
    Invoke-WebRequest -Uri $ArchiveUrl -OutFile $ZipPath -UseBasicParsing -TimeoutSec 60
    $ExtractDir = Join-Path $TmpDir "extracted"
    Expand-Archive -Path $ZipPath -DestinationPath $ExtractDir -Force
    $Inner = Get-ChildItem -Path $ExtractDir -Directory | Select-Object -First 1
    $Payload = if ($Inner -and (Test-Path (Join-Path $Inner.FullName "bin\malgo-raf.exe"))) { $Inner.FullName } else { $ExtractDir }
    Copy-Item (Join-Path $Payload "bin\*") $BinDir -Force
    foreach ($sub in @("assets", "libraries", "examples", "docs", "ide")) {
        $src = Join-Path $Payload $sub
        if (Test-Path $src) {
            Copy-Item (Join-Path $src "*") (Join-Path $CurrentRoot $sub) -Recurse -Force
        }
    }
    $TargetVersion | Set-Content -Path (Join-Path $CurrentRoot "VERSION") -Encoding UTF8
    & (Join-Path $BinDir "malgo-raf.exe") --doctor
    if ($LASTEXITCODE -ne 0) {
        Write-Host "ИТОГ: ошибка самодиагностики после обновления." -ForegroundColor Red
        exit 1
    }
    Write-Host "ИТОГ: обновлено с $InstalledVersion до $TargetVersion." -ForegroundColor Green
    exit 0
} catch {
    Write-Host "ИТОГ: ошибка обновления ($_). Проверьте интернет и MALGORATH_REPO или скачайте полный архив репозитория." -ForegroundColor Red
    exit 1
} finally {
    Remove-Item -Path $TmpDir -Recurse -Force -ErrorAction SilentlyContinue
}

param(
    [string]$RepoUrl = "https://github.com/Malgorath-Lang/malgorath",
    [string]$TargetVersion = "",
    [string]$WorkspaceRoot = ""
)

$ErrorActionPreference = "Stop"
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
[Console]::InputEncoding = [System.Text.Encoding]::UTF8
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

if ([string]::IsNullOrWhiteSpace($WorkspaceRoot)) {
    $ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
    $WorkspaceRoot = Split-Path -Parent $ScriptDir
}

$RepoProjectDir = if (Test-Path (Join-Path $WorkspaceRoot "Cargo.toml")) {
    $WorkspaceRoot
} elseif (Test-Path (Join-Path $WorkspaceRoot "malgorath\Cargo.toml")) {
    Join-Path $WorkspaceRoot "malgorath"
} else {
    $WorkspaceRoot
}

if ([string]::IsNullOrWhiteSpace($TargetVersion)) {
    $VerPath = Join-Path $RepoProjectDir "VERSION"
    if (Test-Path $VerPath) {
        $TargetVersion = (Get-Content -Path $VerPath -Raw -Encoding UTF8).Trim()
    }
    if ([string]::IsNullOrWhiteSpace($TargetVersion)) { $TargetVersion = "3.3.0" }
}

Write-Host "=== Обновление Malgorath ===" -ForegroundColor Cyan

$InstallRoots = @(
    (Join-Path $env:LOCALAPPDATA "Malgorath"),
    "C:\Malgorath",
    "D:\Malgorath"
)
$CurrentRoot = $InstallRoots | Where-Object { Test-Path (Join-Path $_ "bin\malgo-raf.exe") } | Select-Object -First 1

if (-not $CurrentRoot) {
    Write-Host "Установленный Malgorath не найден. Запускаю полную установку v$TargetVersion..." -ForegroundColor Yellow
    $InstallScript = Join-Path (Split-Path -Parent $MyInvocation.MyCommand.Path) "install.ps1"
    if (Test-Path $InstallScript) {
        & $InstallScript -RepoUrl $RepoUrl -Version $TargetVersion -WorkspaceRoot $WorkspaceRoot
        exit $LASTEXITCODE
    }
    Write-Host "[ERR-UPD-01] Не найден install.ps1 для первичной установки. Запустите install.bat." -ForegroundColor Red
    exit 1
}

$BinDir = Join-Path $CurrentRoot "bin"
$InstalledExe = Join-Path $BinDir "malgo-raf.exe"
$VerOut = & $InstalledExe --version 2>&1 | Out-String
$InstalledVersion = if ($VerOut -match "(\d+\.\d+\.\d+)") { $Matches[1] } else { "0.0.0" }

$LatestRemoteVersion = $null
try {
    $null = Invoke-WebRequest -Uri ($RepoUrl.TrimEnd('/') + "/releases/latest") -MaximumRedirection 0 -UseBasicParsing -ErrorAction SilentlyContinue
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
    (Join-Path $CurrentRoot "docs\MANUAL_RU.md")
)
$Missing = $RequiredFiles | Where-Object { -not (Test-Path $_) }

$OutdatedLocal = $false
if (Test-Path (Join-Path $RepoProjectDir "engine\src\main.rs")) {
    $srcTime = (Get-Item (Join-Path $RepoProjectDir "engine\src\main.rs")).LastWriteTimeUtc
    $binTime = (Get-Item $InstalledExe).LastWriteTimeUtc
    if ($srcTime -gt $binTime) {
        $OutdatedLocal = $true
    }
}

if (($InstalledVersion -eq $TargetVersion) -and ($Missing.Count -eq 0) -and (-not $OutdatedLocal)) {
    Write-Host "ИТОГ: уже последняя версия ($InstalledVersion), все ключевые файлы на месте." -ForegroundColor Green
    exit 0
}

if ($Missing.Count -gt 0) {
    Write-Host "Обнаружены недостающие файлы: $($Missing -join ', ')" -ForegroundColor Yellow
} elseif ($OutdatedLocal) {
    Write-Host "Исходники новее установленных файлов, требуется обновление." -ForegroundColor Yellow
} else {
    Write-Host "Доступна новая версия $TargetVersion (установлена $InstalledVersion)." -ForegroundColor Yellow
}

$InstallScriptPath = Join-Path (Split-Path -Parent $MyInvocation.MyCommand.Path) "install.ps1"
if (Test-Path $InstallScriptPath) {
    & $InstallScriptPath -RepoUrl $RepoUrl -Version $TargetVersion -CustomDir $CurrentRoot -WorkspaceRoot $WorkspaceRoot
    if ($LASTEXITCODE -ne 0) {
        Write-Host "ИТОГ: ошибка при обновлении (код $LASTEXITCODE). Проверьте install.log." -ForegroundColor Red
        exit $LASTEXITCODE
    }
    Write-Host "ИТОГ: обновлено с $InstalledVersion до $TargetVersion." -ForegroundColor Green
    exit 0
} else {
    Write-Host "ИТОГ: ошибка, скрипт install.ps1 не найден. Скачайте и запустите install.bat." -ForegroundColor Red
    exit 1
}

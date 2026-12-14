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
    & code --uninstall-extension malgorath-lang.malgorath-language 2>&1 | Out-Host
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

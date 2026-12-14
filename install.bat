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

echo === Установка Malgorath v%MALGORATH_VERSION% ===

where powershell.exe >nul 2>&1
if errorlevel 1 (
    echo [ERR-PS] PowerShell не найден в системе.
    echo Что делать: установите Windows PowerShell 5.1 или PowerShell 7 и запустите снова.
    if not defined MALGORATH_NO_PAUSE pause
    exit /b 1
)

powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "$utf8=[System.Text.UTF8Encoding]::new($false); $raw=[System.IO.File]::ReadAllText($env:MALGORATH_SELF, $utf8); $mark='# ===MALGORATH_PS_BEGIN==='; $pos=$raw.IndexOf($mark); if($pos -lt 0){Write-Host '[ERR-BAT] Встроенный сценарий установки не найден.' -ForegroundColor Red; exit 2}; $code=$raw.Substring($pos + $mark.Length); $tmp=Join-Path ([System.IO.Path]::GetTempPath()) ('mlg_install_'+[guid]::NewGuid().ToString('N').Substring(0,8)+'.ps1'); [System.IO.File]::WriteAllText($tmp, $code, [System.Text.UTF8Encoding]::new($true)); try { if ([string]::IsNullOrWhiteSpace($env:MALGORATH_ARGS)) { & $tmp } else { Invoke-Expression ('& ' + [char]34 + $tmp + [char]34 + ' ' + $env:MALGORATH_ARGS) }; exit $LASTEXITCODE } finally { Remove-Item -LiteralPath $tmp -Force -ErrorAction SilentlyContinue }"
set "EXIT_CODE=%ERRORLEVEL%"

echo.
if not "%EXIT_CODE%"=="0" (
    echo [ОШИБКА] Установка завершилась с кодом %EXIT_CODE%. Подробности смотрите в файле install.log.
) else (
    echo Установка Malgorath v%MALGORATH_VERSION% завершена успешно.
)
if not defined MALGORATH_NO_PAUSE pause
exit /b %EXIT_CODE%

# ===MALGORATH_PS_BEGIN===
param(
    [string]$RepoUrl = $(if ($env:MALGORATH_REPO) { $env:MALGORATH_REPO } else { "https://github.com/Malgorath-Lang/malgorath" }),
    [string]$Version = $(if ($env:MALGORATH_VERSION) { $env:MALGORATH_VERSION.Trim() } else { "3.3.0" }),
    [ValidateSet("Local", "C", "D")]
    [string]$Target = "Local",
    [string]$CustomDir = "",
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

$VerCandidate = Join-Path $RepoProjectDir "VERSION"
if (Test-Path $VerCandidate) {
    $vtxt = (Get-Content -Path $VerCandidate -Raw -Encoding UTF8).Trim()
    if (-not [string]::IsNullOrWhiteSpace($vtxt)) { $Version = $vtxt }
}

$LogFile = Join-Path (Get-Location).Path "install.log"
try {
    "" | Set-Content -Path $LogFile -Encoding UTF8
} catch {
    $LogFile = Join-Path $env:TEMP "malgorath-install.log"
    "" | Set-Content -Path $LogFile -Encoding UTF8
}

function Write-Log {
    param([string]$Message, [string]$Color = "Gray")
    $ts = Get-Date -Format "yyyy-MM-dd HH:mm:ss"
    $line = "[$ts] $Message"
    Add-Content -Path $LogFile -Value $line -Encoding UTF8
    Write-Host $Message -ForegroundColor $Color
}

function Fail-Install {
    param([string]$Code, [string]$Title, [string]$Hint)
    Write-Log "[$Code] ОШИБКА: $Title" "Red"
    Write-Log "Что делать: $Hint" "Yellow"
    Write-Log "Журнал установки сохранён: $LogFile" "DarkGray"
    exit 1
}

function Verify-Sha256 {
    param([string]$FilePath, [string]$SumsPath, [string]$ExpectedFileName)
    if (-not (Test-Path $SumsPath)) {
        Write-Log "Предупреждение: файл SHA256SUMS.txt не найден, проверка хеша пропущена." "Yellow"
        return $true
    }
    $lines = Get-Content -Path $SumsPath -Encoding UTF8
    $expectedHash = $null
    foreach ($ln in $lines) {
        if ($ln -match "^\s*([0-9a-fA-F]{64})\s+\*?(.+)$") {
            $hashVal = $Matches[1].ToLowerInvariant()
            $nameVal = Split-Path -Leaf $Matches[2].Trim()
            if ($nameVal -eq $ExpectedFileName) {
                $expectedHash = $hashVal
                break
            }
        }
    }
    if (-not $expectedHash) {
        Write-Log "Предупреждение: запись для $ExpectedFileName отсутствует в SHA256SUMS.txt." "Yellow"
        return $true
    }
    $actualHash = (Get-FileHash -Path $FilePath -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($actualHash -ne $expectedHash) {
        Write-Log "ОШИБКА SHA256 для ${ExpectedFileName}: ожидалось $expectedHash, получено $actualHash" "Red"
        return $false
    }
    Write-Log "Контрольная сумма SHA256 подтверждена: $ExpectedFileName" "Green"
    return $true
}

Write-Log "=== Установщик Malgorath v$Version для Windows ===" "Cyan"

$OsArch = [System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
$Is64BitOs = [Environment]::Is64BitOperatingSystem
$AssetArch = if ($Is64BitOs) { "windows-x64" } else { "windows-x86" }
Write-Log "[1/7] ОС: Windows, 64-бит: $Is64BitOs, архитектура: $OsArch ($AssetArch)" "White"

if (-not [string]::IsNullOrWhiteSpace($CustomDir)) {
    $InstallRoot = $CustomDir
} elseif ($Target -eq "C") {
    $InstallRoot = "C:\Malgorath"
} elseif ($Target -eq "D") {
    $InstallRoot = "D:\Malgorath"
} else {
    $InstallRoot = Join-Path $env:LOCALAPPDATA "Malgorath"
}

$NeedsAdmin = ($Target -eq "C" -or $Target -eq "D")
if ($NeedsAdmin) {
    $Identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $Principal = New-Object Security.Principal.WindowsPrincipal($Identity)
    if (-not $Principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
        Fail-Install "ERR-PERM" "Недостаточно прав для записи в $InstallRoot." "Запустите командную строку от имени администратора или устанавливайте без параметров в папку пользователя."
    }
}

$BinDir = Join-Path $InstallRoot "bin"
$ExistingExe = Join-Path $BinDir "malgo-raf.exe"
$OldInstalledVersion = $null
if (Test-Path $ExistingExe) {
    try {
        $vOut = & $ExistingExe --version 2>&1 | Out-String
        if ($vOut -match "(\d+\.\d+\.\d+)") { $OldInstalledVersion = $Matches[1] }
    } catch {}
}
if ($OldInstalledVersion) {
    Write-Log "Обнаружена установленная копия в ${InstallRoot}: v$OldInstalledVersion -> будет заменена на v$Version." "Yellow"
}

try {
    $DriveRoot = [System.IO.Path]::GetPathRoot([System.IO.Path]::GetFullPath($InstallRoot))
    $DriveLetter = $DriveRoot.TrimEnd('\', ':')
    $PsDrive = Get-PSDrive -Name $DriveLetter -ErrorAction SilentlyContinue
    if ($PsDrive -and $PsDrive.Free -lt 524288000) {
        $FreeMb = [math]::Round($PsDrive.Free / 1MB)
        Fail-Install "ERR-DISK" "Недостаточно свободного места на диске ${DriveLetter}: (доступно $FreeMb МБ, нужно минимум 500 МБ)." "Освободите место на диске или выберите другой каталог через -CustomDir."
    }
} catch {
    Write-Log "Не удалось проверить свободное место на диске: $_" "Yellow"
}

try {
    New-Item -ItemType Directory -Force -Path $InstallRoot | Out-Null
    $ProbeFile = Join-Path $InstallRoot ".write_test"
    "ok" | Set-Content -Path $ProbeFile -Encoding UTF8
    Remove-Item -Path $ProbeFile -Force -ErrorAction SilentlyContinue
} catch {
    Fail-Install "ERR-PERM" "Нет прав на запись в каталог $InstallRoot." "Проверьте права доступа к папке или выберите каталог пользователя."
}
Write-Log "Каталог установки: $InstallRoot" "Cyan"

$AssetsDir = Join-Path $InstallRoot "assets"
$LibsDir = Join-Path $InstallRoot "libraries"
$ExamplesDir = Join-Path $InstallRoot "examples"
$DocsDir = Join-Path $InstallRoot "docs"
$IdeDir = Join-Path $InstallRoot "ide"
New-Item -ItemType Directory -Force -Path $BinDir, $AssetsDir, $LibsDir, $ExamplesDir, $DocsDir, $IdeDir | Out-Null

Write-Log "[2/7] Поиск готового релиза на $RepoUrl..." "White"
$DownloadedOk = $false
$TempWork = Join-Path $env:TEMP ("malgorath_dl_" + [guid]::NewGuid().ToString("N").Substring(0, 8))
New-Item -ItemType Directory -Force -Path $TempWork | Out-Null

$CleanRepoUrl = $RepoUrl.TrimEnd('/')
$BaseDownload = "$CleanRepoUrl/releases/latest/download"
$ArchiveName = "malgorath-v$Version-$AssetArch.zip"
$ArchiveUrl = "$BaseDownload/$ArchiveName"
$SumsUrl = "$BaseDownload/SHA256SUMS.txt"
$ArchivePath = Join-Path $TempWork $ArchiveName
$SumsPath = Join-Path $TempWork "SHA256SUMS.txt"
$VsCodeVsixName = "malgorath-language-$Version.vsix"
$VsCodeVsixPath = Join-Path $TempWork $VsCodeVsixName
$VsVsixName = "Malgorath.VSIX.vsix"
$VsVsixPath = Join-Path $TempWork $VsVsixName

try {
    try {
        Invoke-WebRequest -Uri $SumsUrl -OutFile $SumsPath -UseBasicParsing -TimeoutSec 20
    } catch {
        Write-Log "Файл SHA256SUMS.txt не загружен: $_" "Yellow"
    }

    Write-Log "Скачивание готовой сборки $ArchiveUrl..." "Gray"
    Invoke-WebRequest -Uri $ArchiveUrl -OutFile $ArchivePath -UseBasicParsing -TimeoutSec 60

    if (-not (Verify-Sha256 -FilePath $ArchivePath -SumsPath $SumsPath -ExpectedFileName $ArchiveName)) {
        Write-Log "Контрольная сумма архива не совпала. Переход к локальной сборке." "Yellow"
    } else {
        $ExtractDir = Join-Path $TempWork "extracted"
        Expand-Archive -Path $ArchivePath -DestinationPath $ExtractDir -Force
        $InnerDir = Get-ChildItem -Path $ExtractDir -Directory | Select-Object -First 1
        $PayloadRoot = if ($InnerDir -and (Test-Path (Join-Path $InnerDir.FullName "bin\malgo-raf.exe"))) {
            $InnerDir.FullName
        } else {
            $ExtractDir
        }

        if (Test-Path (Join-Path $PayloadRoot "bin\malgo-raf.exe")) {
            Copy-Item (Join-Path $PayloadRoot "bin\*") $BinDir -Force
            foreach ($sub in @("assets", "libraries", "examples", "docs", "ide")) {
                $srcSub = Join-Path $PayloadRoot $sub
                if (Test-Path $srcSub) {
                    Copy-Item (Join-Path $srcSub "*") (Join-Path $InstallRoot $sub) -Recurse -Force
                }
            }
            $DownloadedOk = $true
            Write-Log "Готовые бинарники успешно установлены из релиза." "Green"

            try {
                Invoke-WebRequest -Uri "$BaseDownload/$VsCodeVsixName" -OutFile $VsCodeVsixPath -UseBasicParsing -TimeoutSec 30
                [void](Verify-Sha256 -FilePath $VsCodeVsixPath -SumsPath $SumsPath -ExpectedFileName $VsCodeVsixName)
            } catch {
                Write-Log "Готовый VS Code .vsix не скачан отдельно: $_" "Yellow"
            }
            try {
                Invoke-WebRequest -Uri "$BaseDownload/$VsVsixName" -OutFile $VsVsixPath -UseBasicParsing -TimeoutSec 30
                [void](Verify-Sha256 -FilePath $VsVsixPath -SumsPath $SumsPath -ExpectedFileName $VsVsixName)
            } catch {
                Write-Log "Готовый Visual Studio .vsix не скачан отдельно: $_" "Yellow"
            }
        }
    }
} catch {
    Write-Log "Не удалось скачать готовый релиз ($ArchiveUrl): $_" "Yellow"
    Write-Log "Перехожу к сборке из исходников..." "Yellow"
}

if (-not $DownloadedOk) {
    $ManifestPath = Join-Path $RepoProjectDir "Cargo.toml"
    if (-not (Test-Path $ManifestPath)) {
        Fail-Install "ERR-NET" "Не удалось скачать готовый релиз и рядом не найдены исходники Malgorath (Cargo.toml)." "Проверьте интернет, переменную MALGORATH_REPO в install.bat или скачайте полный архив репозитория."
    }

    Write-Log "[3/7] Проверка Rust (cargo) для сборки из исходников..." "White"
    $CargoCmd = Get-Command cargo -ErrorAction SilentlyContinue
    if (-not $CargoCmd) {
        $DefaultCargoBin = Join-Path $env:USERPROFILE ".cargo\bin"
        if (Test-Path (Join-Path $DefaultCargoBin "cargo.exe")) {
            $env:Path = $DefaultCargoBin + ";" + $env:Path
            $CargoCmd = Get-Command cargo -ErrorAction SilentlyContinue
        }
    }

    if (-not $CargoCmd) {
        Write-Log "cargo не найден. Скачиваю и устанавливаю rustup..." "Yellow"
        $RustupUrl = if ($OsArch -eq "Arm64") {
            "https://static.rust-lang.org/rustup/dist/aarch64-pc-windows-msvc/rustup-init.exe"
        } elseif ($Is64BitOs) {
            "https://static.rust-lang.org/rustup/dist/x86_64-pc-windows-msvc/rustup-init.exe"
        } else {
            "https://static.rust-lang.org/rustup/dist/i686-pc-windows-msvc/rustup-init.exe"
        }
        $RustupTmp = Join-Path $TempWork "rustup-init.exe"
        try {
            Invoke-WebRequest -Uri $RustupUrl -OutFile $RustupTmp -UseBasicParsing -TimeoutSec 60
        } catch {
            Fail-Install "ERR-RUSTUP" "Не удалось скачать rustup-init.exe." "Проверьте интернет или установите Rust вручную с https://rustup.rs/."
        }
        $HasMsvc = $null -ne (Get-Command link.exe -ErrorAction SilentlyContinue)
        $HostToolchain = if ($HasMsvc) { "stable" } elseif ($Is64BitOs) { "stable-x86_64-pc-windows-gnu" } else { "stable-i686-pc-windows-gnu" }
        $proc = Start-Process -FilePath $RustupTmp -ArgumentList "-y --default-toolchain $HostToolchain --profile minimal" -Wait -PassThru
        if ($proc.ExitCode -ne 0) {
            Fail-Install "ERR-RUSTUP" "Установка Rust завершилась с кодом $($proc.ExitCode)." "Установите Visual Studio C++ Build Tools или MinGW."
        }
        $env:Path = (Join-Path $env:USERPROFILE ".cargo\bin") + ";" + $env:Path
        $CargoCmd = Get-Command cargo -ErrorAction SilentlyContinue
        if (-not $CargoCmd) {
            Fail-Install "ERR-RUSTUP" "Команда cargo не найдена даже после установки rustup." "Перезапустите консоль и повторите запуск install.bat."
        }
    }

    Write-Log "Сборка Malgorath v$Version в режиме Release (это может занять 1-3 минуты)..." "White"
    Push-Location $RepoProjectDir
    try {
        $buildOutput = & cargo build --release --workspace 2>&1
        $buildOutput | ForEach-Object { Add-Content -Path $LogFile -Value $_ -Encoding UTF8 }
        if ($LASTEXITCODE -ne 0) {
            Fail-Install "ERR-BUILD" "Сборка cargo build --release завершилась ошибкой (код $LASTEXITCODE)." "Откройте $LogFile. Убедитесь, что установлены C++ Build Tools (MSVC) или MinGW."
        }
    } finally {
        Pop-Location
    }

    $ReleaseDir = Join-Path $RepoProjectDir "target\release"
    foreach ($exe in @("malgo-raf.exe", "mlg.exe", "malgorath-lsp.exe")) {
        $src = Join-Path $ReleaseDir $exe
        if (-not (Test-Path $src)) {
            Fail-Install "ERR-BIN" "Собранный файл $exe не найден." "Откройте $LogFile и проверьте ошибки сборки."
        }
        Copy-Item $src (Join-Path $BinDir $exe) -Force
    }
    foreach ($sub in @("assets", "libraries", "examples", "docs", "ide")) {
        $srcSub = Join-Path $RepoProjectDir $sub
        if (Test-Path $srcSub) {
            Copy-Item (Join-Path $srcSub "*") (Join-Path $InstallRoot $sub) -Recurse -Force
        }
    }
    Write-Log "Локальная сборка и копирование файлов завершены." "Green"
} else {
    Write-Log "[3/7] Локальная сборка не требуется (использован готовый релиз)." "Gray"
}

$VersionFile = Join-Path $InstallRoot "VERSION"
$Version | Set-Content -Path $VersionFile -Encoding UTF8

Write-Log "[4/7] Настройка переменной среды PATH и проверка старых копий..." "White"
$UserPath = [Environment]::GetEnvironmentVariable("Path", "User")
$MachinePath = [Environment]::GetEnvironmentVariable("Path", "Machine")
$CombinedSearch = @()
if (-not [string]::IsNullOrWhiteSpace($MachinePath)) { $CombinedSearch += $MachinePath.Split(";") }
if (-not [string]::IsNullOrWhiteSpace($UserPath)) { $CombinedSearch += $UserPath.Split(";") }

foreach ($dir in $CombinedSearch) {
    $d = $dir.Trim().TrimEnd('\')
    if ([string]::IsNullOrWhiteSpace($d)) { continue }
    if ($d.Equals($BinDir.TrimEnd('\'), [System.StringComparison]::OrdinalIgnoreCase)) { continue }
    $cand = Join-Path $d "malgo-raf.exe"
    if (Test-Path $cand) {
        $oldVer = "неизвестна"
        try {
            $out = & $cand --version 2>&1 | Out-String
            if ($out -match "(\d+\.\d+\.\d+)") { $oldVer = $Matches[1] }
        } catch {}
        Write-Log "Обнаружена конфликтующая копия в PATH: $cand (версия $oldVer)." "Yellow"
        if ($d.StartsWith($env:USERPROFILE, [System.StringComparison]::OrdinalIgnoreCase) -or $d.StartsWith($env:LOCALAPPDATA, [System.StringComparison]::OrdinalIgnoreCase)) {
            try {
                Remove-Item -Path $cand -Force -ErrorAction SilentlyContinue
                foreach ($extraExe in @("mlg.exe", "malgorath-lsp.exe")) {
                    $extraCand = Join-Path $d $extraExe
                    if (Test-Path $extraCand) { Remove-Item -Path $extraCand -Force -ErrorAction SilentlyContinue }
                }
                Write-Log "Старая пользовательская копия удалена из $d." "Green"
            } catch {
                Write-Log "Старую копию не удалось удалить, новый каталог $BinDir будет поставлен в начало PATH." "Yellow"
            }
        } else {
            Write-Log "Копия в системном каталоге $d будет перекрыта постановкой $BinDir в начало пользовательского PATH." "Yellow"
        }
    }
}

$Parts = if ([string]::IsNullOrWhiteSpace($UserPath)) { @() } else { $UserPath.Split(";") | Where-Object { $_ -ne "" -and -not $_.TrimEnd('\').Equals($BinDir.TrimEnd('\'), [System.StringComparison]::OrdinalIgnoreCase) } }
$NewPath = (@($BinDir) + $Parts) -join ";"
[Environment]::SetEnvironmentVariable("Path", $NewPath, "User")
Write-Log "Каталог $BinDir установлен первым в пользовательском PATH." "Green"
$env:Path = $BinDir + ";" + (($env:Path.Split(";") | Where-Object { $_ -ne "" -and -not $_.TrimEnd('\').Equals($BinDir.TrimEnd('\'), [System.StringComparison]::OrdinalIgnoreCase) }) -join ";")

Write-Log "[5/7] Регистрация ассоциации файлов .mlg..." "White"
try {
    $IcoPath = Join-Path $AssetsDir "malgorath.ico"
    $ClassesRoot = "HKCU:\Software\Classes"
    New-Item -Path (Join-Path $ClassesRoot ".mlg") -Force | Out-Null
    Set-ItemProperty -Path (Join-Path $ClassesRoot ".mlg") -Name "(default)" -Value "Malgorath.SourceFile"
    Set-ItemProperty -Path (Join-Path $ClassesRoot ".mlg") -Name "Content Type" -Value "text/plain"

    $ProgIdKey = Join-Path $ClassesRoot "Malgorath.SourceFile"
    New-Item -Path $ProgIdKey -Force | Out-Null
    Set-ItemProperty -Path $ProgIdKey -Name "(default)" -Value "Исходный код Malgorath v$Version"
    if (Test-Path $IcoPath) {
        New-Item -Path (Join-Path $ProgIdKey "DefaultIcon") -Force | Out-Null
        Set-ItemProperty -Path (Join-Path $ProgIdKey "DefaultIcon") -Name "(default)" -Value "`"$IcoPath`",0"
    }
    New-Item -Path (Join-Path $ProgIdKey "shell\open\command") -Force | Out-Null
    Set-ItemProperty -Path (Join-Path $ProgIdKey "shell\open\command") -Name "(default)" -Value "cmd.exe /k `"`"$BinDir\malgo-raf.exe`" `"%1`"`""
    Write-Log "Ассоциация .mlg успешно зарегистрирована." "Green"
} catch {
    Write-Log "Предупреждение: не удалось записать ассоциацию .mlg в реестр: $_" "Yellow"
}

Write-Log "[6/7] Установка и обновление расширений для IDE..." "White"
$CodeCmd = Get-Command code -ErrorAction SilentlyContinue
if ($CodeCmd) {
    $VsCodePackage = $null
    if (Test-Path $VsCodeVsixPath) {
        $VsCodePackage = $VsCodeVsixPath
    } else {
        $LocalVsix = Get-ChildItem -Path (Join-Path $IdeDir "vscode") -Filter "*.vsix" -ErrorAction SilentlyContinue | Select-Object -First 1
        if ($LocalVsix) {
            $VsCodePackage = $LocalVsix.FullName
        } elseif ((Get-Command npm -ErrorAction SilentlyContinue) -and (Test-Path (Join-Path $IdeDir "vscode\package.json"))) {
            Write-Log "Сборка .vsix для VS Code на месте..." "Gray"
            Push-Location (Join-Path $IdeDir "vscode")
            try {
                & npm install 2>&1 | Tee-Object -FilePath $LogFile -Append | Out-Host
                & npm run compile 2>&1 | Tee-Object -FilePath $LogFile -Append | Out-Host
                & npx @vscode/vsce package -o $VsCodeVsixName 2>&1 | Tee-Object -FilePath $LogFile -Append | Out-Host
                $BuiltVsix = Join-Path (Join-Path $IdeDir "vscode") $VsCodeVsixName
                if (Test-Path $BuiltVsix) { $VsCodePackage = $BuiltVsix }
            } catch {
                Write-Log "Ошибка локальной сборки VS Code .vsix: $_" "Red"
            } finally {
                Pop-Location
            }
        }
    }

    if ($VsCodePackage -and (Test-Path $VsCodePackage)) {
        & code --uninstall-extension malgorath-lang.malgorath-language 2>&1 | Out-Null
        Write-Log "Установка VS Code расширения: $VsCodePackage" "Gray"
        $codeOut = & code --install-extension $VsCodePackage --force 2>&1
        $codeOut | ForEach-Object { Write-Log "  [VS Code] $_" "Gray" }
        if ($LASTEXITCODE -ne 0) {
            Write-Log "[ERR-VSIX] Ошибка установки расширения VS Code (код $LASTEXITCODE)." "Red"
            Write-Log "Что делать: запустите вручную: code --install-extension `"$VsCodePackage`"" "Yellow"
        } else {
            Write-Log "Расширение VS Code v$Version успешно установлено." "Green"
        }
    } else {
        Write-Log "Файл .vsix для VS Code не найден (ни в релизе, ни в ide\vscode)." "Yellow"
    }
} else {
    Write-Log "Команда 'code' (VS Code) не найдена в PATH, пропуск." "Gray"
}

$VsInstallerCandidates = @(
    "${env:ProgramFiles}\Microsoft Visual Studio\2022\Community\Common7\IDE\VSIXInstaller.exe",
    "${env:ProgramFiles}\Microsoft Visual Studio\2022\Professional\Common7\IDE\VSIXInstaller.exe",
    "${env:ProgramFiles}\Microsoft Visual Studio\2022\Enterprise\Common7\IDE\VSIXInstaller.exe"
)
$VsInstaller = $VsInstallerCandidates | Where-Object { Test-Path $_ } | Select-Object -First 1
if ($VsInstaller) {
    $VsPkg = $null
    if (Test-Path $VsVsixPath) {
        $VsPkg = $VsVsixPath
    } else {
        $LocalVsPkg = Get-ChildItem -Path (Join-Path $IdeDir "visualstudio") -Filter "*.vsix" -Recurse -ErrorAction SilentlyContinue | Select-Object -First 1
        if ($LocalVsPkg) { $VsPkg = $LocalVsPkg.FullName }
    }
    if ($VsPkg -and (Test-Path $VsPkg)) {
        Start-Process -FilePath $VsInstaller -ArgumentList "/quiet /uninstall:Malgorath.VSIX.8f1c9a20-4b3e-4e89-9a01-7c6d4e5a3000" -Wait | Out-Null
        Write-Log "Установка расширения Visual Studio 2022: $VsPkg" "Gray"
        $vsProc = Start-Process -FilePath $VsInstaller -ArgumentList "/quiet `"$VsPkg`"" -Wait -PassThru
        if ($vsProc.ExitCode -ne 0 -and $vsProc.ExitCode -ne 1001) {
            Write-Log "[ERR-VS-VSIX] VSIXInstaller завершился с кодом $($vsProc.ExitCode)." "Red"
            Write-Log "Что делать: запустите `"$VsPkg`" двойным кликом для просмотра деталей." "Yellow"
        } else {
            Write-Log "Расширение Visual Studio v$Version установлено." "Green"
        }
    } else {
        Write-Log "Visual Studio найдена, но пакет Malgorath.VSIX.vsix не найден." "Yellow"
    }
} else {
    Write-Log "Visual Studio 2022 не обнаружена, пропуск установки VSIX." "Gray"
}

Write-Log "[7/7] Проверка активной версии в новом окружении и --doctor..." "Cyan"
$FreshUserPath = [Environment]::GetEnvironmentVariable("Path", "User")
$FreshSysPath = [Environment]::GetEnvironmentVariable("Path", "Machine")
$VerifyOut = & cmd.exe /c "set `"PATH=$FreshUserPath;$FreshSysPath`" && malgo-raf --version" 2>&1 | Out-String
$ActiveExeOut = & cmd.exe /c "set `"PATH=$FreshUserPath;$FreshSysPath`" && where malgo-raf" 2>&1 | Out-String
if ($VerifyOut -notmatch [regex]::Escape($Version)) {
    Fail-Install "ERR-VER" "Команда 'malgo-raf --version' в новом терминале вернула '$($VerifyOut.Trim())' вместо '$Version'. Мешает копия: $($ActiveExeOut.Trim())" "Удалите старый malgo-raf.exe по указанному пути и повторите установку."
}
Write-Log "Подтверждено в PATH: malgo-raf --version -> $($VerifyOut.Trim())" "Green"

& (Join-Path $BinDir "malgo-raf.exe") --doctor
if ($LASTEXITCODE -ne 0) {
    Fail-Install "ERR-DOCTOR" "Самодиагностика вернула ошибку (код $LASTEXITCODE)." "Откройте $LogFile и проверьте состояние установки."
}

Remove-Item -Path $TempWork -Recurse -Force -ErrorAction SilentlyContinue
if ($OldInstalledVersion -and $OldInstalledVersion -ne $Version) {
    Write-Log "=== Обновлено с v$OldInstalledVersion до v$Version! ===" "Green"
} else {
    Write-Log "=== Установка Malgorath v$Version успешно завершена! ===" "Green"
}

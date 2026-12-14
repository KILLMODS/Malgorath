[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
[Console]::InputEncoding = [System.Text.Encoding]::UTF8
$Exe = Get-Command malgo-raf -ErrorAction SilentlyContinue
if (-not $Exe) {
    foreach ($d in @((Join-Path $env:LOCALAPPDATA "Malgorath\bin"), "C:\Malgorath\bin", "D:\Malgorath\bin")) {
        $cand = Join-Path $d "malgo-raf.exe"
        if (Test-Path $cand) { $Exe = $cand; break }
    }
}
if (-not $Exe) {
    Write-Host "[ОШИБКА] malgo-raf.exe не найден в PATH и каталогах установки." -ForegroundColor Red
    Write-Host "Подсказка: запустите install.bat в корне проекта для установки Malgorath v3.3." -ForegroundColor Yellow
    exit 1
}
$Path = if ($Exe -is [System.Management.Automation.ApplicationInfo]) { $Exe.Source } else { $Exe }
& $Path --doctor
exit $LASTEXITCODE

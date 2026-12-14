# Интеграция Malgorath v3.1 для Visual Studio 2022 / Community

## Что входит в пакет
- Регистрация расширения `.mlg` с иконкой `Resources/malgorath.ico`, подсветка синтаксиса TextMate и клиент LSP (`MalgorathLanguageClient.cs`).
- Цели MSBuild (`Malgorath.props`, `Malgorath.targets`) и шаблон проекта `Templates/MalgorathConsole.zip`.
- Готовый проект сборки `.vsix`: `Malgorath.VSIX.sln` и `Malgorath.VSIX.csproj`.
- Конфигурации для режима **Открыть папку (Open Folder)**: `OpenFolder/launch.vs.json` и `OpenFolder/tasks.vs.json`.

## Как запускается программа
- Нажатие **Ctrl+F5** (или выбор конфигурации запуска в Visual Studio) открывает консольное окно UTF-8, запускает `malgo-raf.exe "${file}"` и ждёт нажатия клавиши в конце, чтобы вы успели увидеть весь вывод программы.
- Полноценная пошаговая отладка (точки останова, шаг по строкам, просмотр переменных) через DAP поддерживается в **Visual Studio Code**. Visual Studio Community использует Open Folder для запуска, проверки `--check` и сборки `.exe`.

## Сборка и установка `.vsix`
1. Готовый файл `Malgorath.VSIX.vsix` собирается в CI (или командой MSBuild):
   ```cmd
   msbuild Malgorath.VSIX.sln /t:Restore,Build /p:Configuration=Release
   ```
2. Корневой установщик `install.bat` автоматически находит `VSIXInstaller.exe` и устанавливает `Malgorath.VSIX.vsix`, если пакет лежит рядом с дистрибутивом или скачан из GitHub Releases.
3. При необходимости поставьте расширение вручную:
   ```cmd
   "%ProgramFiles%\Microsoft Visual Studio\2022\Community\Common7\IDE\VSIXInstaller.exe" bin\Release\Malgorath.VSIX.vsix
   ```

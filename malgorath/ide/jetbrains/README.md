# Интеграция Malgorath v3.0 для JetBrains (IntelliJ IDEA, CLion, Rider)

## Подключение подсветки синтаксиса (TextMate Bundle)
1. Откройте **Settings (`Ctrl+Alt+S`) → Editor → TextMate Bundles**.
2. Нажмите **+** и выберите папку `ide/vscode` из репозитория Malgorath (в ней лежит актуальный `syntaxes/malgorath.tmLanguage.json` и `package.json`).
3. Нажмите **Apply** - файлы `.mlg` сразу получат полную подсветку Malgorath v3.1.

## Подключение автодополнения и диагностики (LSP4IJ)
1. Установите плагин **LSP4IJ** из JetBrains Marketplace.
2. Перейдите в **Settings -> Languages & Frameworks -> Language Servers -> +**.
3. Заполните параметры согласно файлу `lsp4ij-settings.json`:
   - **Name:** `Malgorath LSP v3.1`
   - **Command:** `malgorath-lsp` (или `malgo-raf --lsp`)
   - **Mappings -> File name pattern:** `*.mlg` -> Language ID: `malgorath`.

## Запуск одной кнопкой (Run Configuration)
1. Скопируйте файл `MalgorathRun.run.xml` в папку `.idea/runConfigurations/` вашего проекта (либо создайте **Shell Script** в меню *Run -> Edit Configurations*).
2. В поле **Script text** укажите: `malgo-raf "$FilePath$"`.
3. Теперь текущий открытый файл `.mlg` запускается кнопкой Play или горячей клавишей `Shift+F10`.

## Отладка (DAP)
Для пошаговой отладки с точками останова используйте `malgo-raf --dap` в настройках DAP-плагина или в VS Code.

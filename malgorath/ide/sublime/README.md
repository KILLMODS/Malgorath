# Интеграция Malgorath v3.0 для Sublime Text

## Установка
1. Откройте папку пользовательских пакетов Sublime Text: **Preferences → Browse Packages…**
2. Скопируйте файлы `Malgorath.sublime-syntax` и `Malgorath.sublime-build` в подпапку `User/Malgorath/`.
3. Откройте любой файл `.mlg`: подсветка синтаксиса включится автоматически.

## Запуск и сборка
- Нажмите **Ctrl+B** для немедленного запуска активного `.mlg`-файла через `malgo-raf`.
- Нажмите **Ctrl+Shift+B** для выбора варианта:
  - *Проверить (`--check`)*
  - *Отчёт стоимости (`--cost-report`)*
  - *Собрать EXE (`--emit=exe`)*
  - *Собрать байткод (`--emit=bytecode`)*
- Двойной клик по строке с ошибкой в панели вывода (`строка:столбец`) переносит курсор на нужную позицию.

## Поддержка LSP
Если в Sublime Text установлен пакет **LSP**, добавьте в настройки `LSP.sublime-settings`:
```json
{
  "clients": {
    "malgorath": {
      "enabled": true,
      "command": ["malgorath-lsp"],
      "selector": "source.malgorath"
    }
  }
}
```

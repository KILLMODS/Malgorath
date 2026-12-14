# Malgorath v3.3 (файлы `.mlg`)

Язык программирования на Rust со стековой виртуальной машиной байткода `MLGBYTE3`, нативной кодогенерацией, строгими типами, контрактами чистоты, отладчиком DAP, сервером языка LSP, низкоуровневыми инструментами анализа форматов/дизассемблирования и богатой стандартной библиотекой.

## Установка

### Windows

1. Запустите `install.bat` из корня проекта.
2. Скрипт скачает готовые бинарники с GitHub Releases и проверит SHA256 (или соберёт через Rust), настроит `PATH`, проверит отсутствие старых копий, зарегистрирует `.mlg` и обновит расширения VS Code / Visual Studio 2022.
3. Для обновления запустите `update.bat`, для полного удаления `uninstall.bat`.

### Linux / macOS

```bash
./install.sh
```

Проверка установки:

```bash
malgo-raf --doctor
malgo-raf malgorath/examples/01_hello.mlg
```

## Основные команды CLI

- `malgo-raf file.mlg` - запуск программы в стековой VM (`--profile` для профилирования).
- `malgo-raf file.mlg --native` - запуск с нативной кодогенерацией (с откатом на VM для неподдерживаемых конструкций).
- `malgo-raf file.mlg --check` - проверка синтаксиса, типов, видимости и бюджета.
- `malgo-raf fmt [file.mlg]` - форматирование кода (`--check` для проверки).
- `malgo-raf repl` - интерактивный цикл чтения-вычисления.
- `malgo-raf test [path]` - запуск встроенных тестов программы.
- `malgo-raf doc [path]` - генерация документации из `///` комментариев (Markdown и HTML).
- `malgo-raf file.mlg --cost-report` - отчёт стоимости `~cost`.
- `malgo-raf file.mlg --emit=bytecode -o out.mlgb` - сборка байткода.
- `malgo-raf out.mlgb --decompile` - декомпиляция байткода.
- `malgo-raf file.mlg --emit=exe -o app.exe` - упаковка автономного файла.
- `malgo-raf --doctor` - самодиагностика (проверка версий CLI, LSP и IDE).
- `malgo-raf --lsp` / `malgo-raf --dap` - серверы LSP и DAP.

## Работа в IDE

- **VS Code:** кнопка Play / `Ctrl+F5` запускает программу в терминале; `F5` запускает отладку DAP; полный LSP IntelliSense.
- **Visual Studio 2022 / Community 2022:** VSIX с TextMate-подсветкой, сворачиванием `<{ }>`, полным LSP (`completion`, `signatureHelp`, `hover`, `definition`, `references`, `rename`, `codeAction`, `formatting`, `semanticTokens`), поддержкой Open Folder и `Ctrl+F5`.

## Документация

- Самоучитель с нуля (для телефона и ПК, 38 глав): `docs/manual/00_TOC.md` и `docs/MANUAL_RU.md`
- Краткий путеводитель: `GUIDE.md`
- История изменений: `CHANGELOG.md`
- Формальная спецификация: `docs/SPEC.md`
- Бенчмарки: `bench/README.md`
- Спецификации библиотек: `libraries/specs/`
- Примеры и проекты: `examples/`

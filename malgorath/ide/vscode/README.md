# Расширение Malgorath v3.1 для Visual Studio Code

Поддержка языка **Malgorath (.mlg)** в Visual Studio Code: подсветка, иконки, LSP, запуск в терминале и пошаговая отладка DAP.

## Возможности
- **Независимый запуск (`Ctrl+F5` или кнопка Play):** открывает встроенный терминал VS Code в папке файла и выполняет `malgo-raf`, поддерживает ввод с клавиатуры (`System->>input`) и пути с кириллицей и пробелами.
- **Отладка (`F5`) через DAP (`malgo-raf --dap`):** точки останова, шаги, переменные и перенаправление вывода. Если отладчик не ответит за 3 секунды, расширение автоматически запустит файл в терминале.
- **Поиск компилятора и LSP:** `malgorath.executablePath` -> `malgorath.compilerPath` -> системный `PATH` -> стандартная папка установки (`%LOCALAPPDATA%\Malgorath\bin` или `~/.local/share/malgorath/bin`). При отсутствии выводится сообщение с кнопкой перехода в настройки.
- **Сборка (`Ctrl+Shift+B`):** компиляция в `.exe` и `.mlgb`, отчёт стоимости `--cost-report` и декомпиляция.

## Ручная сборка `.vsix`
```bash
cd ide/vscode
npm ci
npm run compile
npx vsce package
code --install-extension malgorath-language-3.1.0.vsix
```
При установке через `install.bat` или `install.sh` готовый `.vsix` устанавливается автоматически.

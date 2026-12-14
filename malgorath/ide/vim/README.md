# Интеграция Malgorath v3.0 для Vim и Neovim

## Установка плагина и подсветки
Скопируйте каталоги `ftdetect/`, `syntax/` и `plugin/` в `~/.vim/` (или `~/.config/nvim/`), либо добавьте путь `ide/vim` в менеджер плагинов (`vim-plug`, `lazy.nvim`, `packer`).

## Команды
- `:MalgorathRun` - запустить текущий `.mlg`-файл через `malgo-raf`.
- `:MalgorathCheck` - проверить синтаксис и типы (`--check`).
- `:MalgorathCost` - отчёт стоимости (`--cost-report`).
- `:MalgorathBuildExe` - собрать исполняемый файл (`--emit=exe`).

## Подключение LSP в Neovim
Подключите файл `lsp.lua` из `init.lua`:
```lua
dofile('/путь/к/malgorath/ide/vim/lsp.lua')
```
При открытии любого `.mlg`-файла автоматически запустится сервер `malgorath-lsp`.

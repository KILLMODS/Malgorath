#!/usr/bin/env bash
set -euo pipefail

INSTALL_ROOT="${MALGORATH_PREFIX:-$HOME/.local/share/malgorath}"
YES_FLAG=0
for arg in "$@"; do
    case "$arg" in
        -y|--yes) YES_FLAG=1 ;;
    esac
done

echo "=== Полное удаление Malgorath (Linux / macOS) ==="
if [ "$YES_FLAG" -eq 0 ]; then
    printf "Удалить Malgorath, бинарники, символические ссылки и расширение VS Code? [Д/н]: "
    read -r ANS
    case "$ANS" in
        [ДдYy]*) ;;
        *)
            echo "Удаление отменено пользователем."
            exit 0
            ;;
    esac
fi

for bin in malgo-raf mlg malgorath-lsp; do
    rm -f "$HOME/.local/bin/$bin"
done

if [ -d "$INSTALL_ROOT" ]; then
    rm -rf "$INSTALL_ROOT"
    echo "Удалён каталог: $INSTALL_ROOT"
fi

if command -v code >/dev/null 2>&1; then
    code --uninstall-extension malgorath-lang.malgorath-language 2>&1 || true
fi

for ext in "$HOME/.vscode/extensions"/malgorath-lang.malgorath-language-*; do
    if [ -d "$ext" ]; then
        rm -rf "$ext"
        echo "Удалена папка расширения VS Code: $ext"
    fi
done

echo "Удаление Malgorath завершено. При необходимости удалите строку PATH в ~/.bashrc или ~/.zshrc."

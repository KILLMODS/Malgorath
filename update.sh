#!/usr/bin/env bash
set -euo pipefail

MALGORATH_REPO="${MALGORATH_REPO:-https://github.com/Malgorath-Lang/malgorath}"
TARGET_VERSION="3.3.0"

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
if [ -f "$SCRIPT_DIR/Cargo.toml" ]; then
    PROJECT_DIR="$SCRIPT_DIR"
elif [ -f "$SCRIPT_DIR/malgorath/Cargo.toml" ]; then
    PROJECT_DIR="$SCRIPT_DIR/malgorath"
else
    PROJECT_DIR="$SCRIPT_DIR"
fi

if [ -f "$PROJECT_DIR/VERSION" ]; then
    TARGET_VERSION="$(tr -d ' \r\n' < "$PROJECT_DIR/VERSION")"
fi

INSTALL_ROOT="${MALGORATH_PREFIX:-$HOME/.local/share/malgorath}"
BIN_EXE="$INSTALL_ROOT/bin/malgo-raf"

echo "=== Обновление Malgorath ==="

if [ ! -x "$BIN_EXE" ]; then
    echo "Установленный Malgorath не найден. Запускаю установку v$TARGET_VERSION..."
    if [ -x "$SCRIPT_DIR/install.sh" ]; then
        exec "$SCRIPT_DIR/install.sh"
    elif [ -x "$PROJECT_DIR/scripts/install.sh" ]; then
        exec "$PROJECT_DIR/scripts/install.sh"
    fi
    echo "ИТОГ: ошибка, не найден install.sh для первичной установки."
    exit 1
fi

INSTALLED_VER="$("$BIN_EXE" --version 2>/dev/null | grep -oE '[0-9]+\.[0-9]+\.[0-9]+' | head -n 1 || echo '0.0.0')"

echo "Установленная версия : $INSTALLED_VER ($INSTALL_ROOT)"
echo "Целевая версия       : $TARGET_VERSION"

MISSING=0
for f in "$INSTALL_ROOT/bin/malgo-raf" "$INSTALL_ROOT/bin/mlg" "$INSTALL_ROOT/bin/malgorath-lsp" "$INSTALL_ROOT/libraries/manifest.toml" "$INSTALL_ROOT/docs/MANUAL_RU.md"; do
    if [ ! -e "$f" ]; then
        echo "Не найден обязательный файл: $f"
        MISSING=1
    fi
done

OUTDATED=0
if [ -f "$PROJECT_DIR/engine/src/main.rs" ] && [ "$PROJECT_DIR/engine/src/main.rs" -nt "$BIN_EXE" ]; then
    OUTDATED=1
fi

if [ "$INSTALLED_VER" = "$TARGET_VERSION" ] && [ "$MISSING" -eq 0 ] && [ "$OUTDATED" -eq 0 ]; then
    echo "ИТОГ: уже последняя версия ($INSTALLED_VER), все ключевые файлы совпадают."
    exit 0
fi

if [ -x "$SCRIPT_DIR/install.sh" ]; then
    if MALGORATH_REPO="$MALGORATH_REPO" "$SCRIPT_DIR/install.sh"; then
        echo "ИТОГ: обновлено с $INSTALLED_VER до $TARGET_VERSION."
        exit 0
    else
        echo "ИТОГ: ошибка при обновлении. Откройте install.log и проверьте причину."
        exit 1
    fi
else
    echo "ИТОГ: ошибка, не найден скрипт install.sh рядом с update.sh."
    exit 1
fi

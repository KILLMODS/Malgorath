#!/usr/bin/env bash
set -euo pipefail

BIN=""
if command -v malgo-raf >/dev/null 2>&1; then
    BIN="$(command -v malgo-raf)"
else
    for cand in "$HOME/.local/share/malgorath/bin/malgo-raf" "$HOME/.local/bin/malgo-raf" "$HOME/.cargo/bin/malgo-raf" "/usr/local/bin/malgo-raf"; do
        if [ -x "$cand" ]; then
            BIN="$cand"
            break
        fi
    done
fi

if [ -z "$BIN" ]; then
    echo "[ОШИБКА] malgo-raf не найден в PATH или каталоге установки."
    echo "Подсказка: выполните ./scripts/install.sh"
    exit 1
fi

"$BIN" --doctor

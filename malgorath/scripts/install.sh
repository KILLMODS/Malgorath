#!/usr/bin/env bash
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_INSTALL="$(dirname "$(dirname "$SCRIPT_DIR")")/install.sh"
if [ -x "$ROOT_INSTALL" ]; then
    exec "$ROOT_INSTALL" "$@"
fi
exec bash "$(dirname "$SCRIPT_DIR")/../install.sh" "$@" 2>/dev/null || {
    echo "Запустите корневой install.sh для установки Malgorath v3.3.0"
    exit 1
}

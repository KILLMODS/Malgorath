#!/usr/bin/env bash
set -euo pipefail

MALGORATH_REPO="${MALGORATH_REPO:-https://github.com/Malgorath-Lang/malgorath}"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
if [ -f "$SCRIPT_DIR/Cargo.toml" ]; then
    PROJECT_DIR="$SCRIPT_DIR"
elif [ -f "$SCRIPT_DIR/malgorath/Cargo.toml" ]; then
    PROJECT_DIR="$SCRIPT_DIR/malgorath"
else
    PROJECT_DIR="$SCRIPT_DIR"
fi

MALGORATH_VERSION="3.3.0"
if [ -f "$PROJECT_DIR/VERSION" ]; then
    MALGORATH_VERSION="$(tr -d ' \r\n' < "$PROJECT_DIR/VERSION")"
elif [ -f "$SCRIPT_DIR/VERSION" ]; then
    MALGORATH_VERSION="$(tr -d ' \r\n' < "$SCRIPT_DIR/VERSION")"
fi

INSTALL_ROOT="${MALGORATH_PREFIX:-$HOME/.local/share/malgorath}"
LOG_FILE="$PWD/install.log"
: > "$LOG_FILE" 2>/dev/null || { LOG_FILE="/tmp/malgorath-install.log"; : > "$LOG_FILE"; }

log() {
    printf "[%s] %s\n" "$(date '+%Y-%m-%d %H:%M:%S')" "$1" | tee -a "$LOG_FILE"
}

fail_install() {
    log "[$1] ОШИБКА: $2"
    log "Что делать: $3"
    log "Журнал установки сохранён: $LOG_FILE"
    exit 1
}

verify_sha256() {
    local file_path="$1"
    local sums_path="$2"
    local file_name="$3"
    if [ ! -f "$sums_path" ]; then
        log "Предупреждение: SHA256SUMS.txt не найден, проверка хеша пропущена."
        return 0
    fi
    local expected
    expected="$(awk -v name="$file_name" '$2 == name || $2 == "*"name || $2 ~ "/"name"$" {print tolower($1); exit}' "$sums_path")"
    if [ -z "$expected" ]; then
        log "Предупреждение: запись для $file_name отсутствует в SHA256SUMS.txt."
        return 0
    fi
    local actual=""
    if command -v sha256sum >/dev/null 2>&1; then
        actual="$(sha256sum "$file_path" | awk '{print tolower($1)}')"
    elif command -v shasum >/dev/null 2>&1; then
        actual="$(shasum -a 256 "$file_path" | awk '{print tolower($1)}')"
    else
        log "Предупреждение: утилита sha256sum/shasum не найдена."
        return 0
    fi
    if [ "$actual" != "$expected" ]; then
        log "ОШИБКА SHA256 для $file_name: ожидалось $expected, получено $actual"
        return 1
    fi
    log "Контрольная сумма SHA256 подтверждена: $file_name"
    return 0
}

log "=== Установщик Malgorath v$MALGORATH_VERSION (Linux / macOS) ==="

OS_NAME="$(uname -s)"
ARCH_NAME="$(uname -m)"
ASSET_TAG=""
case "$OS_NAME:$ARCH_NAME" in
    Linux:x86_64|Linux:amd64) ASSET_TAG="linux-x64" ;;
    Darwin:arm64|Darwin:aarch64) ASSET_TAG="macos-arm64" ;;
    *) ASSET_TAG="" ;;
esac

OLD_VER=""
if [ -x "$INSTALL_ROOT/bin/malgo-raf" ]; then
    OLD_VER="$("$INSTALL_ROOT/bin/malgo-raf" --version 2>/dev/null | grep -oE '[0-9]+\.[0-9]+\.[0-9]+' | head -n 1 || true)"
    [ -n "$OLD_VER" ] && log "Обнаружена установленная копия в $INSTALL_ROOT: v$OLD_VER (будет обновлена до v$MALGORATH_VERSION)."
fi

log "[1/6] Система: $OS_NAME ($ARCH_NAME), каталог установки: $INSTALL_ROOT"

mkdir -p "$INSTALL_ROOT" 2>/dev/null || fail_install "ERR-PERM" "Нет прав на создание каталога $INSTALL_ROOT." "Проверьте права или укажите MALGORATH_PREFIX."
touch "$INSTALL_ROOT/.write_test" 2>/dev/null || fail_install "ERR-PERM" "Нет прав на запись в $INSTALL_ROOT." "Проверьте права доступа к папке."
rm -f "$INSTALL_ROOT/.write_test"

AVAIL_MB="$(df -Pm "$INSTALL_ROOT" 2>/dev/null | awk 'NR==2 {print $4}' || echo 9999)"
if [ "${AVAIL_MB:-9999}" -lt 500 ]; then
    fail_install "ERR-DISK" "Недостаточно свободного места (доступно ${AVAIL_MB} МБ, нужно минимум 500 МБ)." "Освободите место на диске или задайте другой MALGORATH_PREFIX."
fi

TMP_WORK="$(mktemp -d)"
trap 'rm -rf "$TMP_WORK"' EXIT

BIN_DIR="$INSTALL_ROOT/bin"
mkdir -p "$BIN_DIR" "$INSTALL_ROOT/assets" "$INSTALL_ROOT/libraries" "$INSTALL_ROOT/examples" "$INSTALL_ROOT/docs" "$INSTALL_ROOT/ide" "$HOME/.local/bin"

DOWNLOADED_OK=0
BASE_DL="${MALGORATH_REPO%/}/releases/latest/download"
VSIX_VSCODE_NAME="malgorath-language-$MALGORATH_VERSION.vsix"
VSIX_VSCODE_PATH="$TMP_WORK/$VSIX_VSCODE_NAME"

if [ -n "$ASSET_TAG" ] && command -v curl >/dev/null 2>&1; then
    ARCHIVE_NAME="malgorath-v$MALGORATH_VERSION-$ASSET_TAG.tar.gz"
    ARCHIVE_PATH="$TMP_WORK/$ARCHIVE_NAME"
    SUMS_PATH="$TMP_WORK/SHA256SUMS.txt"

    log "[2/6] Поиск готового релиза ($BASE_DL/$ARCHIVE_NAME)..."
    curl -fsSL "$BASE_DL/SHA256SUMS.txt" -o "$SUMS_PATH" 2>/dev/null || true
    if curl -fsSL "$BASE_DL/$ARCHIVE_NAME" -o "$ARCHIVE_PATH" 2>>"$LOG_FILE"; then
        if verify_sha256 "$ARCHIVE_PATH" "$SUMS_PATH" "$ARCHIVE_NAME"; then
            EXTRACT_DIR="$TMP_WORK/extracted"
            mkdir -p "$EXTRACT_DIR"
            tar -xzf "$ARCHIVE_PATH" -C "$EXTRACT_DIR"
            INNER_DIR="$(find "$EXTRACT_DIR" -mindepth 1 -maxdepth 1 -type d | head -n 1 || true)"
            PAYLOAD="$EXTRACT_DIR"
            if [ -n "$INNER_DIR" ] && [ -f "$INNER_DIR/bin/malgo-raf" ]; then
                PAYLOAD="$INNER_DIR"
            fi
            if [ -f "$PAYLOAD/bin/malgo-raf" ]; then
                cp "$PAYLOAD/bin/"* "$BIN_DIR/"
                chmod +x "$BIN_DIR/"*
                for sub in assets libraries examples docs ide; do
                    [ -d "$PAYLOAD/$sub" ] && cp -r "$PAYLOAD/$sub/"* "$INSTALL_ROOT/$sub/"
                done
                DOWNLOADED_OK=1
                log "Готовые бинарники успешно установлены из релиза."
                curl -fsSL "$BASE_DL/$VSIX_VSCODE_NAME" -o "$VSIX_VSCODE_PATH" 2>/dev/null && verify_sha256 "$VSIX_VSCODE_PATH" "$SUMS_PATH" "$VSIX_VSCODE_NAME" || rm -f "$VSIX_VSCODE_PATH"
            fi
        fi
    else
        log "Не удалось скачать готовый релиз, перехожу к локальной сборке..."
    fi
else
    log "[2/6] Пропуск скачивания готового релиза (архитектура '$OS_NAME/$ARCH_NAME' или нет curl), перехожу к сборке..."
fi

if [ "$DOWNLOADED_OK" -eq 0 ]; then
    [ -f "$PROJECT_DIR/Cargo.toml" ] || fail_install "ERR-NET" "Не удалось скачать готовый релиз и не найден локальный Cargo.toml." "Проверьте сеть, MALGORATH_REPO или скачайте полный репозиторий."
    log "[3/6] Проверка инструментария Rust (cargo)..."
    if ! command -v cargo >/dev/null 2>&1; then
        if [ -x "$HOME/.cargo/bin/cargo" ]; then
            export PATH="$HOME/.cargo/bin:$PATH"
        else
            command -v curl >/dev/null 2>&1 || fail_install "ERR-RUSTUP" "Не найдена утилита curl для установки rustup." "Установите curl или Rust вручную с https://rustup.rs/."
            log "Установка rustup в автоматическом режиме..."
            curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --default-toolchain stable --profile minimal >>"$LOG_FILE" 2>&1 || \
                fail_install "ERR-RUSTUP" "Ошибка установки rustup." "Проверьте наличие cc/gcc/clang и подключение к сети."
            export PATH="$HOME/.cargo/bin:$PATH"
        fi
    fi

    log "Сборка релиза Malgorath v$MALGORATH_VERSION..."
    (
        cd "$PROJECT_DIR"
        cargo build --release --workspace >>"$LOG_FILE" 2>&1
    ) || fail_install "ERR-BUILD" "Сборка cargo build --release завершилась ошибкой." "Откройте $LOG_FILE и проверьте наличие gcc/clang и pkg-config."

    for bin in malgo-raf mlg malgorath-lsp; do
        SRC="$PROJECT_DIR/target/release/$bin"
        [ -f "$SRC" ] || fail_install "ERR-BIN" "Не найден бинарник $bin." "Откройте $LOG_FILE и проверьте результат сборки."
        cp "$SRC" "$BIN_DIR/$bin"
        chmod +x "$BIN_DIR/$bin"
    done
    for sub in assets libraries examples docs ide; do
        [ -d "$PROJECT_DIR/$sub" ] && cp -r "$PROJECT_DIR/$sub/"* "$INSTALL_ROOT/$sub/"
    done
else
    log "[3/6] Локальная сборка не требуется."
fi

for bin in malgo-raf mlg malgorath-lsp; do
    [ -f "$BIN_DIR/$bin" ] && ln -sf "$BIN_DIR/$bin" "$HOME/.local/bin/$bin"
done
printf "%s\n" "$MALGORATH_VERSION" > "$INSTALL_ROOT/VERSION"

log "[4/6] Настройка PATH и проверка конфликтующих копий..."
IFS=':' read -ra PATH_DIRS <<< "$PATH"
for d in "${PATH_DIRS[@]}"; do
    [ -z "$d" ] && continue
    [ "$d" = "$BIN_DIR" ] && continue
    [ "$d" = "$HOME/.local/bin" ] && continue
    if [ -x "$d/malgo-raf" ]; then
        OLD_CAND_VER="$("$d/malgo-raf" --version 2>/dev/null | grep -oE '[0-9]+\.[0-9]+\.[0-9]+' | head -n 1 || echo '?')"
        log "Предупреждение: в PATH обнаружена другая копия $d/malgo-raf (v$OLD_CAND_VER). Новая установка ставится в начало PATH."
    fi
done

EXPORT_LINE="export PATH=\"$BIN_DIR:\$PATH\""
for rc in "$HOME/.bashrc" "$HOME/.zshrc" "$HOME/.profile"; do
    if [ -f "$rc" ] && ! grep -Fq "$BIN_DIR" "$rc"; then
        printf "\n# Malgorath v%s\n%s\n" "$MALGORATH_VERSION" "$EXPORT_LINE" >> "$rc"
    fi
done
export PATH="$BIN_DIR:$PATH"

log "[5/6] Установка расширения VS Code..."
if command -v code >/dev/null 2>&1; then
    VSIX_TO_USE=""
    if [ -f "$VSIX_VSCODE_PATH" ]; then
        VSIX_TO_USE="$VSIX_VSCODE_PATH"
    else
        VSIX_TO_USE="$(find "$INSTALL_ROOT/ide/vscode" -maxdepth 1 -name '*.vsix' 2>/dev/null | head -n 1 || true)"
        if [ -z "$VSIX_TO_USE" ] && command -v npm >/dev/null 2>&1 && [ -f "$INSTALL_ROOT/ide/vscode/package.json" ]; then
            (
                cd "$INSTALL_ROOT/ide/vscode"
                npm install >>"$LOG_FILE" 2>&1
                npm run compile >>"$LOG_FILE" 2>&1
                npx @vscode/vsce package -o "$VSIX_VSCODE_NAME" >>"$LOG_FILE" 2>&1
            ) || true
            VSIX_TO_USE="$(find "$INSTALL_ROOT/ide/vscode" -maxdepth 1 -name '*.vsix' 2>/dev/null | head -n 1 || true)"
        fi
    fi

    if [ -n "$VSIX_TO_USE" ] && [ -f "$VSIX_TO_USE" ]; then
        code --uninstall-extension malgorath-lang.malgorath-language >/dev/null 2>&1 || true
        if ! code --install-extension "$VSIX_TO_USE" --force 2>&1 | tee -a "$LOG_FILE"; then
            log "[ERR-VSIX] Ошибка установки расширения VS Code из $VSIX_TO_USE."
        else
            log "Расширение VS Code v$MALGORATH_VERSION успешно установлено."
        fi
    else
        log "Предупреждение: файл .vsix для VS Code не найден. Соберите его в ide/vscode через npm install && npm run compile && npx vsce package."
    fi
else
    log "Команда 'code' (VS Code) не найдена в PATH, пропуск."
fi

log "[6/6] Проверка активной версии и --doctor..."
ACTIVE_VER="$(env PATH="$BIN_DIR:$PATH" malgo-raf --version 2>/dev/null || true)"
if ! echo "$ACTIVE_VER" | grep -Fq "$MALGORATH_VERSION"; then
    WHICH_BIN="$(env PATH="$BIN_DIR:$PATH" command -v malgo-raf || true)"
    fail_install "ERR-VER" "Команда malgo-raf --version вернула '$ACTIVE_VER' вместо '$MALGORATH_VERSION' (путь: $WHICH_BIN)." "Удалите старую копию и повторите установку."
fi
"$BIN_DIR/malgo-raf" --doctor || fail_install "ERR-DOCTOR" "Самодиагностика завершилась ошибкой." "Откройте $LOG_FILE."
if [ -n "$OLD_VER" ] && [ "$OLD_VER" != "$MALGORATH_VERSION" ]; then
    log "=== Обновлено с v$OLD_VER до v$MALGORATH_VERSION! ==="
else
    log "=== Установка Malgorath v$MALGORATH_VERSION завершена! ==="
fi

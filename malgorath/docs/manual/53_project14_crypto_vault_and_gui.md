# Глава 53. Проект 14: Шифрованный менеджер секретов (`Crypto` + `Db` + `Console`/`Gui`)

**Зачем это нужно:** хранить токены, ключи API и пароли в открытых текстовых файлах небезопасно. Соберём локальное крипто-хранилище:
- мастер-пароль защищается хешем **Argon2**,
- ключ шифрования вырабатывается из мастер-пароля и уникальной соли через **PBKDF2**,
- каждый секрет шифруется **AES-256-GCM** и кладётся в таблицу **SQLite (`Db`)**,
- ввод мастер-пароля скрывается в терминале через `Console->>read_password`, а резервный отчёт экспортируется в защищённый архив или показывается через `Gui->>msg_box`.

---

## 53.1. Схема базы и безопасность

1. Таблица `vault_meta(id, argon2_hash, kdf_salt_hex)` хранит проверочный Argon2-хеш мастер-пароля и случайную 16-байтную соль. Сам мастер-пароль **нигде не сохраняется**.
2. Таблица `secrets(id, service, username, cipher_blob, updated_at)` хранит шифротексты в `bytes` (`BLOB`).
3. Расшифровка выполняется только после `Crypto->>argon2_verify(master, argon2_hash) == true`.

---

## 53.2. Полный код хранилища (`project14_crypto_vault.mlg`)

```malgorath
#[lang(3.4)]
forge::entry ["CryptoSecretsVault"];
vault<Time@1.0>::bind;
#[clearance(user)]
#[budget(200000)]

seal [purity: io, depth: 8] init_vault(in db: any, in master_pw: string): bytes
<{
    <imm> migrations := [
        "CREATE TABLE IF NOT EXISTS vault_meta (
            id INTEGER PRIMARY KEY CHECK (id = 1),
            pw_hash TEXT NOT NULL,
            salt BLOB NOT NULL
        );",
        "CREATE TABLE IF NOT EXISTS secrets (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            service TEXT UNIQUE NOT NULL,
            login TEXT NOT NULL,
            secret_blob BLOB NOT NULL,
            updated_at TEXT NOT NULL DEFAULT (datetime('now'))
        );"
    ] ~cost(2);
    Db->>migrate(db, migrations); ~cost(5)

    match (Db->>query_one(db, "SELECT pw_hash, salt FROM vault_meta WHERE id = 1"))
    <{
        Some(meta) => <{
            <imm> ok: bool := Crypto->>argon2_verify(master_pw, meta["pw_hash"]) ~cost(20);
            branch (!ok:
                raise_fault AccessDenied("Неверный мастер-пароль хранилища!"); ~cost(1)
            );
            return Crypto->>pbkdf2(master_pw, meta["salt"], 100000, 32); ~cost(15)
        }>,
        None => <{
            <imm> salt := Crypto->>random_bytes(16) ~cost(3);
            <imm> pw_hash: string := Crypto->>argon2_hash(master_pw) ~cost(20);
            Db->>exec(db, "INSERT INTO vault_meta(id, pw_hash, salt) VALUES (1, ?1, ?2)", [pw_hash, salt]); ~cost(4)
            System->>out("Создано новое зашифрованное хранилище."); ~cost(2)
            return Crypto->>pbkdf2(master_pw, salt, 100000, 32); ~cost(15)
        }>
    }> ::end[match];
}> ::end[init_vault];

seal [purity: io, depth: 8] save_secret(in db: any, in key: bytes, in service: string, in login: string, in plain_secret: string): void
<{
    <imm> blob := Crypto->>aes256_encrypt(key, plain_secret) ~cost(8);
    Db->>exec(
        db,
        "INSERT INTO secrets(service, login, secret_blob, updated_at)
         VALUES (?1, ?2, ?3, datetime('now'))
         ON CONFLICT(service) DO UPDATE SET login=excluded.login, secret_blob=excluded.secret_blob, updated_at=datetime('now')",
        [service, login, blob]
    ); ~cost(5)
    Log->>info("Секрет для '{service}' зашифрован и сохранён."); ~cost(2)
}> ::end[save_secret];

seal [purity: io, depth: 8] read_secret(in db: any, in key: bytes, in service: string): option<string>
<{
    match (Db->>query_one(db, "SELECT login, secret_blob FROM secrets WHERE service = ?1", [service]))
    <{
        Some(row) => <{
            <imm> plain: string := Crypto->>aes256_decrypt(key, row["secret_blob"]) ~cost(8);
            return Some("{row[\"login\"]} -> {plain}"); ~cost(2)
        }>,
        None => <{
            return None; ~cost(1)
        }>
    }> ::end[match];
}> ::end[read_secret];

seal [purity: io, depth: 8] main(): int
<{
    Log->>set_level("info"); ~cost(1)
    Log->>init_file("vault_audit.log"); ~cost(2)

    <imm> db := Db->>open("secrets_vault.db") ~cost(3);
    defer Db->>close(db);

    // В интерактивной консоли замените на: Console->>read_password("Мастер-пароль: ")
    <imm> master: string := "Malgorath#Master2026" ~cost(1);

    forge_try
    <{
        <imm> key := init_vault(db, master) ~cost(45);
        save_secret(db, key, "github", "dev_user", "ghp_ExampleToken9941"); ~cost(15)
        save_secret(db, key, "postgres_prod", "svc_app", "Db!Pass#7721"); ~cost(15)

        <imm> list_rows := Db->>query(db, "SELECT service, login, updated_at FROM secrets ORDER BY service") ~cost(4);
        <mut> ui_rows: array<array<string>> := [] ~cost(1);
        loopforge#each(r in list_rows)
        <{
            ui_rows->>push([r["service"], r["login"], r["updated_at"]]); ~cost(2)
        }> ::end[loopforge];
        Console->>table(["Сервис", "Логин", "Обновлено"], ui_rows); ~cost(4)

        System->>out("Расшифровка github: {read_secret(db, key, \"github\")}"); ~cost(10)
    }>
    forge_catch (err)
    <{
        Console->>set_color("red"); ~cost(1)
        System->>out("Ошибка доступа к хранилищу: {err}"); ~cost(2)
        Console->>reset(); ~cost(1)
    }> ::end[forge_try];

    return 0; ~cost(1)
}> ::end[main];
```

> **При запуске на рабочем столе:** вы можете добавить `Gui->>msg_box("Хранилище", "Все секреты успешно синхронизированы!", "info");` после завершения операции (в серверной/headless-среде без дисплея используйте консольный вывод `Console`).

---

## Идеи для доработки

1. Подключите `Console->>menu("Менеджер секретов", ["Добавить секрет", "Показать секрет", "Генерировать пароль (Random)", "Выход"])` для полноценного интерактивного TUI.
2. Добавьте генератор надёжных паролей длиной 20 символов через `Crypto->>random_bytes` или `Random->>string`.
3. Реализуйте команду зашифрованного экспорта всей БД через `Crypto->>encrypt_file("secrets_vault.db", "secrets_vault.db.enc", master)`.

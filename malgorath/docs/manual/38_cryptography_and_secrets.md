# Глава 38. Криптография и защита секретов (`Crypto`)

**Зачем это нужно:** защита конфиденциальных файлов, токенов сессий, пользовательских паролей и ключей API не допускает «самодельных» шифров. Модуль **`Crypto`** в Malgorath 3.4 предоставляет проверенные криптографические примитивы: симметричное аутентифицированное шифрование **AES-256-GCM**, хеширование паролей **Argon2** и **PBKDF2**, подпись **HMAC** и сравнение секретов за постоянное время.

---

## 38.1. Справочник методов `Crypto`

| Метод | Назначение |
|---|---|
| `Crypto->>random_bytes(n)` | Криптографически стойкие случайные байты (CSPRNG) |
| `Crypto->>derive_key_sha256(password, salt)` | Вывод 32-байтного ключа на базе пароля и соли |
| `Crypto->>aes256_encrypt(key_32b, plaintext)` | Шифрует данные (строку или `bytes`) в **AES-256-GCM** |
| `Crypto->>aes256_decrypt(key_32b, ciphertext)` | Расшифровывает и проверяет тег целостности AES-256-GCM |
| `Crypto->>encrypt_file(src, dst, password)` | Шифрует файл целиком под паролем |
| `Crypto->>decrypt_file(src, dst, password)` | Расшифровывает зашифрованный файл |
| `Crypto->>argon2_hash(password)` | Хеширует пароль с солью алгоритмом **Argon2** |
| `Crypto->>argon2_verify(password, hash)` | Проверяет пароль по Argon2-хешу |
| `Crypto->>pbkdf2(password, salt, iterations [, len])` | Выработка ключа по стандарту PBKDF2-HMAC-SHA256 |
| `Crypto->>hmac_sha256(key, data)` / `hmac_sha512` | Аутентификация сообщений HMAC |
| `Crypto->>constant_time_eq(a, b)` | Сравнение секретов/токенов без утечки по времени выполнения |

---

## 38.2. Шифрование данных в AES-256-GCM

```malgorath
#[lang(3.4)]
forge::entry ["CryptoAesDemo"];
vault<Time@1.0>::bind;
#[clearance(user)]
#[budget(15000)]

seal [purity: io, depth: 8] main(): int
<{
    <imm> salt := Crypto->>random_bytes(16) ~cost(3);
    <imm> key := Crypto->>derive_key_sha256("master_passphrase", salt) ~cost(5);

    <imm> secret: string := "API_KEY=mlg_live_98421_confidential" ~cost(1);
    <imm> sealed := Crypto->>aes256_encrypt(key, secret) ~cost(8);
    <imm> opened: string := Crypto->>aes256_decrypt(key, sealed) ~cost(8);

    System->>out("Зашифровано ({sealed->>len()} байт)"); ~cost(2)
    System->>out("Расшифровано: {opened}"); ~cost(2)

    // Попытка подмены или неверного ключа перехватывается через forge_try
    <imm> wrong_key := Crypto->>random_bytes(32) ~cost(3);
    forge_try
    <{
        Crypto->>aes256_decrypt(wrong_key, sealed); ~cost(8)
    }>
    forge_catch (err)
    <{
        System->>out("Защита от подделки сработала: {err}"); ~cost(2)
    }> ::end[forge_try];

    return 0; ~cost(1)
}> ::end[main];
```

---

## 38.3. Пароли через Argon2 и защита от timing-атак

Обычное сравнение строк `==` останавливается на первом несовпадающем символе, что иногда позволяет злоумышленнику угадывать секретный токен по времени отклика. Для токенов и подписей всегда применяйте **`Crypto->>constant_time_eq`**.

```malgorath
#[lang(3.4)]
forge::entry ["PasswordAuthDemo"];
vault<Time@1.0>::bind;
#[clearance(user)]
#[budget(20000)]

seal [purity: io, depth: 8] main(): int
<{
    <imm> pw_hash: string := Crypto->>argon2_hash("S3cur3!Vault#2026") ~cost(15);
    System->>out("Argon2 hash: {pw_hash}"); ~cost(2)

    <imm> valid: bool := Crypto->>argon2_verify("S3cur3!Vault#2026", pw_hash) ~cost(15);
    <imm> wrong: bool := Crypto->>argon2_verify("123456", pw_hash) ~cost(15);
    System->>out("Верный пароль: {valid}, неверный: {wrong}"); ~cost(2)

    <imm> sig_a: string := Crypto->>hmac_sha256("shared_secret", "payload") ~cost(3);
    <imm> sig_b: string := Crypto->>hmac_sha256("shared_secret", "payload") ~cost(3);
    System->>out("Подпись сошлась: {Crypto->>constant_time_eq(sig_a, sig_b)}"); ~cost(2)
    return 0; ~cost(1)
}> ::end[main];
```

---

## Типичная ошибка

**Было (ошибка):**
```malgorath
// Захардкоженный статичный 32-байтный ключ прямо в исходном коде
<imm> key := Bytes->>from_string("12345678901234567890123456789012") ~cost(1);
```

**Стало (верно):**
```malgorath
// Ключ вырабатывается из пароля/секрета с уникальной случайной солью
// либо берётся из переменной окружения (Env->>get)
<imm> salt := Crypto->>random_bytes(16) ~cost(3);
<imm> key := Crypto->>pbkdf2(Env->>get("VAULT_PASS") ?? "dev-only", salt, 100000, 32) ~cost(10);
```

---

## Задания

1. Напишите программу, которая принимает пароль, зашифровывает файл `notes.txt` в `notes.enc` через `Crypto->>encrypt_file`, а затем расшифровывает в `notes_restored.txt`.
2. Реализуйте простую регистрацию и вход пользователя в памяти: храните `argon2_hash` вместо исходного пароля и проверяйте вход через `argon2_verify`.
3. Сравните два HMAC-тега для сообщения с помощью `Crypto->>constant_time_eq` и убедитесь, что изменение 1 символа в сообщении даёт `false`.

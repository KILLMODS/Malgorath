# Глава 37. Хеширование (`Hash`) и детерминированный `Random`

**Зачем это нужно:** контроль целостности загруженных файлов, вычисление отпечатков данных, генерация UUID, перемешивание выборок и воспроизводимые симуляции — ежедневные задачи разработчика. В Malgorath 3.4 эти функции собраны в модулях **`Hash`** и **`Random`**.

---

## 37.1. Модуль `Hash`: контрольные суммы и дайджесты

`Hash` работает как со строками и `bytes`, так и напрямую с большими файлами в потоковом режиме (без загрузки всего файла в ОЗУ).

| Метод | Назначение |
|---|---|
| `Hash->>sha256(data)` / `sha384` / `sha512` | Стандартные криптографические хеши (возвращают hex-строку) |
| `Hash->>blake3(data)` | Сверхбыстрый современный хеш BLAKE3 |
| `Hash->>hmac_sha256(key, data)` / `hmac_sha512` | Код аутентификации сообщения с ключом |
| `Hash->>crc32(data)` / `md5(data)` / `sha1(data)` | Быстрая контрольная сумма / совместимость со старыми системами |
| `Hash->>sha256_file(path)` / `sha512_file` / `blake3_file` | Потоковое хеширование файла на диске |
| `Hash->>verify_file_sha256(path, expected_hex)` | Сверка файла с эталонным SHA-256 (`true` / `false`) |

```malgorath
#[lang(3.4)]
forge::entry ["HashDemo"];
vault<Time@1.0>::bind;
#[clearance(user)]
#[budget(10000)]

seal [purity: io, depth: 8] main(): int
<{
    <imm> payload: string := "Malgorath-3.4-release" ~cost(1);
    System->>out("SHA-256: {Hash->>sha256(payload)}"); ~cost(3)
    System->>out("BLAKE3 : {Hash->>blake3(payload)}"); ~cost(3)
    System->>out("CRC32  : {Hash->>crc32(payload)}"); ~cost(2)
    System->>out("HMAC   : {Hash->>hmac_sha256(\"secret_key\", payload)}"); ~cost(3)
    return 0; ~cost(1)
}> ::end[main];
```

---

## 37.2. Модуль `Random`: случайные числа и зерно (`seed`)

Если нужно генерировать игры или тесты, которые повторяют один и тот же результат при одинаковом запуске, используйте **`Random->>seed(n)`** или изолированный генератор **`Random->>new_seeded(n)`**:

| Метод | Описание |
|---|---|
| `Random->>seed(n)` | Задаёт глобальное зерно ГПСЧ |
| `Random->>new_seeded(n)` | Создаёт независимый генератор с зерном `n` |
| `Random->>int(min, max)` / `range(min, max)` | Случайное целое число |
| `Random->>double()` | Число с плавающей точкой в `[0.0, 1.0)` |
| `Random->>bool([prob])` | Случайное `true`/`false` (опционально с вероятностью `0.0..1.0`) |
| `Random->>bytes(count)` | Случайные `bytes` заданной длины |
| `Random->>uuid()` | Генерация UUID v4 |
| `Random->>string(len [, charset])` | Случайная строка (пароль, токен) |
| `Random->>choice(arr)` / `sample(arr, k)` / `shuffle(arr)` | Выбор одного элемента, `k` уникальных или перемешивание |

```malgorath
#[lang(3.4)]
forge::entry ["RandomDemo"];
vault<Time@1.0>::bind;
#[clearance(user)]
#[budget(10000)]

seal [purity: io, depth: 8] main(): int
<{
    Random->>seed(2026); ~cost(1)
    <imm> roll: int := Random->>int(1, 6) ~cost(2);
    <imm> uid: string := Random->>uuid() ~cost(2);
    <imm> token: string := Random->>string(12) ~cost(2);
    <imm> cards := ["A", "K", "Q", "J", "10"] ~cost(1);
    <imm> picked := Random->>sample(cards, 3) ~cost(3);

    System->>out("Кубик={roll}, UUID={uid}, Token={token}"); ~cost(2)
    System->>out("Выборка карт: {picked}"); ~cost(2)
    return 0; ~cost(1)
}> ::end[main];
```

---

## Типичная ошибка

**Было (ошибка):**
```malgorath
// Хранение паролей через быстрый SHA-256 или MD5 вместо криптостойкого KDF
<imm> bad_pw_hash := Hash->>sha256(user_password) ~cost(3);
```

**Стало (верно):**
```malgorath
// Для контрольных сумм файлов используйте Hash->>sha256_file / blake3_file,
// а для паролей — Argon2 / PBKDF2 из модуля Crypto (см. Главу 38):
<imm> file_ok: bool := Hash->>verify_file_sha256("release.zip", expected_sha) ~cost(5);
```

---

## Задания

1. Напишите функцию `verify_download(in path: string, in expected_sha256: string): bool`, которая выводит как фактический хеш `Hash->>sha256_file`, так и результат `Hash->>verify_file_sha256`.
2. Создайте два независимых генератора через `Random->>new_seeded(777)` и убедитесь, что оба выдают одинаковую последовательность из 5 чисел `int(0, 100)`.
3. Сгенерируйте 5 уникальных UUID-идентификаторов и 3 случайных промокода длиной 8 символов.

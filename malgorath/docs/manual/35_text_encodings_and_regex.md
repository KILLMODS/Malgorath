# Глава 35. Продвинутый текст, кодировки (`Text`) и регулярные выражения (`Regex`)

**Зачем это нужно:** современные программы обмениваются текстами на разных языках и в разных кодировках (UTF-8, Windows-1251, CP866 для старой консоли, UTF-16), нормализуют заголовки и парсят логи сложными шаблонами. В Malgorath 3.4 эти задачи решают модули **`Text`** и **`Regex`**.

---

## 35.1. Обработка текста и кодировки (`Text`)

Основные группы методов модуля `Text`:

| Категория | Методы |
|---|---|
| Регистр и обрезка | `upper(s)`, `lower(s)`, `trim(s)`, `trim_start(s)`, `trim_end(s)`, `capitalize(s)`, `title_case(s)`, `eq_ignore_case(a, b)` |
| Длина и поиск | `len(s)`, `is_empty(s)`, `contains(s, sub)`, `starts_with(s, p)`, `ends_with(s, p)`, `count(s, sub)` |
| Разбиение и сборка | `split(s, sep)`, `join(arr, sep)`, `lines(s)`, `chars(s)`, `replace(s, old, new)`, `substring(s, start, len)` |
| Оформление и ЧПУ | `repeat(s, n)`, `reverse(s)`, `wrap(s, width)`, `pad_left/pad_right/pad_center(s, w [, ch])`, `transliterate(s)`, `slugify(s)` |
| Кодировки | `encode(s, enc_name)`, `decode(bytes, enc_name)` (`"utf-8"`, `"utf-16"`, `"windows-1251"`, `"cp866"`, `"ascii"`) |

```malgorath
#[lang(3.4)]
forge::entry ["TextEncodingsDemo"];
vault<Time@1.0>::bind;
#[clearance(user)]
#[budget(10000)]

seal [purity: io, depth: 8] main(): int
<{
    <imm> raw_title: string := "  привет, Malgorath 3.4!  " ~cost(1);
    <imm> cleaned: string := Text->>trim(raw_title) ~cost(1);
    <imm> slug: string := Text->>slugify("Запуск Проекта 2026") ~cost(2);

    System->>out("title_case: {Text->>title_case(cleaned)}"); ~cost(2)
    System->>out("translit:   {Text->>transliterate(\"Привет мир\")}"); ~cost(2)
    System->>out("slugify:    {slug}"); ~cost(2)

    // Преобразование в Windows-1251 и обратно в UTF-8
    <imm> win_bytes := Text->>encode("Отчёт №1", "windows-1251") ~cost(3);
    <imm> restored: string := Text->>decode(win_bytes, "windows-1251") ~cost(3);
    System->>out("CP1251 байт ({win_bytes->>len()}): {win_bytes->>to_hex()}"); ~cost(2)
    System->>out("Восстановлено: {restored}"); ~cost(2)
    return 0; ~cost(1)
}> ::end[main];
```

---

## 35.2. Регулярные выражения (`Regex`)

`Regex` поддерживает мгновенные разовые вызовы с паттерном и предкомпиляцию через `Regex->>compile(pattern)`:

| Метод | Описание |
|---|---|
| `Regex->>compile(pattern)` | Компилирует выражение и возвращает объект шаблона |
| `Regex->>is_match(pattern_or_re, text)` | Возвращает `true`, если найдено совпадение |
| `Regex->>find(pattern_or_re, text)` | Первое совпадение `{ text, start, end }` (или пусто) |
| `Regex->>find_all(pattern_or_re, text)` | Массив всех совпадений |
| `Regex->>captures(pattern_or_re, text)` | Группы захвата `(...)` из первого совпадения |
| `Regex->>split(pattern_or_re, text)` | Разбивает строку по шаблону |
| `Regex->>replace_all(pattern_or_re, text, repl)` | Заменяет все совпадения (поддерживает `$1`, `$2`) |

```malgorath
#[lang(3.4)]
forge::entry ["RegexDemo"];
vault<Time@1.0>::bind;
#[clearance(user)]
#[budget(10000)]

seal [purity: io, depth: 8] main(): int
<{
    <imm> log_line: string := "2026-12-16 [WARN] user=alex ip=192.168.1.45 latency=18ms" ~cost(1);

    <imm> ok: bool := Regex->>is_match("^\\d{4}-\\d{2}-\\d{2}", log_line) ~cost(3);
    <imm> caps := Regex->>captures("user=([a-zA-Z0-9_]+)\\s+ip=(\\d+\\.\\d+\\.\\d+\\.\\d+)", log_line) ~cost(4);
    <imm> masked: string := Regex->>replace_all("ip=\\d+\\.\\d+\\.\\d+\\.\\d+", log_line, "ip=***") ~cost(3);

    System->>out("Дата корректна: {ok}"); ~cost(2)
    System->>out("Группы захвата: {caps}"); ~cost(2)
    System->>out("Маскировка IP:  {masked}"); ~cost(2)
    return 0; ~cost(1)
}> ::end[main];
```

---

## Типичная ошибка

**Было (ошибка):**
```malgorath
// Забыли экранировать '\' внутри обычной строки (\\d вместо \d)
<imm> re_ok: bool := Regex->>is_match("\d+", "42") ~cost(3);
```

**Стало (верно):**
```malgorath
<imm> re_ok: bool := Regex->>is_match("\\d+", "42") ~cost(3);
System->>out("Найдено число: {re_ok}"); ~cost(2)
```

---

## Задания

1. Преобразуйте строку `"Пользователь: Иван_42"` в URL-безопасный идентификатор (`Text->>slugify`) и в CP866-байты (`Text->>encode(..., "cp866")`).
2. Напишите шаблон `Regex` для извлечения всех e-mail адресов из многострочного текста с помощью `Regex->>find_all`.
3. Замените в датах формата `DD.MM.YYYY` порядок на `YYYY-MM-DD`, используя группы захвата и `Regex->>replace_all` с шаблоном `"$3-$2-$1"`.

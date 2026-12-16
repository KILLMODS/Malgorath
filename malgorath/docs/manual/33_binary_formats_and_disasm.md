# Глава 33. Анализ бинарных форматов (`Format`) и дизассемблирование (`Disasm`)

**Зачем это нужно:** при создании инспекторов файлов, анти-подмены ресурсов, утилит сборки или инструментов обратной разработки важно уметь распознавать внутреннюю структуру бинарников (PE, ELF, PNG, ZIP, PDF и др.) и разбирать машинный код x86/x64 в читаемые инструкции. В Malgorath 3.4 это делают модули **`Format`** (только чтение) и **`Disasm`** (на базе `iced-x86`).

---

## 33.1. Модуль `Format`: разбор заголовков файлов

Все методы `Format->>*` работают **строго в режиме чтения** и принимают либо путь к файлу (`string`), либо буфер `bytes`.

| Метод | Что делает |
|---|---|
| `Format->>detect(src)` | Определяет тип файла по сигнатуре (`"PE"`, `"ELF"`, `"PNG"`, `"BMP"`, `"WAV"`, `"ZIP"`, `"JPEG"`, `"PDF"`, `"UNKNOWN"`) |
| `Format->>parse(src)` | Автоматически определяет формат и возвращает `map` с разобранными полями |
| `Format->>pe(src)` | Подробный разбор Windows PE (`.exe`/`.dll`): разрядность, точка входа, секции (`.text`, `.rdata`, ...), таблицы |
| `Format->>elf(src)` | Разбор Linux ELF: класс (32/64), архитектура, точка входа, заголовки программ |
| `Format->>png(src)` / `bmp` / `jpeg` | Габариты, глубина цвета, чанки/теги |
| `Format->>wav(src)` | Частота дискретизации, каналы, битность звука |
| `Format->>zip(src)` / `pdf(src)` | Число записей/страниц, метаданные |

```malgorath
#[lang(3.4)]
forge::entry ["FormatInspect"];
vault<Time@1.0>::bind;
#[clearance(user)]
#[budget(10000)]

seal [purity: io, depth: 8] main(): int
<{
    // Пример с буфером PNG-сигнатуры и инспекцией файла
    <imm> sig := Bytes->>from_array([0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]) ~cost(2);
    System->>out("Определён формат буфера: {Format->>detect(sig)}"); ~cost(2)

    forge_try
    <{
        <imm> info := Format->>parse("assets/icon.png") ~cost(5);
        System->>out("Разбор PNG: {info}"); ~cost(2)
    }>
    forge_catch (err)
    <{
        System->>out("Файл не найден или повреждён: {err}"); ~cost(2)
    }> ::end[forge_try];

    return 0; ~cost(1)
}> ::end[main];
```

---

## 33.2. Модуль `Disasm`: дизассемблирование x86 / x64

`Disasm` декодирует машинный код (из `bytes` или hex-строки) и секции реальных исполняемых файлов PE.

| Метод | Аргументы и результат |
|---|---|
| `Disasm->>decode(bytes_or_hex, bits [, base_addr [, limit]])` | Декодирует инструкции (32 или 64 бит), возвращая массив `map` (`address`, `bytes`, `mnemonic`, `text`, `kind`) |
| `Disasm->>find_calls(bytes, bits [, base_addr])` | Фильтрует только инструкции вызова (`call`) |
| `Disasm->>find_jumps(bytes, bits [, base_addr])` | Фильтрует только переходы (`jmp`, `je`, `jne`, ...) |
| `Disasm->>find_strings(bytes_or_path [, min_len])` | Извлекает печатные ASCII-строки (массив `{ offset, text }`) |
| `Disasm->>decode_pe_section(pe_path [, section [, limit]])` | Дизассемблирует указанную секцию PE-файла (по умолчанию `".text"`) |

```malgorath
#[lang(3.4)]
forge::entry ["DisasmDemo"];
vault<Time@1.0>::bind;
#[clearance(user)]
#[budget(10000)]

seal [purity: io, depth: 8] main(): int
<{
    // Пролог функции x86-64: push rbp; mov rbp, rsp; mov eax, 42; pop rbp; ret
    <imm> machine_code := "55 48 89 E5 B8 2A 00 00 00 5D C3" ~cost(1);
    <imm> insns := Disasm->>decode(machine_code, 64, 0x401000, 32) ~cost(10);

    loopforge#each(ins in insns)
    <{
        <imm> addr: int := ins["address"] ~cost(1);
        <imm> text: string := ins["text"] ~cost(1);
        <imm> kind: string := ins["kind"] ~cost(1);
        System->>out("0x{addr:08X}  {text:<24} ; {kind}"); ~cost(2)
    }> ::end[loopforge];

    // Поиск ASCII-строк в байтовом потоке
    <imm> bin := Bytes->>from_string("\x00\x01MalgorathEngine\x00OK") ~cost(2);
    <imm> strings := Disasm->>find_strings(bin, 4) ~cost(5);
    System->>out("Найденные строки: {strings}"); ~cost(2)
    return 0; ~cost(1)
}> ::end[main];
```

Вывод:
```
0x00401000  push rbp                 ; other
0x00401001  mov rbp,rsp              ; other
0x00401004  mov eax,2Ah              ; other
0x00401009  pop rbp                  ; other
0x0040100A  ret                      ; ret
```

---

## Типичная ошибка

**Было (ошибка):**
```malgorath
// Передана разрядность 16 (поддерживаются только 32 или 64)
<imm> out := Disasm->>decode("55 C3", 16) ~cost(5);
```

**Стало (верно):**
```malgorath
<imm> out := Disasm->>decode("55 C3", 64, 0x1000) ~cost(5);
System->>out("Инструкций: {out->>len()}"); ~cost(2)
```

---

## Задания

1. Напишите функцию, принимающую путь к файлу, которая вызывает `Format->>detect(path)` и выводит сводку полей из `Format->>parse(path)`.
2. Передайте hex-код `"E8 05 00 00 00 74 02 90 C3"` в `Disasm->>find_calls` и `Disasm->>find_jumps` (64 бит) и проверьте найденные смещения.
3. Извлеките все ASCII-строки длиной не менее 6 символов из любого локального бинарного файла через `Disasm->>find_strings(path, 6)`.

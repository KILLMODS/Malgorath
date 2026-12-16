# Глава 32. Потоковый бинарный ввод-вывод, `Bytes` и `mmap`

**Зачем это нужно:** читать целиком файл на несколько гигабайт в строку неэффективно и опасно по памяти. В Malgorath 3.4 для работы с бинарными данными есть тип **`bytes`** (динамический байтовый буфер), потоковое чтение кусками (`read_chunk`), безопасное точечное патчирование (`patch_bytes` с резервной копией `.bak`) и отображение файлов в память (**`mmap`**).

---

## 32.1. Тип `bytes` и его методы

Буфер байтов `bytes` создаётся тремя конструкторами и поддерживает удобные методы:

```malgorath
#[lang(3.4)]
forge::entry ["BytesDemo"];
vault<Time@1.0>::bind;
#[clearance(user)]
#[budget(5000)]

seal [purity: io, depth: 8] main(): int
<{
    <imm> b1 := Bytes->>from_string("MLG") ~cost(2);
    b1->>push(0x34); ~cost(1) // добавить байт 0..255
    <imm> b2 := Bytes->>from_array([0x4D, 0x5A, 0x90, 0x00]) ~cost(2);

    System->>out("len={b1->>len()}, hex={b1->>to_hex()}, str={b1->>to_string()}"); ~cost(3)
    System->>out("b2[1] = {b2->>get(1)}, slice(0,2) = {b2->>slice(0, 2)->>to_hex()}"); ~cost(3)

    b2->>set(2, 0xFF); ~cost(1)
    System->>out("после set: {b2->>to_hex()}"); ~cost(2)
    return 0; ~cost(1)
}> ::end[main];
```

Основные методы экземпляра `bytes`: `len()`, `is_empty()`, `clear()`, `push(b)`, `get(i)`, `set(i, b)`, `slice(start, end)`, `iter()`, `to_string()`, `to_hex()`.

---

## 32.2. Потоковое чтение блоками (`read_chunk`) и точечный патч (`patch_bytes`)

Метод `File->>read_chunk(handle, chunk_size)` читает очередные `chunk_size` байт и возвращает `option<bytes>` (`None` в конце файла), а `File->>patch_bytes(path, offset, bytes [, no_backup])` обновляет нужный участок файла.

```malgorath
#[lang(3.4)]
forge::entry ["BinaryStreamDemo"];
vault<Files@1.0>::bind;
#[clearance(user)]
#[budget(20000)]

seal [purity: io, depth: 8] main(): int
<{
    // Подготовим тестовый бинарный файл
    <imm> w := File->>open("sample.bin", "w") ~cost(3);
    File->>write_bytes(w, Bytes->>from_array([0x4D, 0x4C, 0x47, 0x01, 0x10, 0x20, 0x30, 0x40])); ~cost(3)
    File->>close(w); ~cost(2)

    // Точечно заменим 2 байта начиная со смещения 4 (по умолчанию создаётся sample.bin.bak)
    File->>patch_bytes("sample.bin", 4, Bytes->>from_array([0xAA, 0xBB])); ~cost(5)

    // Потоковое чтение порциями по 4 байта
    <imm> r := File->>open("sample.bin", "r") ~cost(3);
    defer File->>close(r);

    <mut> chunk_idx: int := 0 ~cost(1);
    loopforge#infinite
    <{
        match (File->>read_chunk(r, 4))
        <{
            Some(chunk) => <{
                System->>out("Блок #{chunk_idx}: {chunk->>to_hex()}"); ~cost(2)
                chunk_idx := chunk_idx + 1; ~cost(1)
            }>,
            None => <{
                break_forge; ~cost(1)
            }>
        }> ::end[match];
    }> ::end[loopforge];

    return 0; ~cost(1)
}> ::end[main];
```

---

## 32.3. Отображение файла в память (`File->>mmap_*`)

**Memory-mapped I/O (`mmap`)** позволяет операционной системе проецировать содержимое файла в адресное пространство процесса и мгновенно читать числа или искать сигнатуры без копирования всего файла целиком.

| Метод | Назначение |
|---|---|
| `File->>mmap_open(path)` | Открывает отображение файла (только чтение) и возвращает дескриптор `mm` |
| `File->>mmap_len(mm)` | Размер отображённого файла в байтах |
| `File->>mmap_read_u8/u16/u32/u64(mm, offset)` | Читает Little-Endian целое со смещения `offset` с проверкой границ |
| `File->>mmap_read_bytes(mm, offset, count)` | Читает `count` байт начиная с `offset` |
| `File->>mmap_find(mm, pattern)` | Ищет последовательность байтов/строки в отображении (возвращает смещение или `-1`) |
| `File->>mmap_close(mm)` | Закрывает отображение (при забытом закрытии VM выведет `[W001]`) |

```malgorath
#[lang(3.4)]
forge::entry ["MmapDemo"];
vault<Files@1.0>::bind;
#[clearance(user)]
#[budget(10000)]

seal [purity: io, depth: 8] main(): int
<{
    <imm> mm := File->>mmap_open("sample.bin") ~cost(5);
    defer File->>mmap_close(mm);

    <imm> total: int := File->>mmap_len(mm) ~cost(1);
    <imm> magic32: int := File->>mmap_read_u32(mm, 0) ~cost(2);
    <imm> found_off: int := File->>mmap_find(mm, Bytes->>from_array([0xAA, 0xBB])) ~cost(3);

    System->>out("Размер={total} байт, header=0x{magic32:08X}, сигнатура AA BB на смещении {found_off}"); ~cost(3)
    return 0; ~cost(1)
}> ::end[main];
```

---

## Типичная ошибка

**Было (ошибка):**
```malgorath
// Открыли mmap, но забыли вызвать File->>mmap_close(mm) -> предупреждение [W001]
// или вышли за границы файла в File->>mmap_read_u64(mm, 100000)
<imm> mm := File->>mmap_open("sample.bin") ~cost(5);
<imm> b: int := File->>mmap_read_u8(mm, 0) ~cost(2);
```

**Стало (верно):**
```malgorath
<imm> mm := File->>mmap_open("sample.bin") ~cost(5);
defer File->>mmap_close(mm);
branch (File->>mmap_len(mm) >= 1:
    <imm> b: int := File->>mmap_read_u8(mm, 0) ~cost(2);
    System->>out("Первый байт: 0x{b:02X}"); ~cost(2)
);
```

---

## Задания

1. Напишите утилиту `hex_dump_file(in path: string)`, которая читает файл кусками по 16 байт через `File->>read_chunk` и печатает смещение и hex-строку каждого блока.
2. Откройте любой файл на диске через `File->>mmap_open`, проверьте его длину и найдите первое вхождение ASCII-строки `"Malgorath"` через `File->>mmap_find`.
3. Используйте `File->>patch_bytes` для замены заголовка тестового 64-байтного файла и проверьте, что создался файл `.bak`.

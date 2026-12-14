# Глава 16. Учебные проекты 6-10

Зачем это нужно: освоить работу с бинарными форматами, сжатием и алгоритмами.

## Проект 6. Поиск сигнатуры байтов

Цель: найти все позиции нужной последовательности байтов внутри файла.
Полный файл: `examples/19_proj06_pattern_search.mlg`.

```malgorath
#[lang(3.0)]
forge::entry["proj06_find"];
vault<Program@1.0, System@1.0, Files@1.0>::bind;
#[clearance(user)]
#[budget(90)]

open<imm> hw: FileHandle :=
    File->>open("fw.bin", "write")->>unwrap()
    ~cost(1) ~mem(stack);
File->>write_bytes(hw, Bytes->>from_array(
    [0x01, 0xDE, 0xAD, 0x22, 0xDE, 0xAD]))->>unwrap();
File->>close(hw)->>unwrap();

open<imm> sig: bytes :=
    Bytes->>from_array([0xDE, 0xAD]) ~cost(1) ~mem(heap);
open<imm> hr: FileHandle :=
    File->>open("fw.bin", "read")->>unwrap()
    ~cost(1) ~mem(stack);
open<imm> pos: option<int> :=
    File->>find_bytes(hr, sig)->>unwrap()
    ~cost(1) ~mem(stack);
System->>echoln(System->>format("Найдено: {}", pos));
File->>close(hr)->>unwrap();
File->>delete("fw.bin")->>unwrap();
```

Разбор по строкам:
- Строки 7-15: пишем тестовые данные и задаём шаблон `[0xDE, 0xAD]`.
- Строки 19-22: `find_bytes` возвращает первое смещение в виде `Some(индекс)` или `None`.

Типичная ошибка: не сдвигать курсор `File->>seek` на `pos + 1` при поиске всех вхождений.
Усложни сам: посчитай в цикле все вхождения сигнатуры в файле.

## Проект 7. Чтение заголовка файла

Цель: определить формат файла (ELF, ZIP, PE или PNG) по его первым байтам.
Полный файл: `examples/20_proj07_header_reader.mlg`.

```malgorath
#[lang(3.0)]
forge::entry["proj07_hdr"];
vault<Program@1.0, System@1.0, Files@1.0>::bind;
#[clearance(user)]
#[budget(90)]

open<imm> hz: FileHandle :=
    File->>open("a.zip", "write")->>unwrap()
    ~cost(1) ~mem(stack);
File->>write_bytes(hz, Bytes->>from_array(
    [0x50, 0x4B, 0x03, 0x04, 0x14, 0x00]))->>unwrap();
File->>close(hz)->>unwrap();

open<imm> info: map<string, string> :=
    File->>read_header("a.zip")->>unwrap()
    ~cost(1) ~mem(heap);
System->>echoln("Формат: " +
    info->>get("format")->>unwrap_or("?"));
File->>delete("a.zip")->>unwrap();
```

Разбор по строкам:
- Строки 7-12: пишем магические байты ZIP (`50 4B 03 04`).
- Строки 14-18: `File->>read_header` разбирает заголовок только на чтение и возвращает словарь.

Типичная ошибка: передавать слишком короткий или пустой файл без проверки `is_ok()`.
Усложни сам: проверь сигнатуру PNG `[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]`.

## Проект 8. Архиватор RLE

Цель: сжать повторяющиеся байты парами `(число_повторов, байт)` и восстановить обратно.
Полный файл: `examples/21_proj08_rle_archiver.mlg`.

```malgorath
#[lang(3.0)]
forge::entry["proj08_rle"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(90)]

seal[purity: pure, depth: 6]
pack(in data: bytes): bytes <{
    open<mut> out: bytes :=
        Bytes->>new(0) ~cost(1) ~mem(heap);
    open<mut> i: int := 0 ~cost(1) ~mem(stack);
    while (i < data->>len()) <{
        open<imm> v: byte :=
            data->>get(i) ~cost(1) ~mem(stack);
        open<mut> k: int := 1 ~cost(1) ~mem(stack);
        while (i + k < data->>len() && k < 255 &&
               data->>get(i + k) == v) <{
            k := k + 1;
        }>
        out->>push(k);
        out->>push(cast<int>(v));
        i := i + k;
    }>
    seal_return out;
}> ::end[pack];

open<imm> s: bytes :=
    Bytes->>from_string("AAAAABBB") ~cost(1) ~mem(heap);
open<imm> p: bytes := pack(s) ~cost(1) ~mem(heap);
System->>echoln(System->>format("Было {}, стало {}",
    s->>len(), p->>len()));
```

Разбор по строкам:
- Строки 7-22: функция подсчитывает серии одинаковых байтов длиной до 255.
- Строки 25-29: проверяем сжатие строки из 8 байт в 4 байта.

Типичная ошибка: не ограничивать серию `k < 255`, из-за чего счётчик не поместится в один байт.
Усложни сам: добавь функцию распаковки `unpack` из `examples/21_proj08_rle_archiver.mlg`.

## Проект 9. Сравнение сортировок

Цель: сравнить число операций пузырьковой и быстрой сортировки.
Полный файл: `examples/22_proj09_sort_benchmark.mlg`.

```malgorath
#[lang(3.0)]
forge::entry["proj09_sort"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(90)]

seal[purity: pure, depth: 8]
bubble(ref arr: array<int>): int <{
    open<imm> n: int := arr->>len() ~cost(1) ~mem(stack);
    open<mut> ops: int := 0 ~cost(1) ~mem(stack);
    for (i: int := 0; i < n; i := i + 1) <{
        for (j: int := 0; j + 1 < n - i; j := j + 1) <{
            ops := ops + 1;
            if (arr[j] > arr[j + 1]) <{
                open<imm> t: int :=
                    arr[j] ~cost(1) ~mem(stack);
                arr[j] := arr[j + 1];
                arr[j + 1] := t;
            }>
        }>
    }>
    seal_return ops;
}> ::end[bubble];

open<mut> a: array<int> := [5, 1, 4, 2] ~cost(1) ~mem(heap);
open<imm> ops: int := bubble(a) ~cost(1) ~mem(stack);
System->>echoln(
    System->>format("Отсортировано: {} ({})", a, ops)
);
```

Разбор по строкам:
- Строка 8: параметр `ref arr` позволяет менять список прямо внутри функции.
- Строки 11-21: два вложенных цикла меняют соседние элементы и считают сравнения.

Типичная ошибка: передать `in arr` вместо `ref arr`, тогда компилятор запретит менять элементы.
Усложни сам: добавь замер реального времени через `Time->>start_stopwatch()`.

## Проект 10. Мини-блокнот

Цель: дописывать заметки в текстовый файл и выводить их пронумерованным списком.
Полный файл: `examples/23_proj10_mini_notepad.mlg`.

```malgorath
#[lang(3.0)]
forge::entry["proj10_note"];
vault<Program@1.0, System@1.0, Files@1.0>::bind;
#[clearance(user)]
#[budget(90)]

seal[purity: io, depth: 6]
add_note(in p: string, in txt: string):
result<void, IoError> <{
    open<imm> h: FileHandle :=
        File->>open(p, "append")? ~cost(1) ~mem(stack);
    File->>write_text(h, txt + "\n")?;
    File->>close(h)?;
    seal_return Ok();
}> ::end[add_note];

open<imm> f: string := "notes.txt" ~cost(1) ~mem(heap);
add_note(f, "Первая заметка")->>unwrap();
add_note(f, "Вторая заметка")->>unwrap();
System->>echoln(File->>read_all_text(f)->>unwrap());
File->>delete(f)->>unwrap();
```

Разбор по строкам:
- Строки 7-15: функция `add_note` открывает файл в режиме `"append"` и дописывает строку.
- Строки 17-21: добавляем две записи, печатаем весь список и удаляем временный файл.

Типичная ошибка: открыть файл в режиме `"write"` вместо `"append"`, стирая старые заметки.
Усложни сам: сделай меню ввода через `System->>input`, чтобы добавлять заметки с клавиатуры.

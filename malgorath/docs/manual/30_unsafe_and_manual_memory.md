# Глава 30. Низкоуровневая память: блоки `unsafe` и модуль `Mem`

**Зачем это нужно:** при работе с внешними C-библиотеками, драйверными структурами, бинарными протоколами и аппаратными буферами иногда требуется напрямую выделять байтовый блок, смещать указатель и читать/записывать слова заданной разрядности. В Malgorath 3.4 это делается явно и под строгим контролем безопасности.

---

## 30.1. Требования доступа к `Mem`

Операции с управляемыми указателями `Mem->>*` проверяются компилятором и VM на три вещи:
1. Наличие блока **`unsafe <{ ... }> ::end[unsafe];`** (или аннотации `#[memory(manual)]` / допуска `#[clearance(root)]`).
2. **Проверка границ (bounds check):** попытка чтения/записи за пределами выделенного размера вызывает ошибку **`E032`**.
3. **Защита от `use-after-free` и `double-free`:** обращение после `Mem->>free(ptr)` или повторный `Mem->>free(ptr)` немедленно останавливаются ошибкой **`E031`**.
4. **Контроль утечек (`W002`):** при завершении программы VM предупреждает о каждом блоке, для которого забыли вызвать `Mem->>free()`.

---

## 30.2. Полный справочник методов `Mem`

| Метод | Назначение |
|---|---|
| `Mem->>alloc(size)` | Выделяет нулевой буфер размером `1..268435456` байт, возвращает указатель `ptr` |
| `Mem->>realloc(ptr, new_size)` | Изменяет размер блока и возвращает новый `ptr` |
| `Mem->>free(ptr)` | Освобождает блок |
| `Mem->>ptr_add(ptr, delta)` | Смещает указатель на `delta` байт (положительное или отрицательное) |
| `Mem->>size(ptr)` | Оставшийся размер от текущего смещения указателя до конца блока |
| `Mem->>is_valid(ptr)` | Возвращает `true`, если блок ещё не освобождён и смещение корректно |
| `Mem->>read_u8/u16/u32/u64/i64(ptr)` | Читает целое число (Little-Endian) по адресу `ptr` |
| `Mem->>write_u8/u16/u32/u64/i64(ptr, val)` | Записывает целое число (Little-Endian) по адресу `ptr` |
| `Mem->>read_bytes(ptr, count)` | Читает `count` байт в `bytes` |
| `Mem->>write_bytes(ptr, bytes)` | Записывает `bytes` начиная с `ptr` |
| `Mem->>copy(dst, src, count)` | Безопасное копирование `count` байт между блоками |
| `Mem->>fill(ptr, byte, count)` | Заполнение области значением `byte` |
| `Mem->>compare(a, b, count)` | Побайтовое сравнение (`-1`, `0`, `1`) |

---

## 30.3. Практический пример: упаковка заголовка пакета

```malgorath
#[lang(3.4)]
forge::entry ["UnsafeMemDemo"];
vault<Time@1.0>::bind;
#[clearance(root)]
#[budget(10000)]

seal [purity: system, depth: 8] main(): int
<{
    unsafe
    <{
        <imm> buf := Mem->>alloc(16) ~cost(5);
        defer Mem->>free(buf); // Гарантированное освобождение без утечки W002

        // Записываем магическое число, версию и длину по смещениям
        Mem->>write_u32(buf, 0x4D4C4700); ~cost(2)
        <imm> p_ver := Mem->>ptr_add(buf, 4) ~cost(1);
        Mem->>write_u16(p_ver, 304); ~cost(2)
        <imm> p_payload := Mem->>ptr_add(buf, 6) ~cost(1);
        Mem->>write_bytes(p_payload, Bytes->>from_string("DATA")); ~cost(3)

        <imm> magic: int := Mem->>read_u32(buf) ~cost(2);
        <imm> ver: int := Mem->>read_u16(p_ver) ~cost(2);
        <imm> raw := Mem->>read_bytes(buf, 10) ~cost(2);

        System->>out("Magic=0x{magic:08X}, Ver={ver}, Bytes={raw->>to_hex()}"); ~cost(3)
    }> ::end[unsafe];

    return 0; ~cost(1)
}> ::end[main];
```

---

## 30.4. Защитный шаблон: `defer Mem->>free(...)`

Всегда ставьте `defer Mem->>free(ptr);` на следующей же строке после `Mem->>alloc(...)`. Тогда даже при ошибке внутри `forge_try` или досрочном `return` вы никогда не получите предупреждение об утечке `[W002]`.

---

## Типичная ошибка

**Было (ошибка):**
```malgorath
#[clearance(user)] // Недостаточный допуск! Нужен #[clearance(root)]
seal [purity: system, depth: 4] bad_mem(): void <{
    unsafe <{
        <imm> p := Mem->>alloc(8) ~cost(2);
        Mem->>write_u64(p, 123); ~cost(2)
        Mem->>free(p); ~cost(2)
        // Повторное чтение после free вызывает E031!
        <imm> x: int := Mem->>read_u64(p) ~cost(2);
    }> ::end[unsafe];
}> ::end[bad_mem];
```

**Стало (верно):**
```malgorath
#[clearance(root)]
seal [purity: system, depth: 4] safe_mem(): int <{
    <mut> x: int := 0 ~cost(1);
    unsafe <{
        <imm> p := Mem->>alloc(8) ~cost(2);
        defer Mem->>free(p);
        Mem->>write_u64(p, 123); ~cost(2)
        x := Mem->>read_u64(p); ~cost(2)
    }> ::end[unsafe];
    return x; ~cost(1)
}> ::end[safe_mem];
```

---

## Задания

1. Выделите два буфера по 32 байта с помощью `Mem->>alloc(32)`. Заполните первый байтом `0xAA` (`Mem->>fill`), скопируйте 16 байт во второй (`Mem->>copy`) и сравните первые 16 байт через `Mem->>compare`.
2. Убедитесь, что `defer Mem->>free(p);` предотвращает предупреждение `[W002]` даже при раннем выходе из функции.
3. Реализуйте функцию записи и чтения 3D-вектора (`3` числа `u32`) в буфере размером 12 байт с использованием `Mem->>ptr_add`.

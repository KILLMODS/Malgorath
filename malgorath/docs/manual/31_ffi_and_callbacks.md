# Глава 31. Динамические библиотеки FFI и обратные вызовы (`callbacks`)

**Зачем это нужно:** на компьютере уже есть тысячи системных и сторонних библиотек (`.dll` в Windows, `.so` в Linux, `.dylib` в macOS). Модуль **`Ffi`** в Malgorath 3.4 (на базе `libloading`) позволяет загружать такие библиотеки во время выполнения, проверять наличие экспортируемых символов, вызывать C-функции, маршалить C-структуры и регистрировать обратные вызовы (`callback`).

---

## 31.1. Допуск и жизненный цикл FFI-библиотеки

Вызов методов `Ffi->>*` требует уровня допуска не ниже **`#[clearance(kernel)]`** (или `#[clearance(root)]`). При более низком уровне компилятор/VM выдаст ошибку **`E028`**.

| Метод | Описание |
|---|---|
| `Ffi->>open(path)` / `load(path)` | Загружает DLL/SO и возвращает числовой дескриптор `lib_id` |
| `Ffi->>close(lib_id)` | Выгружает библиотеку |
| `Ffi->>has_symbol(lib_id, name)` | Проверяет, экспортирует ли библиотека функцию с именем `name` |
| `Ffi->>call(lib_id, symbol, ...args)` / `call_i64` / `call_stdcall` | Вызывает C-функцию (до 4 целочисленных или указательных аргументов) |
| `Ffi->>call_cstr(lib_id, symbol, str_arg)` | Передаёт нуль-терминированную C-строку `*const c_char`, возвращает `i64` |
| `Ffi->>read_cstr(ptr_addr)` | Читает C-строку из сырого адреса памяти |
| `Ffi->>pack_struct(struct_val)` | Упаковывает `struct` (желательно с `#[c_layout]`) в `bytes` |
| `Ffi->>callback(seal_fn)` | Регистрирует функцию `seal` как callback и возвращает `cb_id` |
| `Ffi->>release_callback(cb_id)` | Освобождает зарегистрированный callback |

---

## 31.2. Пример вызова системной библиотеки

На Windows системная `kernel32.dll` экспортирует `GetCurrentProcessId` и `GetTickCount64` (в Linux можно открыть `libc.so.6` и вызвать `getpid` / `strlen`).

```malgorath
#[lang(3.4)]
forge::entry ["FfiDemo"];
vault<Time@1.0>::bind;
#[clearance(kernel)]
#[budget(10000)]

#[c_layout]
struct RectC {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32
};

seal [purity: system, depth: 8] on_tick(in code: int): int
<{
    System->>out("Сработал callback с кодом: {code}"); ~cost(2)
    return code + 1; ~cost(1)
}> ::end[on_tick];

seal [purity: system, depth: 8] main(): int
<{
    // Упаковка C-структуры в бинарный буфер
    <imm> rect: RectC := RectC { left: 10, top: 20, right: 310, bottom: 220 } ~cost(1);
    <imm> packed := Ffi->>pack_struct(rect) ~cost(3);
    System->>out("RectC в памяти ({packed->>len()} байт): {packed->>to_hex()}"); ~cost(3)

    // Загрузка библиотеки (пример для Linux; на Windows укажите "kernel32.dll" и "GetCurrentProcessId")
    forge_try
    <{
        <imm> lib: int := Ffi->>open("libc.so.6") ~cost(5);
        defer Ffi->>close(lib);

        branch (Ffi->>has_symbol(lib, "getpid"):
            <imm> pid: int := Ffi->>call_i64(lib, "getpid") ~cost(5);
            System->>out("PID процесса через libc: {pid}"); ~cost(2)
        );

        branch (Ffi->>has_symbol(lib, "strlen"):
            <imm> slen: int := Ffi->>call_cstr(lib, "strlen", "Malgorath") ~cost(5);
            System->>out("strlen(\"Malgorath\") = {slen}"); ~cost(2)
        );
    }>
    forge_catch (err)
    <{
        System->>out("Библиотека недоступна на этой ОС: {err}"); ~cost(2)
    }> ::end[forge_try];

    // Регистрация и освобождение callback
    <imm> cb_id: int := Ffi->>callback(on_tick) ~cost(2);
    System->>out("Зарегистрирован callback #{cb_id}"); ~cost(2)
    Ffi->>release_callback(cb_id); ~cost(1)
    return 0; ~cost(1)
}> ::end[main];
```

---

## 31.3. Правила безопасности для FFI

1. Обязательно проверяйте **`Ffi->>has_symbol(lib, name)`** перед вызовом неизвестного символа в разных версиях ОС.
2. Помечайте структуры, передаваемые в C-код, атрибутом **`#[c_layout]`** и используйте точные типы полей (`i32`, `u32`, `i64`, `u64`, `double`, `byte`).
3. Не передавайте в `Ffi->>read_cstr(addr)` непроверенные или неинициализированные числа — читайте только адреса, которые вернула доверенная C-функция (при `0` функция безопасно возвращает пустую строку `""`).
4. Всегда закрывайте библиотеку через `defer Ffi->>close(lib);`.

---

## Типичная ошибка

**Было (ошибка):**
```malgorath
#[clearance(user)] // E028: нужен как минимум kernel!
seal [purity: io, depth: 4] main(): int <{
    <imm> lib: int := Ffi->>open("kernel32.dll") ~cost(5);
    return 0; ~cost(1)
}> ::end[main];
```

**Стало (верно):**
```malgorath
#[clearance(kernel)]
seal [purity: system, depth: 4] main(): int <{
    <imm> lib: int := Ffi->>open("kernel32.dll") ~cost(5);
    defer Ffi->>close(lib);
    return 0; ~cost(1)
}> ::end[main];
```

---

## Задания

1. Напишите `#[c_layout] struct PointC { x: i32, y: i32 }` и проверьте, что `Ffi->>pack_struct(...)` даёт ровно 8 байт в формате Little-Endian.
2. Загрузите системную библиотеку вашей ОС (`kernel32.dll` или `libc.so.6`), проверьте наличие двух символов и аккуратно закройте её через `defer`.
3. Оберните `Ffi->>open` в `forge_try / forge_catch`, чтобы при отсутствии файла `"missing.dll"` программа не падала, а выводила понятное сообщение.

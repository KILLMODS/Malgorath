# Глава 18. Точные целые типы и побитовые операции

Зачем это нужно: чтобы экономить память, контролировать переполнение чисел и работать с флагами, масками и бинарными протоколами.

## Точные целочисленные типы

Обычный тип `int` в Malgorath — это 64-битное знаковое целое число (`i64`). Когда требуется точный размер в байтах (например, для бинарных форматов, сетевых пакетов или FFI), выбирают конкретный целый тип:

| Тип | Размер | Диапазон значений |
| --- | --- | --- |
| `i8` | 1 байт | `-128 .. 127` |
| `i16` | 2 байта | `-32 768 .. 32 767` |
| `i32` | 4 байта | `-2 147 483 648 .. 2 147 483 647` |
| `i64` / `int` | 8 байт | `-9.22e18 .. 9.22e18` |
| `u8` / `byte` | 1 байт | `0 .. 255` |
| `u16` | 2 байта | `0 .. 65 535` |
| `u32` | 4 байта | `0 .. 4 294 967 295` |
| `u64` | 8 байт | `0 .. 18 446 744 073 709 551 615` |

Преобразование между размерами выполняется строго явно через `cast<Тип>(...)`.

```malgorath
#[lang(3.4)]
forge::entry["numeric_types"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(40)]

open<imm> port: u16 := cast<u16>(8080) ~cost(1) ~mem(stack);
open<imm> temp: i8 := cast<i8>(-15) ~cost(1) ~mem(stack);
open<imm> b: byte := cast<byte>(0xFF) ~cost(1) ~mem(stack);
System->>echoln("port={port}, temp={temp}, byte={b}");
```

## Безопасная арифметика при переполнении

По умолчанию арифметика `+`, `-`, `*` останавливает программу при выходе за границы типа с ошибкой `E023 OverflowError`. Если нужен управляемый результат, используйте методы:

- `checked_add(n)` / `checked_sub(n)` / `checked_mul(n)` — возвращают `option<T>` (`None` при переполнении);
- `wrapping_add(n)` / `wrapping_sub(n)` / `wrapping_mul(n)` — «оборачивают» значение по модулю $2^k$.

```malgorath
#[lang(3.4)]
forge::entry["safe_overflow"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(40)]

open<imm> a: u8 := cast<u8>(250) ~cost(1) ~mem(stack);
open<imm> wrapped: u8 := a->>wrapping_add(10) ~cost(1) ~mem(stack);
open<imm> checked: option<u8> := a->>checked_add(10) ~cost(1) ~mem(stack);
System->>echoln("wrapped={wrapped}, is_none={checked->>is_none()}");
```

Результат:

```text
wrapped=4, is_none=true
```

## Побитовые операции

Для работы с отдельными битами и масками прав доступа предусмотрены 6 побитовых операторов:

- `a & b` — побитовое «И» (проверка или сброс флага);
- `a | b` — побитовое «ИЛИ» (установка флага);
- `a ^ b` — исключающее «ИЛИ» (переключение бита);
- `~a` — побитовая инверсия (дополнение до единицы);
- `a << n` — сдвиг влево (умножение на $2^n$);
- `a >> n` — сдвиг вправо (деление на $2^n$).

```malgorath
#[lang(3.4)]
forge::entry["bitwise_flags"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(40)]

open<imm> READ: int := 1 << 0 ~cost(1) ~mem(stack);
open<imm> WRITE: int := 1 << 1 ~cost(1) ~mem(stack);
open<imm> EXEC: int := 1 << 2 ~cost(1) ~mem(stack);

open<mut> perms: int := READ | WRITE ~cost(1) ~mem(stack);
open<imm> can_write: bool := (perms & WRITE) != 0 ~cost(1) ~mem(stack);
perms := perms ^ WRITE;
open<imm> after_toggle: bool := (perms & WRITE) != 0 ~cost(1) ~mem(stack);

System->>echoln("маска={perms:04b}, write_до={can_write}, write_после={after_toggle}");
```

## Типичная ошибка

Неявное смешивание `int` и `u8` (или переполнение без `wrapping_*`) вызывает ошибку компилятора или VM.

Было (ошибка):

```malgorath
open<imm> x: u8 := 255;
open<imm> y: u8 := x + 1;
```

Стало (верно):

```malgorath
open<imm> x: u8 := cast<u8>(255) ~cost(1) ~mem(stack);
open<imm> y: u8 := x->>wrapping_add(1) ~cost(1) ~mem(stack);
```

## Задания

1. Напишите программу, которая хранит в одном `int` три битовых флага (`1 << 0`, `1 << 1`, `1 << 2`) и проверяет наличие каждого.
2. Упакуйте два байта `hi := 0xAB` и `lo := 0xCD` в одно число `u16` через `(cast<int>(hi) << 8) | cast<int>(lo)` и выведите в шестнадцатеричном виде.
3. Проверьте разницу между `checked_mul` и `wrapping_mul` для `u8` с числами `20` и `20`.

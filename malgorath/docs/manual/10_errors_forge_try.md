# Глава 10. Ошибки и их обработка

Зачем это нужно: чтобы программа не падала при неверных данных или сбое диска.

## Типы option и result

- `option<T>` хранит либо `Some(значение)`, либо `None` (пусто).
- `result<T, E>` хранит либо успех `Ok(значение)`, либо ошибку `Err(причина)`.

Чтобы безопасно достать значение:
- метод `unwrap_or(запас)` вернёт запасное значение вместо падения;
- оператор `?` внутри функции вернёт `Err(...)` наверх, если операция не удалась.

## Блок forge_try

Конструкция `forge_try <{ ... }> ::fault(err: Ошибка) <{ ... }> ::seal_err;`
перехватывает сбой и выполняет запасной код.

## Пример кода

```malgorath
#[lang(3.0)]
forge::entry["errors"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(50)]

seal[purity: pure, depth: 4]
safe_div(in a: double, in b: double):
result<double, MathError> <{
    if (b == 0.0) <{
        seal_return Err("Деление на ноль");
    }>
    seal_return Ok(a / b);
}> ::end[safe_div];

open<imm> res: result<double, MathError> :=
    safe_div(10.0, 0.0) ~cost(1) ~mem(stack);
if (res->>is_ok()) <{
    System->>echoln(res->>unwrap());
}> else <{
    System->>echoln("Ошибка: " + res->>err_message());
}>
```

## Что выведет программа

```text
Ошибка: Деление на ноль
```

## Типичная ошибка

Вызывать `->>unwrap()` без проверки `is_ok()`.
Если внутри лежит `Err(...)`, программа остановится с ошибкой `E026 UnwrapError`.

Было (ошибка):

```malgorath
open<imm> v: double :=
    safe_div(1.0, 0.0)->>unwrap() ~cost(1) ~mem(stack);
```

Стало (верно):

```malgorath
open<imm> v: double :=
    safe_div(1.0, 0.0)->>unwrap_or(0.0)
    ~cost(1) ~mem(stack);
```

## Задания

1. Напишите `match (res)` для обработки `Ok(val)` и `Err(msg)`.
2. Создайте функцию с `purity: io`, где используется оператор `?`.
3. Проверьте перехват ошибки с помощью `forge_try ... ::fault ... ::seal_err;`.

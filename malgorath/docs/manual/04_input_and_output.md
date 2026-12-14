# Глава 4. Ввод и вывод в консоли

Зачем это нужно: чтобы программа спрашивала данные у человека и отвечала ему.

## Вывод текста

- `System->>echoln(текст)` печатает строку и переводит курсор ниже.
- `System->>echo(текст)` печатает без перевода строки.
- `System->>format("А={}, Б={}", a, b)` подставляет значения вместо `{}`.

## Чтение с клавиатуры

Функции ввода встроены в ядро `System` без лишних библиотек:
- `System->>input("Вопрос: ")` читает строку текста;
- `System->>input_int("Число: ", true)` читает целое число;
- `System->>input_double("Дробь: ", true)` читает дробное число;
- `System->>input_bool("Да/нет? ", true)` понимает `да`/`нет`, `true`/`false`, `1`/`0`.

Второй параметр `true` включает повторный запрос при опечатке.
Если нажать `Ctrl+Z` (Windows) или `Ctrl+D` (Linux), программа не упадёт, а вернёт понятную ошибку.

## Пример кода

```malgorath
#[lang(3.0)]
forge::entry["anketa"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(40)]

open<imm> user: string :=
    System->>input("Ваше имя: ") ~cost(1) ~mem(heap);
open<imm> a: int :=
    System->>input_int("Число 1: ", true)
    ~cost(1) ~mem(stack);
open<imm> b: int :=
    System->>input_int("Число 2: ", true)
    ~cost(1) ~mem(stack);

System->>echoln(
    System->>format("{}, сумма = {}", user, a + b)
);
```

## Что выведет программа

Если ввести `Иван`, `4` и `6`:

```text
Ваше имя: Иван
Число 1: 4
Число 2: 6
Иван, сумма = 10
```

## Типичная ошибка

Значение от `System->>input(...)` всегда строка `string`.
Складывать её как число нельзя без `input_int` или `cast<int>`.

Было (ошибка):

```malgorath
open<imm> n: int :=
    System->>input("Число: ") ~cost(1) ~mem(stack);
```

Стало (верно):

```malgorath
open<imm> n: int :=
    System->>input_int("Число: ", true)
    ~cost(1) ~mem(stack);
```

## Задания

1. Напишите программу из `examples/24_input_calculator_survey.mlg` и проверьте её.
2. Спросите у пользователя год рождения и выведите возраст в 2026 году.
3. Проверьте, как `input_double` реагирует на ввод текста вместо числа.

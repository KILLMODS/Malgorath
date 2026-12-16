# Глава 23. Лямбды, замыкания, конвейеры и функции высшего порядка

Зачем это нужно: чтобы писать короткие преобразования данных без лишних циклов, передавать логику в качестве аргументов и выстраивать цепочки обработки.

## Лямбда-выражения и замыкания

Лямбда — это анонимная функция, которую можно сохранить в переменную или сразу передать в метод. Записывается через стрелку `=>`:

- В одно выражение: `(x: int) => x * 2`
- С многострочным телом: `(x: int): int => <{ seal_return x + 1; }>`
- С захватом окружения по значению: `move (x: int) => x + offset`

Замыкание «запоминает» внешние переменные (захватывает их), даже когда передаётся в другую функцию.

```malgorath
#[lang(3.4)]
forge::entry["lambdas_closures"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(80)]

open<imm> tax_rate: double := 1.2 ~cost(1) ~mem(stack);
open<imm> add_tax: fn := (price: double) => price * tax_rate ~cost(1) ~mem(heap);
System->>echoln("С налогом: {add_tax(100.0):.2f}");
```

## Функции высшего порядка на массивах и итераторах

Массивы (`array<T>`) и ленивые итераторы (`IterHandle`) поддерживают стандартный набор методов:

- `arr->>map(fn)` — применяет `fn` к каждому элементу, возвращает новый массив.
- `arr->>filter(pred)` — оставляет элементы, для которых `pred(x) == true`.
- `arr->>reduce(init, fn)` / `arr->>fold(init, fn)` — сворачивает массив в одно значение.
- `arr->>for_each(fn)` — выполняет `fn` для каждого элемента.
- `arr->>any(pred)` / `arr->>all(pred)` — проверяет условие хотя бы для одного / для всех элементов.
- `arr->>find(pred)` — возвращает `option<T>` с первым подходящим элементом.
- `arr->>flatten()` — разворачивает вложенные массивы на один уровень.
- `arr->>zip(other)` и `arr->>enumerate()` — объединяют элементы в кортежи.

```malgorath
#[lang(3.4)]
forge::entry["array_hofs"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(100)]

open<imm> raw: array<int> := [1, 2, 3, 4, 5, 6] ~cost(1) ~mem(heap);
open<imm> sum_even_sq: int := raw
    ->>filter((n: int) => n % 2 == 0)
    ->>map((n: int) => n * n)
    ->>reduce(0, (acc: int, x: int) => acc + x) ~cost(1) ~mem(stack);

open<imm> has_big: bool := raw->>any((n: int) => n > 5) ~cost(1) ~mem(stack);
open<imm> first_gt3: option<int> := raw->>find((n: int) => n > 3) ~cost(1) ~mem(stack);

System->>echoln("sum={sum_even_sq}, has_big={has_big}, first={first_gt3->>unwrap_or(0)}");
```

Результат: `2² + 4² + 6² = 4 + 16 + 36 = 56`:

```text
sum=56, has_big=true, first=4
```

## Конвейерный оператор `|>`

Чтобы не вкладывать вызовы функций друг в друга как `h(g(f(x)))`, в Malgorath работает конвейер `|>`: левое значение подставляется первым аргументом в функцию справа.

```malgorath
seal[purity: pure, depth: 4] double_it(in x: int): int <{ seal_return x * 2; }> ::end[double_it];
seal[purity: pure, depth: 4] add_ten(in x: int): int <{ seal_return x + 10; }> ::end[add_ten];

open<imm> res: int := 5 |> double_it() |> add_ten() ~cost(1) ~mem(stack);
// Эквивалентно add_ten(double_it(5)) -> 20
```

## Типичная ошибка

Перепутать `=>` (лямбда и ветки `match`) с `->>` (вызов библиотечного или объектного метода).

Было (ошибка):

```malgorath
nums->>map((x: int) -> x + 1);
```

Стало (верно):

```malgorath
nums->>map((x: int) => x + 1);
```

## Задания

1. Возьмите массив `[-3, 0, 5, -1, 8, 2]` и получите сумму только положительных элементов, умноженных на `10`.
2. Проверьте через `all(...)`, что все строки в массиве длиннее 2 символов.
3. Перепишите выражение `square(inc(4))` с использованием конвейера `|>`.

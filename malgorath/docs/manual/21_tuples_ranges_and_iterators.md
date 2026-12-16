# Глава 21. Кортежи, диапазоны и итераторы `Iter`

Зачем это нужно: чтобы возвращать из функций сразу несколько разнотипных значений, разбирать их на лету и обрабатывать последовательности без лишних промежуточных копий.

## Кортежи (`tuple`)

Кортеж объединяет несколько значений разных типов в одну группу: `(int, string, bool)`. В отличие от `struct`, у элементов кортежа нет имён — к ним обращаются по индексу (`t.0`, `t.1`, `t[0]`) или с помощью деструктуризации.

```malgorath
#[lang(3.4)]
forge::entry["tuples_and_destructure"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(60)]

seal[purity: pure, depth: 4] div_rem(in a: int, in b: int): (int, int) <{
    seal_return (a / b, a % b);
}> ::end[div_rem];

open<imm> res: (int, int) := div_rem(17, 5) ~cost(1) ~mem(heap);
open<imm> (q, r) := div_rem(17, 5);
System->>echoln("Индекс: {res.0} и {res.1} | Деструктуризация: {q} ост {r}");
```

У кортежей есть встроенные методы `->>len()` и `->>get(i)` (возвращает `option`).

## Диапазоны и ленивые итераторы (`Iter@1.0`)

Подключите `Iter@1.0` в блоке `vault` для работы с генераторами числовых последовательностей и ленивыми итераторами:

- `Iter->>range(start, end [, step])` — возвращает готовый `array<int>`.
- `Iter->>range_inclusive(start, end [, step])` — включает конечное значение `end`.
- `Iter->>range_iter(start, end [, step])` — создаёт ленивый итератор (`IterHandle`), который вычисляет элементы по мере запроса.
- `Iter->>from_array(arr)`, `Iter->>repeat(val, n)`, `Iter->>enumerate(xs)`, `Iter->>zip(a, b)`, `Iter->>chain(a, b)`.

Методы самого итератора `IterHandle`:
- `it->>next()` -> `option<T>` (следующий элемент);
- `it->>take(n)` — взять первые `n` элементов;
- `it->>skip(n)` — пропустить первые `n`;
- `it->>map(fn)`, `it->>filter(fn)`, `it->>reduce(init, fn)`, `it->>any(fn)`, `it->>all(fn)`;
- `it->>collect()` — собрать результат в `array`.

```malgorath
#[lang(3.4)]
forge::entry["iter_demo"];
vault<Program@1.0, System@1.0, Iter@1.0>::bind;
#[clearance(user)]
#[budget(100)]

open<imm> nums: array<int> := Iter->>range(1, 6) ~cost(1) ~mem(heap);
open<imm> even_squares: array<int> := Iter->>range_iter(1, 10)
    ->>filter((x: int) => x % 2 == 0)
    ->>map((x: int) => x * x)
    ->>take(3)
    ->>collect() ~cost(1) ~mem(heap);

System->>echoln("nums={nums}, even_squares={even_squares}");
```

## Деструктуризация в цикле `loopforge#each`

Очень удобно перебирать пары `(индекс, значение)` из `enumerate()` или записи словаря `map`:

```malgorath
#[lang(3.4)]
forge::entry["each_destructure"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(80)]

open<imm> langs: array<string> := ["Rust", "Malgorath", "C"] ~cost(1) ~mem(heap);
loopforge#each ((idx, name) in langs->>enumerate()) <{
    System->>echoln("#{idx + 1}: {name}");
}> ::end[loopforge];
```

## Типичная ошибка

Забыть подключить `Iter@1.0` в `vault<...>::bind;` при вызове `Iter->>range(...)`.

Было (ошибка `E003`):

```malgorath
vault<Program@1.0, System@1.0>::bind;
open<imm> a: array<int> := Iter->>range(0, 5) ~cost(1) ~mem(heap);
```

Стало (верно):

```malgorath
vault<Program@1.0, System@1.0, Iter@1.0>::bind;
open<imm> a: array<int> := Iter->>range(0, 5) ~cost(1) ~mem(heap);
```

## Задания

1. Напишите функцию `min_max(in arr: array<int>): (int, int)` и распакуйте её результат через `open<imm> (mn, mx) := ...`.
2. Сгенерируйте диапазон нечётных чисел от `1` до `19` шагом `2` через `Iter->>range(1, 20, 2)`.
3. Используя `Iter->>range_iter(100, 1000)`, пропустите первые 5 элементов (`skip(5)`), возьмите следующие 3 (`take(3)`) и соберите в массив.

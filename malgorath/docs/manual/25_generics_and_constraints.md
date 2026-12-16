# Глава 25. Обобщённое программирование (дженерики)

Зачем это нужно: чтобы писать универсальные функции и контейнеры один раз для любых совместимых типов без дублирования кода.

## Обобщённые функции `seal`

Параметры типа записываются в угловых скобках `<T>` сразу после имени функции (или структуры/класса):

```malgorath
#[lang(3.4)]
forge::entry["generics_basic"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(60)]

seal[purity: pure, depth: 4] first_or_default<T>(in arr: array<T>, in fallback: T): T <{
    if (arr->>len() == 0) <{
        seal_return fallback;
    }>
    seal_return arr[0];
}> ::end[first_or_default];

open<imm> n: int := first_or_default([10, 20], -1) ~cost(1) ~mem(stack);
open<imm> s: string := first_or_default(["Malgorath"], "Пусто") ~cost(1) ~mem(heap);
System->>echoln("n={n}, s={s}");
```

## Ограничения типажей (`T: Bound` и `where`)

Не над каждым типом `T` допустимо делать арифметику или сравнение. Чтобы компилятор разрешил операции внутри дженерика, указываются ограничения:

- `comparable` — значения поддерживают сравнение (`==`, `<`, `>`).
- `numeric` — числовые типы (`int`, `double`, `float`, `i8`..`u64`).
- Имя пользовательского `trait` — например `T: Printable` или `where T: Area + Printable`.

```malgorath
#[lang(3.4)]
forge::entry["generics_bounds"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(80)]

seal[purity: pure, depth: 4] max_of<T: comparable>(in a: T, in b: T): T <{
    if (a > b) <{
        seal_return a;
    }>
    seal_return b;
}> ::end[max_of];

seal[purity: pure, depth: 4] sum_pair<T>(in a: T, in b: T): T where T: numeric <{
    seal_return a + b;
}> ::end[sum_pair];

System->>echoln("max={max_of(12, 45)}, sum={sum_pair(1.5, 2.5)}");
```

## Обобщённые структуры

Вы также можете параметризовать `struct` и `enum`:

```malgorath
open struct Pair<A, B> {
    first: A;
    second: B;
}

open<imm> entry_item: Pair<string, int> := Pair { first: "FPS", second: 60 } ~cost(1) ~mem(heap);
```

## Типичная ошибка

Попытаться складывать или сравнивать параметр типа `T` без указания ограничения `numeric` или `comparable`.

Было (ошибка `E015` / `E029`):

```malgorath
seal[purity: pure, depth: 4] add_gen<T>(in a: T, in b: T): T <{
    seal_return a + b;
}> ::end[add_gen];
```

Стало (верно):

```malgorath
seal[purity: pure, depth: 4] add_gen<T: numeric>(in a: T, in b: T): T <{
    seal_return a + b;
}> ::end[add_gen];
```

## Задания

1. Напишите обобщённую функцию `clamp<T: comparable>(in val: T, in lo: T, in hi: T): T`.
2. Создайте структуру `Boxed<T>` с полем `value: T` и методом `get(): T` через `impl`.
3. Объявите функцию с двумя типовыми параметрами `<K, V>` и проверьте её с `(string, double)`.

# Глава 29. Специализированные коллекции: `Set`, `Stack`, `Queue`, `Deque`, `Heap`, `SortedMap`, `LinkedList`, `Bitset`

**Зачем это нужно:** обычного массива и хеш-словаря не всегда достаточно. Когда важна уникальность элементов, порядок LIFO/FIFO, приоритет задач или компактные битовые флаги, стандартная библиотека Malgorath 3.4 предоставляет восемь готовых структур данных с быстрыми операциями.

---

## 29.1. Обзор коллекций и их создание

Коллекции создаются через конструктор соответствующего модуля (`Set->>new()`, `Heap->>min()`, ...) или через фабрику `Collections->>имя()`:

| Тип | Конструктор | Особенность |
|---|---|---|
| Множество | `Set->>new()` / `Collections->>set()` | Хранит уникальные элементы + операции `union`, `intersect`, `diff` |
| Стек (LIFO) | `Stack->>new()` / `Collections->>stack()` | Последний вошёл — первый вышел (`push`, `pop`, `peek`) |
| Очередь (FIFO) | `Queue->>new()` / `Collections->>queue()` | Первый вошёл — первый вышел (`enqueue`, `dequeue`, `peek`) |
| Двусторонняя очередь | `Deque->>new()` / `Collections->>deque()` | Добавление и удаление с обоих концов (`*_front`, `*_back`) |
| Приоритетная куча | `Heap->>min()` / `Heap->>max()` | Быстрое извлечение минимума или максимума |
| Упорядоченная карта | `SortedMap->>new()` / `Collections->>sorted_map()` | Ключи всегда отсортированы (`min_key`, `max_key`) |
| Двусвязный список | `LinkedList->>new()` / `Collections->>linked_list()` | Быстрая вставка/удаление с краёв (`push_front`, `pop_back`) |
| Битовый набор | `Bitset->>new(nbits)` / `Collections->>bitset(nbits)` | Компактное хранение тысяч булевых флагов побитово |

> Методы `pop`, `peek`, `dequeue`, `front`, `back`, `get`, `min_key`, `max_key` возвращают `option` (`Some(...)` или `None`). Любую коллекцию можно преобразовать в массив методом `->>to_array()`.

---

## 29.2. Множества (`Set`) и операции теории множеств

```malgorath
#[lang(3.4)]
forge::entry ["SetDemo"];
vault<Time@1.0>::bind;
#[clearance(user)]
#[budget(5000)]

seal [purity: io, depth: 8] main(): int
<{
    <imm> a := Set->>new() ~cost(1);
    a->>add("rust"); ~cost(1)
    a->>add("malgorath"); ~cost(1)
    a->>add("rust"); ~cost(1) // дубликат игнорируется (вернёт false)

    <imm> b := Collections->>set() ~cost(1);
    b->>add("malgorath"); ~cost(1)
    b->>add("llvm"); ~cost(1)

    <imm> u := a->>union(b) ~cost(3);
    <imm> inter := a->>intersect(b) ~cost(3);
    <imm> only_a := a->>diff(b) ~cost(3);

    System->>out("union     = {u->>to_array()}"); ~cost(2)
    System->>out("intersect = {inter->>to_array()}"); ~cost(2)
    System->>out("diff      = {only_a->>to_array()}"); ~cost(2)
    System->>out("содержит 'rust'? {a->>contains(\"rust\")}"); ~cost(2)
    return 0; ~cost(1)
}> ::end[main];
```

Методы `Set`: `add` / `insert` / `push`, `remove`, `contains` / `has`, `union`, `intersect`, `diff`, `len`, `is_empty`, `clear`, `to_array`.

---

## 29.3. `Stack`, `Queue`, `Deque` и `LinkedList`

```malgorath
#[lang(3.4)]
forge::entry ["LinearCollections"];
vault<Time@1.0>::bind;
#[clearance(user)]
#[budget(8000)]

seal [purity: io, depth: 8] main(): int
<{
    // Стек (LIFO)
    <imm> st := Stack->>new() ~cost(1);
    st->>push(10); st->>push(20); st->>push(30); ~cost(3)
    System->>out("stack pop: {st->>pop()}"); ~cost(2)

    // Очередь (FIFO)
    <imm> q := Queue->>new() ~cost(1);
    q->>enqueue("task_1"); q->>enqueue("task_2"); ~cost(2)
    System->>out("queue dequeue: {q->>dequeue()}"); ~cost(2)

    // Двусторонняя очередь Deque
    <imm> dq := Deque->>new() ~cost(1);
    dq->>push_back("B"); ~cost(1)
    dq->>push_front("A"); ~cost(1)
    dq->>push_back("C"); ~cost(1)
    System->>out("deque: {dq->>to_array()}, pop_back={dq->>pop_back()}"); ~cost(3)

    // Двусвязный список LinkedList
    <imm> ll := LinkedList->>new() ~cost(1);
    ll->>push_front(2); ll->>push_front(1); ll->>push_back(3); ~cost(3)
    System->>out("linked_list len={ll->>len()}, items={ll->>to_array()}"); ~cost(2)
    return 0; ~cost(1)
}> ::end[main];
```

---

## 29.4. `Heap`, `SortedMap` и `Bitset`

```malgorath
#[lang(3.4)]
forge::entry ["HeapSortedBitset"];
vault<Time@1.0>::bind;
#[clearance(user)]
#[budget(10000)]

seal [purity: io, depth: 8] main(): int
<{
    // Min-Heap и Max-Heap
    <imm> h := Heap->>min() ~cost(1);
    h->>push(50); h->>push(12); h->>push(33); ~cost(3)
    System->>out("min-heap pop 1: {h->>pop()}, pop 2: {h->>pop()}"); ~cost(3)

    // SortedMap хранит ключи в алфавитном порядке
    <imm> sm := SortedMap->>new() ~cost(1);
    sm->>set("charlie", 3); ~cost(1)
    sm->>set("alpha", 1); ~cost(1)
    sm->>set("bravo", 2); ~cost(1)
    System->>out("ключи по порядку: {sm->>keys()}, min={sm->>min_key()}, max={sm->>max_key()}"); ~cost(4)

    // Bitset для компактных флагов
    <imm> bs := Bitset->>new(128) ~cost(1);
    bs->>set(5); ~cost(1)
    bs->>set(64); ~cost(1)
    bs->>set(120); ~cost(1)
    bs->>unset(64); ~cost(1)
    System->>out("bit 5={bs->>test(5)}, bit 64={bs->>test(64)}, всего единиц={bs->>count_ones()}"); ~cost(4)
    return 0; ~cost(1)
}> ::end[main];
```

---

## Типичная ошибка

**Было (ошибка):**
```malgorath
<imm> st := Stack->>new() ~cost(1);
// st->>pop() возвращает option (например Some(x) или None), а не голый int
<imm> x: int := st->>pop() + 1;
```

**Стало (верно):**
```malgorath
<imm> st := Stack->>new() ~cost(1);
st->>push(10); ~cost(1)
match (st->>pop())
<{
    Some(v) => <{
        <imm> x: int := v + 1 ~cost(1);
        System->>out("x = {x}"); ~cost(2)
    }>,
    None => <{
        System->>out("Стек пуст"); ~cost(2)
    }>
}> ::end[match];
```

---

## Задания

1. Даны два массива тегов. С помощью `Set` найдите теги, присутствующие в обоих массивах, и теги, уникальные только для первого массива.
2. Проверьте сбалансированность скобок `()`, `[]`, `{}` во входной строке, используя `Stack`.
3. Реализуйте «решето Эратосфена» до числа 200 с помощью `Bitset->>new(201)` (сначала отметьте флаги, затем снимите составные числа и выведите все оставшиеся).

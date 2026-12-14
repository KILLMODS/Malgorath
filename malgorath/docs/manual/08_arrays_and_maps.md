# Глава 8. Списки и словари

Зачем это нужно: чтобы хранить сразу много значений в одной переменной.

## Список array<T>

Список хранит элементы одного типа по номерам, начиная с `0`.
Основные операции:
- создать: `[10, 20, 30]`;
- длина: `arr->>len()`;
- добавить в конец: `arr->>push(40)`;
- прочитать или заменить: `arr[0] := 99;`.

## Словарь map<K, V>

Словарь хранит пары «ключ -> значение» (например, слово и его цену).
Создаётся так: `Map->>new()`.
Чтение через `m->>get(k)` возвращает `option<V>` (нужно `unwrap_or`).

## Пример кода

```malgorath
#[lang(3.0)]
forge::entry["collections"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(50)]

open<mut> nums: array<int> := [2, 4] ~cost(1) ~mem(heap);
nums->>push(6);
System->>echoln(System->>format("Длина: {}", nums->>len()));

open<mut> ages: map<string, int> :=
    Map->>new() ~cost(1) ~mem(heap);
ages->>set("Олег", 25);
open<imm> val: int :=
    ages->>get("Олег")->>unwrap_or(0) ~cost(1) ~mem(stack);
System->>echoln(System->>format("Олег: {}", val));
```

## Что выведет программа

```text
Длина: 3
Олег: 25
```

## Типичная ошибка

Попытка взять элемент за концом списка (`arr[10]` при длине `3`).
Перед доступом проверяйте индекс через `arr->>len()`.

Было (ошибка):

```malgorath
open<imm> nums: array<int> := [1, 2] ~cost(1) ~mem(heap);
System->>echoln(nums[5]);
```

Стало (верно):

```malgorath
open<imm> nums: array<int> := [1, 2] ~cost(1) ~mem(heap);
if (nums->>len() > 1) <{
    System->>echoln(nums[1]);
}>
```

## Задания

1. Создайте список из 4 чисел и найдите их сумму циклом `for`.
2. Создайте словарь цен на 2 товара и выведите цену одного по ключу.
3. Попробуйте прочитать несуществующий ключ через `unwrap_or(-1)`.

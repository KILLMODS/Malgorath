# Глава 19. Структуры `struct` и расположение в памяти

Зачем это нужно: чтобы группировать связанные данные в лёгкие значения без лишней иерархии классов и передавать структуры в нативные C-библиотеки.

## Отличие `struct` от `rune`

В Malgorath есть два способа описывать составные объекты:

- **`rune`** — полноценный класс с наследованием (`inherits`), инвариантами и параметрами конструктора `rune Point(in x: int) { ... }`.
- **`struct`** — лёгкая структура с именованными полями, значениями по умолчанию и возможностью точной раскладки памяти для языка C (`#[c_layout]`). Методы к `struct` добавляются через блоки `impl` (Глава 24).

## Объявление и создание структуры

Поля структуры перечисляются внутри фигурных скобок `{ ... }`. После типа поля можно указать значение по умолчанию `:= выражение`.

```malgorath
#[lang(3.4)]
forge::entry["structs_intro"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(50)]

open struct UserProfile {
    name: string;
    level: int := 1;
    active: bool := true;
}

open<imm> u1: UserProfile := UserProfile {
    name: "Алексей",
    level: 5,
    active: true
} ~cost(1) ~mem(heap);

open<imm> u2: UserProfile := UserProfile { name: "Ирина" } ~cost(1) ~mem(heap);
System->>echoln("{u1.name} (ур. {u1.level}) | {u2.name} (ур. {u2.level})");
```

Вывод:

```text
Алексей (ур. 5) | Ирина (ур. 1)
```

Если поле имеет значение по умолчанию, его разрешено опускать при создании экземпляра. Если значения по умолчанию нет, компилятор потребует указать это поле явно.

## Изменяемость полей структуры

Чтобы менять поля структуры после создания, саму переменную необходимо объявить с модификатором `<mut>`, а нужное поле пометить `open<mut>` (по умолчанию поля без модификатора открыты для чтения; для явного управления можно писать `open<mut>` или `locked<imm>`).

```malgorath
#[lang(3.4)]
forge::entry["structs_mut"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(50)]

open struct Rect {
    open<mut> width: double;
    open<mut> height: double;
}

open<mut> box_item: Rect := Rect { width: 4.0, height: 2.5 } ~cost(1) ~mem(heap);
box_item.width := box_item.width * 2.0;
System->>echoln("Площадь = {box_item.width * box_item.height}");
```

## Атрибут `#[c_layout]` для совместимости с C и FFI

Когда структура передаётся во внешнюю DLL или записывается в бинарный буфер с фиксированными смещениями (как в языке C), перед объявлением ставится `#[c_layout]`:

```malgorath
#[c_layout]
open struct WinPoint {
    x: i32;
    y: i32;
}
```

При `#[c_layout]` компилятор сохраняет точный порядок полей, выравнивает каждое поле по требованиям ABI C и гарантирует предсказуемый размер для `Ffi->>pack_struct`.

## Типичная ошибка

Нельзя пропустить обязательное поле без значения по умолчанию или перепутать конструктор `struct` `{ ... }` с вызовом функции `( ... )`.

Было (ошибка):

```malgorath
open struct Point { x: int; y: int; }
open<imm> p: Point := Point(1, 2) ~cost(1) ~mem(heap);
```

Стало (верно):

```malgorath
open struct Point { x: int; y: int; }
open<imm> p: Point := Point { x: 1, y: 2 } ~cost(1) ~mem(heap);
```

## Задания

1. Объявите структуру `Book` с полями `title: string`, `pages: int`, `read: bool := false`. Создайте два экземпляра.
2. Пометьте поле `pages` как `open<mut>`, измените его после создания и выведите обновлённое значение.
3. Опишите структуру `Header` с `#[c_layout]` и полями `magic: u32`, `version: u16`, `flags: u16`.

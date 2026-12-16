# Глава 20. Перечисления `enum` и продвинутый `match`

Зачем это нужно: чтобы точно описывать конечный набор состояний программы и безопасно разбирать любые варианты без пропущенных ветвей.

## Перечисления `enum`

`enum` (перечисление) задаёт тип, значение которого является ровно одним из перечисленных вариантов. Варианты бывают трёх видов:

1. **Простые (единичные):** `Mode::Fast`, `Mode::Slow`.
2. **С явным числовым дискриминантом:** `HttpStatus::Ok = 200`, `HttpStatus::NotFound = 404`.
3. **С данными (алгебраические варианты):** `Shape::Circle(r: double)`, `Shape::Rect(w: double, h: double)`.

```malgorath
#[lang(3.4)]
forge::entry["enums_demo"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(80)]

open enum Packet {
    Ping,
    ErrorCode = 500,
    Message(id: int, text: string),
}

open<imm> p1: Packet := Packet::Ping ~cost(1) ~mem(stack);
open<imm> p2: Packet := Packet::Message(7, "Готово") ~cost(1) ~mem(heap);
```

## Расширенный оператор `match`

В Malgorath v3.4 оператор `match` умеет проверять не только точные значения, но и сложные шаблоны:

- **Варианты `enum`** с извлечением полей: `case Packet::Message(id, txt) => ...`
- **Диапазоны чисел:** `case 1..10 => ...` (не включая 10) и `case 10..=20 => ...` (включая 20)
- **Несколько альтернатив (`|`):** `case 200 | 201 | 204 => ...`
- **Охранное условие (`if`):** `case n if n % 2 == 0 => ...`
- **Деконструкция кортежей и структур:** `case (0, y) => ...`, `case Point { x, y: 0 } => ...`
- **Подстановочный шаблон (`_`):** перехватывает все остальные случаи.

```malgorath
#[lang(3.4)]
forge::entry["match_patterns"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(80)]

open enum Command {
    Quit,
    Move(x: int, y: int),
    Say(msg: string),
}

seal[purity: io, depth: 4] handle_cmd(in cmd: Command): void <{
    match (cmd) {
        case Command::Quit => <{
            System->>echoln("Выход из программы");
        }>
        case Command::Move(0, 0) => <{
            System->>echoln("Возврат в центр");
        }>
        case Command::Move(x, y) if x > 0 => <{
            System->>echoln("Шаг вправо: ({x}, {y})");
        }>
        case Command::Move(x, y) => <{
            System->>echoln("Смещение: ({x}, {y})");
        }>
        case Command::Say(text) => <{
            System->>echoln("Сообщение: {text}");
        }>
    }
}> ::end[handle_cmd];

handle_cmd(Command::Move(0, 0));
handle_cmd(Command::Move(4, -2));
handle_cmd(Command::Say("Привет!"));
```

## Классификация чисел через диапазоны и альтернативы

```malgorath
seal[purity: pure, depth: 4] grade_label(in score: int): string <{
    match (score) {
        case 90..=100 => <{ seal_return "Отлично"; }>
        case 75..90 => <{ seal_return "Хорошо"; }>
        case 50..75 => <{ seal_return "Удовлетворительно"; }>
        case 0 | 1 => <{ seal_return "Минимум"; }>
        case _ => <{ seal_return "Не сдано"; }>
    }
}> ::end[grade_label];
```

## Проверка исчерпываемости

Компилятор проверяет `match` по `enum` и `bool`: если вы забыли обработать какой-либо вариант (и не поставили `case _`), анализ типов выдаст предупреждение с точным списком пропущенных вариантов, чтобы ошибка не проявилась на рабочем сервере.

## Типичная ошибка

Нельзя путать исключающий диапазон `1..5` (значения 1, 2, 3, 4) и включающий `1..=5` (значения 1, 2, 3, 4, 5).

Было (ошибка границы):

```malgorath
case 0..100 => <{ seal_return "Максимум 100 не попадёт сюда!"; }>
```

Стало (верно):

```malgorath
case 0..=100 => <{ seal_return "От 0 до 100 включительно"; }>
```

## Задания

1. Создайте `enum TrafficLight { Red, Yellow, Green }` и функцию, возвращающую действие для водителя через `match`.
2. Напишите функцию, принимающую код ошибки HTTP (`int`) и обрабатывающую `200 | 201`, диапазоны `400..500`, `500..600` и ветку `_`.
3. Добавьте вариант с данными `ResultRow::Pair(key: string, val: int)` и выведите значения через деконструкцию в `match`.

# Глава 24. Интерфейсы `trait`, блоки `impl` и полиморфизм

Зачем это нужно: чтобы задавать единый контракт поведения для разных структур, перечислений и классов, а затем работать с ними единообразно через `dyn Trait`.

## Блок `impl` — методы для `struct` и `enum`

Обычные структуры `struct` и перечисления `enum` сами по себе хранят только данные. Чтобы добавить им методы, используют блок `impl Тип { ... }`. Внутри методов текущий экземпляр доступен через `self`.

```malgorath
#[lang(3.4)]
forge::entry["impl_methods"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(80)]

open struct Vec2 {
    x: double;
    y: double;
}

impl Vec2 {
    open seal[purity: pure, depth: 4] length_sq(): double <{
        seal_return self.x * self.x + self.y * self.y;
    }> ::end[length_sq];

    static open seal[purity: pure, depth: 4] zero(): Vec2 <{
        seal_return Vec2 { x: 0.0, y: 0.0 };
    }> ::end[zero];
}

open<imm> v: Vec2 := Vec2 { x: 3.0, y: 4.0 } ~cost(1) ~mem(heap);
open<imm> z: Vec2 := Vec2->>zero() ~cost(1) ~mem(heap);
System->>echoln("v^2={v.length_sq()}, z=({z.x}, {z.y})");
```

## Определение интерфейса `trait`

`trait` описывает набор методов (и при желании констант), которые обязан реализовать каждый тип, поддерживающий этот интерфейс. Метод внутри `trait` объявляется через `seal`, а тело можно опустить (`;`) либо задать реализацию по умолчанию (`<{ ... }>`).

```malgorath
open trait Printable {
    seal[purity: pure, depth: 4] describe(): string;
    seal[purity: io, depth: 4] print_line(): void <{
        System->>echoln(self.describe());
    }> ::end[print_line];
}
```

## Реализация `impl Trait for Type`

```malgorath
#[lang(3.4)]
forge::entry["traits_poly"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(100)]

open trait Area {
    seal[purity: pure, depth: 4] area(): double;
}

open struct Square { side: double; }
open struct Circle { radius: double; }

impl Area for Square {
    open seal[purity: pure, depth: 4] area(): double <{
        seal_return self.side * self.side;
    }> ::end[area];
}

impl Area for Circle {
    open seal[purity: pure, depth: 4] area(): double <{
        seal_return 3.14159 * self.radius * self.radius;
    }> ::end[area];
}

open<imm> sq: dyn Area := cast<dyn Area>(Square { side: 4.0 }) ~cost(1) ~mem(heap);
open<imm> cr: dyn Area := cast<dyn Area>(Circle { radius: 2.0 }) ~cost(1) ~mem(heap);
open<imm> shapes: array<dyn Area> := [sq, cr] ~cost(1) ~mem(heap);

loopforge#each (s in shapes) <{
    System->>echoln("Площадь: {s.area():.2f}");
}> ::end[loopforge];
```

Вывод:

```text
Площадь: 16.00
Площадь: 12.57
```

Тип `dyn Area` (trait-объект) позволяет складывать разные структуры в один массив и вызывать общий метод `s.area()`, не зная заранее, квадрат это или круг.

## Типичная ошибка

Забыть реализовать один из обязательных методов `trait` внутри `impl Trait for Type` (ошибка `E029 TraitError`) или указать несовместимую чистоту `purity`.

Было (ошибка):

```malgorath
impl Area for Square { }
```

Стало (верно):

```malgorath
impl Area for Square {
    open seal[purity: pure, depth: 4] area(): double <{
        seal_return self.side * self.side;
    }> ::end[area];
}
```

## Задания

1. Объявите `trait Logger { seal[purity: io, depth: 4] log(in msg: string): void; }` и реализуйте его для двух структур: `ConsoleLog` и `PrefixedLog`.
2. Добавьте к `enum Status { Ok, Fail(code: int) }` блок `impl Status` с методом `is_ok(): bool`.
3. Соберите массив `array<dyn Area>` и вычислите сумму площадей через `reduce`.

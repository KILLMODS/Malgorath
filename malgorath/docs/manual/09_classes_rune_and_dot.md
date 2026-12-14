# Глава 9. Классы rune и точка

Зачем это нужно: чтобы объединять данные и действия над ними в один объект.

## Смысл

Класс `rune` - это чертёж объекта.
У объекта есть поля (данные внутри) и методы (действия объекта).
К полям и методам обращаются через обычную точку `.` (или стрелку `->>`).

Правила видимости:
- `open` видно снаружи;
- `locked` видно только внутри методов самого класса.

Также в классе можно писать статические функции, вызываемые от имени класса (`Point.origin()`).
Объекты можно передавать в функции `seal`, возвращать из них и хранить в списке `array<Point>`.

## Пример кода

```malgorath
#[lang(3.0)]
forge::entry["oop"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(80)]

rune Point(in sx: int, in sy: int) {
    open<mut> x: int := sx ~cost(1) ~mem(stack);
    open<mut> y: int := sy ~cost(1) ~mem(stack);
    locked<imm> tag: string := "P" ~cost(1) ~mem(heap);

    open seal[purity: pure, depth: 4] origin(): Point <{
        seal_return Point(0, 0);
    }> ::end[origin];

    open seal[purity: pure, depth: 4]
    set(in nx: int, in ny: int): void <{
        x := nx;
        y := ny;
    }> ::end[set];

    open seal[purity: pure, depth: 4]
    shift(in dx: int, in dy: int): void <{
        set(self.x + dx, self.y + dy);
    }> ::end[shift];

    open seal[purity: pure, depth: 4] info(): string <{
        seal_return self.tag + "(" +
            cast<string>(self.x) + "," +
            cast<string>(self.y) + ")";
    }> ::end[info];
} ::end[Point];

open<mut> p: Point := Point.origin() ~cost(2) ~mem(heap);
p.set(10, 20);
p.x := 5;
p.shift(2, -5);
System->>echoln(p.info());
```

## Что выведет программа

```text
P(7,15)
```

Если метод объявлен внутри `rune`, но никогда не вызван, его код не выполнится.
Полный пример со списком объектов смотрите в `examples/25_rune_oop_points.mlg`.

## Типичная ошибка

Попытка прочитать или изменить `locked` поле снаружи даёт ошибку `E017 VisibilityError`.

Было (ошибка):

```malgorath
System->>echoln(p.tag);
```

Стало (верно):

```malgorath
System->>echoln(p.info());
```

## Задания

1. Добавьте в `Point` поле `open<mut> label: string` и поменяйте его через `p.label := "A";`.
2. Создайте массив из двух объектов `array<Point>` и выведите второй элемент.
3. Попробуйте прочитать `locked` поле снаружи и посмотрите на код ошибки.

# Глава 12. Математика и геометрия

Зачем это нужно: чтобы решать уравнения, работать с матрицами, векторами и фигурами.

## Математические библиотеки

В стандартную библиотеку входят четыре модуля:
- `Algebra@1.0`: числа (`fact`, `gcd`, `lcm`, `is_prime`), тригонометрия (`sin`, `cos`),
  матрицы (`mat_det`, `mat_inv`, `mat_rank`), СЛАУ (`solve_linear`),
  полиномы (`poly_eval`, `poly_roots`), дроби (`frac_add`),
  большие числа (`big_mul`) и статистика (`mean`, `median`, `stddev`);
- `Geometry@1.0`: 2D и 3D точки, `distance2d`, `distance3d`, площади и периметры,
  пересечения прямых и окружностей, `point_in_polygon`, `convex_hull`, повороты;
- `Calculus@1.0`: производная `diff`, интеграл `integrate`, ОДУ `solve_ode`;
- `Complex@1.0`: комплексные числа `Complex->>new(re, im)` и БПФ `fft`.

Полный список параметров смотрите в папке `libraries/specs/`.

## Пример кода

```malgorath
#[lang(3.0)]
forge::entry["math_demo"];
vault<Program@1.0, System@1.0,
      Algebra@1.0, Geometry@1.0>::bind;
#[clearance(user)]
#[budget(80)]

open<imm> d: int :=
    Algebra->>gcd(48, 18) ~cost(1) ~mem(stack);
open<imm> roots: array<complex> :=
    Algebra->>solve_quadratic(1.0, -5.0, 6.0)
    ~cost(1) ~mem(heap);

open<imm> p1: vector2 :=
    vector2(0.0, 0.0) ~cost(1) ~mem(stack);
open<imm> p2: vector2 :=
    vector2(3.0, 4.0) ~cost(1) ~mem(stack);
open<imm> dist: double :=
    Geometry->>distance2d(p1, p2) ~cost(1) ~mem(stack);

System->>echoln(
    System->>format("НОД={}, dist={}", d, dist)
);
System->>echoln(System->>format("Корни: {}", roots));
```

## Что выведет программа

```text
НОД=6, dist=5
Корни: [3 + 0i, 2 + 0i]
```

## Типичная ошибка

Попытка найти обратную матрицу при определителе `0` или взять корень из `-1` в `Algebra`.
Это вызывает ошибку `E018 MathError` (для мнимых чисел есть `Complex->>sqrt`).

Было (ошибка):

```malgorath
open<imm> r: double :=
    Algebra->>sqrt(-1.0) ~cost(1) ~mem(stack);
```

Стало (верно):

```malgorath
open<imm> r: double :=
    Algebra->>sqrt(9.0) ~cost(1) ~mem(stack);
```

## Задания

1. Найдите факториал `7` с помощью `Algebra->>fact(7)`.
2. Посчитайте среднее списка `[2.0, 4.0, 6.0]` через `Algebra->>mean`.
3. Найдите площадь круга радиуса `3.0` с помощью `Geometry->>circle_area`.

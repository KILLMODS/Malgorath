# Глава 40. Длинная арифметика (`BigNum`), математический анализ (`Calculus`) и БПФ (`Complex`)

**Зачем это нужно:** стандартное 64-битное целое переполняется уже на `21!`, а `double` округляет дроби вроде `0.1 + 0.2`. Для финансовых расчётов, криптографии, точной теории чисел, численного интегрирования и спектрального анализа сигналов в Malgorath 3.4 есть модули **`BigNum`**, **`Calculus`** и **`Complex`**.

---

## 40.1. Модуль `BigNum`: `bigint`, `ratio` и `decimal`

`BigNum` поддерживает три точных представления:
- **`bigint`** — целые числа произвольной длины (`BigNum->>bigint("999999999999999999999999")`);
- **`ratio`** — точные рациональные дроби `p / q` без потери точности (`BigNum->>ratio(1, 3)`);
- **`decimal`** — десятичные числа с фиксированной точностью для денег (`BigNum->>decimal("19.99")`).

| Категория | Методы |
|---|---|
| Целые (`bigint`) | `bigint(s)` / `from_string`, `abs`, `cmp`, `add`, `sub`, `mul`, `div`, `mod`, `bit_and`, `bit_or`, `bit_xor`, `shl`, `shr`, `pow`, `mod_pow(base, exp, modulus)`, `gcd`, `fact(n)`, `fib(n)`, `is_prime(n)` |
| Дроби (`ratio`) | `ratio(num, den)`, `ratio_add`, `ratio_sub`, `ratio_mul`, `ratio_div`, `ratio_to_double` |
| Деньги (`decimal`) | `decimal(str)`, `decimal_add`, `decimal_sub`, `decimal_mul`, `decimal_div(a, b, scale)`, `to_double` |

```malgorath
#[lang(3.4)]
forge::entry ["BigNumDemo"];
vault<Time@1.0>::bind;
#[clearance(user)]
#[budget(10000)]

seal [purity: io, depth: 8] main(): int
<{
    // Факториал 50! не уместится в i64, но точен в BigNum
    <imm> f50 := BigNum->>fact(50) ~cost(5);
    <imm> p := BigNum->>bigint("170141183460469231731687303715884105727") ~cost(2);
    System->>out("50! = {f50}"); ~cost(2)
    System->>out("M127 простое? {BigNum->>is_prime(p)}"); ~cost(5)

    // Точная рациональная арифметика: 1/3 + 1/6 = 1/2
    <imm> third := BigNum->>ratio(1, 3) ~cost(1);
    <imm> sixth := BigNum->>ratio(1, 6) ~cost(1);
    <imm> sum_r := BigNum->>ratio_add(third, sixth) ~cost(2);
    System->>out("1/3 + 1/6 = {sum_r} ({BigNum->>ratio_to_double(sum_r)})"); ~cost(2)

    // Финансовый decimal: 0.10 + 0.20 == 0.30 без 0.30000000000000004
    <imm> d1 := BigNum->>decimal("0.10") ~cost(1);
    <imm> d2 := BigNum->>decimal("0.20") ~cost(1);
    System->>out("0.10 + 0.20 = {BigNum->>decimal_add(d1, d2)}"); ~cost(2)
    return 0; ~cost(1)
}> ::end[main];
```

---

## 40.2. Численный анализ и полиномы (`Calculus`)

С `vault<Calculus@1.0>::bind;` доступны численное дифференцирование, интегрирование (Симпсон / трапеции), решение ОДУ (Эйлер / RK4) и операции с многочленами:

```malgorath
#[lang(3.4)]
forge::entry ["CalculusDemo"];
vault<Calculus@1.0>::bind;
#[clearance(user)]
#[budget(20000)]

seal [purity: pure, depth: 8] sq(in x: double): double
<{
    return x * x; ~cost(2)
}> ::end[sq];

seal [purity: pure, depth: 8] decay_ode(in t: double, in y: double): double
<{
    return -0.5 * y; ~cost(2)
}> ::end[decay_ode];

seal [purity: io, depth: 8] main(): int
<{
    <imm> deriv: double := Calculus->>diff(sq, 3.0, 0.0001) ~cost(10);
    <imm> area: double := Calculus->>integrate("simpson", sq, 0.0, 3.0, 100) ~cost(50);
    <imm> y_end: double := Calculus->>solve_ode_final("rk4", decay_ode, 0.0, 10.0, 2.0, 40) ~cost(50);

    System->>out("d/dx (x^2) в x=3  ≈ {deriv:.6f}"); ~cost(2)
    System->>out("∫(x^2) от 0 до 3   ≈ {area:.6f}"); ~cost(2)
    System->>out("RK4 y(2.0)         ≈ {y_end:.6f}"); ~cost(2)

    // Многочлен 1*x^2 - 5*x + 6 = 0 (коэффициенты по возрастанию или формату poly_roots)
    <imm> p_val: double := Calculus->>poly_eval([6.0, -5.0, 1.0], 2.0) ~cost(5);
    System->>out("P(2.0) = {p_val}"); ~cost(2)
    return 0; ~cost(1)
}> ::end[main];
```

---

## 40.3. Комплексные числа и БПФ (`Complex->>fft`)

Модуль `Complex` (`vault<Complex@1.0>::bind;`) включает арифметику (`add`, `sub`, `mul`, `div`, `pow`, `sqrt`, `exp`, `ln`), полярную форму (`from_polar`, `to_polar`, `modulus`, `argument`) и быстрое преобразование Фурье **`Complex->>fft`**:

```malgorath
#[lang(3.4)]
forge::entry ["ComplexFftDemo"];
vault<Complex@1.0>::bind;
#[clearance(user)]
#[budget(10000)]

seal [purity: io, depth: 8] main(): int
<{
    <imm> z1 := Complex->>new(3.0, 4.0) ~cost(1);
    <imm> z2 := Complex->>from_polar(2.0, 0.5) ~cost(2);
    System->>out("|z1| = {Complex->>modulus(z1)}, z1*z2 = {Complex->>mul(z1, z2)}"); ~cost(3)

    // Дискретный сигнал длины 4 -> спектр БПФ
    <imm> signal := [1.0, 0.0, -1.0, 0.0] ~cost(1);
    <imm> spectrum := Complex->>fft(signal) ~cost(15);
    System->>out("Спектр FFT: {spectrum}"); ~cost(2)
    return 0; ~cost(1)
}> ::end[main];
```

---

## Типичная ошибка

**Было (ошибка):**
```malgorath
// Забыли vault<Calculus@1.0>::bind; или передали нечётное число разбиений в метод Симпсона
<imm> s: double := Calculus->>integrate("simpson", sq, 0.0, 1.0, 5) ~cost(10);
```

**Стало (верно):**
```malgorath
// Для метода Симпсона передавайте чётное число интервалов (например 100)
<imm> s: double := Calculus->>integrate("simpson", sq, 0.0, 1.0, 100) ~cost(20);
```

---

## Задания

1. С помощью `BigNum->>mod_pow` вычислите `3^12345 mod 1000000007` и найдите НОД двух 40-значных чисел через `BigNum->>gcd`.
2. Вычислите определённый интеграл функции `sin(x)` на отрезке `[0, PI]` методом `"simpson"` с 200 шагами и сравните результат с точным значением `2.0`.
3. Подайте массив из 8 отсчётов косинусоиды в `Complex->>fft` и выведите модули гармоник с помощью `Complex->>modulus`.

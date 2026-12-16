# Глава 48. Тестирование (`#[test]`, `Test`), фаззинг и документация `///` (`doc`)

**Зачем это нужно:** ручные запуски с выводом в консоль не защищают от регрессий при росте проекта. В Malgorath 3.4 встроена система модульных тестов (`#[test]` и `Test->>assert*`), приёмы фаззинга граничных входов через `Random` и генератор Markdown/HTML-документации прямо из `///`-комментариев (`engine/src/docgen.rs`).

---

## 48.1. Атрибут `#[test]` и модуль `Test`

Пометьте любую тестовую функцию `seal` атрибутом **`#[test]`**. Исполнитель тестов (`engine/src/test_runner.rs`) находит все `#[test] seal ...` в файле или каталоге, прогоняет каждую изолированно и подсчитывает `passed` / `failed`.

Методы модуля **`Test`**:

| Метод | Проверка |
|---|---|
| `Test->>group(name)` | Логически группирует проверки в отчёте |
| `Test->>assert(cond [, msg])` | Истинность условия |
| `Test->>assert_eq(actual, expected [, msg])` | Строгое равенство |
| `Test->>assert_ne(actual, expected [, msg])` | Неравенство |
| `Test->>assert_near(a, b, eps [, msg])` | Сравнение `double` с погрешностью `eps` |
| `Test->>assert_contains(haystack, needle)` | Вхождение подстроки или элемента массива |
| `Test->>assert_err(result_val [, msg])` | Ожидание ошибки/неудачного результата |
| `Test->>skip(reason)` | Пометка теста как пропущенного |
| `Test->>temp_file()` / `temp_dir()` / `cleanup()` | Временные файлы для тестов с автоочисткой |
| `Test->>mock_set(key, val)` / `mock_get` / `mock_clear` | Подмена (моки) тестовых зависимостей |
| `Test->>timer_start()` / `timer_ms()` / `report()` | Замер времени теста и итоговый отчёт |

```malgorath
#[lang(3.4)]
forge::entry ["MathUnitTests"];
vault<Time@1.0>::bind;
#[clearance(user)]
#[budget(20000)]

/// Вычисляет гипотенузу прямоугольного треугольника.
seal [purity: pure, depth: 4] hypot_sq(in a: int, in b: int): int
<{
    return a * a + b * b; ~cost(4)
}> ::end[hypot_sq];

#[test]
seal [purity: io, depth: 8] test_hypot_basic(): void
<{
    Test->>group("Геометрия"); ~cost(1)
    Test->>assert_eq(hypot_sq(3, 4), 25, "Египетский треугольник 3-4-5"); ~cost(2)
    Test->>assert_ne(hypot_sq(1, 1), 3); ~cost(2)
    Test->>assert_near(3.14159, 3.1415, 0.001); ~cost(2)
}> ::end[test_hypot_basic];

#[test]
seal [purity: io, depth: 8] test_collections_mock(): void
<{
    Test->>mock_set("env", "staging"); ~cost(1)
    Test->>assert_eq(Test->>mock_get("env"), "staging"); ~cost(2)
    Test->>assert_contains(["alpha", "beta", "gamma"], "beta"); ~cost(2)
    Test->>mock_clear(); ~cost(1)
}> ::end[test_collections_mock];

seal [purity: io, depth: 8] main(): int
<{
    test_hypot_basic(); ~cost(10)
    test_collections_mock(); ~cost(10)
    System->>out("Отчёт тестов: {Test->>report()}"); ~cost(2)
    return 0; ~cost(1)
}> ::end[main];
```

---

## 48.2. Мини-фаззинг с фиксированным зерном (`Random`)

Для проверки парсеров и алгоритмов на «мусорных» и граничных входах напишите цикл на 500–1000 итераций с `Random->>new_seeded(seed)`. Если какой-то вход ломает инвариант, печать зерна `seed` и номера итерации позволяет воспроизвести сбой 1-в-1.

```malgorath
#[test]
seal [purity: io, depth: 8] fuzz_roundtrip_hex(): void
<{
    <imm> rng := Random->>new_seeded(4242) ~cost(1);
    <mut> step: int := 0 ~cost(1);
    loopforge#counted(step < 50; step := step + 1)
    <{
        <imm> raw: string := Random->>string(16) ~cost(2);
        <imm> b := Bytes->>from_string(raw) ~cost(2);
        Test->>assert_eq(b->>to_string(), raw, "Roundtrip строка->bytes->строка"); ~cost(2)
    }> ::end[loopforge];
}> ::end[fuzz_roundtrip_hex];
```

---

## 48.3. Документация из `///` (`docgen.rs`)

Комментарии с тремя слешами **`///`** перед `seal`, `rune`, `struct`, `enum`, `const`, `trait`, `namespace` автоматически считываются лексером (`tokenize_with_docs`) и сохраняются в AST.

Генератор документации (`engine/src/docgen.rs`, CLI `malgo-raf doc <путь>`) обходит `.mlg`-файлы и создаёт:
- файлы **Markdown (`<модуль>.md`)** для репозитория Git;
- файлы **HTML (`<модуль>.html`)** + общий индекс документации с перечнем всех публичных символов, их сигнатур, чистоты (`purity`), допуска и описаний из `///`.

---

## Типичная ошибка

**Было (ошибка):**
```malgorath
// Сравнение чисел double строгим assert_eq вместо assert_near
Test->>assert_eq(0.1 + 0.2, 0.3); ~cost(2)
```

**Стало (верно):**
```malgorath
Test->>assert_near(0.1 + 0.2, 0.3, 0.000001, "Сравнение с погрешностью"); ~cost(2)
```

---

## Задания

1. Напишите 3 теста с атрибутом `#[test]` для модуля калькулятора (включая проверку деления на ноль через `forge_try` + `Test->>assert`).
2. Добавьте `///`-документацию ко всем структурам и функциям вашего учебного модуля (укажите назначение, параметры и возвращаемое значение).
3. Реализуйте фаззинг-тест для `Data->>json_parse(Data->>json_stringify(...))` на 100 случайных строках и числах с фиксированным `seed = 1337`.

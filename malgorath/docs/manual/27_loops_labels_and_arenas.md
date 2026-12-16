# Глава 27. Метки циклов (`label`) и арены памяти (`arena_forge`)

**Зачем это нужно:** при вложенных циклах (поиск в матрице, парсер протокола) обычный `break_forge` выходит только из внутреннего цикла. А в алгоритмах с тысячами временных мелких объектов (обход дерева, рендеринг, парсинг) поэлементное освобождение создаёт лишнюю нагрузку — здесь помогают аренные аллокации `arena_forge`.

---

## 27.1. Метки циклов: `label`, `break_forge` и `continue_forge`

Перед любым циклом (`loopforge`, `while`, `for`) можно поставить метку `label <имя>:` (или `label <имя>`):

```malgorath
#[lang(3.4)]
forge::entry ["LabelLoops"];
vault<Time@1.0>::bind;
#[clearance(user)]
#[budget(10000)]

seal [purity: io, depth: 8] find_pair(in matrix: array<array<int>>, in target: int): bool
<{
    <mut> r: int := 0 ~cost(1);
    label outer: loopforge#counted(r < matrix->>len(); r := r + 1)
    <{
        <imm> row: array<int> := matrix[r] ~cost(1);
        <mut> c: int := 0 ~cost(1);
        loopforge#counted(c < row->>len(); c := c + 1)
        <{
            branch (row[c] < 0:
                continue_forge outer; ~cost(1)
            );
            branch (row[c] == target:
                System->>out("Найдено в [{r}][{c}]"); ~cost(2)
                break_forge outer; ~cost(1)
            );
        }> ::end[loopforge];
    }> ::end[loopforge];
    return true; ~cost(1)
}> ::end[find_pair];

seal [purity: io, depth: 8] main(): int
<{
    <imm> m: array<array<int>> := [[1, -1, 5], [2, 9, 4], [7, 8, 3]] ~cost(3);
    find_pair(m, 9); ~cost(20)
    return 0; ~cost(1)
}> ::end[main];
```

### Что делает каждая команда

| Конструкция | Действие |
|---|---|
| `break_forge;` | Прерывает текущий ближайший цикл |
| `break_forge outer;` | Прерывает цикл, помеченный как `label outer:` |
| `continue_forge;` | Переходит к следующей итерации текущего цикла |
| `continue_forge outer;` | Переходит к следующей итерации внешнего цикла `outer` |

---

## 27.2. Арены памяти: `arena_forge ... ::purge[...]`

Арена — это изолированная область памяти для временных данных: вы создаёте внутри неё промежуточные строки, массивы или структуры с пометкой `~mem(arena)`, а в конце блока вся арена мгновенно очищается целиком (`::purge[имя]`).

```malgorath
#[lang(3.4)]
forge::entry ["ArenaDemo"];
vault<Time@1.0>::bind;
#[clearance(user)]
#[budget(10000)]

seal [purity: io, depth: 8] main(): int
<{
    <mut> summary_len: int := 0 ~cost(1);

    arena_forge scratch_pool
    <{
        <mut> tokens: array<string> := [] ~mem(arena) ~cost(1);
        <mut> i: int := 0 ~mem(stack) ~cost(1);
        loopforge#counted(i < 10; i := i + 1)
        <{
            tokens->>push("tok_{i}"); ~cost(2)
        }> ::end[loopforge];

        summary_len := tokens->>len(); ~cost(1)
        System->>out("Собрано временных токенов: {summary_len}"); ~cost(2)
    }> ::purge[scratch_pool];

    System->>out("Арена очищена, итог сохранён: {summary_len}"); ~cost(2)
    return 0; ~cost(1)
}> ::end[main];
```

### Уровни памяти `~mem(...)`

| Аннотация | Где хранятся данные |
|---|---|
| `~mem(stack)` | Локальные примитивы на стеке |
| `~mem(heap)` | Динамические строки, массивы, словари, объекты |
| `~mem(arena)` | Временные объекты внутри блока `arena_forge` (освобождаются на `::purge`) |

> **Совет:** не сохраняйте ссылки на объекты, размещённые в `arena_forge`, наружу — наружу выносите итоговые числа, флаги или явные копии результатов. Аннотацию `~mem(arena)` разрешено использовать **только** внутри `arena_forge`.

---

## Типичная ошибка

**Было (ошибка):**
```malgorath
// 1) Использование ~mem(arena) вне arena_forge
<imm> x: int := 10 ~mem(arena) ~cost(1);

// 2) Забыто ::purge[имя] в конце arena_forge
arena_forge temp <{
    <imm> s: string := "abc" ~mem(arena) ~cost(1);
}>;
```

**Стало (верно):**
```malgorath
arena_forge temp
<{
    <imm> s: string := "abc" ~mem(arena) ~cost(1);
}> ::purge[temp];
```

---

## Задания

1. Напишите поиск первого простого числа, большего 50, в двумерной сетке чисел `4 x 4`, используя `label grid_scan:` и `break_forge grid_scan;`.
2. Реализуйте пропуск всей строки матрицы через `continue_forge rows;`, если первый элемент строки равен `0`.
3. Создайте блок `arena_forge frame_cache <{ ... }> ::purge[frame_cache];`, внутри которого генерируется массив из 20 временных строк `~mem(arena)`, подсчитывается их суммарная длина и выводится за пределами арены.

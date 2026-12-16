# Глава 28. Модули (`include`, `namespace`, `use`) и пакетный менеджер (`mlg.toml`)

**Зачем это нужно:** когда программа вырастает больше одного файла, код нужно разделять на модули, избегать конфликтов имён между библиотеками и подключать внешние пакеты с фиксированными версиями. В Malgorath 3.4 это обеспечивают директивы `include`, пространства имён `namespace`, импорты `use` и система пакетов `mlg.toml` / `mlg.lock`.

---

## 28.1. Подключение файлов: `include` и `include ... as`

Разделим проект на два файла в одном каталоге.

Файл `math_utils.mlg`:
```malgorath
#[lang(3.4)]

open seal [purity: pure, depth: 4] clamp_int(in v: int, in lo: int, in hi: int): int
<{
    branch (v < lo: return lo; ~cost(1));
    branch (v > hi: return hi; ~cost(1));
    return v; ~cost(1)
}> ::end[clamp_int];

locked seal [purity: pure, depth: 2] secret_helper(): int
<{
    return 42; ~cost(1)
}> ::end[secret_helper];
```

Файл `main.mlg`:
```malgorath
#[lang(3.4)]
forge::entry ["ModulesDemo"];
vault<Time@1.0>::bind;
#[clearance(user)]
#[budget(5000)]

include "math_utils.mlg" as mu;

seal [purity: io, depth: 8] main(): int
<{
    <imm> clamped: int := mu.clamp_int(150, 0, 100); ~cost(5)
    System->>out("Ограниченное значение: {clamped}"); ~cost(2)
    return 0; ~cost(1)
}> ::end[main];
```

Особенности `include`:
- **Защита от циклов:** если `a.mlg` подключает `b.mlg`, а `b.mlg` — `a.mlg`, компилятор остановится с понятной ошибкой, а повторное подключение того же файла разными модулями безопасно кэшируется.
- **Видимость:** наружу экспортируются символы с модификатором `open`. Символы `locked` остаются приватными внутри своего файла.
- Если `as псевдоним` не указан (`include "math_utils.mlg";`), публичные функции подключаются напрямую в текущую область видимости.

---

## 28.2. Пространства имён `namespace` и импорт `use`

`namespace` группирует функции, структуры, перечисления и константы внутри одного или нескольких файлов, не создавая лишних файлов:

```malgorath
#[lang(3.4)]
forge::entry ["NamespaceDemo"];
vault<Time@1.0>::bind;
#[clearance(user)]
#[budget(5000)]

open namespace Geometry2D <{
    open const ORIGIN_X: int := 0;

    open struct Vec2 {
        x: double,
        y: double
    };

    open seal [purity: pure, depth: 4] dot(in a: Vec2, in b: Vec2): double
    <{
        return a.x * b.x + a.y * b.y; ~cost(4)
    }> ::end[dot];
}> ::end[Geometry2D];

use Geometry2D::dot as vec_dot;

seal [purity: io, depth: 8] main(): int
<{
    <imm> u: Geometry2D::Vec2 := Geometry2D::Vec2 { x: 3.0, y: 4.0 } ~cost(1);
    <imm> v: Geometry2D::Vec2 := Geometry2D::Vec2 { x: 1.0, y: 2.0 } ~cost(1);
    <imm> d: double := vec_dot(u, v); ~cost(5)
    System->>out("Скалярное произведение = {d}"); ~cost(2)
    return 0; ~cost(1)
}> ::end[main];
```

Варианты директивы `use`:
- `use Net, Time, Files;` — краткое объявление модулей;
- `use Geometry2D::Vec2;` — импорт одного типа/функции;
- `use Geometry2D::*;` — импорт всех публичных элементов пространства имён;
- `use Geometry2D::dot as vec_dot;` — импорт с переименованием.

---

## 28.3. Пакеты, `mlg.toml`, `mlg.lock` и `include pkg`

Проект на Malgorath описывается манифестом **`mlg.toml`**:

```toml
[package]
name = "invoice_cli"
version = "0.2.0"
author = "Malgorath Developer"
license = "MIT"
entry = "src/main.mlg"
lang = "3.4"
description = "Утилита обработки счетов"

[dependencies]
json_extra = "^1.2"
local_math = { path = "../local_math" }

[dev-dependencies]
test_kit = ">=0.4"
```

### Основные правила разрешения пакетов

1. Зависимости могут указываться строкой semver (`"^1.2"`, `">=0.4, <2.0"`, `"*"`) или таблицей `{ path = "..." }`, `{ git = "...", branch = "main" }`, `{ version = "1.0.0", registry = "..." }`.
2. Точный граф версий и контрольные суммы **SHA-256** каждого пакета сохраняются в **`mlg.lock`** (не редактируйте `mlg.lock` вручную — он гарантирует воспроизводимую сборку).
3. Подключение внешнего пакета в коде делается через `include pkg`:

```malgorath
include pkg "json_extra" as jx;
```

Локальный кэш пакетов и локальный реестр хранятся в `$MALGORATH_HOME` (по умолчанию `~/.malgorath/packages` и `~/.malgorath/registry`).

---

## Типичная ошибка

**Было (ошибка):**
```malgorath
// Попытка вызвать закрытую функцию из подключённого модуля или забыт as-префикс
include "math_utils.mlg" as mu;
// secret_helper(); // ошибка: символ locked
// clamp_int(5, 0, 10); // ошибка: при 'as mu' вызывается как mu.clamp_int(...)
```

**Стало (верно):**
```malgorath
include "math_utils.mlg" as mu;
// <imm> v: int := mu.clamp_int(5, 0, 10);
```

---

## Задания

1. Вынесите две функции форматирования заголовков в файл `banner.mlg` с модификатором `open`, а вспомогательную функцию сделайте `locked`. Подключите `banner.mlg as bn` из `main.mlg`.
2. Объявите два `namespace` (`Metrics` и `Formatting`) с одноимённой функцией `render` и импортируйте обе через `use ... as ...` без конфликта имён.
3. Напишите пример файла `mlg.toml` для библиотечного пакета `geo_calc` версии `1.0.0` с точкой входа `src/lib.mlg` и одной локальной зависимостью.

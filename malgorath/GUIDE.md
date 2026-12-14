# Краткий путеводитель по Malgorath v3.3

Полный самоучитель с нуля: `docs/manual/00_TOC.md` (или `docs/MANUAL_RU.md`).
Формальная спецификация и коды ошибок: `docs/SPEC.md`.

## Минимальный пролог программы

```malgorath
#[lang(3.3)]
forge::entry["my_app"];
vault<Program@1.0, System@1.0, Files@1.0>::bind;
#[clearance(user)]
#[budget(100)]
```

- `#[lang(3.3)]` - рекомендуемая директива актуальной версии языка (`2.0`/`3.0`/`3.1`/`3.2` работают с предупреждением; обновление через `malgo-raf --migrate`).
- `forge::entry["..."];` - обязательная точка входа программы.
- `vault<...>::bind;` - подключение библиотек (`Algebra`, `Geometry`, `Calculus`, `Complex`, `SystemCore`, `Files`, `Time`, `Win`, `Win32`, `Win64`, `OS`, `Hash`, `Compress`, `Data`, `Random`, `Net`, `Thread`, `Mem`, `Collections`, `Format`, `Disasm`, `Diff`, `Text`, `Console`, `Process`, `Crypto`, `Db`, `BigNum`, `Log`, `Image`, `Gui`).
- `#[clearance(user | kernel | root)]` - уровень допуска к файлам, ручной памяти и ОС.
- `#[budget(N)]` - предел статической стоимости `~cost(...)` и шагов VM.

## Что нового в v3.2 - v3.3

- Единая версия `3.3.0` во всех инструментах (`VERSION`), улучшенные установщики с заменой старых копий.
- Основы языка: `struct` (в том числе для C/FFI), `enum` (числовые дискриминанты и данные), `const`, расширенный `match` (диапазоны, `|`, guard), модули `include "file.mlg" [as alias]`, лямбды и замыкания, методы массивов (`map`, `filter`, `reduce`, ...), `defer`, параметры по умолчанию, именованные аргументы, вариадики `...T`, метки циклов `label`, дженерики `<T: comparable | numeric>`.
- Низкоуровневое и инструменты: побитовые операции, FFI к DLL (`libloading`) и FFI callback (`stdcall`/`cdecl`), `File->>mmap_*`, `unsafe <{ ... }>` и `Mem`, коллекции (`set`, `stack`, `queue`, `deque`, `heap`, `sorted_map`, `linked_list`, `bitset`), `Format`, `Disasm`, `Diff` / `Patch`.
- Новые библиотеки: `Hash`, `Compress`, `Data`, `Random`, `Net`, `Thread`, `Text` + `Regex`, `Console`, `Process`, `Crypto`, `Db`, `BigNum`, `Log`, `Image`, `Gui`.
- CLI и IDE: `fmt`, `repl`, `test`, `doc`, `--profile`, `--native`, полный IntelliSense в `malgorath-lsp`, VS Code и Visual Studio 2022.

Примеры находятся в `examples/`.

# Формальная спецификация языка Malgorath v3.1

**Версия языка:** `3.0` (`#[lang(3.0)]`), платформа `v3.1`
**Файлы:** `.mlg` (исходный текст UTF-8), `.mlgb` (бинарный байткод `MLGBYTE3`)
**Инструменты:** `malgo-raf` (`mlg`), сервер языка `malgorath-lsp`

## 1. Модель безопасности и исполнение

Malgorath v3.1 сочетает статические проверки с исполнением в стековой VM:
- **Вычислительный бюджет:** `#[budget(N)]` против суммы `~cost(M)` и рантайм-счётчика шагов (`Time->>sleep` шаги не тратит).
- **Память:** `~mem(stack | heap | arena)` и явные арены `arena_forge ... ::purge[имя];`.
- **Изменяемость и владение:** `<imm>` / `<mut>`, параметры `in` / `ref` / `own`.
- **Функции и методы:** объявление `seal` и методов `rune` никогда не исполняется без явного вызова.
- **Допуск к ОС:** `#[clearance(user | kernel | root)]`; библиотека `OS@1.0` требует `#[clearance(root)]` и прав администратора.
- **Разрядность:** `Win@1.0` универсальна, `Win32@1.0` только 32-бит, `Win64@1.0` только 64-бит.

## 2. Лексическая структура

- Кодировка: UTF-8.
- Комментарии: однострочные `// ...`, многострочные `note{ ... }note`.
- Идентификаторы: `[A-Za-z_][A-Za-z0-9_]*`.
- Литералы: целые (`42`, `1_000`, `0xFF`, `0b1010`), вещественные (`3.14`, `1e-4`), символы `'A'`, строки `"..."`, булевы `true`/`false`.

## 3. Грамматика (EBNF)

```ebnf
Program       ::= [ LangAttr ] PrologueTop { TopLevelItem } EOF ;
LangAttr      ::= "#[" "lang" "(" FloatOrVer ")" "]" ;
PrologueTop   ::= EntryDecl VaultDecl ClearanceAttr BudgetAttr ;
EntryDecl     ::= "forge" "::" "entry" "[" StringLit "]" ";" ;
VaultDecl     ::= "vault" "<" ModuleList ">" "::" "bind" ";" ;
ModuleList    ::= ModuleRef { "," ModuleRef } ;
ModuleRef     ::= Ident "@" Version ;
ClearanceAttr ::= "#[" "clearance" "(" ( "user" | "kernel" | "root" ) ")" "]" ;
BudgetAttr    ::= "#[" "budget" "(" IntLit ")" "]" ;

TopLevelItem  ::= RuneDef | SealDef | Statement ;
RuneDef       ::= "rune" Ident "(" [ ParamList ] ")" [ "inherits" Ident "(" [ ArgList ] ")" ]
                  "{" { RuneMember } "}" "::" "end" "[" Ident "]" ";" ;
RuneMember    ::= Visibility ModDecl ";"
                | "invariant" "(" Expr "," StringLit ")" ";"
                | [ Visibility ] SealDef ;

SealDef       ::= ( "seal" "[" "purity" ":" Purity "," "depth" ":" IntLit "]"
                  | "seal" "#danger" "[" "clearance" ":" Clearance "," "purity" ":" Purity "," "depth" ":" IntLit "]" )
                  Ident "(" [ ParamList ] ")" ":" TypeExpr "<{" { Statement } "}>"
                  "::" "end" "[" Ident "]" ";" ;

ParamList     ::= Param { "," Param } ;
Param         ::= ( "in" | "ref" | "own" ) Ident ":" TypeExpr ;
ModDecl       ::= Visibility "<" ( "imm" | "mut" ) ">" Ident ":" TypeExpr ":=" Expr [ CostAnn ] [ MemAnn ] ;
Visibility    ::= "open" | "locked" | "guarded" ;
```

Обращение к полям и методам объектов `rune` поддерживается как через точку (`obj.x`, `obj.x := 5`, `obj.set(1, 2)`, `Point.origin()`), так и через стрелку (`obj->>x`, `obj->>set(1, 2)`).

## 4. Типы данных и встроенные библиотеки

1. Строгая типизация запрещает неявное смешивание `int`, `double`, `string` (`E012 CastRequiredError`); преобразование выполняется через `cast<Тип>(выражение)`.
2. Целочисленные типы проверяют переполнение (`E023 OverflowError`), для безопасных операций есть `checked_add`/`wrapping_add`.
3. `System` содержит встроенный ввод: `input([prompt])`, `input_int([prompt, retry])`, `input_double([prompt, retry])`, `input_bool([prompt, retry])` с поддержкой UTF-8 и безопасной обработкой конца ввода EOF.
4. Библиотеки:
   - `Files@1.0` (`File`, `Path`): дескрипторы, режимы и флаги, кодировки `utf8`/`ascii`/`utf16`, буферизация, `seek`/`tell`/`truncate`/`sync`, `stat`, `chmod`, ссылки, блокировки, `walk_dir`, `patch_bytes` (`.bak`), `read_header` (PE/ELF/ZIP/PNG), автозакрытие дескрипторов с `W001`.
   - `Algebra@1.0`, `Geometry@1.0`, `Calculus@1.0`, `Complex@1.0`: числа, дроби, большие целые, матрицы, полиномы, СЛАУ, статистика, 2D/3D геометрия, интегрирование, ОДУ, комплексные числа и БПФ.
   - `Time@1.0`: `sleep(sec)`, `now()`, `elapsed()`, секундомеры, системные дата/время при совместном подключении с `Win@1.0`, арифметика дат.
   - `Win@1.0`, `Win32@1.0`, `Win64@1.0`: чтение характеристик ОС, железа, процессов и `uptime`.
   - `OS@1.0`: управление процессами, `OS->>start("script.mlg")`, `run`/`exec`, скачивание, реестр/окружение/службы, выключение с `confirm` и журналом аудита `set_audit_log`.

## 5. Байткод MLGBYTE3 и автономный EXE

- Заголовок `.mlgb`: `MLGBYTE3` (8 байт), версия `u32 = 3`, контрольная сумма `CRC32 IEEE` (4 байта), константы, таблицы рун и функций, инструкции VM.
- Сложение длин секций при чтении `.mlgb` проверяется через `checked_*` для защиты от некорректных файлов.
- Автономный `.exe` (`--emit=exe`): добавляет 28-байтный трейлер в конец копии `malgo-raf` с проверкой `CRC32`.

## 6. Коды ошибок и предупреждений

- `E001 LexError` - неверный токен, незакрытая строка или комментарий.
- `E002 ParseError` - синтаксическая ошибка, пропущена `;` или несогласованы скобки.
- `E003 PrologueError` - ошибка пролога или отсутствует библиотека в `vault`.
- `E004 TerminatorMismatch` - несовпадение имени в `::end[X];` или `::purge[X];`.
- `E005 MissingCostAnnotation` - отсутствует `~cost(N)` или указано значение `<= 0`.
- `E006 BudgetExceededError` - превышен `#[budget(N)]` или лимит шагов VM.
- `E007 MutabilityError` - попытка изменить `<imm>` переменную или `in` параметр.
- `E008 MemoryTierError` - неверный уровень `~mem(stack | heap)` для типа.
- `E009 PurityViolationError` - ввод-вывод или системный вызов внутри `purity: pure`.
- `E010 StackDepthFault` - превышена глубина рекурсии.
- `E011 InvariantViolationError` - нарушен `invariant(...)` или `prove(...)`.
- `E012 CastRequiredError` - несовместимые типы без `cast<T>`.
- `E013 ArenaError` - `~mem(arena)` вне `arena_forge`.
- `E014 MissingSealErr` - отсутствует `::seal_err;` в `forge_try`.
- `E015 TypeError` - ошибка типа, числа аргументов или несуществующий метод.
- `E016 ClearanceError` - недостаточный уровень `#[clearance(...)]`.
- `E017 VisibilityError` - доступ к `locked` / `guarded` члену `rune` снаружи.
- `E018 MathError` - деление на ноль, корень/логарифм вне области определения, вырожденная матрица.
- `E019 SystemError` - ошибка вызова ОС, процесса или некорректный консольный ввод.
- `E020 RuntimeError` - выход индекса за границы или `raise_fault`.
- `E021 BytecodeError` - повреждённый `.mlgb` файл или неверный `CRC32`.
- `E022 IoError` - ошибка чтения, записи, поиска или блокировки файла.
- `E023 OverflowError` - целочисленное переполнение.
- `E026 UnwrapError` - `unwrap()` на `None`/`Err` или `?` вне функции с `result`.
- `E028 AccessDenied` - вызов `OS` без `#[clearance(root)]` и прав администратора.
- `E041 ArchitectureError` - `Win64@1.0` на 32-битной цели/системе.
- `E042 ArchitectureError` - `Win32@1.0` без поддержки 32-бит.
- `E043 ConflictingArchitectureError` - одновременный импорт `Win32` и `Win64`.
- `W001 Warning` - незакрытый дескриптор файла (закрыт автоматически) или длинная пауза `sleep`.

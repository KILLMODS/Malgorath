# Глава 17. Каталог ошибок, шпаргалка и ответы

Зачем это нужно: быстро расшифровать код ошибки, освежить синтаксис и сверить задания.

## Каталог частых ошибок

- **E001 LexError**: незакрытая строка или неизвестный символ.
  Исправление: закройте двойные кавычки `"..."`.
  Было: `open<imm> s: string := "привет;`
  Стало: `open<imm> s: string := "привет";`

- **E002 ParseError**: пропущена `;` или перепутаны скобки `<{ }>`.
  Исправление: проверьте `;` в конце строки и угловые скобки `<{ }>`.
  Было: `if (x == 1) { break; }`
  Стало: `if (x == 1) <{ break; }>`

- **E003 PrologueError**: нет обязательной строки в прологе или библиотеки в `vault`.
  Исправление: проверьте 4 обязательные строки шапки и перечислите нужные модули.
  Было: `File->>open("a.txt", "read");` без `Files@1.0`.
  Стало: добавьте `Files@1.0` в `vault<...>::bind;`.

- **E004 TerminatorMismatch**: имя в `::end[...]` не совпадает с функцией или классом.
  Исправление: напишите одинаковое имя.
  Было: `seal[...] foo() ... ::end[bar];`
  Стало: `seal[...] foo() ... ::end[foo];`

- **E007 MutabilityError**: попытка изменить переменную с `<imm>`.
  Исправление: объявите переменную с `<mut>`.
  Было: `open<imm> n: int := 1; n := 2;`
  Стало: `open<mut> n: int := 1; n := 2;`

- **E009 PurityViolationError**: вывод на экран или работа с файлом в `pure` функции.
  Исправление: поставьте `purity: io`.
  Было: `seal[purity: pure, depth: 4] f() <{ System->>echoln("ok"); }>`
  Стало: `seal[purity: io, depth: 4] f() <{ System->>echoln("ok"); }>`

- **E012 CastRequiredError**: смешивание `int` с `double` или со `string`.
  Исправление: переведите значение через `cast<Тип>(x)`.
  Было: `"x=" + 5`
  Стало: `"x=" + cast<string>(5)`

- **E016 / E028 ClearanceError / AccessDenied**: вызов `OS` без `#[clearance(root)]` и прав администратора.
  Исправление: укажите `#[clearance(root)]` и запустите от имени администратора.
  Было: `#[clearance(user)]` + `OS->>start("a.mlg");`
  Стало: `#[clearance(root)]` + запуск от администратора.

- **E017 VisibilityError**: обращение к `locked` полю или методу класса снаружи.
  Исправление: используйте `open` метод класса.
  Было: `p.secret_field`
  Стало: `p.get_info()`

- **E026 UnwrapError**: вызов `unwrap()` на пустом `None` или ошибке `Err`.
  Исправление: проверьте `is_ok()` или используйте `unwrap_or(...)`.
  Было: `res->>unwrap()`
  Стало: `res->>unwrap_or(0)`

## Шпаргалка на одну страницу

Шапка программы:

```malgorath
#[lang(3.0)]
forge::entry["app"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(60)]
```

Переменная: `open<mut> x: int := 0 ~cost(1) ~mem(stack);`
Ввод и вывод: `System->>input("? ")`, `System->>echoln(x)`
Условие: `if (x > 0) <{ ... }> else <{ ... }>`
Цикл: `for (i: int := 0; i < 5; i := i + 1) <{ ... }>`
Функция (помни о вызове!):

```malgorath
seal[purity: pure, depth: 4]
add(in a: int, in b: int): int <{
    seal_return a + b;
}> ::end[add];
open<imm> s: int := add(2, 3) ~cost(1) ~mem(stack);
```

Класс: `p.method()`, `p.field := 5;`
Пауза: `Time->>sleep(1.0);`

## Глоссарий

- **Переменная**: именованная ячейка памяти для хранения значения.
- **Функция (`seal`)**: именованный блок кода, который срабатывает только при вызове.
- **Класс (`rune`)**: описание объекта, объединяющее его поля и методы.
- **Дескриптор (`FileHandle`)**: числовой ключ к открытому файлу в ОС.
- **VM (виртуальная машина)**: программа `malgo-raf`, которая исполняет байткод `.mlgb`.
- **Бюджет (`#[budget]`)**: защита от бесконечного цикла и лишней нагрузки.
- **Уровень допуска (`clearance`)**: права доступа программы к файлам и ОС (`user`, `kernel`, `root`).

## Ответы на задания глав 1-14

- **Глава 1**: 1) `System->>echoln("Привет, Алексей!");` 2) два вызова `echoln` подряд; 3) покажет `Malgorath 3.1.0`.
- **Глава 2**: 1) `malgo-raf app.mlg --check`; 2) выведет `E002 ParseError`; 3) компилятор укажет на неверное выражение в условии.
- **Глава 3**: 1) `open<mut> temp: double := 1.0 ~cost(1) ~mem(stack); temp := temp + 1.5;`; 2) `cast<double>(n) + 2.5`; 3) `open<imm> city: string := "Москва" ~cost(1) ~mem(heap);`.
- **Глава 4**: 1) запуск `malgo-raf examples/24_input_calculator_survey.mlg`; 2) `2026 - year`; 3) при `true` попросит ввести число снова.
- **Глава 5**: 1) `if (n % 2 == 0) <{ System->>echoln("Чётное"); }>`; 2) `match (d) <{ 1 => <{ ... }> _ => <{ ... }> }>`; 3) `if (n >= 10 && n <= 20) <{ ... }>`.
- **Глава 6**: 1) `for (i: int := 2; i <= 10; i := i + 2)`; 2) `total := total + i;`; 3) `if (total > 20) <{ break; }>`.
- **Глава 7**: 1) без вызова консоль пуста; 2) `cube(3); cube(4);`; 3) `seal[purity: pure, depth: 4] inc(ref x: int): void <{ x := x + 10; }> ::end[inc];`.
- **Глава 8**: 1) `for (x in nums) <{ sum := sum + x; }>`; 2) `prices->>set("Хлеб", 50);`; 3) `prices->>get("Нет")->>unwrap_or(-1)`.
- **Глава 9**: 1) добавьте поле и присвойте через точку; 2) `open<imm> arr: array<Point> := [Point(1,1), Point(2,2)] ~cost(1) ~mem(heap);`; 3) ошибка `E017 VisibilityError`.
- **Глава 10**: 1) `match (res) <{ Ok(v) => <{ ... }> Err(e) => <{ ... }> }>`; 2) поставьте `?` после вызова `result`; 3) `forge_try <{ ... }> ::fault(e: Error) <{ ... }> ::seal_err;`.
- **Глава 11**: 1) `File->>read_lines(p)->>unwrap()`; 2) `File->>stat(p)->>unwrap()`; 3) вернёт путь с нужным разделителем ОС.
- **Глава 12**: 1) `Algebra->>fact(7)` даст `5040`; 2) `Algebra->>mean([2.0, 4.0, 6.0])` даст `4`; 3) `Geometry->>circle_area(3.0)`.
- **Глава 13**: 1) покажет дату, ядра и время сна; 2) `Time->>timezone()`; 3) `false` без прав администратора.
- **Глава 14**: 1) `malgo-raf examples/01_hello.mlg --emit=exe`; 2) добавьте `--check` и `--cost-report`; 3) кнопка Play или `Ctrl+F5`.

# Глава 54. Полная шпаргалка Malgorath v3.4, карта библиотек, ошибки E001–E043 и ответы

**Зачем это нужно:** эта итоговая глава собирает воедино весь язык **Malgorath v3.4**: таблицу ключевых конструкций синтаксиса, полный каталог всех встроенных модулей, таблицу всех кодов ошибок компилятора и VM (`E001`–`E043`), а также ответы и решения к заданиям из глав 18–49.

---

## 54.1. Шпаргалка по синтаксису v3.4

```malgorath
#[lang(3.4)]
forge::entry ["AppName"];
vault<Time@1.0, Files@1.0>::bind;
#[clearance(user)]          // user | kernel | root
#[budget(50000)]

const MAX_ITEMS: int := 64;
type Matrix = array<array<double>>;

include "helpers.mlg" as h;
use Geometry2D::Vec2;

struct Point { x: double, y: double := 0.0 };
enum State { Idle, Running(int), Failed(string) };

trait Printable {
    seal [purity: pure, depth: 4] fmt(): string;
};

impl Printable for Point {
    seal [purity: pure, depth: 4] fmt(): string
    <{
        return "({self.x:.2f}, {self.y:.2f})"; ~cost(2)
    }> ::end[fmt];
};

#[test]
seal [purity: io, depth: 8] test_point(): void
<{
    <imm> p: Point := Point { x: 3.5 } ~cost(1);
    Test->>assert_eq(p.fmt(), "(3.50, 0.00)"); ~cost(2)
}> ::end[test_point];

seal [purity: io, depth: 8] main(): int
<{
    defer System->>out("Завершение main (LIFO)");
    <imm> items := [1, 2, 3] ~cost(1);
    <imm> doubled := items->>map((x: int) => x * 2) ~cost(5);
    System->>out("doubled = {doubled}"); ~cost(2)
    return 0; ~cost(1)
}> ::end[main];
```

---

## 54.2. Карта стандартных библиотек и модулей Malgorath v3.4

| Категория | Модули | Глава |
|---|---|---|
| Ядро и ввод-вывод | `System`, `Program`, `Env`, `Args`, `Console`, `Log` | Гл. 04, 43, 44 |
| Итераторы и строки | `Iter`, `Text`, `Regex`, `String`, `Bytes` | Гл. 21, 22, 32, 35 |
| Коллекции | `Collections`, `Set`, `Stack`, `Queue`, `Deque`, `Heap`, `SortedMap`, `LinkedList`, `Bitset` | Гл. 08, 29 |
| Математика и наука | `Algebra`, `Geometry`, `Calculus`, `Complex`, `BigNum` | Гл. 12, 40 |
| Файлы и форматы | `Files` (`File`, `Path`), `Data`, `Compress`, `Archive`, `Format` | Гл. 11, 32, 33, 36 |
| Безопасность и БД | `Hash`, `Random`, `Crypto`, `Db` | Гл. 37, 38, 39 |
| Сеть и потоки | `Net`, `Thread` (`spawn`, `async_spawn`, `parallel_map`, `channel`, `mutex_*`) | Гл. 41, 42 |
| Низкоуровневое | `Mem` (`unsafe`), `Ffi`, `Disasm`, `Diff`, `Patch` | Гл. 30, 31, 33, 34 |
| Система и автоматизация | `Time`, `OS`, `Process`, `SystemCore`, `Win`, `Win32`, `Win64`, `Control` | Гл. 13, 43, 45 |
| Графика и тест | `Image`, `Gui`, `Audio`, `Arrow`, `Test` | Гл. 46, 48 |

---

## 54.3. Полный каталог кодов ошибок (`E001`–`E043`)

| Код | Класс ошибки | Причина и как исправить |
|---|---|---|
| `E001` | `LexError` | Неверный символ, незакрытая кавычка или комментарий `/* ...` |
| `E002` | `ParseError` | Ошибка грамматики: пропущена `;`, неверные скобки `<{ ... }>` |
| `E003` | `PrologueError` | Отсутствует заголовок пролога или библиотека не подключена в `vault` |
| `E004` | `TerminatorMismatch` | Имя в `::end[X];` или `::purge[X];` не совпадает с заголовком блока |
| `E005` | `MissingCostAnnotation` | Нет `~cost(N)` или указано `<= 0` |
| `E006` | `BudgetExceededError` | Суммарная стоимость превысила `#[budget(N)]` или `--max-steps` |
| `E007` | `MutabilityError` | Изменение `<imm>` переменной или параметра `in` |
| `E008` | `MemoryTierError` | Неподходящий уровень `~mem(stack\|heap)` |
| `E009` | `PurityViolationError` | I/O или системный вызов внутри `seal [purity: pure, ...]` |
| `E010` | `StackDepthFault` | Превышен предел рекурсии `depth` или `--max-depth` |
| `E011` | `InvariantViolationError` | Провалена проверка `invariant(...)` или `prove(...)` |
| `E012` | `CastRequiredError` | Несовместимые типы без явного `cast<T>(...)` |
| `E013` | `ArenaError` | Использование `~mem(arena)` вне блока `arena_forge` |
| `E014` | `MissingSealErr` | Пропущена секция восстановления или терминатор в `forge_try` |
| `E015` | `TypeError` | Неверный тип аргумента, их число или неизвестный метод |
| `E016` | `ClearanceError` | Уровень `#[clearance(...)]` ниже требуемого |
| `E017` | `VisibilityError` | Обращение снаружи к `locked`/`guarded` члену |
| `E018` | `MathError` | Деление на `0`, `sqrt` отрицательного числа, вырожденная матрица |
| `E019` | `SystemError` | Сбой системного вызова, процесса или консоли |
| `E020` | `RuntimeError` | Индекс за границами массива или ручной `raise_fault` |
| `E021` | `BytecodeError` | Повреждён `.mlgb` или не сошёлся `CRC32` |
| `E022` | `IoError` | Ошибка чтения/записи/блокировки файла |
| `E023` | `OverflowError` | Целочисленное переполнение (используйте `checked_*` / `wrapping_*`) |
| `E024` | `ArchitectureError` | Несоответствие `Win32`/`Win64` текущей цели |
| `E025` | `ConflictingArchitectureError` | Одновременный импорт `Win32` и `Win64` |
| `E026` | `UnwrapError` | Вызов `unwrap()` на `None`/`Err` или `?` вне `result`-функции |
| `E027` | `VersionError` | Устаревшая/неизвестная директива `#[lang(...)]` |
| `E028` | `AccessDenied` | Запрещённый системный/FFI/Mem доступ без нужных прав или `unsafe` |
| `E029` | `TraitError` | В `impl Trait` отсутствует обязательный метод или нарушено `where` |
| `E030` | `TraitConflict` | Дублирующая реализация одного и того же `trait` для типа |
| `E031` | `MemoryError` | Ошибка `Mem`: `use-after-free`, `double-free` или неверный указатель |
| `E032` | `PackageError` | Ошибка `mlg.toml`, конфликта semver, `mlg.lock` (или выход за буфер `Mem`) |
| `E033` | `NetworkError` | Ошибка сети: DNS, TCP/TLS, HTTP, WebSocket, SMTP |
| `E034` | `AudioError` | Ошибка аудиоустройства, кодека или синтеза WAV |
| `E035` | `ArchiveError` | Ошибка архива ZIP/TAR/GZ или небезопасный путь распаковки |
| `E036` | `ControlError` | Сбой `Control` (нет прав/подтверждения или сработал `failsafe`) |
| `E037` | `TimeoutError` | Истёк таймаут операции (сеть, процесс, канал) |
| `E038` | `FormatError` | Ошибка парсинга JSON/CSV/TOML/INI/XML/YAML или спецификатора `:spec` |
| `E039` | `RegexError` | Неверный синтаксис регулярного выражения |
| `E040` | `DatabaseError` | Ошибка SQLite/SQL/миграции в `Db` |
| `E041` | `GuiError` | Ошибка GUI (нет дисплея или неверный дескриптор виджета) |
| `E042` | `ArrowError` | Ошибка `Arrow` (лимит шагов, неверные координаты/цвет/экспорт) |
| `E043` | `ConflictingArchitectureError` | Конфликт целевой архитектуры в заголовке `Win32`/`Win64` |

Также встречаются предупреждения компилятора и VM:
- **`W001`** — незакрытый файловый или `mmap` дескриптор (автоосвобождение при выходе);
- **`W002`** — утечка ручной памяти `Mem->>alloc()` без `Mem->>free()`.

---

## 54.4. Ответы и решения к заданиям глав 18–49

### Главы 18–25 (Ядро и система типов)
- **Глава 18:**
  1. Проверка бита: `(flags & (1 << k)) != 0`.
  2. Установка и снятие: `flags := flags | (1 << k);` и `flags := flags & ~(1 << k);`.
  3. Безопасная сумма: `match (a->>checked_add(b)) { Some(v) => v, None => 0 }` либо `wrapping_add` для кольцевой арифметики.
- **Глава 19:**
  1. `struct Color { r: byte, g: byte, b: byte, a: byte := 255 };`.
  2. Поле с изменяемостью: `open<mut> count: int := 0`.
  3. `#[c_layout] struct HeaderC { magic: u32, version: u16, flags: u16 };`.
- **Глава 20:**
  1. Используйте `enum HttpStatus { Ok := 200, NotFound := 404, Error := 500 };`.
  2. Диапазоны в `match`: `0..=59 => "Неуд", 60..=74 => "Удовл", 75..=89 => "Хор", 90..=100 => "Отл", _ => "Ошибка"`.
  3. Охранник: `Some(x) if x > 0 => "положительное"`.
- **Глава 21:**
  1. Кортеж `(min, max)` возвращается как `return (lo, hi);` и распаковывается `let (mn, mx) = min_max(arr);`.
  2. Итератор: `Iter->>range_inclusive(1, 100)->>filter((n: int) => n % 3 == 0)->>reduce(0, (a: int, b: int) => a + b)`.
  3. `loopforge#each((idx, val) in Iter->>enumerate(items)) <{ ... }> ::end[loopforge];`.
- **Глава 22:**
  1. Таблица hex/bin: `"{i:>3} | 0x{i:04X} | 0b{i:08b}"`.
  2. Экранирование: `"JSON: \\{ \"ok\": true \\}"`.
  3. Выравнивание цен: `"{name:<15} {price:>8.2f} руб."`.
- **Глава 23:**
  1. Конвейер: `nums |> (a: array<int>) => a->>filter((x: int) => x % 2 == 0) |> (a: array<int>) => a->>map((x: int) => x * x)`.
  2. Счётчик с `move`: замыкание захватывает `<mut> c: int := 0` по значению при `move () => ...`.
  3. `words->>any((w: string) => w->>len() > 10)` и `words->>find((w: string) => w->>starts_with("M"))`.
- **Глава 24:**
  1. Опишите `trait Area { seal [purity: pure, depth: 4] area(): double; };` и реализуйте `impl Area for Circle` / `impl Area for Rect`.
  2. Положите экземпляры в массив через `cast<dyn Area>(circle)` и просуммируйте площади в цикле.
  3. Включите метод по умолчанию `describe()` прямо в тело `trait`.
- **Глава 25:**
  1. `seal [purity: pure, depth: 4] swap_pair<A, B>(in a: A, in b: B): tuple<B, A> <{ return (b, a); }> ::end[swap_pair];`.
  2. `seal [purity: pure, depth: 4] clamp_num<T: numeric>(in v: T, in lo: T, in hi: T): T`.
  3. `struct BoxPair<T> where T: comparable { first: T, second: T };`.

### Главы 26–34 (Управление потоком, модули, коллекции и низкий уровень)
- **Глава 26:** `format_tag(text: "OK", left: "<<", right: ">>")`, `in ...rest: int`, `defer` печатает `C`, затем `B`, затем `A`.
- **Глава 27:** `label grid_scan:` перед внешним циклом и `break_forge grid_scan;` при нахождении простого числа; внутри `arena_forge frame_cache` переменные помечаются `~mem(arena)` и блок закрывается `::purge[frame_cache];`.
- **Глава 28:** `open seal` видим снаружи, `locked` скрыт; `use Metrics::render as m_render; use Formatting::render as f_render;`.
- **Глава 29:** пересечение `a->>intersect(b)`, уникальные для `a` — `a->>diff(b)`; проверка скобок стеком `Stack->>push` / `Stack->>pop`; в решете Эратосфена вызывайте `bs->>set(i)` и снимайте кратные через `bs->>unset(j)`.
- **Глава 30:** используйте `#[clearance(root)]`, `unsafe <{ ... }>`, сразу `defer Mem->>free(ptr);`, смещения по `Mem->>ptr_add(ptr, 4 * idx)`.
- **Глава 31:** `#[clearance(kernel)]`, `#[c_layout] struct PointC`, `Ffi->>open` в `forge_try` и закрытие в `defer Ffi->>close(lib);`.
- **Глава 32:** цикл `loopforge#infinite` с `match (File->>read_chunk(f, 16))`; для mmap обязательно `defer File->>mmap_close(mm);`.
- **Глава 33:** `Format->>detect(path)` + `Format->>parse(path)`; `Disasm->>find_calls("E8 05 00 00 00 74 02 90 C3", 64)` находит `call`; `Disasm->>find_strings(path, 6)`.
- **Глава 34:** подсчёт элементов из `Diff->>text` по `item["op"] == "+"`; цикл `Patch->>create` -> `Patch->>apply` -> `Patch->>revert`.

### Главы 35–42 (Стандартная библиотека, БД, сеть и потоки)
- **Глава 35:** `Text->>slugify`, `Text->>encode(..., "cp866")`, двойные обратные слеши `"\\b[\\w.-]+@[\\w.-]+\\.\\w+\\b"` в `Regex->>find_all` и `"$3-$2-$1"` в `Regex->>replace_all`.
- **Глава 36:** `Data->>parse_csv`, модификация массива записей, `Data->>convert(rows, "json")`; чтение `mlg.toml` через `Data->>read_toml("mlg.toml")`; проверка архива `Archive->>verify`.
- **Глава 37:** `Hash->>sha256_file` + `Hash->>verify_file_sha256`; два `Random->>new_seeded(777)` гарантируют одинаковые 5 чисел.
- **Глава 38:** `Crypto->>encrypt_file` / `decrypt_file`; `Crypto->>argon2_hash` при регистрации и `argon2_verify` при входе; `Crypto->>constant_time_eq` вернёт `false` при отличии даже в 1 байт.
- **Глава 39:** `Db->>migrate(db, [sql1, sql2])` пропускает уже применённую `v1` и применяет только `v2`; параметры всегда в массиве `[param1, ...]`.
- **Глава 40:** `BigNum->>mod_pow(BigNum->>bigint("3"), BigNum->>bigint("12345"), BigNum->>bigint("1000000007"))`; в `Calculus->>integrate("simpson", ..., 200)` число шагов чётное; `Complex->>fft` возвращает спектр для `Complex->>modulus`.
- **Глава 41:** цикл `8000..=8010` с `Net->>port_open("127.0.0.1", p)`; `Net->>url_encode`; в сервере обработка `/time` возвращает `"{Time->>unix()}"`.
- **Глава 42:** 4 вызова `Thread->>spawn` суммируются после `t->>join()`; `Thread->>try_recv(ch)` в `match` по `Some`/`None`.

### Главы 43–49 (Система, графика, инструменты и IDE)
- **Глава 43:** `Process->>which("git")`; `Args->>subcommand(cli, "scan", ...)`; цикл с `Process->>install_ctrlc()` и `Process->>was_ctrlc()`.
- **Глава 44:** `Console->>progress_bar` + `Thread->>sleep_ms(50)`; `defer Console->>reset();`; `Log->>init_file("app.log")`.
- **Глава 45:** `(used * 100.0) / total`; `Control->>window_list()` -> `Control->>clipboard_set(...)`; `Control->>set_dry_run(true)` + `Control->>set_failsafe(true)`.
- **Глава 46:** `defer Image->>close(img);`, цикл с `Image->>set_pixel` + `Image->>blur`; три вызова `Audio->>write_tone_wav`; `Arrow->>plot(xs, ys)` -> `Arrow->>save("parabola.png")`.
- **Глава 47:** `malgo-raf --check --cost-report`, `--emit=bytecode` -> `--decompile`, `malgo-raf --doctor`.
- **Глава 48:** три `#[test]` с `forge_try` + `Test->>assert`; `///`-комментарии перед объявлениями; цикл 100 случайных объектов с `Random->>new_seeded(1337)`.
- **Глава 49:** опечатка `Sytem->>out` вызывает `E015`/`E003` с подсказкой Левенштейна «Вы имели в виду System?»; `malgo-raf --doctor` проверяет `malgorath-lsp` и расширение IDE.

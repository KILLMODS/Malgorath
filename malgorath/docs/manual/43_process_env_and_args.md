# Глава 43. Процессы (`Process`), переменные окружения (`Env`) и CLI-аргументы (`Args`)

**Зачем это нужно:** консольные утилиты и скрипты автоматизации должны считывать флаги командной строки, читать переменные окружения (`PATH`, `HOME`, токены), запускать внешние программы с таймаутами и перехватывать сигнал `Ctrl+C`. В Malgorath 3.4 эти задачи решают модули **`Process`**, **`Env`** и **`Args`**.

---

## 43.1. Управление процессами и сигналами (`Process`)

| Метод | Описание |
|---|---|
| `Process->>args()` | Аргументы запуска скрипта (переданные после `--`) |
| `Process->>pid()` / `os_name()` / `arch()` | Идентификатор процесса, ОС и архитектура CPU |
| `Process->>cwd()` / `set_cwd(dir)` | Текущий рабочий каталог и его смена |
| `Process->>which(exe_name)` | Поиск исполняемого файла в `PATH` |
| `Process->>run_capture(cmd, args_arr)` | Запуск внешней команды с перехватом `{ exit_code, stdout, stderr }` |
| `Process->>run_timeout(cmd, args_arr, ms)` | Запуск с ограничением по времени (таймаут) |
| `Process->>pipe(cmd1, args1, cmd2, args2)` | Конвейер из двух команд |
| `Process->>kill(pid)` | Завершение процесса по PID |
| `Process->>install_ctrlc()` / `was_ctrlc()` | Регистрация перехвата `Ctrl+C` и проверка флага прерывания |

---

## 43.2. Переменные окружения (`Env`)

Модуль `Env` позволяет безопасно читать и обновлять окружение текущего процесса:

| Метод | Возвращаемое значение |
|---|---|
| `Env->>get(key)` | `Some(val)` или `None` (`option<string>`) |
| `Env->>has(key)` | `bool` |
| `Env->>keys()` | `array<string>` всех имён переменных |
| `Env->>set(key, value)` | Устанавливает переменную для процесса |
| `Env->>remove(key)` | Удаляет переменную |

---

## 43.3. Парсер аргументов командной строки (`Args`)

Модуль `Args` позволяет декларативно описать флаги (`--verbose`), опции со значением (`--port 8080`, с типом `"int"` / `"double"` / `"string"` / `"bool"`), позиционные аргументы и подкоманды, а также автоматически сгенерировать `--help`.

```malgorath
#[lang(3.4)]
forge::entry ["ProcessEnvArgsDemo"];
vault<Time@1.0>::bind;
#[clearance(kernel)]
#[budget(10000)]

seal [purity: system, depth: 8] main(): int
<{
    System->>out("PID={Process->>pid()}, OS={Process->>os_name()}, CWD={Process->>cwd()}"); ~cost(3)

    Env->>set("MLG_MODE", "production"); ~cost(1)
    <imm> mode: string := Env->>get("MLG_MODE") ?? "dev" ~cost(2);
    System->>out("MLG_MODE = {mode}"); ~cost(2)

    // Декларативный разбор CLI-аргументов
    <imm> cli := Args->>new("mytool", "Демонстрационная утилита v1.0") ~cost(2);
    Args->>flag(cli, "verbose", "v", "Подробный вывод"); ~cost(1)
    Args->>option(cli, "workers", "w", "int", "4", "Число потоков"); ~cost(1)
    Args->>positional(cli, "input", "Входной файл"); ~cost(1)

    <imm> parsed := Args->>parse(cli, ["--verbose", "--workers", "8", "data.bin"]) ~cost(4);
    System->>out("Разобранные аргументы: {parsed}"); ~cost(2)
    System->>out("\n{Args->>help(cli)}"); ~cost(2)
    return 0; ~cost(1)
}> ::end[main];
```

---

## Типичная ошибка

**Было (ошибка):**
```malgorath
// Env->>get("HOME") возвращает option<string>, а не голую строку
<imm> home: string := Env->>get("HOME") + "/logs" ~cost(2);
```

**Стало (верно):**
```malgorath
<imm> home: string := Env->>get("HOME") ?? "." ~cost(2);
System->>out("Каталог логов: {home}/logs"); ~cost(2)
```

---

## Задания

1. Напишите программу, которая проверяет наличие утилит `git` и `cargo` через `Process->>which(...)` и выводит их пути.
2. Постройте парсер `Args` с флагом `--dry-run`, опцией `--limit` (целое число, по умолчанию `50`) и подкомандой `scan`, протестируйте его на массиве тестовых флагов.
3. Установите обработчик `Process->>install_ctrlc()` и организуйте цикл опроса `Process->>was_ctrlc()` с паузой `Thread->>sleep_ms(100)` до нажатия `Ctrl+C` (или 50 итераций по таймауту).

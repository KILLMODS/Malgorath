# Глава 44. Консольный интерфейс (`Console`) и структурное логирование (`Log`)

**Зачем это нужно:** современные CLI-утилиты умеют окрашивать вывод, рисовать таблицы и индикаторы прогресса, безопасно запрашивать пароли без отображения символов на экране и вести подробный журнал работы в файл (в текстовом формате или JSON) для последующего анализа. В Malgorath 3.4 для этого служат модули **`Console`** и **`Log`**.

---

## 44.1. Интерактивная консоль и TUI (`Console`)

| Категория | Методы `Console->>...` |
|---|---|
| Цвета и стиль | `set_color(fg [, bg])`, `style(attr)` (`"bold"`, `"dim"`, ...), `reset()` |
| Экран и курсор | `clear()`, `clear_line()`, `move_cursor(x, y)`, `hide_cursor()`, `show_cursor()`, `set_title(title)`, `size()` |
| Безопасный ввод | `read_key()`, `read_password(prompt)`, `confirm(prompt)`, `prompt(msg [, default])`, `menu(title, items)` |
| Виджеты | `table(headers, rows)`, `progress_bar(cur, total [, width [, label]])`, `spinner(frame, label)` |

```malgorath
#[lang(3.4)]
forge::entry ["ConsoleTuiDemo"];
vault<Time@1.0>::bind;
#[clearance(user)]
#[budget(10000)]

seal [purity: io, depth: 8] main(): int
<{
    Console->>set_color("cyan"); ~cost(1)
    System->>out("=== Панель отчёта Malgorath 3.4 ==="); ~cost(2)
    Console->>reset(); ~cost(1)

    <imm> headers := ["Модуль", "Статус", "Версия"] ~cost(1);
    <imm> rows := [
        ["Crypto", "OK", "3.4"],
        ["SQLite", "OK", "3.4"],
        ["Disasm", "OK", "3.4"]
    ] ~cost(1);
    Console->>table(headers, rows); ~cost(4)

    // Отрисовка шага прогресс-бара
    Console->>progress_bar(75, 100, 30, "Индексация"); ~cost(3)
    System->>out(""); ~cost(1)
    return 0; ~cost(1)
}> ::end[main];
```

---

## 44.2. Журналирование в файл и JSON (`Log`)

Модуль **`Log`** поддерживает четыре уровня важности (`debug`, `info`, `warn`, `error`), два формата (`"text"` и `"json"`), одновременный вывод в консоль и файлы, а также чтение накопленных записей из памяти (`get_records`).

| Метод | Описание |
|---|---|
| `Log->>set_level(lvl)` | Устанавливает порог фильтрации: `"debug"`, `"info"`, `"warn"`, `"error"` |
| `Log->>set_format(fmt)` | Формат вывода: `"text"` или `"json"` |
| `Log->>init_file(path)` / `add_target(path)` | Подключает запись логов в файл |
| `Log->>set_console(enabled)` | Включает или отключает вывод логов в консоль |
| `Log->>debug/info/warn/error(msg [, ctx])` | Пишет событие выбранного уровня |
| `Log->>get_records()` / `clear_records()` | Возвращает массив записей в памяти / очищает его |

```malgorath
#[lang(3.4)]
forge::entry ["LoggingDemo"];
vault<Time@1.0>::bind;
#[clearance(user)]
#[budget(10000)]

seal [purity: io, depth: 8] main(): int
<{
    Log->>set_level("info"); ~cost(1)
    Log->>set_format("json"); ~cost(1)
    Log->>init_file("service.log.jsonl"); ~cost(2)

    Log->>debug("Отладочное сообщение — не попадёт при уровне info"); ~cost(1)
    Log->>info("Сервер запущен на порту 8080"); ~cost(2)
    Log->>warn("Очередь задач заполнена на 80%"); ~cost(2)
    Log->>error("Таймаут подключения к узлу #2"); ~cost(2)

    System->>out("Записано событий: {Log->>get_records()->>len()}"); ~cost(2)
    return 0; ~cost(1)
}> ::end[main];
```

---

## Типичная ошибка

**Было (ошибка):**
```malgorath
// Изменили цвет в терминале и не сбросили в конце (весь дальнейший текст окрашен)
Console->>set_color("red"); ~cost(1)
System->>out("Ошибка!"); ~cost(1)
```

**Стало (верно):**
```malgorath
Console->>set_color("red"); ~cost(1)
defer Console->>reset(); // гарантированно вернёт цвет консоли
System->>out("Ошибка!"); ~cost(1)
```

---

## Задания

1. Отрисуйте в цикле анимацию прогресс-бара `Console->>progress_bar(i, 20, 25, "Загрузка")` с паузой `50` мс через `Thread->>sleep_ms(50)`.
2. Создайте интерактивное подтверждение удаления через `Console->>confirm("Удалить временные файлы?")` и вывод таблицы статистики через `Console->>table`.
3. Настройте `Log` в текстовом формате с записью в файл `app.log`, запишите 5 событий разных уровней и выведите отчёт по количеству записей.

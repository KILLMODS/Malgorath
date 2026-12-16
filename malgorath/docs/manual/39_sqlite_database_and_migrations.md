# Глава 39. Встроенная база данных SQLite (`Db`), транзакции и миграции

**Зачем это нужно:** локальные приложения, сервисы, индексаторы и трекеры задач нуждаются в надёжном табличном хранилище без установки отдельного сервера. Модуль **`Db`** (на базе встроенного движка SQLite `rusqlite`) даёт параметризованные SQL-запросы, транзакции, подготовленные выражения и автоматическую систему миграций схемы.

---

## 39.1. Основные операции модуля `Db`

| Метод | Описание |
|---|---|
| `Db->>open(path)` | Открывает файл БД (или `":memory:"` в ОЗУ) и возвращает дескриптор `db` |
| `Db->>close(db)` | Закрывает соединение |
| `Db->>exec(db, sql [, params])` | Выполняет `INSERT`/`UPDATE`/`DELETE`/`DDL`, возвращает число изменённых строк |
| `Db->>query(db, sql [, params])` | Выполняет `SELECT`, возвращает массив словарей `array<map>` |
| `Db->>query_one(db, sql [, params])` | Возвращает первую строку или `None` |
| `Db->>prepare(db, sql)` | Компилирует запрос один раз, возвращая `stmt` |
| `Db->>exec_prepared(stmt, params)` / `query_prepared(stmt, params)` / `close_stmt(stmt)` | Быстрое многократное выполнение подготовленного запроса |
| `Db->>last_insert_id(db)` | Возвращает `rowid` последней вставленной записи |
| `Db->>tables(db)` | Список таблиц текущей БД |
| `Db->>migrate(db, migrations_array)` | Применяет новые SQL-миграции и фиксирует их версии в таблице `_mlg_migrations` |
| `Db->>begin(db)` / `commit(db)` / `rollback(db)` | Управление транзакциями |

---

## 39.2. Параметризованные запросы, транзакции и миграции

> **Правило №1 против SQL-инъекций:** никогда не склеивайте пользовательские строки напрямую в SQL-запрос (`"... WHERE name = '" + name + "'"`). Всегда передавайте параметры массивом `[arg1, arg2]` для заполнителей `?1`, `?2` (или `?`).

```malgorath
#[lang(3.4)]
forge::entry ["SqliteDemo"];
vault<Time@1.0>::bind;
#[clearance(user)]
#[budget(15000)]

seal [purity: io, depth: 8] main(): int
<{
    <imm> db := Db->>open(":memory:") ~cost(3);
    defer Db->>close(db);

    // Последовательные версионированные миграции схемы
    <imm> migrations := [
        "CREATE TABLE users (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL, role TEXT NOT NULL);",
        "ALTER TABLE users ADD COLUMN active INTEGER NOT NULL DEFAULT 1;"
    ] ~cost(2);
    <imm> applied: int := Db->>migrate(db, migrations) ~cost(5);
    System->>out("Применено миграций: {applied}, таблицы: {Db->>tables(db)}"); ~cost(3)

    // Транзакционная вставка нескольких записей
    Db->>begin(db); ~cost(1)
    Db->>exec(db, "INSERT INTO users(name, role) VALUES (?1, ?2)", ["Алиса", "admin"]); ~cost(3)
    Db->>exec(db, "INSERT INTO users(name, role) VALUES (?1, ?2)", ["Борис", "user"]); ~cost(3)
    Db->>commit(db); ~cost(1)

    // Подготовленный запрос для повторного поиска
    <imm> st := Db->>prepare(db, "SELECT id, name, role FROM users WHERE role = ?1") ~cost(2);
    defer Db->>close_stmt(st);

    <imm> admins := Db->>query_prepared(st, ["admin"]) ~cost(3);
    loopforge#each(row in admins)
    <{
        System->>out("Администратор #{row[\"id\"]}: {row[\"name\"]}"); ~cost(2)
    }> ::end[loopforge];

    return 0; ~cost(1)
}> ::end[main];
```

---

## 39.3. Автоматический откат при сбое транзакции

При массовой записи удобно сочетать `Db->>begin(db)` и блок `forge_try / forge_catch`:

```malgorath
Db->>begin(db);
forge_try
<{
    Db->>exec(db, "UPDATE accounts SET balance = balance - 100 WHERE id = ?1", [1]);
    Db->>exec(db, "UPDATE accounts SET balance = balance + 100 WHERE id = ?1", [2]);
    Db->>commit(db);
}>
forge_catch (err)
<{
    Db->>rollback(db);
    System->>out("Транзакция отменена: {err}");
}> ::end[forge_try];
```

---

## Типичная ошибка

**Было (ошибка):**
```malgorath
// SQL-инъекция через конкатенацию / интерполяцию пользовательского ввода!
<imm> uname: string := "admin' OR '1'='1" ~cost(1);
<imm> rows := Db->>query(db, "SELECT * FROM users WHERE name = '{uname}'") ~cost(3);
```

**Стало (верно):**
```malgorath
<imm> uname: string := "admin' OR '1'='1" ~cost(1);
<imm> rows := Db->>query(db, "SELECT * FROM users WHERE name = ?1", [uname]) ~cost(3);
```

---

## Задания

1. Создайте базу данных `tasks.db` с миграцией таблицы `tasks(id, title, done)` и добавьте туда 3 задачи в одной транзакции.
2. Напишите функцию `complete_task(in db: any, in task_id: int)`, отмечающую задачу выполненной (`done = 1`) через `Db->>exec`, и распечатайте все незавершённые задачи через `Db->>query`.
3. Добавьте вторую миграцию в массив (`CREATE INDEX idx_tasks_done ON tasks(done);`) и убедитесь, что повторный вызов `Db->>migrate` применяет только новую миграцию `v2`.

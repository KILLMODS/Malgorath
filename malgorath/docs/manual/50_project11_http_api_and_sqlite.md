# Глава 50. Проект 11: Локальный HTTP API-сервис заметок на SQLite + JSON + Log

**Зачем это нужно:** объединим сразу три реальные технологии Malgorath 3.4 — встроенный веб-сервер **`Net`**, реляционную БД **`Db` (SQLite)**, парсер/генератор **`Data` (JSON)** и структурный журнал **`Log`** — в законченный микросервис заметок с отложенным закрытием ресурсов (`defer`) и безопасными параметризованными запросами.

---

## 50.1. Архитектура сервиса

Сервис выполняет следующие шаги:
1. Открывает базу данных `notes_api.db` (и закрывает её в `defer Db->>close(db)`).
2. Применяет версионированную миграцию таблицы `notes(id, title, body, created_at)`.
3. Настраивает JSON-логгер `Log` с записью в файл `notes_api.log`.
4. Поднимает HTTP-сервер на `127.0.0.1:18090` и обслуживает маршруты:
   - `GET /health` — проверка состояния сервиса и числа заметок в БД;
   - `GET /notes` — выгрузка списка заметок в формате JSON;
   - `POST /notes` — создание новой заметки из JSON-тела запроса (`title`, `body`);
   - любой другой путь — ответ `404 Not Found`.

---

## 50.2. Полный код проекта (`project11_notes_api.mlg`)

```malgorath
#[lang(3.4)]
forge::entry ["NotesHttpApi"];
vault<Time@1.0>::bind;
#[clearance(user)]
#[budget(200000)]

seal [purity: io, depth: 8] json_headers(): map
<{
    return { "Content-Type": "application/json; charset=utf-8" }; ~cost(1)
}> ::end[json_headers];

seal [purity: io, depth: 8] init_database(in path: string): any
<{
    <imm> db := Db->>open(path) ~cost(3);
    <imm> migrations := [
        "CREATE TABLE IF NOT EXISTS notes (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            title TEXT NOT NULL,
            body TEXT NOT NULL,
            created_at TEXT NOT NULL DEFAULT (datetime('now'))
        );"
    ] ~cost(2);
    Db->>migrate(db, migrations); ~cost(5)
    return db; ~cost(1)
}> ::end[init_database];

seal [purity: io, depth: 8] handle_request(in db: any, in req: map): void
<{
    <imm> method: string := req["method"] ~cost(1);
    <imm> path: string := req["path"] ~cost(1);
    <imm> hdrs := json_headers() ~cost(2);

    Log->>info("HTTP {method} {path}"); ~cost(2)

    branch (method == "GET" && path == "/health":
        <imm> rows := Db->>query(db, "SELECT COUNT(*) AS cnt FROM notes") ~cost(4);
        <imm> payload := Data->>json_stringify({
            "status": "ok",
            "notes_count": rows[0]["cnt"],
            "timestamp": Time->>unix()
        }) ~cost(4);
        Net->>http_respond(req, 200, payload, hdrs); ~cost(3)
        return; ~cost(1)
    );

    branch (method == "GET" && path == "/notes":
        <imm> notes := Db->>query(db, "SELECT id, title, body, created_at FROM notes ORDER BY id DESC") ~cost(5);
        <imm> out_json: string := Data->>json_pretty({ "items": notes }) ~cost(4);
        Net->>http_respond(req, 200, out_json, hdrs); ~cost(3)
        return; ~cost(1)
    );

    branch (method == "POST" && path == "/notes":
        forge_try
        <{
            <imm> raw_body: string := req["body"] ~cost(1);
            <imm> doc := Data->>json_parse(raw_body) ~cost(3);
            <imm> title: string := Data->>json_get(doc, "title") ~cost(2);
            <imm> body_txt: string := Data->>json_get(doc, "body") ~cost(2);

            Db->>exec(db, "INSERT INTO notes(title, body) VALUES (?1, ?2)", [title, body_txt]); ~cost(4)
            <imm> new_id: int := Db->>last_insert_id(db) ~cost(1);
            Net->>http_respond(req, 201, Data->>json_stringify({ "created_id": new_id }), hdrs); ~cost(3)
        }>
        forge_catch (err)
        <{
            Log->>warn("Некорректный JSON POST /notes: {err}"); ~cost(2)
            Net->>http_respond(req, 400, Data->>json_stringify({ "error": err }), hdrs); ~cost(3)
        }> ::end[forge_try];
        return; ~cost(1)
    );

    Net->>http_respond(req, 404, "{\"error\":\"route_not_found\"}", hdrs); ~cost(3)
}> ::end[handle_request];

seal [purity: io, depth: 8] main(): int
<{
    Log->>set_level("info"); ~cost(1)
    Log->>set_format("json"); ~cost(1)
    Log->>init_file("notes_api.log"); ~cost(2)

    <imm> db := init_database("notes_api.db") ~cost(10);
    defer Db->>close(db);

    <imm> srv := Net->>http_server("127.0.0.1:18090") ~cost(5);
    defer Net->>stop(srv);

    System->>out("API заметок запущен на http://127.0.0.1:18090"); ~cost(2)
    System->>out("Ожидаем 5 запросов (Ctrl+C для досрочной остановки)..."); ~cost(2)

    <mut> handled: int := 0 ~cost(1);
    loopforge#counted(handled < 5; handled := handled + 1)
    <{
        <imm> req := Net->>http_accept(srv) ~cost(5);
        handle_request(db, req); ~cost(25)
    }> ::end[loopforge];

    System->>out("Сессия завершена. Записей в логе: {Log->>get_records()->>len()}"); ~cost(2)
    return 0; ~cost(1)
}> ::end[main];
```

---

## 50.3. Как проверить работу

1. Запустите сервер: `malgo-raf project11_notes_api.mlg`.
2. В другом терминале отправьте запросы через `curl`:
   - `curl -X POST http://127.0.0.1:18090/notes -d '{"title":"План","body":"Освоить Malgorath 3.4"}'`
   - `curl http://127.0.0.1:18090/notes`
   - `curl http://127.0.0.1:18090/health`

---

## Идеи для доработки

1. Добавьте маршрут `DELETE /notes/{id}` (или `POST /notes/delete`) с подготовленным запросом `Db->>prepare`.
2. Защитите запись заголовком `Authorization` и сравнением токена через `Crypto->>constant_time_eq`.
3. Сохраняйте резервную копию таблицы заметок в CSV (`Data->>write_csv_file`) при завершении работы.

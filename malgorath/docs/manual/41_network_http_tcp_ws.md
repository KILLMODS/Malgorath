# Глава 41. Сеть: HTTP, TCP/UDP, WebSocket и SSE (`Net`)

**Зачем это нужно:** микросервисы, REST-клиенты, загрузка артефактов, веб-сокеты и диагностика портов требуют встроенного сетевого стека. Модуль **`Net`** в Malgorath 3.4 объединяет HTTP/HTTPS-клиент, встроенный HTTP-сервер с маршрутизацией, сырые TCP/TLS/UDP-сокеты, WebSocket, Server-Sent Events (SSE) и отправку писем SMTP.

---

## 41.1. Допуск и карта возможностей `Net`

Большинство сетевых операций требуют как минимум **`#[clearance(user)]`** (или `#[clearance(kernel)]` в зависимости от политики среды). Для локального тестирования удобно использовать адрес `127.0.0.1` и свободные порты (`> 1024`).

| Протокол | Основные методы `Net->>...` |
|---|---|
| **HTTP-клиент** | `get(url [, headers])`, `post(url, body [, headers])`, `put`, `patch`, `delete`, `head`, `options`, `request(method, url, ...)`, `download(url, out_path)`, `upload(url, file_path)` |
| **HTTP-сервер** | `http_server(addr)`, `route(srv, method, path, handler)`, `http_accept(srv)`, `http_respond(req, status, body [, headers])`, `stop(srv)` |
| **URL и диагностика** | `url_parse(url)`, `url_encode(s)`, `url_decode(s)`, `resolve(host)`, `port_open(host, port)`, `local_ip()`, `tcp_ping(host, port)` |
| **TCP / TLS / UDP** | `tcp_connect`, `tls_connect`, `tcp_listen`, `tcp_accept`, `tcp_send`, `tcp_recv`, `set_timeout`, `set_nonblocking`, `tcp_close`, `udp_bind`, `udp_send`, `udp_recv`, `udp_broadcast` |
| **WebSocket и SSE** | `ws_connect(url)`, `ws_listen(addr)`, `ws_accept`, `ws_send`, `ws_ping`, `ws_recv`, `ws_close`, `sse_connect(url)`, `sse_read(stream)` |
| **Почта** | `smtp_send(config_map)` |

---

## 41.2. HTTP-клиент и разбор URL

```malgorath
#[lang(3.4)]
forge::entry ["NetClientDemo"];
vault<Time@1.0>::bind;
#[clearance(user)]
#[budget(10000)]

seal [purity: io, depth: 8] main(): int
<{
    <imm> u := Net->>url_parse("https://api.example.com:8443/v1/items?q=rust+lang") ~cost(2);
    System->>out("Разобранный URL: {u}"); ~cost(2)
    System->>out("Локальный IP: {Net->>local_ip()}"); ~cost(2)

    // Пример безопасного GET-запроса с обработкой сетевой ошибки
    forge_try
    <{
        <imm> resp := Net->>get("http://127.0.0.1:8080/health") ~cost(10);
        System->>out("Статус: {resp[\"status\"]}, Тело: {resp[\"body\"]}"); ~cost(2)
    }>
    forge_catch (err)
    <{
        System->>out("Сервер сейчас недоступен: {err}"); ~cost(2)
    }> ::end[forge_try];

    return 0; ~cost(1)
}> ::end[main];
```

---

## 41.3. Мини-HTTP-сервер (`http_server`, `http_accept`, `http_respond`)

```malgorath
#[lang(3.4)]
forge::entry ["MiniHttpServer"];
vault<Time@1.0>::bind;
#[clearance(user)]
#[budget(50000)]

seal [purity: io, depth: 8] main(): int
<{
    <imm> srv := Net->>http_server("127.0.0.1:18080") ~cost(5);
    defer Net->>stop(srv);

    System->>out("HTTP-сервер слушает http://127.0.0.1:18080 (ждём 1 запрос)"); ~cost(2)
    <imm> req := Net->>http_accept(srv) ~cost(5);
    <imm> path: string := req["path"] ~cost(1);

    <imm> headers := { "Content-Type": "application/json; charset=utf-8" } ~cost(1);
    branch (path == "/health":
        Net->>http_respond(req, 200, "{\"status\":\"ok\",\"engine\":\"Malgorath 3.4\"}", headers); ~cost(3)
    ) otherwise (
        Net->>http_respond(req, 404, "{\"error\":\"not_found\"}", headers); ~cost(3)
    );

    System->>out("Обработан запрос {req[\"method\"]} {path}"); ~cost(2)
    return 0; ~cost(1)
}> ::end[main];
```

---

## 41.4. TCP и WebSocket в одном взгляде

Для низкоуровневого обмена по TCP:
1. Сервер открывает порт через `srv := Net->>tcp_listen("127.0.0.1:19000")`, принимает клиента `cli := Net->>tcp_accept(srv)`, читает `Net->>tcp_recv(cli, 4096)` и отвечает `Net->>tcp_send(cli, data)`.
2. Для двустороннего реального времени WebSocket: клиент подключается через `ws := Net->>ws_connect("ws://127.0.0.1:19001")`, отправляет кадр `Net->>ws_send(ws, "ping")`, читает ответ `Net->>ws_recv(ws)` и закрывает `Net->>ws_close(ws)`.

---

## Типичная ошибка

**Было (ошибка):**
```malgorath
// Сетевой вызов без обработки ошибки: при отключении Wi-Fi/сервера программа упадет
<imm> r := Net->>get("https://unreachable.local/data") ~cost(10);
```

**Стало (верно):**
```malgorath
forge_try
<{
    <imm> r := Net->>get("https://unreachable.local/data") ~cost(10);
    System->>out("Ответ: {r[\"status\"]}"); ~cost(2)
}>
forge_catch (err)
<{
    System->>out("Сетевой сбой обработан штатно: {err}"); ~cost(2)
}> ::end[forge_try];
```

---

## Задания

1. Напишите сканер диапазона локальных портов `8000..=8010` с использованием `Net->>port_open("127.0.0.1", port)`.
2. Используйте `Net->>url_encode` и `Net->>url_decode` для кодирования кириллического поискового запроса `"язык Malgorath 3.4"`.
3. Поднимите локальный HTTP-сервер на порту `18085`, принимающий `GET /time` и возвращающий текущую метку времени из `Time->>unix()`.

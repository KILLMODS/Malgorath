use crate::error::{ClearanceLevel, Diagnostic, ErrorKind, MlgResult, Span};
use crate::value::Value;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream, UdpSocket};
use std::rc::Rc;
use std::time::Duration;

pub struct NetRegistry {
    next_id: u64,
    tcp_streams: HashMap<u64, TcpStream>,
    tcp_listeners: HashMap<u64, TcpListener>,
    udp_sockets: HashMap<u64, UdpSocket>,
}

impl Default for NetRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl NetRegistry {
    pub fn new() -> Self {
        Self {
            next_id: 1,
            tcp_streams: HashMap::new(),
            tcp_listeners: HashMap::new(),
            udp_sockets: HashMap::new(),
        }
    }

    pub fn close_all(&mut self) {
        self.tcp_streams.clear();
        self.tcp_listeners.clear();
        self.udp_sockets.clear();
    }
}

fn ok_val(v: Value) -> Value {
    Value::ResultVal(Ok(Box::new(v)))
}

fn net_err(msg: impl Into<String>) -> Value {
    Value::ResultVal(Err(Box::new(Value::FaultObj {
        error_type: "NetError".to_string(),
        message: msg.into(),
    })))
}

fn extract_payload_bytes(val: &Value, span: Span) -> MlgResult<Vec<u8>> {
    match val {
        Value::String(s) => Ok(s.as_bytes().to_vec()),
        other => other.as_bytes_vec(span),
    }
}

fn parse_http_url(url: &str) -> Result<(String, u16, String), String> {
    if url.starts_with("https://") {
        return Err(
            "Прямой HTTPS без внешнего TLS-модуля не поддерживается; используйте http:// или локальный прокси".to_string(),
        );
    }
    let rest = url
        .strip_prefix("http://")
        .ok_or_else(|| "URL должен начинаться с http://".to_string())?;
    let (host_port, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    if host_port.is_empty() {
        return Err("В URL не указан адрес хоста".to_string());
    }
    let (host, port) = if let Some(colon) = host_port.rfind(':') {
        let h = &host_port[..colon];
        let p = host_port[colon + 1..]
            .parse::<u16>()
            .map_err(|_| "Некорректный порт в URL".to_string())?;
        (h.to_string(), p)
    } else {
        (host_port.to_string(), 80u16)
    };
    Ok((host, port, path.to_string()))
}

fn perform_http_request(
    method: &str,
    url: &str,
    body: Option<(&str, &str)>,
) -> Result<Value, String> {
    let (host, port, path) = parse_http_url(url)?;
    let addr = format!("{}:{}", host, port);
    let mut stream = TcpStream::connect(&addr)
        .map_err(|e| format!("Не удалось подключиться к '{}': {}", addr, e))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));

    let mut req = format!(
        "{} {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nUser-Agent: Malgorath/3.3.0\r\n",
        method, path, host
    );
    if let Some((payload, ctype)) = body {
        req.push_str(&format!(
            "Content-Type: {}\r\nContent-Length: {}\r\n\r\n{}",
            ctype,
            payload.len(),
            payload
        ));
    } else {
        req.push_str("\r\n");
    }

    stream
        .write_all(req.as_bytes())
        .map_err(|e| format!("Ошибка отправки HTTP-запроса: {}", e))?;

    let mut raw = Vec::new();
    stream
        .read_to_end(&mut raw)
        .map_err(|e| format!("Ошибка чтения HTTP-ответа: {}", e))?;

    let split_pos = raw.windows(4).position(|w| w == b"\r\n\r\n");
    let (head_bytes, body_bytes) = match split_pos {
        Some(pos) => (&raw[..pos], &raw[pos + 4..]),
        None => (raw.as_slice(), &[][..]),
    };

    let head_str = String::from_utf8_lossy(head_bytes);
    let mut lines = head_str.lines();
    let status_line = lines.next().unwrap_or("HTTP/1.1 0");
    let status_code = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(0);

    let mut headers_map = BTreeMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers_map.insert(k.trim().to_lowercase(), Value::String(v.trim().to_string()));
        }
    }

    let mut resp = BTreeMap::new();
    resp.insert("status".to_string(), Value::Int(status_code));
    resp.insert(
        "headers".to_string(),
        Value::Map(Rc::new(RefCell::new(headers_map))),
    );
    resp.insert(
        "body".to_string(),
        Value::String(String::from_utf8_lossy(body_bytes).to_string()),
    );
    Ok(Value::Map(Rc::new(RefCell::new(resp))))
}

/// Диспетчер вызовов сетевого модуля `Net->>...`.
pub fn call_net(
    reg: &mut NetRegistry,
    method: &str,
    args: Vec<Value>,
    clearance: ClearanceLevel,
    span: Span,
) -> MlgResult<Value> {
    if clearance < ClearanceLevel::Kernel && matches!(method, "tcp_listen" | "udp_bind") {
        return Err(Diagnostic::error(
            ErrorKind::ClearanceError,
            format!(
                "Открытие прослушивающего сокета 'Net->>{}' требует #[clearance(kernel)] или root",
                method
            ),
            span,
        ));
    }

    match method {
        "tcp_connect" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Net->>tcp_connect ожидает 2 аргумента (host, port)",
                    span,
                ));
            }
            let host = args[0].as_string(span)?;
            let port = args[1].as_i64(span)?;
            if !(1..=65535).contains(&port) {
                return Ok(net_err(format!("Некорректный порт TCP: {}", port)));
            }
            let addr = format!("{}:{}", host, port);
            match TcpStream::connect(&addr) {
                Ok(stream) => {
                    let id = reg.next_id;
                    reg.next_id = reg.next_id.saturating_add(1);
                    reg.tcp_streams.insert(id, stream);
                    Ok(ok_val(Value::Int(id as i64)))
                }
                Err(e) => Ok(net_err(format!("Ошибка подключения к '{}': {}", addr, e))),
            }
        }
        "tcp_listen" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Net->>tcp_listen ожидает 1 аргумент (addr, например \"127.0.0.1:8080\")",
                    span,
                ));
            }
            let addr = args[0].as_string(span)?;
            match TcpListener::bind(&addr) {
                Ok(listener) => {
                    let id = reg.next_id;
                    reg.next_id = reg.next_id.saturating_add(1);
                    reg.tcp_listeners.insert(id, listener);
                    Ok(ok_val(Value::Int(id as i64)))
                }
                Err(e) => Ok(net_err(format!("Не удалось открыть TCP-порт '{}': {}", addr, e))),
            }
        }
        "tcp_accept" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Net->>tcp_accept ожидает 1 аргумент (listener_handle)",
                    span,
                ));
            }
            let id = args[0].as_u64(span)?;
            let Some(listener) = reg.tcp_listeners.get(&id) else {
                return Ok(net_err(format!("TCP-слушатель #{} не найден", id)));
            };
            match listener.accept() {
                Ok((stream, _peer)) => {
                    let sid = reg.next_id;
                    reg.next_id = reg.next_id.saturating_add(1);
                    reg.tcp_streams.insert(sid, stream);
                    Ok(ok_val(Value::Int(sid as i64)))
                }
                Err(e) => Ok(net_err(format!("Ошибка tcp_accept: {}", e))),
            }
        }
        "tcp_send" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Net->>tcp_send ожидает 2 аргумента (handle, bytes или string)",
                    span,
                ));
            }
            let id = args[0].as_u64(span)?;
            let payload = extract_payload_bytes(&args[1], span)?;
            let Some(stream) = reg.tcp_streams.get_mut(&id) else {
                return Ok(net_err(format!("TCP-сокет #{} не найден", id)));
            };
            match stream.write(&payload) {
                Ok(n) => Ok(ok_val(Value::Int(n as i64))),
                Err(e) => Ok(net_err(format!("Ошибка отправки по TCP: {}", e))),
            }
        }
        "tcp_recv" => {
            if args.is_empty() || args.len() > 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Net->>tcp_recv ожидает 1 или 2 аргумента (handle [, max_bytes])",
                    span,
                ));
            }
            let id = args[0].as_u64(span)?;
            let max_bytes = if args.len() == 2 {
                (args[1].as_i64(span)?).clamp(1, 16 * 1024 * 1024) as usize
            } else {
                4096
            };
            let Some(stream) = reg.tcp_streams.get_mut(&id) else {
                return Ok(net_err(format!("TCP-сокет #{} не найден", id)));
            };
            let mut buf = vec![0u8; max_bytes];
            match stream.read(&mut buf) {
                Ok(n) => {
                    buf.truncate(n);
                    Ok(ok_val(Value::Bytes(Rc::new(RefCell::new(buf)))))
                }
                Err(e) => Ok(net_err(format!("Ошибка чтения из TCP: {}", e))),
            }
        }
        "tcp_close" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Net->>tcp_close ожидает 1 аргумент (handle)",
                    span,
                ));
            }
            let id = args[0].as_u64(span)?;
            let removed = reg.tcp_streams.remove(&id).is_some()
                || reg.tcp_listeners.remove(&id).is_some()
                || reg.udp_sockets.remove(&id).is_some();
            if removed {
                Ok(ok_val(Value::Void))
            } else {
                Ok(net_err(format!("Сокет #{} уже закрыт или не найден", id)))
            }
        }
        "udp_bind" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Net->>udp_bind ожидает 1 аргумент (addr)",
                    span,
                ));
            }
            let addr = args[0].as_string(span)?;
            match UdpSocket::bind(&addr) {
                Ok(sock) => {
                    let id = reg.next_id;
                    reg.next_id = reg.next_id.saturating_add(1);
                    reg.udp_sockets.insert(id, sock);
                    Ok(ok_val(Value::Int(id as i64)))
                }
                Err(e) => Ok(net_err(format!("Ошибка udp_bind '{}': {}", addr, e))),
            }
        }
        "udp_send" => {
            if args.len() != 3 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Net->>udp_send ожидает 3 аргумента (handle, addr, data)",
                    span,
                ));
            }
            let id = args[0].as_u64(span)?;
            let addr = args[1].as_string(span)?;
            let payload = extract_payload_bytes(&args[2], span)?;
            let Some(sock) = reg.udp_sockets.get(&id) else {
                return Ok(net_err(format!("UDP-сокет #{} не найден", id)));
            };
            match sock.send_to(&payload, &addr) {
                Ok(n) => Ok(ok_val(Value::Int(n as i64))),
                Err(e) => Ok(net_err(format!("Ошибка udp_send на '{}': {}", addr, e))),
            }
        }
        "udp_recv" => {
            if args.is_empty() || args.len() > 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Net->>udp_recv ожидает 1 или 2 аргумента (handle [, max_bytes])",
                    span,
                ));
            }
            let id = args[0].as_u64(span)?;
            let max_bytes = if args.len() == 2 {
                (args[1].as_i64(span)?).clamp(1, 65535) as usize
            } else {
                4096
            };
            let Some(sock) = reg.udp_sockets.get(&id) else {
                return Ok(net_err(format!("UDP-сокет #{} не найден", id)));
            };
            let mut buf = vec![0u8; max_bytes];
            match sock.recv_from(&mut buf) {
                Ok((n, src)) => {
                    buf.truncate(n);
                    let mut m = BTreeMap::new();
                    m.insert("from".to_string(), Value::String(src.to_string()));
                    m.insert("data".to_string(), Value::Bytes(Rc::new(RefCell::new(buf))));
                    Ok(ok_val(Value::Map(Rc::new(RefCell::new(m)))))
                }
                Err(e) => Ok(net_err(format!("Ошибка udp_recv: {}", e))),
            }
        }
        "http_get" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Net->>http_get ожидает 1 аргумент (url)",
                    span,
                ));
            }
            let url = args[0].as_string(span)?;
            match perform_http_request("GET", &url, None) {
                Ok(v) => Ok(ok_val(v)),
                Err(msg) => Ok(net_err(msg)),
            }
        }
        "http_post" => {
            if args.len() < 2 || args.len() > 3 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Net->>http_post ожидает 2 или 3 аргумента (url, body [, content_type])",
                    span,
                ));
            }
            let url = args[0].as_string(span)?;
            let body = args[1].as_string(span)?;
            let ctype = if args.len() == 3 {
                args[2].as_string(span)?
            } else {
                "application/json".to_string()
            };
            match perform_http_request("POST", &url, Some((&body, &ctype))) {
                Ok(v) => Ok(ok_val(v)),
                Err(msg) => Ok(net_err(msg)),
            }
        }
        _ => Err(Diagnostic::error(
            ErrorKind::RuntimeError,
            format!("Неизвестный метод 'Net->>{}'", method),
            span,
        )),
    }
}

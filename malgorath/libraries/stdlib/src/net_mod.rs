use crate::error::{ClearanceLevel, Diagnostic, ErrorKind, MlgResult, Span};
use crate::value::Value;
use base64::Engine;
use flate2::read::{DeflateDecoder, GzDecoder};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, ClientConnection, DigitallySignedStruct, RootCertStore, SignatureScheme, StreamOwned};
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Once};
use std::time::{Duration, Instant};
use tungstenite::{Message, WebSocket};

static TLS_INIT: Once = Once::new();

fn ensure_tls_provider() {
    TLS_INIT.call_once(|| {
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}

#[derive(Debug)]
struct NoVerifyCerts;

impl ServerCertVerifier for NoVerifyCerts {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![
            SignatureScheme::RSA_PKCS1_SHA256,
            SignatureScheme::RSA_PKCS1_SHA384,
            SignatureScheme::RSA_PKCS1_SHA512,
            SignatureScheme::ECDSA_NISTP256_SHA256,
            SignatureScheme::ECDSA_NISTP384_SHA384,
            SignatureScheme::ED25519,
            SignatureScheme::RSA_PSS_SHA256,
            SignatureScheme::RSA_PSS_SHA384,
            SignatureScheme::RSA_PSS_SHA512,
        ]
    }
}

trait ReadWrite: Read + Write {}
impl<T: Read + Write> ReadWrite for T {}

pub enum NetStream {
    Plain(TcpStream),
    Tls(Box<StreamOwned<ClientConnection, TcpStream>>),
}

impl Read for NetStream {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            NetStream::Plain(s) => s.read(buf),
            NetStream::Tls(s) => s.read(buf),
        }
    }
}

impl Write for NetStream {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self {
            NetStream::Plain(s) => s.write(buf),
            NetStream::Tls(s) => s.write(buf),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            NetStream::Plain(s) => s.flush(),
            NetStream::Tls(s) => s.flush(),
        }
    }
}

pub enum WsConn {
    Plain(WebSocket<TcpStream>),
    Tls(Box<WebSocket<StreamOwned<ClientConnection, TcpStream>>>),
}

pub struct HttpRouteEntry {
    pub status: u16,
    pub content_type: String,
    pub body: String,
    pub headers: BTreeMap<String, String>,
}

pub struct HttpServerState {
    pub listener: TcpListener,
    pub routes: HashMap<String, HttpRouteEntry>,
    pub static_dir: Option<PathBuf>,
    pub running: bool,
}

pub struct HttpClientConn {
    pub stream: TcpStream,
    pub method: String,
    pub path: String,
    pub query: BTreeMap<String, String>,
    pub headers: BTreeMap<String, String>,
    pub body: Vec<u8>,
}

pub struct NetRegistry {
    next_id: u64,
    tcp_streams: HashMap<u64, NetStream>,
    tcp_listeners: HashMap<u64, TcpListener>,
    udp_sockets: HashMap<u64, UdpSocket>,
    websockets: HashMap<u64, WsConn>,
    http_servers: HashMap<u64, HttpServerState>,
    http_pending: HashMap<u64, HttpClientConn>,
    sse_streams: HashMap<u64, NetStream>,
    cookies: BTreeMap<String, String>,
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
            websockets: HashMap::new(),
            http_servers: HashMap::new(),
            http_pending: HashMap::new(),
            sse_streams: HashMap::new(),
            cookies: BTreeMap::new(),
        }
    }

    fn alloc_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        id
    }

    pub fn close_all(&mut self) {
        self.tcp_streams.clear();
        self.tcp_listeners.clear();
        self.udp_sockets.clear();
        self.websockets.clear();
        self.http_servers.clear();
        self.http_pending.clear();
        self.sse_streams.clear();
    }
}

fn ok_val(v: Value) -> Value {
    Value::ResultVal(Ok(Box::new(v)))
}

fn net_err(msg: impl Into<String>) -> Value {
    Value::ResultVal(Err(Box::new(Value::FaultObj {
        error_type: "NetworkError".to_string(),
        message: msg.into(),
    })))
}

fn net_diag(msg: impl Into<String>, span: Span) -> Diagnostic {
    Diagnostic::error(ErrorKind::NetworkError, msg, span)
}

fn extract_payload_bytes(val: &Value, span: Span) -> MlgResult<Vec<u8>> {
    match val {
        Value::String(s) => Ok(s.as_bytes().to_vec()),
        other => other.as_bytes_vec(span),
    }
}

#[derive(Debug, Clone)]
struct ParsedUrl {
    scheme: String,
    host: String,
    port: u16,
    path: String,
    query: String,
    fragment: String,
}

fn default_port_for_scheme(scheme: &str) -> u16 {
    match scheme {
        "https" | "wss" => 443,
        "http" | "ws" => 80,
        "smtps" => 465,
        "smtp" => 587,
        _ => 80,
    }
}

fn parse_url_struct(raw_url: &str) -> Result<ParsedUrl, String> {
    let trimmed = raw_url.trim();
    let (scheme, rest) = if let Some((s, r)) = trimmed.split_once("://") {
        (s.to_ascii_lowercase(), r)
    } else {
        return Err("URL должен содержать схему (например, https:// или http://)".to_string());
    };

    let (before_frag, fragment) = match rest.split_once('#') {
        Some((a, f)) => (a, f.to_string()),
        None => (rest, String::new()),
    };

    let (authority, path_and_q) = match before_frag.find('/') {
        Some(idx) => (&before_frag[..idx], &before_frag[idx..]),
        None => (before_frag, "/"),
    };

    let (path, query) = match path_and_q.split_once('?') {
        Some((p, q)) => (
            if p.is_empty() { "/" } else { p }.to_string(),
            q.to_string(),
        ),
        None => (path_and_q.to_string(), String::new()),
    };

    if authority.is_empty() {
        return Err("В URL не указан хост".to_string());
    }

    let host_port = authority
        .rsplit_once('@')
        .map(|(_, hp)| hp)
        .unwrap_or(authority);

    let (host, port) = if host_port.starts_with('[') {
        if let Some(end) = host_port.find(']') {
            let h = &host_port[1..end];
            let tail = &host_port[end + 1..];
            let port = if let Some(p_str) = tail.strip_prefix(':') {
                p_str
                    .parse::<u16>()
                    .map_err(|_| "Некорректный порт в IPv6 URL".to_string())?
            } else {
                default_port_for_scheme(&scheme)
            };
            (h.to_string(), port)
        } else {
            return Err("Некорректный IPv6-адрес в URL".to_string());
        }
    } else if let Some((h, p_str)) = host_port.rsplit_once(':') {
        let port = p_str
            .parse::<u16>()
            .map_err(|_| format!("Некорректный порт '{}' в URL", p_str))?;
        (h.to_string(), port)
    } else {
        (host_port.to_string(), default_port_for_scheme(&scheme))
    };

    Ok(ParsedUrl {
        scheme,
        host,
        port,
        path,
        query,
        fragment,
    })
}

fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for b in input.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b' ' => out.push_str("%20"),
            other => {
                out.push('%');
                out.push_str(&format!("{:02X}", other));
            }
        }
    }
    out
}

fn percent_decode(input: &str) -> Result<String, String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
        } else if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3])
                .map_err(|_| "Некорректная %-кодировка".to_string())?;
            let val = u8::from_str_radix(hex, 16)
                .map_err(|_| format!("Некорректный hex '%{}' в URL", hex))?;
            out.push(val);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| "Некорректная UTF-8 строка после URL-декодирования".to_string())
}

fn build_tls_config(insecure: bool) -> Arc<ClientConfig> {
    ensure_tls_provider();
    if insecure {
        Arc::new(
            ClientConfig::builder()
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(NoVerifyCerts))
                .with_no_client_auth(),
        )
    } else {
        let mut root_store = RootCertStore::empty();
        root_store.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        Arc::new(
            ClientConfig::builder()
                .with_root_certificates(root_store)
                .with_no_client_auth(),
        )
    }
}

fn open_net_stream(
    host: &str,
    port: u16,
    use_tls: bool,
    insecure: bool,
    connect_timeout_ms: u64,
    rw_timeout_ms: u64,
    proxy: Option<&str>,
) -> Result<NetStream, String> {
    let tcp = if let Some(proxy_url) = proxy {
        let pu = parse_url_struct(proxy_url)?;
        let proxy_addr = format!("{}:{}", pu.host, pu.port);
        let mut addrs = proxy_addr
            .to_socket_addrs()
            .map_err(|e| format!("Ошибка DNS прокси '{}': {}", proxy_addr, e))?;
        let sock_addr = addrs
            .next()
            .ok_or_else(|| format!("Не найден адрес прокси '{}'", proxy_addr))?;
        let mut s = TcpStream::connect_timeout(&sock_addr, Duration::from_millis(connect_timeout_ms))
            .map_err(|e| format!("Не удалось подключиться к прокси '{}': {}", proxy_addr, e))?;
        let _ = s.set_read_timeout(Some(Duration::from_millis(rw_timeout_ms)));
        let _ = s.set_write_timeout(Some(Duration::from_millis(rw_timeout_ms)));
        let connect_req = format!(
            "CONNECT {}:{} HTTP/1.1\r\nHost: {}:{}\r\n\r\n",
            host, port, host, port
        );
        s.write_all(connect_req.as_bytes())
            .map_err(|e| format!("Ошибка CONNECT к прокси: {}", e))?;
        let mut buf = [0u8; 1024];
        let n = s
            .read(&mut buf)
            .map_err(|e| format!("Ошибка ответа прокси CONNECT: {}", e))?;
        let resp = String::from_utf8_lossy(&buf[..n]);
        if !resp.starts_with("HTTP/1.1 200") && !resp.starts_with("HTTP/1.0 200") {
            return Err(format!("Прокси отклонил туннель CONNECT: {}", resp.lines().next().unwrap_or("")));
        }
        s
    } else {
        let addr_str = format!("{}:{}", host, port);
        let mut addrs = addr_str
            .to_socket_addrs()
            .map_err(|e| format!("Ошибка разрешения DNS '{}': {}", addr_str, e))?;
        let sock_addr = addrs
            .next()
            .ok_or_else(|| format!("Адрес '{}' не найден", addr_str))?;
        let s = TcpStream::connect_timeout(&sock_addr, Duration::from_millis(connect_timeout_ms))
            .map_err(|e| format!("Не удалось подключиться к '{}': {}", addr_str, e))?;
        let _ = s.set_read_timeout(Some(Duration::from_millis(rw_timeout_ms)));
        let _ = s.set_write_timeout(Some(Duration::from_millis(rw_timeout_ms)));
        s
    };

    if use_tls {
        let cfg = build_tls_config(insecure);
        let server_name = ServerName::try_from(host.to_string())
            .map_err(|_| format!("Некорректное имя сервера TLS '{}'", host))?;
        let conn = ClientConnection::new(cfg, server_name)
            .map_err(|e| format!("Ошибка инициализации TLS для '{}': {}", host, e))?;
        Ok(NetStream::Tls(Box::new(StreamOwned::new(conn, tcp))))
    } else {
        Ok(NetStream::Plain(tcp))
    }
}

#[derive(Default)]
struct HttpOpts {
    headers: BTreeMap<String, String>,
    query: BTreeMap<String, String>,
    body: Vec<u8>,
    content_type: Option<String>,
    timeout_ms: u64,
    connect_timeout_ms: u64,
    max_redirects: usize,
    retries: usize,
    insecure: bool,
    proxy: Option<String>,
    user_agent: String,
    use_cookies: bool,
}

impl HttpOpts {
    fn standard() -> Self {
        Self {
            timeout_ms: 15_000,
            connect_timeout_ms: 8_000,
            max_redirects: 5,
            retries: 0,
            insecure: false,
            user_agent: "Malgorath/3.4.0".to_string(),
            use_cookies: true,
            ..Default::default()
        }
    }
}

fn parse_http_options(map_val: &Value, span: Span) -> MlgResult<HttpOpts> {
    let mut opts = HttpOpts::standard();
    let Value::Map(m) = map_val else {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "Ожидалась карта map параметров HTTP-запроса",
            span,
        ));
    };
    let b = m.borrow();
    if let Some(Value::Map(hm)) = b.get("headers") {
        for (k, v) in hm.borrow().iter() {
            opts.headers.insert(k.clone(), v.to_string());
        }
    }
    if let Some(Value::Map(qm)) = b.get("query") {
        for (k, v) in qm.borrow().iter() {
            opts.query.insert(k.clone(), v.to_string());
        }
    }
    if let Some(v) = b.get("timeout_ms") {
        opts.timeout_ms = (v.as_i64(span)?).clamp(50, 600_000) as u64;
    }
    if let Some(v) = b.get("connect_timeout_ms") {
        opts.connect_timeout_ms = (v.as_i64(span)?).clamp(50, 120_000) as u64;
    }
    if let Some(v) = b.get("redirects") {
        opts.max_redirects = (v.as_i64(span)?).clamp(0, 20) as usize;
    }
    if let Some(v) = b.get("retries") {
        opts.retries = (v.as_i64(span)?).clamp(0, 10) as usize;
    }
    if let Some(v) = b.get("insecure") {
        opts.insecure = v.as_bool(span)?;
    }
    if let Some(v) = b.get("proxy") {
        opts.proxy = Some(v.as_string(span)?);
    }
    if let Some(v) = b.get("user_agent") {
        opts.user_agent = v.as_string(span)?;
    }
    if let Some(v) = b.get("bearer") {
        let tok = v.as_string(span)?;
        opts.headers
            .insert("Authorization".to_string(), format!("Bearer {}", tok));
    }
    if let Some(Value::Map(auth)) = b.get("basic_auth") {
        let ab = auth.borrow();
        let u = ab.get("user").map(|x| x.to_string()).unwrap_or_default();
        let p = ab.get("password").map(|x| x.to_string()).unwrap_or_default();
        let cred = base64::engine::general_purpose::STANDARD.encode(format!("{}:{}", u, p));
        opts.headers
            .insert("Authorization".to_string(), format!("Basic {}", cred));
    }
    if let Some(v) = b.get("content_type") {
        opts.content_type = Some(v.as_string(span)?);
    }
    if let Some(v) = b.get("body") {
        opts.body = extract_payload_bytes(v, span)?;
    } else if let Some(v) = b.get("json") {
        let json_val = crate::data_mod::value_to_serde_json(v);
        let serialized = serde_json::to_string(&json_val)
            .map_err(|e| net_diag(format!("Ошибка сериализации JSON-тела: {}", e), span))?;
        opts.body = serialized.into_bytes();
        if opts.content_type.is_none() {
            opts.content_type = Some("application/json; charset=utf-8".to_string());
        }
    } else if let Some(Value::Map(form)) = b.get("form") {
        let mut parts = Vec::new();
        for (k, v) in form.borrow().iter() {
            parts.push(format!(
                "{}={}",
                percent_encode(k),
                percent_encode(&v.to_string())
            ));
        }
        opts.body = parts.join("&").into_bytes();
        if opts.content_type.is_none() {
            opts.content_type = Some("application/x-www-form-urlencoded".to_string());
        }
    } else if let Some(Value::Map(multi)) = b.get("multipart") {
        let boundary = "----MalgorathBoundary34";
        let mut buf = Vec::new();
        for (k, v) in multi.borrow().iter() {
            buf.extend_from_slice(format!("--{}\r\n", boundary).as_bytes());
            match v {
                Value::Bytes(raw) => {
                    buf.extend_from_slice(
                        format!(
                            "Content-Disposition: form-data; name=\"{}\"; filename=\"{}.bin\"\r\nContent-Type: application/octet-stream\r\n\r\n",
                            k, k
                        )
                        .as_bytes(),
                    );
                    buf.extend_from_slice(&raw.borrow());
                    buf.extend_from_slice(b"\r\n");
                }
                other => {
                    buf.extend_from_slice(
                        format!("Content-Disposition: form-data; name=\"{}\"\r\n\r\n{}\r\n", k, other)
                            .as_bytes(),
                    );
                }
            }
        }
        buf.extend_from_slice(format!("--{}--\r\n", boundary).as_bytes());
        opts.body = buf;
        opts.content_type = Some(format!("multipart/form-data; boundary={}", boundary));
    }
    Ok(opts)
}

fn decode_chunked_body(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut pos = 0;
    while pos < raw.len() {
        let Some(rel_crlf) = raw[pos..].windows(2).position(|w| w == b"\r\n") else {
            break;
        };
        let size_line = String::from_utf8_lossy(&raw[pos..pos + rel_crlf]);
        let size_hex = size_line.split(';').next().unwrap_or("").trim();
        let Ok(chunk_len) = usize::from_str_radix(size_hex, 16) else {
            return raw.to_vec();
        };
        pos += rel_crlf + 2;
        if chunk_len == 0 {
            break;
        }
        let end = (pos + chunk_len).min(raw.len());
        out.extend_from_slice(&raw[pos..end]);
        pos = end;
        if pos + 2 <= raw.len() && &raw[pos..pos + 2] == b"\r\n" {
            pos += 2;
        }
    }
    out
}

fn decompress_http_body(encoding: Option<&str>, raw: Vec<u8>) -> Vec<u8> {
    let Some(enc) = encoding else {
        return raw;
    };
    let lower = enc.to_ascii_lowercase();
    if lower.contains("gzip") {
        let mut dec = GzDecoder::new(raw.as_slice());
        let mut out = Vec::new();
        if dec.read_to_end(&mut out).is_ok() {
            return out;
        }
    } else if lower.contains("deflate") {
        let mut dec = DeflateDecoder::new(raw.as_slice());
        let mut out = Vec::new();
        if dec.read_to_end(&mut out).is_ok() {
            return out;
        }
    }
    raw
}

fn execute_http_once(
    reg: &mut NetRegistry,
    method: &str,
    url: &str,
    opts: &HttpOpts,
) -> Result<(i64, BTreeMap<String, String>, Vec<u8>, String), String> {
    let parsed = parse_url_struct(url)?;
    let use_tls = match parsed.scheme.as_str() {
        "https" => true,
        "http" => false,
        other => return Err(format!("Неподдерживаемая схема HTTP '{}'", other)),
    };

    let mut path_with_query = parsed.path.clone();
    let mut query_parts = Vec::new();
    if !parsed.query.is_empty() {
        query_parts.push(parsed.query.clone());
    }
    for (k, v) in &opts.query {
        query_parts.push(format!("{}={}", percent_encode(k), percent_encode(v)));
    }
    if !query_parts.is_empty() {
        path_with_query.push('?');
        path_with_query.push_str(&query_parts.join("&"));
    }

    let mut stream = open_net_stream(
        &parsed.host,
        parsed.port,
        use_tls,
        opts.insecure,
        opts.connect_timeout_ms,
        opts.timeout_ms,
        opts.proxy.as_deref(),
    )?;

    let host_header = if (use_tls && parsed.port == 443) || (!use_tls && parsed.port == 80) {
        parsed.host.clone()
    } else {
        format!("{}:{}", parsed.host, parsed.port)
    };

    let mut req = format!(
        "{} {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nAccept-Encoding: gzip, deflate\r\n",
        method, path_with_query, host_header
    );

    if !opts
        .headers
        .keys()
        .any(|k| k.eq_ignore_ascii_case("user-agent"))
    {
        req.push_str(&format!("User-Agent: {}\r\n", opts.user_agent));
    }

    if opts.use_cookies
        && !reg.cookies.is_empty()
        && !opts.headers.keys().any(|k| k.eq_ignore_ascii_case("cookie"))
    {
        let cookie_hdr = reg
            .cookies
            .iter()
            .map(|(k, v)| format!("{}={}", k, v))
            .collect::<Vec<_>>()
            .join("; ");
        req.push_str(&format!("Cookie: {}\r\n", cookie_hdr));
    }

    for (k, v) in &opts.headers {
        req.push_str(&format!("{}: {}\r\n", k, v));
    }

    if !opts.body.is_empty() {
        if let Some(ref ctype) = opts.content_type {
            if !opts
                .headers
                .keys()
                .any(|k| k.eq_ignore_ascii_case("content-type"))
            {
                req.push_str(&format!("Content-Type: {}\r\n", ctype));
            }
        }
        req.push_str(&format!("Content-Length: {}\r\n", opts.body.len()));
    } else if matches!(method, "POST" | "PUT" | "PATCH") {
        req.push_str("Content-Length: 0\r\n");
    }
    req.push_str("\r\n");

    stream
        .write_all(req.as_bytes())
        .map_err(|e| format!("Ошибка отправки HTTP-запроса: {}", e))?;
    if !opts.body.is_empty() {
        stream
            .write_all(&opts.body)
            .map_err(|e| format!("Ошибка отправки тела HTTP-запроса: {}", e))?;
    }
    let _ = stream.flush();

    let mut raw = Vec::new();
    stream
        .read_to_end(&mut raw)
        .map_err(|e| format!("Ошибка чтения HTTP-ответа: {}", e))?;

    let split_pos = raw.windows(4).position(|w| w == b"\r\n\r\n");
    let (head_bytes, raw_body) = match split_pos {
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

    let mut headers = BTreeMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim().to_string();
            if key == "set-cookie" && opts.use_cookies {
                if let Some((kv, _)) = val.split_once(';').or(Some((val.as_str(), ""))) {
                    if let Some((cn, cv)) = kv.split_once('=') {
                        reg.cookies.insert(cn.trim().to_string(), cv.trim().to_string());
                    }
                }
            }
            headers.insert(key, val);
        }
    }

    let decoded_chunked = if headers
        .get("transfer-encoding")
        .map(|s| s.to_ascii_lowercase().contains("chunked"))
        .unwrap_or(false)
    {
        decode_chunked_body(raw_body)
    } else {
        raw_body.to_vec()
    };

    let final_body = decompress_http_body(headers.get("content-encoding").map(|s| s.as_str()), decoded_chunked);
    Ok((status_code, headers, final_body, url.to_string()))
}

fn perform_http_with_redirects(
    reg: &mut NetRegistry,
    method: &str,
    url: &str,
    opts: &HttpOpts,
) -> Result<Value, String> {
    let mut cur_url = url.to_string();
    let mut cur_method = method.to_string();
    let mut cur_opts_body_cleared = false;

    for _hop in 0..=opts.max_redirects {
        let mut last_err = String::new();
        let mut attempt_res = None;

        for attempt in 0..=opts.retries {
            let mut step_opts = HttpOpts {
                headers: opts.headers.clone(),
                query: if cur_url == url {
                    opts.query.clone()
                } else {
                    BTreeMap::new()
                },
                body: if cur_opts_body_cleared {
                    Vec::new()
                } else {
                    opts.body.clone()
                },
                content_type: opts.content_type.clone(),
                timeout_ms: opts.timeout_ms,
                connect_timeout_ms: opts.connect_timeout_ms,
                max_redirects: opts.max_redirects,
                retries: opts.retries,
                insecure: opts.insecure,
                proxy: opts.proxy.clone(),
                user_agent: opts.user_agent.clone(),
                use_cookies: opts.use_cookies,
            };
            if attempt > 0 {
                std::thread::sleep(Duration::from_millis((attempt as u64) * 200));
            }
            match execute_http_once(reg, &cur_method, &cur_url, &mut step_opts) {
                Ok(res) => {
                    attempt_res = Some(res);
                    break;
                }
                Err(e) => last_err = e,
            }
        }

        let Some((status, headers, body, final_url)) = attempt_res else {
            return Err(last_err);
        };

        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            if let Some(loc) = headers.get("location") {
                if loc.starts_with("http://") || loc.starts_with("https://") {
                    cur_url = loc.clone();
                } else {
                    let base = parse_url_struct(&final_url)?;
                    let default_p = default_port_for_scheme(&base.scheme);
                    let port_part = if base.port == default_p {
                        String::new()
                    } else {
                        format!(":{}", base.port)
                    };
                    let sep = if loc.starts_with('/') { "" } else { "/" };
                    cur_url = format!("{}://{}{}{}{}", base.scheme, base.host, port_part, sep, loc);
                }
                if status == 303 || (matches!(status, 301 | 302) && cur_method == "POST") {
                    cur_method = "GET".to_string();
                    cur_opts_body_cleared = true;
                }
                continue;
            }
        }

        let mut hdr_map = BTreeMap::new();
        for (k, v) in headers {
            hdr_map.insert(k, Value::String(v));
        }

        let mut resp = BTreeMap::new();
        resp.insert("status".to_string(), Value::Int(status));
        resp.insert("ok".to_string(), Value::Bool((200..300).contains(&status)));
        resp.insert("url".to_string(), Value::String(final_url));
        resp.insert(
            "headers".to_string(),
            Value::Map(Rc::new(RefCell::new(hdr_map))),
        );
        resp.insert(
            "body".to_string(),
            Value::String(String::from_utf8_lossy(&body).to_string()),
        );
        resp.insert(
            "bytes".to_string(),
            Value::Bytes(Rc::new(RefCell::new(body))),
        );
        return Ok(Value::Map(Rc::new(RefCell::new(resp))));
    }

    Err(format!("Превышен лимит перенаправлений ({})", opts.max_redirects))
}

fn safe_join_static(root: &Path, req_path: &str) -> Option<PathBuf> {
    let clean_rel = req_path.trim_start_matches('/');
    let mut joined = root.to_path_buf();
    for comp in Path::new(clean_rel).components() {
        match comp {
            Component::Normal(p) => joined.push(p),
            Component::CurDir => {}
            _ => return None,
        }
    }
    if joined.is_dir() {
        joined.push("index.html");
    }
    Some(joined)
}

fn read_http_request_from_stream(stream: &mut TcpStream) -> Result<(String, String, BTreeMap<String, String>, BTreeMap<String, String>, Vec<u8>), String> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let mut buf = Vec::new();
    let mut temp = [0u8; 4096];
    let head_end;
    loop {
        let n = stream
            .read(&mut temp)
            .map_err(|e| format!("Ошибка чтения входящего HTTP-запроса: {}", e))?;
        if n == 0 {
            return Err("Клиент закрыл соединение".to_string());
        }
        buf.extend_from_slice(&temp[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            head_end = pos;
            break;
        }
        if buf.len() > 64 * 1024 {
            return Err("Слишком большой заголовок HTTP-запроса".to_string());
        }
    }

    let head_str = String::from_utf8_lossy(&buf[..head_end]);
    let mut lines = head_str.lines();
    let first = lines.next().unwrap_or("GET / HTTP/1.1");
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or("GET").to_string();
    let raw_target = parts.next().unwrap_or("/");
    let (path, raw_query) = match raw_target.split_once('?') {
        Some((p, q)) => (p.to_string(), q.to_string()),
        None => (raw_target.to_string(), String::new()),
    };

    let mut query = BTreeMap::new();
    for pair in raw_query.split('&').filter(|s| !s.is_empty()) {
        if let Some((k, v)) = pair.split_once('=') {
            query.insert(
                percent_decode(k).unwrap_or_else(|_| k.to_string()),
                percent_decode(v).unwrap_or_else(|_| v.to_string()),
            );
        } else {
            query.insert(pair.to_string(), String::new());
        }
    }

    let mut headers = BTreeMap::new();
    let mut content_len = 0usize;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            let kl = k.trim().to_ascii_lowercase();
            let val = v.trim().to_string();
            if kl == "content-length" {
                content_len = val.parse::<usize>().unwrap_or(0).min(16 * 1024 * 1024);
            }
            headers.insert(kl, val);
        }
    }

    let mut body = buf[head_end + 4..].to_vec();
    while body.len() < content_len {
        let n = stream
            .read(&mut temp)
            .map_err(|e| format!("Ошибка чтения тела HTTP-запроса: {}", e))?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&temp[..n]);
    }
    body.truncate(content_len);
    Ok((method, path, query, headers, body))
}

fn write_http_response(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    headers: &BTreeMap<String, String>,
    body: &[u8],
) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        500 => "Internal Server Error",
        _ => "OK",
    };
    let mut head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n",
        status,
        reason,
        content_type,
        body.len()
    );
    for (k, v) in headers {
        head.push_str(&format!("{}: {}\r\n", k, v));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()
}

/// Диспетчер вызовов сетевого модуля `Net->>...` (HTTP/HTTPS, WebSocket, TCP/UDP/TLS, SMTP, URL, DNS).
pub fn call_net(
    reg: &mut NetRegistry,
    method: &str,
    args: Vec<Value>,
    clearance: ClearanceLevel,
    span: Span,
) -> MlgResult<Value> {
    if clearance < ClearanceLevel::Kernel
        && matches!(
            method,
            "tcp_listen" | "udp_bind" | "http_server" | "serve" | "ws_listen"
        )
    {
        return Err(Diagnostic::error(
            ErrorKind::ClearanceError,
            format!(
                "Запуск сетевого сервера или слушающего сокета 'Net->>{}' требует #[clearance(kernel)] или #[clearance(root)]",
                method
            ),
            span,
        ));
    }

    match method {
        "get" | "http_get" | "head" | "delete" | "options" => {
            if args.is_empty() || args.len() > 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    format!("Net->>{} ожидает (url [, options])", method),
                    span,
                ));
            }
            let url = args[0].as_string(span)?;
            let opts = if args.len() == 2 {
                parse_http_options(&args[1], span)?
            } else {
                HttpOpts::standard()
            };
            let http_method = match method {
                "head" => "HEAD",
                "delete" => "DELETE",
                "options" => "OPTIONS",
                _ => "GET",
            };
            match perform_http_with_redirects(reg, http_method, &url, &opts) {
                Ok(v) => Ok(ok_val(v)),
                Err(msg) => Ok(net_err(msg)),
            }
        }
        "post" | "http_post" | "put" | "patch" => {
            if args.len() < 2 || args.len() > 3 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    format!("Net->>{} ожидает (url, body_or_options [, content_type_or_options])", method),
                    span,
                ));
            }
            let url = args[0].as_string(span)?;
            let mut opts = HttpOpts::standard();
            match &args[1] {
                Value::Map(_) if args.len() == 2 => {
                    opts = parse_http_options(&args[1], span)?;
                }
                other => {
                    opts.body = extract_payload_bytes(other, span)?;
                    if args.len() == 3 {
                        if matches!(args[2], Value::Map(_)) {
                            let extra = parse_http_options(&args[2], span)?;
                            opts.headers = extra.headers;
                            opts.query = extra.query;
                            opts.timeout_ms = extra.timeout_ms;
                            opts.connect_timeout_ms = extra.connect_timeout_ms;
                            opts.max_redirects = extra.max_redirects;
                            opts.retries = extra.retries;
                            opts.insecure = extra.insecure;
                            opts.proxy = extra.proxy;
                            opts.user_agent = extra.user_agent;
                            opts.content_type = extra.content_type;
                        } else {
                            opts.content_type = Some(args[2].as_string(span)?);
                        }
                    } else {
                        opts.content_type = Some("application/json; charset=utf-8".to_string());
                    }
                }
            }
            let http_method = match method {
                "put" => "PUT",
                "patch" => "PATCH",
                _ => "POST",
            };
            match perform_http_with_redirects(reg, http_method, &url, &opts) {
                Ok(v) => Ok(ok_val(v)),
                Err(msg) => Ok(net_err(msg)),
            }
        }
        "request" => {
            if args.len() < 2 || args.len() > 3 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Net->>request ожидает (method, url [, options])",
                    span,
                ));
            }
            let http_method = args[0].as_string(span)?.to_ascii_uppercase();
            let url = args[1].as_string(span)?;
            let opts = if args.len() == 3 {
                parse_http_options(&args[2], span)?
            } else {
                HttpOpts::standard()
            };
            match perform_http_with_redirects(reg, &http_method, &url, &opts) {
                Ok(v) => Ok(ok_val(v)),
                Err(msg) => Ok(net_err(msg)),
            }
        }
        "download" => {
            if args.len() < 2 || args.len() > 3 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Net->>download ожидает 2 или 3 аргумента (url, dest_path [, options])",
                    span,
                ));
            }
            let url = args[0].as_string(span)?;
            let dest_path = args[1].as_string(span)?;
            let mut opts = HttpOpts::standard();
            let mut expected_sha256: Option<String> = None;
            let mut resume = false;
            if args.len() == 3 {
                if let Value::Map(m) = &args[2] {
                    let b = m.borrow();
                    if let Some(v) = b.get("sha256") {
                        expected_sha256 = Some(v.as_string(span)?.to_ascii_lowercase());
                    }
                    if let Some(v) = b.get("resume") {
                        resume = v.as_bool(span)?;
                    }
                }
                opts = parse_http_options(&args[2], span)?;
            }

            let existing_len = if resume && Path::new(&dest_path).exists() {
                fs::metadata(&dest_path).map(|m| m.len()).unwrap_or(0)
            } else {
                0
            };
            if existing_len > 0 {
                opts.headers
                    .insert("Range".to_string(), format!("bytes={}-", existing_len));
            }

            match perform_http_with_redirects(reg, "GET", &url, &opts) {
                Ok(Value::Map(resp)) => {
                    let rb = resp.borrow();
                    let status = rb.get("status").and_then(|v| v.as_i64(span).ok()).unwrap_or(0);
                    if status >= 400 || status == 0 {
                        return Ok(net_err(format!("Ошибка загрузки '{}' (HTTP {})", url, status)));
                    }
                    let bytes = match rb.get("bytes") {
                        Some(Value::Bytes(b)) => b.borrow().clone(),
                        _ => Vec::new(),
                    };
                    if let Some(parent) = Path::new(&dest_path).parent() {
                        if !parent.as_os_str().is_empty() {
                            let _ = fs::create_dir_all(parent);
                        }
                    }
                    if existing_len > 0 && status == 206 {
                        let mut f = match OpenOptions::new().append(true).open(&dest_path) {
                            Ok(f) => f,
                            Err(e) => return Ok(net_err(format!("Ошибка дозаписи '{}': {}", dest_path, e))),
                        };
                        if let Err(e) = f.write_all(&bytes) {
                            return Ok(net_err(format!("Ошибка записи '{}': {}", dest_path, e)));
                        }
                    } else if let Err(e) = fs::write(&dest_path, &bytes) {
                        return Ok(net_err(format!("Ошибка сохранения '{}': {}", dest_path, e)));
                    }
                    let final_bytes = fs::read(&dest_path).unwrap_or(bytes);
                    let mut hasher = Sha256::new();
                    hasher.update(&final_bytes);
                    let actual_hex = hex::encode(hasher.finalize());
                    if let Some(exp) = expected_sha256 {
                        if actual_hex != exp {
                            return Ok(net_err(format!(
                                "Контрольная сумма SHA-256 не совпала для '{}': ожидалось {}, получено {}",
                                dest_path, exp, actual_hex
                            )));
                        }
                    }
                    let mut info = BTreeMap::new();
                    info.insert("path".to_string(), Value::String(dest_path));
                    info.insert("bytes".to_string(), Value::Int(final_bytes.len() as i64));
                    info.insert("status".to_string(), Value::Int(status));
                    info.insert("sha256".to_string(), Value::String(actual_hex));
                    Ok(ok_val(Value::Map(Rc::new(RefCell::new(info)))))
                }
                Ok(_) => Ok(net_err("Внутренний сбой формирования ответа")),
                Err(e) => Ok(net_err(e)),
            }
        }
        "upload" => {
            if args.len() < 2 || args.len() > 3 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Net->>upload ожидает 2 или 3 аргумента (url, file_path [, field_name])",
                    span,
                ));
            }
            let url = args[0].as_string(span)?;
            let file_path = args[1].as_string(span)?;
            let field = if args.len() == 3 {
                args[2].as_string(span)?
            } else {
                "file".to_string()
            };
            let raw = match fs::read(&file_path) {
                Ok(b) => b,
                Err(e) => return Ok(net_err(format!("Не удалось прочитать файл '{}': {}", file_path, e))),
            };
            let file_name = Path::new(&file_path)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "upload.bin".to_string());
            let boundary = "----MalgorathUpload34";
            let mut body = Vec::new();
            body.extend_from_slice(
                format!(
                    "--{}\r\nContent-Disposition: form-data; name=\"{}\"; filename=\"{}\"\r\nContent-Type: application/octet-stream\r\n\r\n",
                    boundary, field, file_name
                )
                .as_bytes(),
            );
            body.extend_from_slice(&raw);
            body.extend_from_slice(format!("\r\n--{}--\r\n", boundary).as_bytes());
            let mut opts = HttpOpts::standard();
            opts.body = body;
            opts.content_type = Some(format!("multipart/form-data; boundary={}", boundary));
            match perform_http_with_redirects(reg, "POST", &url, &opts) {
                Ok(v) => Ok(ok_val(v)),
                Err(e) => Ok(net_err(e)),
            }
        }
        "url_parse" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Net->>url_parse ожидает 1 аргумент (url)",
                    span,
                ));
            }
            let raw = args[0].as_string(span)?;
            match parse_url_struct(&raw) {
                Ok(u) => {
                    let mut m = BTreeMap::new();
                    m.insert("scheme".to_string(), Value::String(u.scheme));
                    m.insert("host".to_string(), Value::String(u.host));
                    m.insert("port".to_string(), Value::Int(u.port as i64));
                    m.insert("path".to_string(), Value::String(u.path));
                    m.insert("query".to_string(), Value::String(u.query.clone()));
                    m.insert("fragment".to_string(), Value::String(u.fragment));
                    let mut qp = BTreeMap::new();
                    for pair in u.query.split('&').filter(|s| !s.is_empty()) {
                        if let Some((k, v)) = pair.split_once('=') {
                            qp.insert(
                                percent_decode(k).unwrap_or_else(|_| k.to_string()),
                                Value::String(percent_decode(v).unwrap_or_else(|_| v.to_string())),
                            );
                        }
                    }
                    m.insert("params".to_string(), Value::Map(Rc::new(RefCell::new(qp))));
                    Ok(ok_val(Value::Map(Rc::new(RefCell::new(m)))))
                }
                Err(e) => Ok(net_err(e)),
            }
        }
        "url_encode" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Net->>url_encode ожидает 1 аргумент (string)",
                    span,
                ));
            }
            Ok(Value::String(percent_encode(&args[0].as_string(span)?)))
        }
        "url_decode" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Net->>url_decode ожидает 1 аргумент (string)",
                    span,
                ));
            }
            match percent_decode(&args[0].as_string(span)?) {
                Ok(s) => Ok(ok_val(Value::String(s))),
                Err(e) => Ok(net_err(e)),
            }
        }
        "resolve" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Net->>resolve ожидает 1 аргумент (host)",
                    span,
                ));
            }
            let host = args[0].as_string(span)?;
            match format!("{}:0", host).to_socket_addrs() {
                Ok(addrs) => {
                    let mut ips = Vec::new();
                    for a in addrs {
                        let s = a.ip().to_string();
                        if !ips.iter().any(|x| matches!(x, Value::String(xs) if xs == &s)) {
                            ips.push(Value::String(s));
                        }
                    }
                    Ok(ok_val(Value::Array(Rc::new(RefCell::new(ips)))))
                }
                Err(e) => Ok(net_err(format!("Ошибка DNS для '{}': {}", host, e))),
            }
        }
        "port_open" => {
            if args.len() < 2 || args.len() > 3 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Net->>port_open ожидает (host, port [, timeout_ms])",
                    span,
                ));
            }
            let host = args[0].as_string(span)?;
            let port = args[1].as_i64(span)?;
            let timeout = if args.len() == 3 {
                (args[2].as_i64(span)?).clamp(50, 30_000) as u64
            } else {
                1000
            };
            if !(1..=65535).contains(&port) {
                return Ok(Value::Bool(false));
            }
            let ok = format!("{}:{}", host, port)
                .to_socket_addrs()
                .ok()
                .and_then(|mut it| it.next())
                .and_then(|addr| TcpStream::connect_timeout(&addr, Duration::from_millis(timeout)).ok())
                .is_some();
            Ok(Value::Bool(ok))
        }
        "local_ip" => {
            let sock = UdpSocket::bind("0.0.0.0:0");
            if let Ok(s) = sock {
                if s.connect("8.8.8.8:80").is_ok() {
                    if let Ok(addr) = s.local_addr() {
                        return Ok(ok_val(Value::String(addr.ip().to_string())));
                    }
                }
            }
            Ok(ok_val(Value::String("127.0.0.1".to_string())))
        }
        "tcp_ping" => {
            if args.len() < 2 || args.len() > 3 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Net->>tcp_ping ожидает (host, port [, timeout_ms])",
                    span,
                ));
            }
            let host = args[0].as_string(span)?;
            let port = args[1].as_i64(span)?;
            let timeout = if args.len() == 3 {
                (args[2].as_i64(span)?).clamp(50, 30_000) as u64
            } else {
                2000
            };
            let addr = match format!("{}:{}", host, port)
                .to_socket_addrs()
                .ok()
                .and_then(|mut it| it.next())
            {
                Some(a) => a,
                None => return Ok(net_err(format!("Хост '{}' не найден", host))),
            };
            let start = Instant::now();
            match TcpStream::connect_timeout(&addr, Duration::from_millis(timeout)) {
                Ok(_) => Ok(ok_val(Value::Double(start.elapsed().as_secs_f64() * 1000.0))),
                Err(e) => Ok(net_err(format!("Таймаут/ошибка tcp_ping '{}:{}': {}", host, port, e))),
            }
        }
        "tls_connect" => {
            if args.len() < 2 || args.len() > 3 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Net->>tls_connect ожидает (host, port [, insecure])",
                    span,
                ));
            }
            let host = args[0].as_string(span)?;
            let port = args[1].as_i64(span)?;
            let insecure = if args.len() == 3 {
                args[2].as_bool(span)?
            } else {
                false
            };
            if !(1..=65535).contains(&port) {
                return Ok(net_err(format!("Некорректный порт TLS: {}", port)));
            }
            match open_net_stream(&host, port as u16, true, insecure, 8000, 15000, None) {
                Ok(stream) => {
                    let id = reg.alloc_id();
                    reg.tcp_streams.insert(id, stream);
                    Ok(ok_val(Value::Int(id as i64)))
                }
                Err(e) => Ok(net_err(e)),
            }
        }
        "tcp_connect" => {
            if args.len() < 2 || args.len() > 3 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Net->>tcp_connect ожидает (host, port [, timeout_ms])",
                    span,
                ));
            }
            let host = args[0].as_string(span)?;
            let port = args[1].as_i64(span)?;
            let timeout_ms = if args.len() == 3 {
                (args[2].as_i64(span)?).clamp(50, 120_000) as u64
            } else {
                8000
            };
            if !(1..=65535).contains(&port) {
                return Ok(net_err(format!("Некорректный порт TCP: {}", port)));
            }
            match open_net_stream(&host, port as u16, false, false, timeout_ms, timeout_ms, None) {
                Ok(stream) => {
                    let id = reg.alloc_id();
                    reg.tcp_streams.insert(id, stream);
                    Ok(ok_val(Value::Int(id as i64)))
                }
                Err(e) => Ok(net_err(e)),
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
                    let id = reg.alloc_id();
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
                    let sid = reg.alloc_id();
                    reg.tcp_streams.insert(sid, NetStream::Plain(stream));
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
                return Ok(net_err(format!("TCP/TLS-сокет #{} не найден", id)));
            };
            match stream.write(&payload) {
                Ok(n) => {
                    let _ = stream.flush();
                    Ok(ok_val(Value::Int(n as i64)))
                }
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
                return Ok(net_err(format!("TCP/TLS-сокет #{} не найден", id)));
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
        "set_timeout" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Net->>set_timeout ожидает (handle, timeout_ms)",
                    span,
                ));
            }
            let id = args[0].as_u64(span)?;
            let ms = (args[1].as_i64(span)?).max(0) as u64;
            let dur = if ms == 0 {
                None
            } else {
                Some(Duration::from_millis(ms))
            };
            if let Some(stream) = reg.tcp_streams.get(&id) {
                let tcp = match stream {
                    NetStream::Plain(s) => s,
                    NetStream::Tls(s) => s.get_ref(),
                };
                let _ = tcp.set_read_timeout(dur);
                let _ = tcp.set_write_timeout(dur);
                return Ok(ok_val(Value::Void));
            }
            if let Some(sock) = reg.udp_sockets.get(&id) {
                let _ = sock.set_read_timeout(dur);
                let _ = sock.set_write_timeout(dur);
                return Ok(ok_val(Value::Void));
            }
            Ok(net_err(format!("Сокет #{} не найден", id)))
        }
        "set_nonblocking" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Net->>set_nonblocking ожидает (handle, bool)",
                    span,
                ));
            }
            let id = args[0].as_u64(span)?;
            let nb = args[1].as_bool(span)?;
            if let Some(stream) = reg.tcp_streams.get(&id) {
                let tcp = match stream {
                    NetStream::Plain(s) => s,
                    NetStream::Tls(s) => s.get_ref(),
                };
                return match tcp.set_nonblocking(nb) {
                    Ok(_) => Ok(ok_val(Value::Void)),
                    Err(e) => Ok(net_err(format!("Ошибка set_nonblocking: {}", e))),
                };
            }
            if let Some(l) = reg.tcp_listeners.get(&id) {
                return match l.set_nonblocking(nb) {
                    Ok(_) => Ok(ok_val(Value::Void)),
                    Err(e) => Ok(net_err(format!("Ошибка set_nonblocking: {}", e))),
                };
            }
            if let Some(s) = reg.udp_sockets.get(&id) {
                return match s.set_nonblocking(nb) {
                    Ok(_) => Ok(ok_val(Value::Void)),
                    Err(e) => Ok(net_err(format!("Ошибка set_nonblocking: {}", e))),
                };
            }
            Ok(net_err(format!("Сокет #{} не найден", id)))
        }
        "tcp_close" | "stop" => {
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
                || reg.udp_sockets.remove(&id).is_some()
                || reg.http_servers.remove(&id).is_some()
                || reg.sse_streams.remove(&id).is_some();
            if removed {
                Ok(ok_val(Value::Void))
            } else {
                Ok(net_err(format!("Сетевой дескриптор #{} не найден", id)))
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
                    let id = reg.alloc_id();
                    reg.udp_sockets.insert(id, sock);
                    Ok(ok_val(Value::Int(id as i64)))
                }
                Err(e) => Ok(net_err(format!("Ошибка udp_bind '{}': {}", addr, e))),
            }
        }
        "udp_broadcast" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Net->>udp_broadcast ожидает (handle, bool)",
                    span,
                ));
            }
            let id = args[0].as_u64(span)?;
            let flag = args[1].as_bool(span)?;
            let Some(sock) = reg.udp_sockets.get(&id) else {
                return Ok(net_err(format!("UDP-сокет #{} не найден", id)));
            };
            match sock.set_broadcast(flag) {
                Ok(_) => Ok(ok_val(Value::Void)),
                Err(e) => Ok(net_err(format!("Ошибка udp_broadcast: {}", e))),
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
        "http_server" | "serve" => {
            if args.is_empty() || args.len() > 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Net->>http_server ожидает (addr_or_port [, static_dir])",
                    span,
                ));
            }
            let addr = match &args[0] {
                Value::Int(p) | Value::I64(p) | Value::I32(p) => format!("127.0.0.1:{}", p),
                other => other.as_string(span)?,
            };
            let static_dir = if args.len() == 2 {
                Some(PathBuf::from(args[1].as_string(span)?))
            } else {
                None
            };
            match TcpListener::bind(&addr) {
                Ok(listener) => {
                    let id = reg.alloc_id();
                    reg.http_servers.insert(
                        id,
                        HttpServerState {
                            listener,
                            routes: HashMap::new(),
                            static_dir,
                            running: true,
                        },
                    );
                    Ok(ok_val(Value::Int(id as i64)))
                }
                Err(e) => Ok(net_err(format!("Ошибка запуска HTTP-сервера '{}': {}", addr, e))),
            }
        }
        "route" => {
            if args.len() < 4 || args.len() > 5 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Net->>route ожидает (server_id, method, path, body_or_status [, content_type])",
                    span,
                ));
            }
            let sid = args[0].as_u64(span)?;
            let http_method = args[1].as_string(span)?.to_ascii_uppercase();
            let path = args[2].as_string(span)?;
            let body = args[3].as_string(span)?;
            let ctype = if args.len() == 5 {
                args[4].as_string(span)?
            } else {
                "text/plain; charset=utf-8".to_string()
            };
            let Some(srv) = reg.http_servers.get_mut(&sid) else {
                return Ok(net_err(format!("HTTP-сервер #{} не найден", sid)));
            };
            srv.routes.insert(
                format!("{} {}", http_method, path),
                HttpRouteEntry {
                    status: 200,
                    content_type: ctype,
                    body,
                    headers: BTreeMap::new(),
                },
            );
            Ok(ok_val(Value::Void))
        }
        "http_accept" => {
            if args.is_empty() || args.len() > 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Net->>http_accept ожидает (server_id [, auto_serve_routes])",
                    span,
                ));
            }
            let sid = args[0].as_u64(span)?;
            let auto_routes = if args.len() == 2 {
                args[1].as_bool(span)?
            } else {
                true
            };
            loop {
                let accept_res = {
                    let Some(srv) = reg.http_servers.get(&sid) else {
                        return Ok(net_err(format!("HTTP-сервер #{} не найден", sid)));
                    };
                    srv.listener.accept()
                };
                let (mut stream, peer) = match accept_res {
                    Ok(pair) => pair,
                    Err(e) => return Ok(net_err(format!("Ошибка accept HTTP: {}", e))),
                };
                let (req_method, path, query, headers, body) = match read_http_request_from_stream(&mut stream) {
                    Ok(r) => r,
                    Err(e) => return Ok(net_err(e)),
                };

                if auto_routes {
                    let route_key = format!("{} {}", req_method, path);
                    if let Some(srv) = reg.http_servers.get(&sid) {
                        if let Some(entry) = srv.routes.get(&route_key) {
                            let _ = write_http_response(
                                &mut stream,
                                entry.status,
                                &entry.content_type,
                                &entry.headers,
                                entry.body.as_bytes(),
                            );
                            continue;
                        }
                        if req_method == "GET" {
                            if let Some(ref root) = srv.static_dir {
                                if let Some(file_path) = safe_join_static(root, &path) {
                                    if file_path.is_file() {
                                        if let Ok(bytes) = fs::read(&file_path) {
                                            let ctype = match file_path
                                                .extension()
                                                .and_then(|e| e.to_str())
                                                .unwrap_or("")
                                            {
                                                "html" | "htm" => "text/html; charset=utf-8",
                                                "json" => "application/json; charset=utf-8",
                                                "css" => "text/css; charset=utf-8",
                                                "js" => "application/javascript; charset=utf-8",
                                                "png" => "image/png",
                                                "svg" => "image/svg+xml",
                                                _ => "application/octet-stream",
                                            };
                                            let _ = write_http_response(
                                                &mut stream,
                                                200,
                                                ctype,
                                                &BTreeMap::new(),
                                                &bytes,
                                            );
                                            continue;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                let req_id = reg.alloc_id();
                let mut hmap = BTreeMap::new();
                for (k, v) in &headers {
                    hmap.insert(k.clone(), Value::String(v.clone()));
                }
                let mut qmap = BTreeMap::new();
                for (k, v) in &query {
                    qmap.insert(k.clone(), Value::String(v.clone()));
                }
                reg.http_pending.insert(
                    req_id,
                    HttpClientConn {
                        stream,
                        method: req_method.clone(),
                        path: path.clone(),
                        query,
                        headers,
                        body: body.clone(),
                    },
                );
                let mut out = BTreeMap::new();
                out.insert("id".to_string(), Value::Int(req_id as i64));
                out.insert("peer".to_string(), Value::String(peer.to_string()));
                out.insert("method".to_string(), Value::String(req_method));
                out.insert("path".to_string(), Value::String(path));
                out.insert("query".to_string(), Value::Map(Rc::new(RefCell::new(qmap))));
                out.insert("headers".to_string(), Value::Map(Rc::new(RefCell::new(hmap))));
                out.insert(
                    "body".to_string(),
                    Value::String(String::from_utf8_lossy(&body).to_string()),
                );
                return Ok(ok_val(Value::Map(Rc::new(RefCell::new(out)))));
            }
        }
        "http_respond" => {
            if args.len() < 3 || args.len() > 4 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Net->>http_respond ожидает (req_id, status, body [, content_type])",
                    span,
                ));
            }
            let req_id = args[0].as_u64(span)?;
            let status = (args[1].as_i64(span)?).clamp(100, 599) as u16;
            let body = extract_payload_bytes(&args[2], span)?;
            let ctype = if args.len() == 4 {
                args[3].as_string(span)?
            } else {
                "text/plain; charset=utf-8".to_string()
            };
            let Some(mut conn) = reg.http_pending.remove(&req_id) else {
                return Ok(net_err(format!("HTTP-запрос #{} не найден или уже закрыт", req_id)));
            };
            match write_http_response(&mut conn.stream, status, &ctype, &BTreeMap::new(), &body) {
                Ok(_) => Ok(ok_val(Value::Void)),
                Err(e) => Ok(net_err(format!("Ошибка отправки HTTP-ответа: {}", e))),
            }
        }
        "ws_connect" => {
            if args.is_empty() || args.len() > 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Net->>ws_connect ожидает (url [, insecure])",
                    span,
                ));
            }
            let url = args[0].as_string(span)?;
            let insecure = if args.len() == 2 {
                args[1].as_bool(span)?
            } else {
                false
            };
            let parsed = match parse_url_struct(&url) {
                Ok(p) => p,
                Err(e) => return Ok(net_err(e)),
            };
            let use_tls = match parsed.scheme.as_str() {
                "wss" => true,
                "ws" => false,
                other => return Ok(net_err(format!("Ожидалась схема ws:// или wss://, получено '{}'", other))),
            };
            let stream = match open_net_stream(&parsed.host, parsed.port, use_tls, insecure, 8000, 15000, None) {
                Ok(s) => s,
                Err(e) => return Ok(net_err(e)),
            };
            let conn = match stream {
                NetStream::Plain(tcp) => match tungstenite::client(&url, tcp) {
                    Ok((ws, _)) => WsConn::Plain(ws),
                    Err(e) => return Ok(net_err(format!("Ошибка рукопожатия WS '{}': {}", url, e))),
                },
                NetStream::Tls(tls) => match tungstenite::client(&url, *tls) {
                    Ok((ws, _)) => WsConn::Tls(Box::new(ws)),
                    Err(e) => return Ok(net_err(format!("Ошибка рукопожатия WSS '{}': {}", url, e))),
                },
            };
            let id = reg.alloc_id();
            reg.websockets.insert(id, conn);
            Ok(ok_val(Value::Int(id as i64)))
        }
        "ws_listen" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Net->>ws_listen ожидает 1 аргумент (addr)",
                    span,
                ));
            }
            let addr = args[0].as_string(span)?;
            match TcpListener::bind(&addr) {
                Ok(l) => {
                    let id = reg.alloc_id();
                    reg.tcp_listeners.insert(id, l);
                    Ok(ok_val(Value::Int(id as i64)))
                }
                Err(e) => Ok(net_err(format!("Ошибка ws_listen '{}': {}", addr, e))),
            }
        }
        "ws_accept" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Net->>ws_accept ожидает 1 аргумент (listener_id)",
                    span,
                ));
            }
            let lid = args[0].as_u64(span)?;
            let Some(listener) = reg.tcp_listeners.get(&lid) else {
                return Ok(net_err(format!("WS-слушатель #{} не найден", lid)));
            };
            let (tcp, _) = match listener.accept() {
                Ok(p) => p,
                Err(e) => return Ok(net_err(format!("Ошибка ws_accept: {}", e))),
            };
            match tungstenite::accept(tcp) {
                Ok(ws) => {
                    let id = reg.alloc_id();
                    reg.websockets.insert(id, WsConn::Plain(ws));
                    Ok(ok_val(Value::Int(id as i64)))
                }
                Err(e) => Ok(net_err(format!("Ошибка серверного WS-рукопожатия: {}", e))),
            }
        }
        "ws_send" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Net->>ws_send ожидает (ws_id, string_or_bytes)",
                    span,
                ));
            }
            let id = args[0].as_u64(span)?;
            let msg = match &args[1] {
                Value::Bytes(b) => Message::Binary(b.borrow().clone().into()),
                other => Message::Text(other.to_string().into()),
            };
            let Some(ws) = reg.websockets.get_mut(&id) else {
                return Ok(net_err(format!("WebSocket #{} не найден", id)));
            };
            let res = match ws {
                WsConn::Plain(w) => w.send(msg),
                WsConn::Tls(w) => w.send(msg),
            };
            match res {
                Ok(_) => Ok(ok_val(Value::Void)),
                Err(e) => Ok(net_err(format!("Ошибка отправки WS: {}", e))),
            }
        }
        "ws_ping" => {
            if args.is_empty() || args.len() > 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Net->>ws_ping ожидает (ws_id [, payload])",
                    span,
                ));
            }
            let id = args[0].as_u64(span)?;
            let payload = if args.len() == 2 {
                extract_payload_bytes(&args[1], span)?
            } else {
                b"ping".to_vec()
            };
            let Some(ws) = reg.websockets.get_mut(&id) else {
                return Ok(net_err(format!("WebSocket #{} не найден", id)));
            };
            let res = match ws {
                WsConn::Plain(w) => w.send(Message::Ping(payload.into())),
                WsConn::Tls(w) => w.send(Message::Ping(payload.into())),
            };
            match res {
                Ok(_) => Ok(ok_val(Value::Void)),
                Err(e) => Ok(net_err(format!("Ошибка ws_ping: {}", e))),
            }
        }
        "ws_recv" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Net->>ws_recv ожидает 1 аргумент (ws_id)",
                    span,
                ));
            }
            let id = args[0].as_u64(span)?;
            let Some(ws) = reg.websockets.get_mut(&id) else {
                return Ok(net_err(format!("WebSocket #{} не найден", id)));
            };
            let res = match ws {
                WsConn::Plain(w) => w.read(),
                WsConn::Tls(w) => w.read(),
            };
            match res {
                Ok(Message::Text(t)) => Ok(ok_val(Value::String(t.to_string()))),
                Ok(Message::Binary(b)) => Ok(ok_val(Value::Bytes(Rc::new(RefCell::new(b.to_vec()))))),
                Ok(Message::Close(_)) => Ok(ok_val(Value::OptionVal(None))),
                Ok(other) => Ok(ok_val(Value::String(format!("{:?}", other)))),
                Err(e) => Ok(net_err(format!("Ошибка чтения WS: {}", e))),
            }
        }
        "ws_close" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Net->>ws_close ожидает 1 аргумент (ws_id)",
                    span,
                ));
            }
            let id = args[0].as_u64(span)?;
            if let Some(mut ws) = reg.websockets.remove(&id) {
                let _ = match &mut ws {
                    WsConn::Plain(w) => w.close(None),
                    WsConn::Tls(w) => w.close(None),
                };
                Ok(ok_val(Value::Void))
            } else {
                Ok(net_err(format!("WebSocket #{} не найден", id)))
            }
        }
        "sse_connect" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Net->>sse_connect ожидает 1 аргумент (url)",
                    span,
                ));
            }
            let url = args[0].as_string(span)?;
            let parsed = match parse_url_struct(&url) {
                Ok(p) => p,
                Err(e) => return Ok(net_err(e)),
            };
            let use_tls = parsed.scheme == "https";
            let mut stream = match open_net_stream(&parsed.host, parsed.port, use_tls, false, 8000, 30_000, None) {
                Ok(s) => s,
                Err(e) => return Ok(net_err(e)),
            };
            let req = format!(
                "GET {} HTTP/1.1\r\nHost: {}\r\nAccept: text/event-stream\r\nCache-Control: no-cache\r\n\r\n",
                parsed.path, parsed.host
            );
            if let Err(e) = stream.write_all(req.as_bytes()) {
                return Ok(net_err(format!("Ошибка SSE-запроса: {}", e)));
            }
            let id = reg.alloc_id();
            reg.sse_streams.insert(id, stream);
            Ok(ok_val(Value::Int(id as i64)))
        }
        "sse_read" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Net->>sse_read ожидает 1 аргумент (sse_id)",
                    span,
                ));
            }
            let id = args[0].as_u64(span)?;
            let Some(stream) = reg.sse_streams.get_mut(&id) else {
                return Ok(net_err(format!("SSE-поток #{} не найден", id)));
            };
            let mut buf = [0u8; 4096];
            match stream.read(&mut buf) {
                Ok(n) => Ok(ok_val(Value::String(
                    String::from_utf8_lossy(&buf[..n]).to_string(),
                ))),
                Err(e) => Ok(net_err(format!("Ошибка чтения SSE: {}", e))),
            }
        }
        "smtp_send" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Net->>smtp_send ожидает 1 аргумент (map: host, port, user, password, from, to, subject, body [, starttls])",
                    span,
                ));
            }
            let Value::Map(m) = &args[0] else {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Net->>smtp_send ожидает map параметров",
                    span,
                ));
            };
            let b = m.borrow();
            let host = b.get("host").map(|v| v.to_string()).unwrap_or_default();
            let port = b.get("port").and_then(|v| v.as_i64(span).ok()).unwrap_or(465) as u16;
            let user = b.get("user").map(|v| v.to_string()).unwrap_or_default();
            let pass = b.get("password").map(|v| v.to_string()).unwrap_or_default();
            let from = b.get("from").map(|v| v.to_string()).unwrap_or_else(|| user.clone());
            let to = b.get("to").map(|v| v.to_string()).unwrap_or_default();
            let subject = b.get("subject").map(|v| v.to_string()).unwrap_or_default();
            let body = b.get("body").map(|v| v.to_string()).unwrap_or_default();
            let insecure = b.get("insecure").and_then(|v| v.as_bool(span).ok()).unwrap_or(false);
            let implicit_tls = port == 465;

            let mut stream = match open_net_stream(&host, port, implicit_tls, insecure, 8000, 15000, None) {
                Ok(s) => s,
                Err(e) => return Ok(net_err(e)),
            };
            let mut read_resp = |s: &mut NetStream| -> Result<String, String> {
                let mut buf = [0u8; 2048];
                let n = s.read(&mut buf).map_err(|e| format!("Ошибка ответа SMTP: {}", e))?;
                Ok(String::from_utf8_lossy(&buf[..n]).to_string())
            };
            let _ = read_resp(&mut stream);
            let ehlo = format!("EHLO localhost\r\n");
            let _ = stream.write_all(ehlo.as_bytes());
            let _ = read_resp(&mut stream);

            if !implicit_tls {
                let _ = stream.write_all(b"STARTTLS\r\n");
                let r = read_resp(&mut stream).unwrap_or_default();
                if r.starts_with("220") {
                    if let NetStream::Plain(tcp) = stream {
                        let cfg = build_tls_config(insecure);
                        let sname = ServerName::try_from(host.clone())
                            .map_err(|_| net_diag("Некорректный SMTP-хост", span))?;
                        let conn = ClientConnection::new(cfg, sname)
                            .map_err(|e| net_diag(format!("Ошибка STARTTLS: {}", e), span))?;
                        stream = NetStream::Tls(Box::new(StreamOwned::new(conn, tcp)));
                        let _ = stream.write_all(b"EHLO localhost\r\n");
                        let _ = read_resp(&mut stream);
                    }
                }
            }

            if !user.is_empty() {
                let _ = stream.write_all(b"AUTH LOGIN\r\n");
                let _ = read_resp(&mut stream);
                let u64s = base64::engine::general_purpose::STANDARD.encode(user.as_bytes());
                let p64s = base64::engine::general_purpose::STANDARD.encode(pass.as_bytes());
                let _ = stream.write_all(format!("{}\r\n", u64s).as_bytes());
                let _ = read_resp(&mut stream);
                let _ = stream.write_all(format!("{}\r\n", p64s).as_bytes());
                let _ = read_resp(&mut stream);
            }

            let cmds = [
                format!("MAIL FROM:<{}>\r\n", from),
                format!("RCPT TO:<{}>\r\n", to),
                "DATA\r\n".to_string(),
                format!(
                    "From: {}\r\nTo: {}\r\nSubject: {}\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{}\r\n.\r\n",
                    from, to, subject, body
                ),
                "QUIT\r\n".to_string(),
            ];
            for cmd in cmds {
                if let Err(e) = stream.write_all(cmd.as_bytes()) {
                    return Ok(net_err(format!("Ошибка SMTP: {}", e)));
                }
                let _ = read_resp(&mut stream);
            }
            Ok(ok_val(Value::Bool(true)))
        }
        _ => Err(Diagnostic::error(
            ErrorKind::RuntimeError,
            format!("Неизвестный метод 'Net->>{}'", method),
            span,
        )),
    }
}

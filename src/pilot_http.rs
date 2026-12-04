//! Loopback-only Nexus participant HTTP API (`127.0.0.1`), enforcing origin,
//! bearer-token, payload-size, and request-idempotency invariants.

use crate::pilot::{Pilot, PilotError};
use regex::Regex;
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    io::{BufRead, BufReader, Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    path::Path,
    sync::{
        Arc, LazyLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

const MAX_BODY: usize = 65_536;
const MAX_HEADERS: usize = 16_384;

pub struct HttpServer {
    listener: TcpListener,
    addr: SocketAddr,
    ledger: Arc<Pilot>,
    stop: Arc<AtomicBool>,
}

impl HttpServer {
    pub fn bind(db_path: &Path, port: u16) -> std::io::Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", port))?;
        let addr = listener.local_addr()?;
        Ok(Self {
            listener,
            addr,
            ledger: Arc::new(Pilot::new(db_path)),
            stop: Arc::new(AtomicBool::new(false)),
        })
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    pub fn stop_handle(&self) -> Arc<AtomicBool> {
        self.stop.clone()
    }

    pub fn serve(&self) -> std::io::Result<()> {
        self.listener.set_nonblocking(true)?;
        while !self.stop.load(Ordering::Relaxed) {
            match self.listener.accept() {
                Ok((stream, _)) => {
                    let _ = handle_connection(stream, &self.ledger, self.addr.port());
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }
}

pub fn dispatch_operation(
    ledger: &Pilot,
    path: &str,
    token: &str,
    data: &Value,
    request_id: Option<&str>,
) -> (u16, Value) {
    let Some(obj) = data.as_object() else {
        return (400, json!({"error": "invalid_input"}));
    };
    if obj.contains_key("token") {
        return (400, json!({"error": "invalid_input"}));
    }
    let result = match path {
        "/v1/discover" => {
            if !obj.is_empty() {
                Err(PilotError::new("invalid_input"))
            } else {
                ledger.discover(token)
            }
        }
        "/v1/claim" => match (obj.get("task").and_then(Value::as_str), obj.len()) {
            (Some(task), 1) => ledger
                .claim(token, task, request_id)
                .map(|attempt| json!(attempt)),
            _ => Err(PilotError::new("invalid_input")),
        },
        "/v1/submit" => {
            match (
                obj.get("task").and_then(Value::as_str),
                obj.get("lease").and_then(Value::as_i64),
                obj.get("report").and_then(Value::as_str),
                obj.len(),
            ) {
                (Some(task), Some(lease), Some(report), 3) => ledger
                    .submit(token, task, lease, report, request_id)
                    .map(|digest| json!(digest)),
                _ => Err(PilotError::new("invalid_input")),
            }
        }
        "/v1/review" => {
            match (
                obj.get("task").and_then(Value::as_str),
                obj.get("digest").and_then(Value::as_str),
                obj.get("verdict").and_then(Value::as_str),
                obj.get("evidence").and_then(Value::as_str),
                obj.len(),
            ) {
                (Some(task), Some(digest), Some(verdict), Some(evidence), 4) => ledger
                    .review(token, task, digest, verdict, evidence, request_id)
                    .map(|status| json!(status)),
                _ => Err(PilotError::new("invalid_input")),
            }
        }
        "/v1/release" => match (obj.get("task").and_then(Value::as_str), obj.len()) {
            (Some(task), 1) => ledger
                .release(token, task)
                .map(|()| json!({"released": task})),
            _ => Err(PilotError::new("invalid_input")),
        },
        _ => return (404, json!({"error": "unknown_action"})),
    };
    match result {
        Ok(val) => (200, val),
        Err(err) => {
            let status = match err.code {
                "unauthorized" => 401,
                "invalid_input" => 400,
                "unknown_task" => 404,
                "capacity" => 429,
                "independence" => 403,
                "storage_unavailable" => 503,
                _ => 409,
            };
            (status, json!({"error": err.code, "message": err.message()}))
        }
    }
}

pub fn has_duplicate_json_keys(raw: &[u8]) -> bool {
    // Reject duplicate keys in the top-level or nested JSON objects before serde_json collapses them.
    let Ok(s) = std::str::from_utf8(raw) else {
        return true;
    };
    let mut stack: Vec<HashSet<String>> = vec![];
    let mut expect_key = vec![];
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'{' => {
                stack.push(HashSet::new());
                expect_key.push(true);
                i += 1;
            }
            b'}' => {
                stack.pop();
                expect_key.pop();
                i += 1;
            }
            b',' => {
                if let Some(last) = expect_key.last_mut() {
                    *last = true;
                }
                i += 1;
            }
            b':' => {
                if let Some(last) = expect_key.last_mut() {
                    *last = false;
                }
                i += 1;
            }
            b'"' => {
                let start = i;
                i += 1;
                while i < bytes.len() {
                    if bytes[i] == b'\\' {
                        i += 2;
                    } else if bytes[i] == b'"' {
                        i += 1;
                        break;
                    } else {
                        i += 1;
                    }
                }
                if expect_key.last().copied() == Some(true)
                    && let Ok(key) = serde_json::from_str::<String>(&s[start..i])
                    && let Some(keys) = stack.last_mut()
                    && !keys.insert(key)
                {
                    return true;
                }
            }
            _ => i += 1,
        }
    }
    false
}

fn handle_connection(mut stream: TcpStream, ledger: &Pilot, port: u16) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
    stream.set_write_timeout(Some(Duration::from_secs(3)))?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line)? == 0 {
        return Ok(());
    }
    let parts: Vec<&str> = request_line.split_whitespace().collect();
    if parts.len() < 2 || parts[0] != "POST" {
        return write_response(&mut stream, 405, &json!({"error": "invalid_input"}));
    }
    let path = parts[1].split('?').next().unwrap_or("/");
    let mut hosts = vec![];
    let mut has_origin = false;
    let mut auths = vec![];
    let mut lengths = vec![];
    let mut has_te = false;
    let mut content_type = None;
    let mut request_ids = vec![];
    let mut total = request_line.len();
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line)?;
        if n == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        total += n;
        if total > MAX_HEADERS {
            return write_response(&mut stream, 400, &json!({"error": "invalid_input"}));
        }
        let Some((name, val)) = line.trim_end_matches(['\r', '\n']).split_once(':') else {
            return write_response(&mut stream, 400, &json!({"error": "invalid_input"}));
        };
        let lower = name.trim().to_ascii_lowercase();
        let val = val.trim().to_owned();
        match lower.as_str() {
            "host" => hosts.push(val),
            "origin" => has_origin = true,
            "authorization" => auths.push(val),
            "content-length" => lengths.push(val),
            "transfer-encoding" => has_te = true,
            "content-type" => content_type = Some(val),
            "x-request-id" => request_ids.push(val),
            _ => {}
        }
    }

    let allowed_host = hosts.len() == 1
        && (hosts[0] == format!("127.0.0.1:{port}") || hosts[0] == format!("localhost:{port}"));
    if !allowed_host || has_origin {
        return write_response(&mut stream, 403, &json!({"error": "invalid_origin"}));
    }
    if !matches!(
        path,
        "/v1/discover" | "/v1/claim" | "/v1/submit" | "/v1/review" | "/v1/release"
    ) {
        return write_response(&mut stream, 404, &json!({"error": "unknown_action"}));
    }
    static BEARER: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\ABearer ([A-Za-z0-9_-]{43})\z").unwrap());
    let Some(token) = auths
        .first()
        .filter(|_| auths.len() == 1)
        .and_then(|h| BEARER.captures(h))
        .map(|c| c[1].to_owned())
    else {
        return write_response(&mut stream, 401, &json!({"error": "unauthorized"}));
    };
    let valid_ct = content_type.as_deref().is_some_and(|ct| {
        ct.split(';')
            .next()
            .is_some_and(|media| media.trim().eq_ignore_ascii_case("application/json"))
    });
    if has_te || lengths.len() != 1 || !valid_ct || request_ids.len() > 1 {
        return write_response(&mut stream, 400, &json!({"error": "invalid_input"}));
    }
    let Ok(len) = lengths[0].parse::<usize>() else {
        return write_response(&mut stream, 400, &json!({"error": "invalid_input"}));
    };
    if len > MAX_BODY {
        return write_response(&mut stream, 413, &json!({"error": "invalid_input"}));
    }
    let mut body = vec![0u8; len];
    if reader.read_exact(&mut body).is_err() {
        return write_response(&mut stream, 400, &json!({"error": "invalid_input"}));
    }
    if has_duplicate_json_keys(&body) {
        return write_response(&mut stream, 400, &json!({"error": "invalid_input"}));
    }
    let Ok(data) = serde_json::from_slice::<Value>(&body) else {
        return write_response(&mut stream, 400, &json!({"error": "invalid_input"}));
    };
    let (status, resp) = dispatch_operation(
        ledger,
        path,
        &token,
        &data,
        request_ids.first().map(String::as_str),
    );
    write_response(&mut stream, status, &resp)
}

fn write_response(stream: &mut TcpStream, code: u16, payload: &Value) -> std::io::Result<()> {
    let body = serde_json::to_vec(payload).unwrap_or_else(|_| b"{}".to_vec());
    let reason = match code {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        413 => "Payload Too Large",
        429 => "Too Many Requests",
        _ => "Service Unavailable",
    };
    let mut head = format!(
        "HTTP/1.1 {code} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n",
        body.len()
    );
    if code == 401 {
        head.push_str("WWW-Authenticate: Bearer\r\n");
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())?;
    stream.write_all(&body)
}

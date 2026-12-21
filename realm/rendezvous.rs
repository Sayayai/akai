use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RealmUri {
    pub tls: bool,
    pub token: String,
    pub host: String,
    pub port: u16,
    pub room: Option<String>,
}

impl RealmUri {
    pub fn parse(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim();
        let (tls, rest) = if let Some(r) = trimmed.strip_prefix("realm://") {
            (true, r)
        } else if let Some(r) = trimmed.strip_prefix("realm+http://") {
            (false, r)
        } else if let Some(r) = trimmed.strip_prefix("https://") {
            (true, r)
        } else if let Some(r) = trimmed.strip_prefix("http://") {
            (false, r)
        } else {
            return Err(format!("unsupported realm URI scheme: {trimmed}"));
        };

        let rest = rest.split('#').next().unwrap_or(rest);
        let rest = rest.split('?').next().unwrap_or(rest);
        let (authority, path_part) = match rest.split_once('/') {
            Some((a, p)) => (a, p),
            None => (rest, ""),
        };

        let (token, host_port) = match authority.rsplit_once('@') {
            Some((t, h)) => (t.to_string(), h),
            None => ("public".to_string(), authority),
        };

        if host_port.is_empty() {
            return Err("realm URI host is empty".to_string());
        }

        let default_port = if tls { 443 } else { 80 };
        let (host, port) = if host_port.starts_with('[') {
            let end = host_port
                .find(']')
                .ok_or_else(|| "unclosed IPv6 literal in realm URI".to_string())?;
            let h = host_port[1..end].to_string();
            let after = &host_port[end + 1..];
            let p = if let Some(ps) = after.strip_prefix(':') {
                ps.parse::<u16>()
                    .map_err(|_| format!("invalid port in realm URI: {ps}"))?
            } else {
                default_port
            };
            (h, p)
        } else if let Some((h, ps)) = host_port.rsplit_once(':') {
            let p = ps
                .parse::<u16>()
                .map_err(|_| format!("invalid port in realm URI: {ps}"))?;
            (h.to_string(), p)
        } else {
            (host_port.to_string(), default_port)
        };

        if host.is_empty() {
            return Err("realm URI host is empty".to_string());
        }

        let room = {
            let r = path_part.trim_matches('/');
            if r.is_empty() {
                None
            } else {
                Some(r.to_string())
            }
        };

        Ok(Self {
            tls,
            token,
            host,
            port,
            room,
        })
    }

    pub fn host_header(&self) -> String {
        let is_default = (self.tls && self.port == 443) || (!self.tls && self.port == 80);
        let h = if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        if is_default {
            h
        } else {
            format!("{h}:{}", self.port)
        }
    }

    pub fn http_base(&self) -> String {
        let scheme = if self.tls { "https" } else { "http" };
        format!("{scheme}://{}", self.host_header())
    }

    pub fn share_url(&self, room: &str, fingerprint: &str) -> String {
        let scheme = if self.tls { "realm" } else { "realm+http" };
        let token_part = if self.token.is_empty() {
            String::new()
        } else {
            format!("{}@", self.token)
        };
        format!(
            "{scheme}://{token_part}{}/{}?fp={}",
            self.host_header(),
            room,
            fingerprint
        )
    }
}

#[derive(Serialize)]
struct AddressesPayload<'a> {
    addresses: &'a [String],
}

#[derive(Deserialize, Debug)]
pub struct RegisterResponse {
    pub session_id: String,
    #[serde(default = "default_ttl")]
    pub ttl: u64,
}

fn default_ttl() -> u64 {
    60
}

#[derive(Deserialize, Debug, Clone)]
pub struct PunchEvent {
    pub addresses: Vec<String>,
    pub nonce: String,
    pub obfs: String,
}

pub enum SseEvent {
    Punch(PunchEvent),
    HeartbeatAck,
}

pub fn register(
    uri: &RealmUri,
    room: &str,
    addresses: &[String],
) -> Result<RegisterResponse, String> {
    let body = serde_json::to_string(&AddressesPayload { addresses })
        .map_err(|e| format!("serialize register body: {e}"))?;
    let path = format!("/v1/{room}");
    let (status, resp_body) = http_request(uri, "POST", &path, &uri.token, Some(&body))?;
    if !(200..300).contains(&status) {
        return Err(format!("register failed (HTTP {status}): {resp_body}"));
    }
    serde_json::from_str::<RegisterResponse>(&resp_body)
        .map_err(|e| format!("parse register response: {e} ({resp_body})"))
}

pub fn heartbeat(
    uri: &RealmUri,
    room: &str,
    session_id: &str,
    addresses: &[String],
) -> Result<u64, String> {
    let body = serde_json::to_string(&AddressesPayload { addresses })
        .map_err(|e| format!("serialize heartbeat body: {e}"))?;
    let path = format!("/v1/{room}/heartbeat");
    let (status, resp_body) = http_request(uri, "POST", &path, session_id, Some(&body))?;
    if !(200..300).contains(&status) {
        return Err(format!("heartbeat failed (HTTP {status}): {resp_body}"));
    }
    #[derive(Deserialize)]
    struct HbResp {
        #[serde(default = "default_ttl")]
        ttl: u64,
    }
    Ok(serde_json::from_str::<HbResp>(&resp_body)
        .map(|r| r.ttl)
        .unwrap_or(60))
}

pub fn post_connect_addresses(
    uri: &RealmUri,
    room: &str,
    session_id: &str,
    nonce: &str,
    addresses: &[String],
) -> Result<(), String> {
    let body = serde_json::to_string(&AddressesPayload { addresses })
        .map_err(|e| format!("serialize connect reply body: {e}"))?;
    let path = format!("/v1/{room}/connects/{nonce}");
    let (status, resp_body) = http_request(uri, "POST", &path, session_id, Some(&body))?;
    if !(200..300).contains(&status) {
        return Err(format!(
            "connect reply failed (HTTP {status}): {resp_body}"
        ));
    }
    Ok(())
}

pub fn deregister(uri: &RealmUri, room: &str, session_id: &str) {
    let path = format!("/v1/{room}");
    let _ = http_request(uri, "DELETE", &path, session_id, None);
}

pub fn listen_events<F>(
    uri: &RealmUri,
    room: &str,
    session_id: &str,
    stop: &AtomicBool,
    mut on_event: F,
) -> Result<(), String>
where
    F: FnMut(SseEvent),
{
    let path = format!("/v1/{room}/events");
    if uri.tls {
        return listen_events_curl(uri, &path, session_id, stop, &mut on_event);
    }
    listen_events_http(uri, &path, session_id, stop, &mut on_event)
}

fn listen_events_http<F>(
    uri: &RealmUri,
    path: &str,
    bearer: &str,
    stop: &AtomicBool,
    on_event: &mut F,
) -> Result<(), String>
where
    F: FnMut(SseEvent),
{
    let addr = format!("{}:{}", uri.host, uri.port);
    let mut stream = TcpStream::connect(&addr)
        .map_err(|e| format!("SSE connect {addr} failed: {e}"))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));

    let req = format!(
        "GET {path} HTTP/1.1\r\nHost: {}\r\nAuthorization: Bearer {bearer}\r\nAccept: text/event-stream\r\nCache-Control: no-cache\r\nConnection: keep-alive\r\n\r\n",
        uri.host_header()
    );
    stream
        .write_all(req.as_bytes())
        .map_err(|e| format!("SSE write request failed: {e}"))?;
    stream.flush().map_err(|e| format!("SSE flush failed: {e}"))?;

    let mut reader = BufReader::new(stream);
    let mut status_line = String::new();
    reader
        .read_line(&mut status_line)
        .map_err(|e| format!("SSE read status failed: {e}"))?;
    let status = parse_status_code(&status_line)?;
    if !(200..300).contains(&status) {
        return Err(format!("SSE returned HTTP {status}: {}", status_line.trim()));
    }

    let mut chunked = false;
    loop {
        let mut line = String::new();
        let n = reader
            .read_line(&mut line)
            .map_err(|e| format!("SSE read header failed: {e}"))?;
        if n == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        let lower = line.to_ascii_lowercase();
        if lower.starts_with("transfer-encoding:") && lower.contains("chunked") {
            chunked = true;
        }
    }

    let mut current_event = String::new();
    let mut current_data = String::new();

    while !stop.load(Ordering::Relaxed) {
        let line_opt = if chunked {
            read_chunked_line(&mut reader, stop)?
        } else {
            read_plain_line(&mut reader, stop)?
        };
        let Some(line) = line_opt else {
            continue;
        };
        process_sse_line(&line, &mut current_event, &mut current_data, on_event);
    }

    Ok(())
}

fn read_plain_line(
    reader: &mut BufReader<TcpStream>,
    stop: &AtomicBool,
) -> Result<Option<String>, String> {
    let mut line = String::new();
    match reader.read_line(&mut line) {
        Ok(0) => Err("SSE stream closed by server".to_string()),
        Ok(_) => Ok(Some(line)),
        Err(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
            ) =>
        {
            if stop.load(Ordering::Relaxed) {
                Ok(None)
            } else {
                Ok(None)
            }
        }
        Err(e) => Err(format!("SSE read error: {e}")),
    }
}

fn read_chunked_line(
    reader: &mut BufReader<TcpStream>,
    stop: &AtomicBool,
) -> Result<Option<String>, String> {
    let mut size_line = String::new();
    match reader.read_line(&mut size_line) {
        Ok(0) => return Err("SSE chunked stream closed".to_string()),
        Ok(_) => {}
        Err(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
            ) =>
        {
            let _ = stop.load(Ordering::Relaxed);
            return Ok(None);
        }
        Err(e) => return Err(format!("SSE chunk size error: {e}")),
    }
    let hex_part = size_line.trim().split(';').next().unwrap_or("").trim();
    if hex_part.is_empty() {
        return Ok(None);
    }
    let len = usize::from_str_radix(hex_part, 16)
        .map_err(|_| format!("invalid SSE chunk size: {hex_part}"))?;
    if len == 0 {
        return Err("SSE chunked stream ended".to_string());
    }
    let mut data = vec![0u8; len];
    reader
        .read_exact(&mut data)
        .map_err(|e| format!("SSE chunk body error: {e}"))?;
    let mut crlf = String::new();
    let _ = reader.read_line(&mut crlf);
    Ok(Some(String::from_utf8_lossy(&data).into_owned()))
}

fn listen_events_curl<F>(
    uri: &RealmUri,
    path: &str,
    bearer: &str,
    stop: &AtomicBool,
    on_event: &mut F,
) -> Result<(), String>
where
    F: FnMut(SseEvent),
{
    let url = format!("{}{path}", uri.http_base());
    let mut child = Command::new("curl")
        .args([
            "-sS",
            "-N",
            "--no-buffer",
            "-H",
            &format!("Authorization: Bearer {bearer}"),
            "-H",
            "Accept: text/event-stream",
            &url,
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("failed to spawn curl for HTTPS SSE: {e}"))?;

    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill();
        return Err("curl stdout unavailable".to_string());
    };

    let reader = BufReader::new(stdout);
    let mut current_event = String::new();
    let mut current_data = String::new();

    for line_res in reader.lines() {
        if stop.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(());
        }
        match line_res {
            Ok(line) => {
                process_sse_line(&line, &mut current_event, &mut current_data, on_event);
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("HTTPS SSE read error: {e}"));
            }
        }
    }
    let _ = child.wait();
    Err("HTTPS SSE stream closed".to_string())
}

fn process_sse_line<F>(
    raw: &str,
    current_event: &mut String,
    current_data: &mut String,
    on_event: &mut F,
) where
    F: FnMut(SseEvent),
{
    let trimmed = raw.strip_suffix('\n').unwrap_or(raw);
    for part in trimmed.split('\n') {
        let line = part.trim_end_matches('\r');
        if line.is_empty() {
            if !current_event.is_empty() || !current_data.is_empty() {
                if current_event == "punch" {
                    if let Ok(evt) = serde_json::from_str::<PunchEvent>(current_data.trim()) {
                        on_event(SseEvent::Punch(evt));
                    }
                } else if current_event == "heartbeat_ack" {
                    on_event(SseEvent::HeartbeatAck);
                }
                current_event.clear();
                current_data.clear();
            }
            continue;
        }
        if line.starts_with(':') {
            continue;
        }
        if let Some(ev) = line.strip_prefix("event:") {
            *current_event = ev.trim().to_string();
        } else if let Some(d) = line.strip_prefix("data:") {
            if !current_data.is_empty() {
                current_data.push('\n');
            }
            current_data.push_str(d.trim());
        }
    }
}

fn http_request(
    uri: &RealmUri,
    method: &str,
    path: &str,
    bearer: &str,
    body: Option<&str>,
) -> Result<(u16, String), String> {
    if uri.tls {
        return http_request_curl(uri, method, path, bearer, body);
    }
    let addr = format!("{}:{}", uri.host, uri.port);
    let mut stream = TcpStream::connect(&addr)
        .map_err(|e| format!("HTTP connect {addr} failed: {e}"))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));

    let payload = body.unwrap_or("");
    let mut req = format!(
        "{method} {path} HTTP/1.1\r\nHost: {}\r\nAuthorization: Bearer {bearer}\r\nConnection: close\r\n",
        uri.host_header()
    );
    if body.is_some() {
        req.push_str("Content-Type: application/json\r\n");
        req.push_str(&format!("Content-Length: {}\r\n", payload.len()));
    }
    req.push_str("\r\n");
    req.push_str(payload);

    stream
        .write_all(req.as_bytes())
        .map_err(|e| format!("HTTP write failed: {e}"))?;
    stream.flush().map_err(|e| format!("HTTP flush failed: {e}"))?;

    let mut raw = Vec::new();
    stream
        .read_to_end(&mut raw)
        .map_err(|e| format!("HTTP read failed: {e}"))?;

    let text = String::from_utf8_lossy(&raw).into_owned();
    let (head, resp_body) = match text.split_once("\r\n\r\n") {
        Some((h, b)) => (h, b),
        None => return Err("malformed HTTP response".to_string()),
    };
    let status_line = head.lines().next().unwrap_or("");
    let status = parse_status_code(status_line)?;
    let decoded_body = if head.to_ascii_lowercase().contains("transfer-encoding: chunked") {
        decode_chunked_body(resp_body)
    } else {
        resp_body.to_string()
    };
    Ok((status, decoded_body))
}

fn http_request_curl(
    uri: &RealmUri,
    method: &str,
    path: &str,
    bearer: &str,
    body: Option<&str>,
) -> Result<(u16, String), String> {
    let url = format!("{}{path}", uri.http_base());
    let mut cmd = Command::new("curl");
    cmd.args([
        "-sS",
        "-X",
        method,
        "--max-time",
        "12",
        "-w",
        "\n%{http_code}",
        "-H",
        &format!("Authorization: Bearer {bearer}"),
    ]);
    if let Some(b) = body {
        cmd.args(["-H", "Content-Type: application/json", "-d", b]);
    }
    cmd.arg(&url);

    let output = cmd
        .output()
        .map_err(|e| format!("failed to invoke curl for HTTPS: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("curl failed: {}", stderr.trim()));
    }
    let out = String::from_utf8_lossy(&output.stdout).into_owned();
    let (resp_body, code_str) = match out.rsplit_once('\n') {
        Some((b, c)) => (b, c),
        None => ("", out.as_str()),
    };
    let status = code_str
        .trim()
        .parse::<u16>()
        .map_err(|_| format!("invalid HTTP status from curl: {code_str}"))?;
    Ok((status, resp_body.to_string()))
}

fn parse_status_code(status_line: &str) -> Result<u16, String> {
    let code_str = status_line
        .split_whitespace()
        .nth(1)
        .ok_or_else(|| format!("malformed HTTP status line: {status_line}"))?;
    code_str
        .parse::<u16>()
        .map_err(|_| format!("invalid HTTP status code: {code_str}"))
}

fn decode_chunked_body(raw: &str) -> String {
    let mut out = String::new();
    let mut rest = raw;
    while !rest.is_empty() {
        let Some((size_line, after)) = rest.split_once("\r\n") else {
            break;
        };
        let hex_part = size_line.trim().split(';').next().unwrap_or("").trim();
        let Ok(len) = usize::from_str_radix(hex_part, 16) else {
            break;
        };
        if len == 0 || after.len() < len {
            break;
        }
        out.push_str(&after[..len]);
        rest = after[len..].strip_prefix("\r\n").unwrap_or(&after[len..]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_realm_uri_variants() {
        let u1 = RealmUri::parse("realm://public@realm.hy2.io").expect("hy2 default");
        assert!(u1.tls);
        assert_eq!(u1.token, "public");
        assert_eq!(u1.host, "realm.hy2.io");
        assert_eq!(u1.port, 443);
        assert_eq!(u1.room, None);

        let u2 = RealmUri::parse("realm+http://secret@127.0.0.1:8080/akai-room1")
            .expect("local http");
        assert!(!u2.tls);
        assert_eq!(u2.token, "secret");
        assert_eq!(u2.host, "127.0.0.1");
        assert_eq!(u2.port, 8080);
        assert_eq!(u2.room.as_deref(), Some("akai-room1"));
        assert_eq!(
            u2.share_url("akai-room1", "abcd"),
            "realm+http://secret@127.0.0.1:8080/akai-room1?fp=abcd"
        );
    }
}

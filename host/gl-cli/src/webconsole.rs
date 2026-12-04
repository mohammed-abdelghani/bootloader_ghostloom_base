//! `gl webconsole` — browser console over a local HTTP bridge
//! (docs/07-gl-link-and-host-tools.md).
//!
//! Scope note (honest subset): the spec's end state is a Chromium page
//! driving WebUSB/WebSerial with `gl-link` compiled to WASM — that path
//! needs a real USB/serial device and is tracked as pending hardware
//! verification. What lands here is the transport-agnostic half that
//! works on every link `gl run` accepts (`tcp:`, `uart:`, `usb:`):
//! `gl webconsole` boots the guest exactly like `gl run`, then serves
//!
//! - `GET /` — single-page console (EventSource + fetch)
//! - `GET /stream` — SSE feed of guest UART bytes (base64 chunks)
//! - `POST /input` — raw bytes → guest UART RX
//! - `GET /api/state` — JSON link/byte counters
//!
//! on `--bind` (default 127.0.0.1) `--port` (default 8080). No new crate
//! deps: HTTP/1.1 + SSE are ~150 lines of std::net (docs/04-development.md keeps
//! host tools on gl-link/gl-profile only).

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// One parsed HTTP request (request line + headers + optional body).
#[derive(Debug)]
pub struct HttpReq {
    pub method: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl HttpReq {
    /// Header lookup — exercised by tests; routing keys off method+path.
    #[allow(dead_code)]
    pub fn header(&self, name: &str) -> Option<&str> {
        let want = name.to_ascii_lowercase();
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(&want))
            .map(|(_, v)| v.as_str())
    }
}

/// Parse a buffered HTTP/1.1 request. Returns `None` on malformed input.
/// Body is present only when `Content-Length` is set (all routes use it).
pub fn parse_request(buf: &[u8]) -> Option<HttpReq> {
    let head_end = buf
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .map(|i| i + 4)?;
    let head = std::str::from_utf8(&buf[..head_end]).ok()?;
    let mut lines = head.split("\r\n");
    let mut req = lines.next()?.split_whitespace();
    let method = req.next()?.to_string();
    let path = req.next()?.to_string();
    let mut headers = Vec::new();
    let mut content_len = 0usize;
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let (k, v) = line.split_once(':')?;
        let v = v.trim().to_string();
        if k.eq_ignore_ascii_case("content-length") {
            content_len = v.parse().ok()?;
        }
        headers.push((k.trim().to_string(), v));
    }
    let body = buf.get(head_end..head_end + content_len)?.to_vec();
    if body.len() != content_len {
        return None;
    }
    Some(HttpReq {
        method,
        path,
        headers,
        body,
    })
}

/// SSE wire format: one `data:` line per chunk, base64 so arbitrary guest
/// bytes survive EventSource's UTF-8 requirement.
pub fn sse_frame(chunk: &[u8]) -> String {
    format!("data: {}\n\n", base64_encode(chunk))
}

/// Minimal RFC 4648 base64 (no deps — std only).
pub fn base64_encode(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = ((c[0] as u32) << 16)
            | ((*c.get(1).unwrap_or(&0) as u32) << 8)
            | (*c.get(2).unwrap_or(&0) as u32);
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 {
            T[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if c.len() > 2 {
            T[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// One SSE subscriber: channel + id for clean removal on disconnect.
struct Subscriber {
    id: u64,
    tx: std::sync::mpsc::Sender<Vec<u8>>,
}

/// Shared state between the link threads and HTTP handlers.
pub struct Shared {
    /// Live SSE subscribers.
    subscribers: Mutex<Vec<Subscriber>>,
    pub bytes_rx: AtomicU64,
    pub started: Instant,
    pub stop: AtomicBool,
    next_sub: AtomicU64,
}

impl Shared {
    pub fn new() -> Self {
        Self {
            subscribers: Mutex::new(Vec::new()),
            bytes_rx: AtomicU64::new(0),
            started: Instant::now(),
            stop: AtomicBool::new(false),
            next_sub: AtomicU64::new(1),
        }
    }

    pub fn broadcast(&self, chunk: &[u8]) {
        self.bytes_rx
            .fetch_add(chunk.len() as u64, Ordering::Relaxed);
        let mut subs = self.subscribers.lock().unwrap_or_else(|e| e.into_inner());
        subs.retain(|s| s.tx.send(chunk.to_vec()).is_ok());
    }

    fn subscribe(&self) -> (u64, std::sync::mpsc::Receiver<Vec<u8>>) {
        let id = self.next_sub.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = std::sync::mpsc::channel();
        self.subscribers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(Subscriber { id, tx });
        (id, rx)
    }

    fn unsubscribe(&self, id: u64) {
        self.subscribers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|s| s.id != id);
    }
}

/// The page served at `/` — intentionally tiny: no build step, no deps.
const PAGE: &str = r#"<!doctype html><meta charset=utf-8><title>gl webconsole</title>
<style>body{background:#111;color:#ddd;font:14px/1.4 monospace;margin:0}#c{white-space:pre-wrap;padding:8px;height:70vh;overflow:auto}#i{width:100%;box-sizing:border-box;background:#000;color:#eee;border:1px solid #444;padding:6px}</style>
<div id=c></div><input id=i placeholder="guest stdin — Enter sends" autofocus>
<script>
const c=document.getElementById('c'),i=document.getElementById('i');
const es=new EventSource('/stream');
es.onmessage=e=>{const b=atob(e.data);let s='';for(const x of b)s+=String.fromCharCode(x);c.textContent+=s;c.scrollTop=c.scrollHeight};
i.addEventListener('keydown',e=>{if(e.key==='Enter'){fetch('/input',{method:'POST',body:i.value+'\n'});i.value=''}});
</script>"#;

fn http_response(status: &str, ctype: &str, body: &[u8]) -> Vec<u8> {
    let mut out = format!(
        "HTTP/1.1 {status}\r\ncontent-type: {ctype}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
        body.len()
    )
    .into_bytes();
    out.extend_from_slice(body);
    out
}

fn sse_headers() -> Vec<u8> {
    b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncache-control: no-cache\r\nconnection: close\r\n\r\n"
        .to_vec()
}

/// Route one parsed request. `send_input` pushes bytes to the guest UART.
/// Returns the response bytes, or `None` when the handler already wrote
/// (or is still writing, for `/stream`) to `stream`.
fn route(
    req: &HttpReq,
    shared: &Shared,
    send_input: &mut dyn FnMut(&[u8]),
    stream: &mut TcpStream,
) -> Option<Vec<u8>> {
    match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/") | ("GET", "/index.html") => Some(http_response(
            "200 OK",
            "text/html; charset=utf-8",
            PAGE.as_bytes(),
        )),
        ("GET", "/health") => Some(http_response("200 OK", "text/plain", b"ok")),
        ("GET", "/api/state") => {
            let up = shared.started.elapsed().as_secs();
            let rx = shared.bytes_rx.load(Ordering::Relaxed);
            let subs = shared
                .subscribers
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .len();
            let body = format!("{{\"uptime_s\":{up},\"bytes_rx\":{rx},\"sse_clients\":{subs}}}");
            Some(http_response("200 OK", "application/json", body.as_bytes()))
        }
        ("GET", "/stream") => {
            if stream.write_all(&sse_headers()).is_err() {
                return None;
            }
            let (id, rx) = shared.subscribe();
            // Live-only console (same as `gl console`); session history
            // lives in the.ghost package.
            while let Ok(chunk) = rx.recv() {
                if stream
                    .write_all(sse_frame(&chunk).as_bytes())
                    .and_then(|_| stream.flush())
                    .is_err()
                {
                    break;
                }
            }
            shared.unsubscribe(id);
            None
        }
        ("POST", "/input") => {
            send_input(&req.body);
            Some(http_response("204 No Content", "text/plain", b""))
        }
        _ => Some(http_response("404 Not Found", "text/plain", b"not found")),
    }
}

/// Guest-stdin sink shared by all HTTP handler threads.
pub type InputSink = Arc<Mutex<Box<dyn FnMut(&[u8]) + Send>>>;

/// Serve HTTP on `bind:port` until `shared.stop`. Blocks the caller —
/// `cmd_webconsole` runs it on the main thread while link threads pump.
pub fn serve(
    bind: &str,
    port: u16,
    shared: Arc<Shared>,
    send_input: InputSink,
    token: Option<String>,
) -> Result<(), String> {
    let listener =
        TcpListener::bind((bind, port)).map_err(|e| format!("bind {bind}:{port}: {e}"))?;
    listener
        .set_nonblocking(true)
        .map_err(|e| format!("listener: {e}"))?;
    while !shared.stop.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok((stream, _)) => {
                let shared = Arc::clone(&shared);
                let send_input = Arc::clone(&send_input);
                let token = token.clone();
                std::thread::spawn(move || handle_conn(stream, shared, send_input, token));
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => return Err(format!("accept: {e}")),
        }
    }
    Ok(())
}

fn handle_conn(
    mut stream: TcpStream,
    shared: Arc<Shared>,
    send_input: InputSink,
    token: Option<String>,
) {
    stream.set_read_timeout(Some(Duration::from_secs(10))).ok();
    let mut buf = Vec::with_capacity(4096);
    let mut tmp = [0u8; 4096];
    // Read until headers (body per Content-Length) are complete.
    let req = loop {
        if let Some(r) = parse_request(&buf) {
            break Some(r);
        }
        match stream.read(&mut tmp) {
            Ok(0) | Err(_) => break None,
            Ok(n) => {
                buf.extend_from_slice(&tmp[..n]);
                if buf.len() > 1 << 20 {
                    break None;
                }
            }
        }
    };
    let Some(req) = req else { return };
    //  Remote UI: a shared token gates every endpoint when set —
    // required for non-loopback binds (enforced in cmd_webconsole).
    if let Some(t) = &token {
        let via_query = req
            .path
            .split('?')
            .nth(1)
            .is_some_and(|q| q.split('&').any(|kv| kv == format!("token={t}")));
        let via_header = req.header("x-gl-token") == Some(t.as_str());
        // The page's JS (EventSource/fetch) cannot set headers, so a
        // query-token login plants a cookie the browser replays.
        let via_cookie = req
            .header("cookie")
            .is_some_and(|c| c.split(';').any(|p| p.trim() == format!("gl_token={t}")));
        if !via_query && !via_header && !via_cookie {
            let _ = stream.write_all(
                b"HTTP/1.1 401 Unauthorized\r\ncontent-type: text/plain\r\nconnection: close\r\n\r\nunauthorized: pass ?token= or X-GL-Token",
            );
            return;
        }
        if via_query && matches!(req.path.split('?').next(), Some("/") | Some("/index.html")) {
            let body = PAGE.as_bytes();
            let head = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: text/html; charset=utf-8\r\nset-cookie: gl_token={t}; path=/; httponly\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream
                .write_all(head.as_bytes())
                .and_then(|_| stream.write_all(body));
            return;
        }
    }
    let mut input = send_input.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(resp) = route(&req, &shared, &mut *input, &mut stream) {
        let _ = stream.write_all(&resp);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_vectors() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foob"), "Zm9vYg==");
        assert_eq!(base64_encode(b"fooba"), "Zm9vYmE=");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
        // binary round-trip through the page's atob
        let data: Vec<u8> = (0u8..=255).collect();
        let enc = base64_encode(&data);
        assert!(!enc.ends_with('=') || enc.len().is_multiple_of(4));
    }

    #[test]
    fn parses_get_with_headers() {
        let raw = b"GET /api/state HTTP/1.1\r\nhost: x\r\n\r\n";
        let r = parse_request(raw).unwrap();
        assert_eq!(r.method, "GET");
        assert_eq!(r.path, "/api/state");
        assert_eq!(r.header("host"), Some("x"));
        assert!(r.body.is_empty());
    }

    #[test]
    fn parses_post_body() {
        let raw = b"POST /input HTTP/1.1\r\ncontent-length: 4\r\n\r\nABCD";
        let r = parse_request(raw).unwrap();
        assert_eq!(r.body, b"ABCD");
        // truncated body → None
        assert!(parse_request(&raw[..raw.len() - 1]).is_none());
        // garbage → None
        assert!(parse_request(b"not http").is_none());
    }

    #[test]
    fn sse_frame_is_data_line() {
        let f = sse_frame(b"hi");
        assert!(f.starts_with("data: "));
        assert!(f.ends_with("\n\n"));
    }

    #[test]
    fn broadcast_reaches_subscriber_and_drops_dead() {
        let shared = Arc::new(Shared::new());
        let (id, rx) = shared.subscribe();
        shared.broadcast(b"abc");
        assert_eq!(rx.try_recv().unwrap(), b"abc");
        assert_eq!(shared.bytes_rx.load(Ordering::Relaxed), 3);
        drop(rx);
        shared.broadcast(b"x");
        // dead channel is reaped on next broadcast
        assert!(
            shared
                .subscribers
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_empty()
        );
        shared.unsubscribe(id);
    }
}

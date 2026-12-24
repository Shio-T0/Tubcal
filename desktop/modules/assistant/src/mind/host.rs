//! Ollama's own API, over a plain connection to this computer. It's a small client
//! of our own so that a question can be let go of at once: closing the connection
//! is what tells Ollama to stop.

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Lets go of what's being waited for, from another thread.
#[derive(Default)]
pub struct Stop {
    on: AtomicBool,
    line: Mutex<Option<TcpStream>>,
}

impl Stop {
    pub fn stop(&self) {
        self.on.store(true, Ordering::Relaxed);
        if let Some(l) = self.line.lock().ok().and_then(|mut l| l.take()) {
            let _ = l.shutdown(Shutdown::Both);
        }
    }
    pub fn stopped(&self) -> bool {
        self.on.load(Ordering::Relaxed)
    }
    fn holds(&self, l: Option<TcpStream>) {
        if let Ok(mut h) = self.line.lock() {
            *h = l;
        }
    }
}

/// Where Ollama is: always on this computer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Host(pub SocketAddr);

pub const AWAY: &str = "Ollama doesn't answer.";

/// The computer's own Ollama: the usual place, or where OLLAMA_HOST says if that's
/// this computer too.
pub fn system() -> Host {
    let usual = SocketAddr::from(([127, 0, 0, 1], 11434));
    let set = std::env::var("OLLAMA_HOST").unwrap_or_default();
    let set = set.trim().trim_start_matches("http://").trim_end_matches('/');
    let (name, port) = match set.rsplit_once(':') {
        Some((n, p)) if p.parse::<u16>().is_ok() => (n, p.parse().unwrap_or(11434)),
        _ => (set, 11434),
    };
    if matches!(name, "" | "0.0.0.0" | "[::]" | "localhost") {
        return Host(SocketAddr::from(([127, 0, 0, 1], port)));
    }
    Host((name.trim_matches(['[', ']']), port).to_socket_addrs().ok().and_then(|mut a| a.find(|a| a.ip().is_loopback())).unwrap_or(usual))
}

impl Host {
    /// Asks, and gives each line of the answer to `line`; false ends it. `wait`:
    /// how long it may be silent.
    fn ask(&self, method: &str, path: &str, body: Option<&Value>, wait: Duration, stop: Option<&Stop>, line: &mut dyn FnMut(Value) -> bool) -> Result<(), String> {
        let gone = |_| AWAY.to_string();
        let s = TcpStream::connect_timeout(&self.0, Duration::from_secs(2)).map_err(gone)?;
        let _ = s.set_nodelay(true);
        s.set_read_timeout(Some(wait)).map_err(gone)?;
        s.set_write_timeout(Some(Duration::from_secs(20))).map_err(gone)?;
        if let Some(stop) = stop {
            stop.holds(s.try_clone().ok());
            if stop.stopped() {
                return Ok(());
            }
        }
        let body = body.map(Value::to_string).unwrap_or_default();
        let head = format!("{method} {path} HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", self.0, body.len());
        let mut w = &s;
        w.write_all(head.as_bytes()).and_then(|()| w.write_all(body.as_bytes())).map_err(gone)?;
        let mut r = BufReader::new(&s);
        let mut first = String::new();
        r.read_line(&mut first).map_err(gone)?;
        let status: u16 = first.split(' ').nth(1).and_then(|n| n.parse().ok()).ok_or(AWAY)?;
        let (mut chunked, mut long) = (false, None);
        loop {
            let mut h = String::new();
            if r.read_line(&mut h).map_err(gone)? == 0 || h.trim().is_empty() {
                break;
            }
            let h = h.to_ascii_lowercase();
            chunked |= h.starts_with("transfer-encoding:") && h.contains("chunked");
            if let Some(n) = h.strip_prefix("content-length:") {
                long = n.trim().parse::<u64>().ok();
            }
        }
        let mut body: Box<dyn BufRead + '_> = match (chunked, long) {
            (true, _) => Box::new(BufReader::new(Chunks { from: r, left: 0, done: false })),
            (_, Some(n)) => Box::new(r.take(n)),
            _ => Box::new(r),
        };
        if status != 200 {
            let mut text = String::new();
            let _ = body.take(4096).read_to_string(&mut text);
            let said = serde_json::from_str::<Value>(&text).ok().and_then(|v| v["error"].as_str().map(str::to_string)).unwrap_or(text);
            return Err(if said.trim().is_empty() { format!("Ollama answered {status}.") } else { format!("Ollama: {}", said.trim()) });
        }
        let mut text = Vec::new();
        loop {
            text.clear();
            let n = match body.read_until(b'\n', &mut text) {
                Ok(n) => n,
                Err(_) if stop.is_some_and(Stop::stopped) => return Ok(()),
                Err(_) => return Err("Ollama stopped in the middle of its answer.".into()),
            };
            if n == 0 {
                return Ok(());
            }
            if text.trim_ascii().is_empty() {
                continue;
            }
            let v: Value = serde_json::from_slice(&text).map_err(|_| "Ollama's answer can't be read.")?;
            if let Some(e) = v["error"].as_str() {
                return Err(format!("Ollama: {e}"));
            }
            if !line(v) {
                return Ok(());
            }
        }
    }

    fn one(&self, method: &str, path: &str, body: Option<&Value>, wait: u64) -> Result<Value, String> {
        let mut got = Value::Null;
        self.ask(method, path, body, Duration::from_secs(wait), None, &mut |v| {
            got = v;
            true
        })?;
        Ok(got)
    }

    pub fn version(&self) -> Result<String, String> {
        Ok(self.one("GET", "/api/version", None, 3)?["version"].as_str().unwrap_or_default().to_string())
    }

    /// The models it has.
    pub fn models(&self) -> Result<Vec<Model>, String> {
        let all = self.one("GET", "/api/tags", None, 10)?;
        let mut out = Vec::new();
        for m in all["models"].as_array().into_iter().flatten() {
            let Some(name) = m["name"].as_str() else { continue };
            // one that runs on Ollama's servers isn't on this computer
            if m["remote_host"].as_str().is_some_and(|h| !h.is_empty()) || name.ends_with("cloud") {
                continue;
            }
            let about = self.one("POST", "/api/show", Some(&json!({ "model": name })), 10).unwrap_or_default();
            let can = |what: &str| about["capabilities"].as_array().is_some_and(|c| c.iter().any(|x| x == what));
            if !can("completion") {
                continue;
            }
            let most = about["model_info"].as_object().and_then(|i| i.iter().find(|(k, _)| k.ends_with(".context_length")).and_then(|(_, v)| v.as_u64())).unwrap_or(8192);
            out.push(Model {
                name: name.to_string(),
                size: m["size"].as_u64().unwrap_or(0),
                tools: can("tools"),
                thinks: can("thinking"),
                reach: most,
            });
        }
        Ok(out)
    }

    /// Brings a model into memory, ahead of the first question.
    pub fn warm(&self, model: &str, reach: u64) {
        let _ = self.one("POST", "/api/chat", Some(&json!({ "model": model, "messages": [], "keep_alive": KEEP, "options": { "num_ctx": reach } })), 120);
    }

    pub fn chat(&self, body: &Value, stop: &Stop, line: &mut dyn FnMut(Value) -> bool) -> Result<(), String> {
        // a big model on a slow computer reads for a while before the first word
        self.ask("POST", "/api/chat", Some(body), Duration::from_secs(300), Some(stop), line)
    }

    /// Downloads a model. `told`: bytes here, of how many.
    pub fn pull(&self, model: &str, stop: &Stop, told: &dyn Fn(u64, u64)) -> Result<(), String> {
        let mut parts: Vec<(String, u64, u64)> = Vec::new();
        let mut whole = false;
        self.ask("POST", "/api/pull", Some(&json!({ "model": model, "stream": true })), Duration::from_secs(120), Some(stop), &mut |v| {
            whole |= v["status"] == "success";
            if let (Some(d), Some(all)) = (v["digest"].as_str(), v["total"].as_u64()) {
                let here = v["completed"].as_u64().unwrap_or(0);
                match parts.iter_mut().find(|p| p.0 == d) {
                    Some(p) => p.1 = here,
                    None => parts.push((d.to_string(), here, all)),
                }
                told(parts.iter().map(|p| p.1).sum(), parts.iter().map(|p| p.2).sum());
            }
            !stop.stopped()
        })?;
        if stop.stopped() {
            return Err(crate::fetch::STOPPED.into());
        }
        if whole { Ok(()) } else { Err("The model's download broke off. What's here is kept: try again.".into()) }
    }

    pub fn delete(&self, model: &str) -> Result<(), String> {
        self.one("DELETE", "/api/delete", Some(&json!({ "model": model })), 20).map(|_| ())
    }
}

/// How long a model stays in memory after the last question.
pub const KEEP: &str = "10m";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Model {
    pub name: String,
    pub size: u64,
    /// It can ask for something to be looked up.
    pub tools: bool,
    pub thinks: bool,
    /// How much it can have before it, in tokens.
    pub reach: u64,
}

/// A body that comes in pieces, each with its length first.
struct Chunks<R> {
    from: R,
    left: u64,
    done: bool,
}

impl<R: BufRead> Read for Chunks<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.done {
            return Ok(0);
        }
        if self.left == 0 {
            let mut l = String::new();
            self.from.read_line(&mut l)?;
            if l.trim().is_empty() {
                // the end of the piece before
                l.clear();
                self.from.read_line(&mut l)?;
            }
            let n = u64::from_str_radix(l.trim().split(';').next().unwrap_or(""), 16).map_err(|_| std::io::Error::other("a piece without a length"))?;
            if n == 0 {
                self.done = true;
                return Ok(0);
            }
            self.left = n;
        }
        let most = buf.len().min(self.left as usize);
        let n = self.from.read(&mut buf[..most])?;
        if n == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        self.left -= n as u64;
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn serve(answer: &'static str) -> Host {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = l.local_addr().unwrap();
        std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut b = [0; 2048];
            let _ = s.read(&mut b);
            let _ = s.write_all(answer.as_bytes());
            std::thread::sleep(Duration::from_millis(300));
        });
        Host(at)
    }

    #[test]
    fn an_answer_in_pieces_comes_line_by_line() {
        let h = serve("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n8\r\n{\"a\":1}\n\r\n5\r\n{\"a\":\r\n3\r\n2}\n\r\n0\r\n\r\n");
        let mut got = Vec::new();
        h.ask("GET", "/", None, Duration::from_secs(2), None, &mut |v| {
            got.push(v["a"].as_i64().unwrap());
            true
        })
        .unwrap();
        assert_eq!(got, [1, 2]);
        let h = serve("HTTP/1.1 404 Not Found\r\nContent-Length: 27\r\n\r\n{\"error\":\"model not found\"}");
        assert_eq!(h.one("GET", "/", None, 2).unwrap_err(), "Ollama: model not found");
        let h = Host(SocketAddr::from(([127, 0, 0, 1], 1)));
        assert_eq!(h.version().unwrap_err(), AWAY);
    }

    #[test]
    fn a_question_can_be_let_go_of() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let h = Host(l.local_addr().unwrap());
        let stop = std::sync::Arc::new(Stop::default());
        let s = stop.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(80));
            s.stop();
        });
        let t = std::time::Instant::now();
        // it never answers
        let _ = h.chat(&json!({}), &stop, &mut |_| true);
        assert!(t.elapsed() < Duration::from_secs(2) && stop.stopped());
    }
}

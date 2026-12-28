//! What goes over a line: messages with their length before them, words (JSON) or
//! bytes (sound, a tunnel). A line begins with what's asked, and either side ends it.

use iroh::endpoint::{Connection, RecvStream, SendStream};
use serde_json::Value;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// The longest message taken from the other side.
pub const MOST: usize = 8 * 1024 * 1024;
const WORDS: u8 = 1;
const BYTES: u8 = 2;

#[derive(Debug, PartialEq)]
pub enum Msg {
    Words(Value),
    Bytes(Vec<u8>),
}

pub struct Line {
    pub tx: Sender,
    pub rx: Receiver,
}

pub struct Sender {
    out: SendStream,
    proof: Option<Proof>,
}
pub struct Receiver(pub(crate) RecvStream);

/// A computer that's switched off says no goodbye, and its connection seems alive for
/// half a minute more. One that's there confirms what it's sent within a round trip,
/// however long its answer takes: where nothing at all comes back, every line of that
/// connection ends, and the next one goes over a new connection.
struct Proof {
    conn: Connection,
    since: Arc<Mutex<Since>>,
}

/// Since when something was said and nothing was heard: the time, and how much had
/// been heard by then.
#[derive(Default)]
struct Since {
    said: Option<(Instant, u64)>,
    watched: bool,
}

/// Long for a round trip. With less, a phone that changes its network would hang up.
const ROUND: Duration = Duration::from_secs(4);

fn heard(conn: &Connection) -> u64 {
    conn.stats().udp_rx.datagrams
}

impl Proof {
    /// Something is about to be said.
    fn ask(&self) {
        let now = heard(&self.conn);
        let mut s = self.since.lock().unwrap();
        if s.said.is_none_or(|(_, then)| then != now) {
            s.said = Some((Instant::now(), now));
        }
        if std::mem::replace(&mut s.watched, true) {
            return;
        }
        drop(s);
        let (conn, since) = (self.conn.clone(), self.since.clone());
        tokio::spawn(async move {
            loop {
                let till = {
                    let mut s = since.lock().unwrap();
                    match s.said.filter(|(_, then)| *then == heard(&conn)) {
                        Some((at, _)) => at + ROUND,
                        None => {
                            s.watched = false;
                            return;
                        }
                    }
                };
                if till <= Instant::now() {
                    return conn.close(0u32.into(), b"silence");
                }
                tokio::time::sleep_until(till.into()).await;
            }
        });
    }
}

impl Sender {
    pub(crate) fn new(out: SendStream) -> Sender {
        Sender { out, proof: None }
    }

    /// One that notices when the other side is gone.
    pub(crate) fn proved(out: SendStream, conn: &Connection) -> Sender {
        Sender { out, proof: Some(Proof { conn: conn.clone(), since: Default::default() }) }
    }

    pub async fn say(&mut self, v: &Value) -> Result<(), String> {
        let b = serde_json::to_vec(v).map_err(|e| e.to_string())?;
        self.put(WORDS, &b).await
    }

    pub async fn bytes(&mut self, b: &[u8]) -> Result<(), String> {
        self.put(BYTES, b).await
    }

    async fn put(&mut self, kind: u8, b: &[u8]) -> Result<(), String> {
        if b.len() > MOST {
            return Err("That’s too much for one message.".into());
        }
        let mut head = [kind; 5];
        head[1..].copy_from_slice(&(b.len() as u32).to_be_bytes());
        if let Some(p) = &self.proof {
            p.ask();
        }
        self.out.write_all(&head).await.map_err(gone)?;
        self.out.write_all(b).await.map_err(gone)
    }

    /// Nothing more comes from here. What was said still arrives.
    pub fn end(&mut self) {
        let _ = self.out.finish();
    }
}

impl Receiver {
    /// The next message; `None` when the other side has ended.
    pub async fn next(&mut self) -> Result<Option<Msg>, String> {
        let kind = match self.0.read_u8().await {
            Ok(k) => k,
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
            Err(e) => return Err(gone(e)),
        };
        let long = self.0.read_u32().await.map_err(gone)? as usize;
        if long > MOST {
            return Err("The other side sent too much at once.".into());
        }
        // grows as it comes: a length alone takes no memory
        let mut b = Vec::with_capacity(long.min(64 * 1024));
        (&mut self.0).take(long as u64).read_to_end(&mut b).await.map_err(gone)?;
        if b.len() < long {
            return Err(gone("cut off"));
        }
        match kind {
            WORDS => serde_json::from_slice(&b).map(|v| Some(Msg::Words(v))).map_err(|_| "The other side sent something that can’t be read.".into()),
            BYTES => Ok(Some(Msg::Bytes(b))),
            // from a newer Tubcal: passed over
            _ => Ok(Some(Msg::Words(Value::Null))),
        }
    }

    /// The next words; bytes in between are passed over.
    pub async fn words(&mut self) -> Result<Value, String> {
        loop {
            match self.next().await? {
                Some(Msg::Words(v)) => return Ok(v),
                Some(Msg::Bytes(_)) => {}
                None => return Err(gone("ended")),
            }
        }
    }
}

impl Line {
    /// One question, one answer. An answer with `error` is one.
    pub async fn ask(&mut self, v: &Value) -> Result<Value, String> {
        self.tx.say(v).await?;
        let back = self.rx.words().await?;
        match back["error"].as_str() {
            Some(e) => Err(e.into()),
            None => Ok(back),
        }
    }

    /// Bytes both ways between the line and a program on this device, until one ends.
    pub async fn tunnel(self, tcp: tokio::net::TcpStream) {
        let (mut from, mut to) = tcp.into_split();
        let (mut tx, mut rx) = (self.tx.out, self.rx.0);
        tokio::join!(
            async {
                let _ = tokio::io::copy(&mut from, &mut tx).await;
                let _ = tx.finish();
            },
            async {
                let _ = tokio::io::copy(&mut rx, &mut to).await;
                let _ = to.shutdown().await;
            }
        );
    }
}

fn gone(e: impl std::fmt::Display) -> String {
    format!("The link broke off ({e}).")
}

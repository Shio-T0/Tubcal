//! The phone's side: it knocks once with the code, and from then on calls the
//! computer it knows.

use crate::wire::{Line, Receiver, Sender};
use crate::{DOOR, LINK, Reach, VERSION, bind, code, plain};
use iroh::endpoint::{Connection, ConnectionError};
use iroh::{Endpoint, EndpointAddr, EndpointId, SecretKey};
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::time::Duration;
use tokio::sync::Mutex;
use tokio::time::timeout;

const HURRY: Duration = Duration::from_secs(20);

/// The computer, as it said itself.
#[derive(Debug)]
pub struct Computer {
    pub id: String,
    pub name: String,
}

/// Why there's no line.
#[derive(Clone, Debug, PartialEq)]
pub enum Away {
    /// It doesn't answer: off, asleep, or Tubcal isn't open there.
    Silent,
    /// It let this phone go.
    Stranger,
    Trouble(String),
}

impl std::fmt::Display for Away {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Away::Silent => f.write_str("The computer doesn’t answer. Tubcal has to be open on it. If it is, this phone may have been unlinked there."),
            Away::Stranger => f.write_str("The computer doesn’t know this phone any more. Link them again."),
            Away::Trouble(e) => f.write_str(e),
        }
    }
}

/// Knocks at the code's door. `at`: where it is, if that's known (tests).
pub async fn knock(given: &str, me: &SecretKey, name: &str, reach: Reach, at: &[SocketAddr]) -> Result<Computer, String> {
    let door = code::door(given).public();
    let end = bind(me.clone(), DOOR, reach).await?;
    let res = timeout(Duration::from_secs(40), async {
        let conn = end.connect(place(door, at), DOOR).await.map_err(|_| NOBODY.to_string())?;
        let (tx, rx) = conn.open_bi().await.map_err(|_| NOBODY.to_string())?;
        let mut line = Line { tx: Sender::new(tx), rx: Receiver(rx) };
        let back = line.ask(&json!({ "v": VERSION, "name": name, "proof": code::proof(given, &me.public(), &door) })).await.map_err(|_| NOBODY.to_string())?;
        let id: EndpointId = back["id"].as_str().and_then(|s| s.parse().ok()).ok_or(NOBODY)?;
        if back["proof"].as_str() != Some(code::proof(given, &id, &door).as_str()) {
            return Err(NOBODY.into());
        }
        line.tx.say(&json!({ "kept": true })).await?;
        line.tx.end();
        let _ = timeout(Duration::from_secs(5), conn.closed()).await;
        Ok(Computer { id: id.to_string(), name: plain(back["name"].as_str().unwrap_or("")) })
    })
    .await
    .unwrap_or_else(|_| Err(NOBODY.into()));
    end.close().await;
    res
}

const NOBODY: &str = "No computer answers to that code. It’s good for ten minutes, while Tubcal on the computer shows it.";

fn place(id: EndpointId, at: &[SocketAddr]) -> EndpointAddr {
    at.iter().fold(EndpointAddr::new(id), |a, s| a.with_ip_addr(*s))
}

/// The line to the computer, opened when something is asked and kept for the next.
pub struct Caller {
    key: SecretKey,
    who: EndpointId,
    reach: Reach,
    now: Mutex<(Option<Endpoint>, Option<Connection>)>,
}

impl Caller {
    pub fn new(key: SecretKey, who: &str, reach: Reach) -> Option<Caller> {
        Some(Caller { key, who: who.parse().ok()?, reach, now: Mutex::new((None, None)) })
    }

    /// Asks something and waits for the first answer; the line is there for more. An
    /// answer with `error` is one (`Away::Trouble`). `at`: where the computer was last
    /// seen, which finds it at home without the internet. What's asked may arrive
    /// twice: a connection that died unseen shows itself only when it's used.
    pub async fn ask(&self, ask: &Value, at: &[SocketAddr], patience: Duration) -> Result<(Line, Value), Away> {
        let mut again = true;
        loop {
            let conn = self.connect(at).await?;
            let got = timeout(patience, async {
                let (tx, rx) = conn.open_bi().await.map_err(|e| e.to_string())?;
                let mut line = Line { tx: Sender::proved(tx, &conn), rx: Receiver(rx) };
                line.tx.say(ask).await?;
                let back = line.rx.words().await?;
                Ok::<_, String>((line, back))
            })
            .await;
            match got {
                Ok(Ok((_, back))) if back["error"].is_string() => return Err(Away::Trouble(back["error"].as_str().unwrap_or("").into())),
                Ok(Ok(x)) => return Ok(x),
                Ok(Err(_)) => {}
                // it's there, and slow
                Err(_) if conn.close_reason().is_none() => return Err(Away::Trouble("The computer takes too long to answer.".into())),
                Err(_) => {}
            }
            // a goodbye can be a moment behind
            let _ = timeout(Duration::from_millis(300), conn.closed()).await;
            if conn.close_reason().is_some_and(|e| why(&e) == Away::Stranger) {
                return Err(Away::Stranger);
            }
            conn.close(0u32.into(), b"again");
            if !std::mem::take(&mut again) {
                return Err(Away::Silent);
            }
        }
    }

    async fn connect(&self, at: &[SocketAddr]) -> Result<Connection, Away> {
        // whoever asks meanwhile waits for the same one
        let mut now = self.now.lock().await;
        if let Some(c) = &now.1 {
            match c.close_reason() {
                None => return Ok(c.clone()),
                // it let this phone go, and with its last phone it stops listening:
                // nobody would be there to say so
                Some(e) if why(&e) == Away::Stranger => return Err(Away::Stranger),
                Some(_) => {}
            }
        }
        let end = match now.0.as_ref().filter(|e| !e.is_closed()) {
            Some(e) => e.clone(),
            None => {
                let e = bind(self.key.clone(), LINK, self.reach).await.map_err(Away::Trouble)?;
                now.0 = Some(e.clone());
                e
            }
        };
        let conn = match timeout(HURRY, end.connect(place(self.who, at), LINK)).await {
            Ok(Ok(c)) => c,
            _ => return Err(Away::Silent),
        };
        now.1 = Some(conn.clone());
        Ok(conn)
    }

    /// Where the computer is, to find it by the next time, and whether the way
    /// there is a direct one.
    pub async fn seen(&self) -> (Vec<SocketAddr>, bool) {
        let now = self.now.lock().await;
        let Some(c) = &now.1 else { return Default::default() };
        let mut at = vec![];
        let mut direct = false;
        for p in c.paths().iter() {
            if let iroh::TransportAddr::Ip(a) = p.remote_addr() {
                at.push(*a);
                direct |= p.is_selected();
            }
        }
        (at, direct)
    }

    /// The network under the phone is another one.
    pub async fn moved(&self) {
        if let Some(e) = self.now.lock().await.0.clone() {
            e.network_change().await;
        }
    }

    /// Hangs up. The next line opens it again.
    pub async fn close(&self) {
        let (end, conn) = std::mem::take(&mut *self.now.lock().await);
        if let Some(c) = conn {
            c.close(0u32.into(), b"bye");
        }
        if let Some(e) = end {
            e.close().await;
        }
    }
}

fn why(e: &ConnectionError) -> Away {
    match e {
        ConnectionError::ApplicationClosed(c) if c.error_code == 1u32.into() => Away::Stranger,
        _ => Away::Silent,
    }
}

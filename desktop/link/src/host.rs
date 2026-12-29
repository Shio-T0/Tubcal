//! The computer's side: it waits for the phones it knows, and for a few minutes at a
//! time behind a code's door for one it doesn't.

use crate::wire::{Line, Receiver, Sender};
use crate::{DOOR, LINK, Reach, VERSION, bind, code, plain};
use iroh::endpoint::Connection;
use iroh::{Endpoint, SecretKey};
use serde_json::{Value, json};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::{sleep, timeout};

const HURRY: Duration = Duration::from_secs(20);

pub type Task = Pin<Box<dyn Future<Output = ()> + Send>>;

/// What the computer does with a phone it knows.
pub trait Host: Send + Sync + 'static {
    fn knows(&self, phone: &str) -> bool;
    /// A phone came, or the last of its connections went.
    fn here(&self, phone: &str, conn: Option<Connection>);
    /// It asked something (`what`), and the line is for the answer.
    fn serve(&self, phone: String, ask: Value, line: Line) -> Task;
}

/// Our end, listening. It goes on until the task is dropped or the endpoint closed.
pub async fn listen(key: SecretKey, reach: Reach, host: Arc<dyn Host>, up: impl FnOnce(Endpoint)) {
    let mut wait = 5;
    let end = loop {
        match bind(key.clone(), LINK, reach).await {
            Ok(e) => break e,
            Err(e) => {
                eprintln!("tubcal: phone: {e}");
                sleep(Duration::from_secs(wait)).await;
                wait = (wait * 2).min(120);
            }
        }
    };
    up(end.clone());
    while let Some(call) = end.accept().await {
        let host = host.clone();
        tokio::spawn(async move {
            let Ok(Some(conn)) = timeout(HURRY, async { call.accept().ok()?.await.ok() }).await else { return };
            let who = conn.remote_id().to_string();
            if !host.knows(&who) {
                conn.close(1u32.into(), b"who are you");
                return;
            }
            host.here(&who, Some(conn.clone()));
            while let Ok((tx, rx)) = conn.accept_bi().await {
                // it may have been let go meanwhile
                if !host.knows(&who) {
                    conn.close(1u32.into(), b"who are you");
                    break;
                }
                let (host, who) = (host.clone(), who.clone());
                tokio::spawn(async move {
                    let mut line = Line { tx: Sender::new(tx), rx: Receiver(rx) };
                    if let Ok(Ok(ask)) = timeout(HURRY, line.rx.words()).await {
                        host.serve(who, ask, line).await;
                    }
                });
            }
            host.here(&who, None);
        });
    }
}

/// Who came through the door: its lasting key, and what it calls itself.
pub struct Guest {
    pub id: String,
    pub name: String,
}

/// Waits behind the code's key until somebody knows the code. `me` is this
/// computer's lasting key, `name` what it's called.
pub async fn hold_door(given: &str, me: &SecretKey, name: &str, reach: Reach, up: impl FnOnce(Endpoint)) -> Result<Guest, String> {
    let key = code::door(given);
    let door = key.public();
    let end = bind(key, DOOR, reach).await?;
    up(end.clone());
    loop {
        let Some(knock) = end.accept().await else { return Err("Linking was cancelled.".into()) };
        // one at a time: a stranger who stands in the door is gone in a moment
        let came = timeout(HURRY, async {
            let conn = knock.accept().ok()?.await.ok()?;
            let who = conn.remote_id();
            let (tx, rx) = conn.accept_bi().await.ok()?;
            let mut line = Line { tx: Sender::new(tx), rx: Receiver(rx) };
            let k = line.rx.words().await.ok()?;
            if k["proof"].as_str() != Some(code::proof(given, &who, &door).as_str()) {
                conn.close(1u32.into(), b"not that code");
                return None;
            }
            let hello = json!({ "v": VERSION, "id": me.public().to_string(), "name": name, "proof": code::proof(given, &me.public(), &door) });
            line.tx.say(&hello).await.ok()?;
            line.tx.end();
            // they say when they have it kept
            line.rx.words().await.ok()?;
            conn.close(0u32.into(), b"welcome");
            Some(Guest { id: who.to_string(), name: plain(k["name"].as_str().unwrap_or("")) })
        })
        .await;
        if let Ok(Some(g)) = came {
            end.close().await;
            return Ok(g);
        }
    }
}

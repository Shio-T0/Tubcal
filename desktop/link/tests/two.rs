//! A computer and a phone, both on this one, with no relay and no lookup: the code,
//! the lines, a tunnel, and a phone that's let go.

use iroh::endpoint::Connection;
use serde_json::{Value, json};
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::oneshot;
use tubcal_link::guest::{Away, Caller, knock};
use tubcal_link::host::{Host, Task, hold_door, listen};
use tubcal_link::{Line, Msg, Reach, code, iroh};

#[derive(Default)]
struct Desk {
    phones: Mutex<Vec<String>>,
    here: Mutex<Vec<Connection>>,
    port: Mutex<u16>,
}

impl Host for Desk {
    fn knows(&self, phone: &str) -> bool {
        self.phones.lock().unwrap().iter().any(|p| p == phone)
    }
    fn here(&self, _: &str, conn: Option<Connection>) {
        self.here.lock().unwrap().extend(conn);
    }
    fn serve(&self, phone: String, ask: Value, mut line: Line) -> Task {
        let port = *self.port.lock().unwrap();
        Box::pin(async move {
            match ask["what"].as_str() {
                Some("hello") => {
                    let _ = line.tx.say(&json!({ "you": phone })).await;
                }
                Some("bytes") => {
                    let _ = line.tx.say(&json!({})).await;
                    let mut n = 0;
                    while let Ok(Some(Msg::Bytes(b))) = line.rx.next().await {
                        n += b.len();
                    }
                    let _ = line.tx.say(&json!({ "n": n })).await;
                }
                Some("door") => {
                    let tcp = tokio::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await.unwrap();
                    let _ = line.tx.say(&json!({})).await;
                    line.tunnel(tcp).await;
                    return;
                }
                _ => {
                    let _ = line.tx.say(&json!({ "error": "What?" })).await;
                }
            }
            line.tx.end();
        })
    }
}

fn at(e: &iroh::Endpoint) -> Vec<SocketAddr> {
    e.bound_sockets().iter().filter(|a| a.is_ipv4()).map(|a| (Ipv4Addr::LOCALHOST, a.port()).into()).collect()
}

fn rt() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap()
}

#[test]
fn a_phone_is_linked_asks_and_is_let_go() {
    rt().block_on(async {
        let (ck, pk) = (iroh::SecretKey::generate(), iroh::SecretKey::generate());
        let given = code::new();

        // the code
        let (up, door) = oneshot::channel();
        let (g, k) = (given.clone(), ck.clone());
        let held = tokio::spawn(async move { hold_door(&g, &k, "Desk", Reach::Here, |e| _ = up.send(e)).await });
        let door = at(&door.await.unwrap());
        let wrong = tokio::time::timeout(Duration::from_secs(3), knock(&code::new(), &pk, "Thief", Reach::Here, &door)).await;
        assert!(!matches!(wrong, Ok(Ok(_))), "another code opens nothing");
        let pc = knock(&given, &pk, " My\u{202e} Pixel\n9a ", Reach::Here, &door).await.unwrap();
        let phone = held.await.unwrap().unwrap();
        assert_eq!((pc.id.as_str(), pc.name.as_str()), (ck.public().to_string().as_str(), "Desk"));
        assert_eq!((phone.id.as_str(), phone.name.as_str()), (pk.public().to_string().as_str(), "My Pixel 9a"));

        // the line
        let desk = Arc::new(Desk::default());
        desk.phones.lock().unwrap().push(phone.id.clone());
        let (up, end) = oneshot::channel();
        let (h, k) = (desk.clone(), ck.clone());
        let open = tokio::spawn(async move { listen(k, Reach::Here, h, |e| _ = up.send(e)).await });
        let end = end.await.unwrap();
        let place = at(&end);
        let me = Caller::new(pk.clone(), &pc.id, Reach::Here).unwrap();
        let soon = Duration::from_secs(5);
        let hello = json!({ "what": "hello" });
        assert_eq!(me.ask(&hello, &place, soon).await.unwrap().1["you"], phone.id.as_str());
        assert_eq!(me.ask(&json!({ "what": "nothing" }), &place, soon).await.err(), Some(Away::Trouble("What?".into())));
        let (mut l, _) = me.ask(&json!({ "what": "bytes" }), &place, soon).await.unwrap();
        for _ in 0..40 {
            l.tx.bytes(&[7; 50_000]).await.unwrap();
        }
        l.tx.end();
        assert_eq!(l.rx.words().await.unwrap()["n"], 2_000_000);
        assert!(me.seen().await.1, "it's a direct way");

        // a tunnel to a program on the computer
        let there = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        *desk.port.lock().unwrap() = there.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (mut s, _) = there.accept().await.unwrap();
            let mut b = [0; 5];
            s.read_exact(&mut b).await.unwrap();
            b.reverse();
            s.write_all(&b).await.unwrap();
        });
        let near = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let mut mail = tokio::net::TcpStream::connect(near.local_addr().unwrap()).await.unwrap();
        let (s, _) = near.accept().await.unwrap();
        let (l, _) = me.ask(&json!({ "what": "door" }), &place, soon).await.unwrap();
        tokio::spawn(l.tunnel(s));
        mail.write_all(b"abcde").await.unwrap();
        let mut b = [0; 5];
        mail.read_exact(&mut b).await.unwrap();
        assert_eq!(&b, b"edcba");

        // the connection dies unseen, and the question goes over a new one
        desk.here.lock().unwrap().drain(..).for_each(|c| c.close(9u32.into(), b""));
        assert!(me.ask(&hello, &place, soon).await.is_ok());

        // let go, and somebody who was never known
        desk.phones.lock().unwrap().clear();
        assert_eq!(me.ask(&hello, &place, soon).await.err(), Some(Away::Stranger));
        let other = Caller::new(iroh::SecretKey::generate(), &pc.id, Reach::Here).unwrap();
        assert_eq!(other.ask(&hello, &place, soon).await.err(), Some(Away::Stranger));
        // with its last phone gone it stops listening, and the phone still knows why
        open.abort();
        end.close().await;
        assert_eq!(me.ask(&hello, &place, soon).await.err(), Some(Away::Stranger));
        me.close().await;
    });
}

/// The computer's Tubcal is killed, says nothing about it, and is started again.
#[test]
fn a_computer_that_vanished_is_noticed_soon() {
    let (ck, pk) = (iroh::SecretKey::generate(), iroh::SecretKey::generate());
    let desk = Arc::new(Desk::default());
    desk.phones.lock().unwrap().push(pk.public().to_string());
    let start = || {
        let there = rt();
        let (h, k) = (desk.clone(), ck.clone());
        let (up, end) = oneshot::channel();
        there.spawn(async move { listen(k, Reach::Here, h, |e| _ = up.send(e)).await });
        let end = there.block_on(end).unwrap();
        (there, at(&end))
    };
    let (first, place) = start();
    let here = rt();
    let me = Caller::new(pk, &ck.public().to_string(), Reach::Here).unwrap();
    let hello = json!({ "what": "hello" });
    let soon = Duration::from_secs(15);
    let (mut line, _) = here.block_on(me.ask(&json!({ "what": "bytes" }), &place, soon)).unwrap();
    first.shutdown_background();
    let (_second, place) = start();

    let from = std::time::Instant::now();
    here.block_on(async {
        // what's said on the old line ends it
        line.tx.bytes(b"there?").await.unwrap();
        assert!(line.rx.words().await.is_err());
        assert!(from.elapsed() < Duration::from_secs(7), "{:?}", from.elapsed());
        assert!(me.ask(&hello, &place, soon).await.is_ok());
        assert!(from.elapsed() < Duration::from_secs(12), "{:?}", from.elapsed());
        me.close().await;
    });
}

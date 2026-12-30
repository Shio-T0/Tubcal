//! Lists and sources that aren't what they seem, through the whole server: every list here is on a web server of the
//! test's own.

use super::super::{shops, sumidoku};
use super::tests::apart;
use super::*;
use serde_json::json;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::Arc;

/// A source with one title. It asks the address in its setting "address" first, when there's one, and has nothing when
/// that doesn't answer. Made from text (`vendor/README.md` says how)
const TRY: &[u8] = b"\
    \x00asm\x01\x00\x00\x00\x01\x16\x04`\x02\x7f\x7f\x01\x7f`\x01\x7f\x01\x7f`\x03\x7f\x7f\x7f\x01\x7f`\x00\x00\x02W\x06\x08\
    defaults\x03get\x00\x00\x03std\x0abuffer_len\x00\x01\x03std\x0bread_buffer\x00\x02\x03net\x04init\x00\x01\x03net\x07set_\
    url\x00\x02\x03net\x04send\x00\x01\x03\x03\x02\x03\x02\x05\x03\x01\x00\x01\x07*\x03\x06memory\x02\x00\x05start\x00\x06\
    \x15get_search_manga_list\x00\x07\x0aL\x02\x02\x00\x0bG\x01\x03\x7fA\x10A\x07\x10\x00!\x03 \x03A\x00N\x04@ \x03\x10\x01!\
    \x04 \x03A\x80\x08 \x04\x10\x02\x1aA\x00\x10\x03!\x05 \x05A\x81\x08 \x04A\x01k\x10\x04\x1a \x05\x10\x05A\x00H\x04@A}\x0f\
    \x0b\x0bA\xc0\x00\x0b\x0b;\x02\x00A\x10\x0b\x07address\x00A\xc0\x00\x0b((\x00\x00\x00\x00\x00\x00\x00\x01\x02k1\x0eHarbo\
    ur Lights\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00";

const SETTINGS: &str = r#"[{"type":"text","key":"address","title":"Address"},{"type":"switch","key":"loud","title":"Loud"}]"#;

/// Files packed without squeezing them
fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    fn crc(bytes: &[u8]) -> u32 {
        !bytes.iter().fold(!0u32, |c, b| (0..8).fold(c ^ u32::from(*b), |c, _| (c >> 1) ^ (0xEDB8_8320 & (c & 1).wrapping_neg())))
    }
    let (mut out, mut index) = (Vec::new(), Vec::new());
    for (name, bytes) in files {
        let at = out.len() as u32;
        let mut about = [20u16, 0, 0, 0, 0x21].map(u16::to_le_bytes).concat();
        about.extend([crc(bytes), bytes.len() as u32, bytes.len() as u32, name.len() as u32].map(u32::to_le_bytes).concat());
        out.extend(b"PK\x03\x04");
        out.extend(&about);
        out.extend(name.as_bytes());
        out.extend(*bytes);
        index.extend(b"PK\x01\x02\x14\x00");
        index.extend(&about);
        index.extend([0; 10]);
        index.extend(at.to_le_bytes());
        index.extend(name.as_bytes());
    }
    let (at, n) = (out.len() as u32, files.len() as u16);
    out.extend(&index);
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend([n, n].map(u16::to_le_bytes).concat());
    out.extend([index.len() as u32, at].map(u32::to_le_bytes).concat());
    out.extend([0; 2]);
    out
}

fn package(key: &str, version: i64) -> Vec<u8> {
    let about = json!({ "info": { "id": key, "name": "Try", "version": version, "url": "https://try.example", "languages": ["en"] } }).to_string();
    zip(&[("Payload/source.json", about.as_bytes()), ("Payload/settings.json", SETTINGS.as_bytes()), ("Payload/main.wasm", TRY)])
}

/// A site on this computer: what it has, and what it was asked for
#[derive(Clone)]
struct Site {
    at: String,
    has: Arc<Mutex<HashMap<String, Vec<u8>>>>,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Site {
    fn new() -> Self {
        let door = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let site = Self { at: format!("http://{}", door.local_addr().unwrap()), has: Default::default(), asked: Default::default() };
        let own = site.clone();
        std::thread::spawn(move || {
            for mut s in door.incoming().flatten() {
                let mut said = [0; 8192];
                let n = s.read(&mut said).unwrap_or(0);
                let path = String::from_utf8_lossy(&said[..n]).split(' ').nth(1).unwrap_or("").to_string();
                let body = own.has.lock().unwrap().get(&path).cloned();
                own.asked.lock().unwrap().push(path);
                let status = if body.is_some() { "200 OK" } else { "404 Not Found" };
                let body = body.unwrap_or_default();
                let _ = s.write_all(format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes());
                let _ = s.write_all(&body);
            }
        });
        site
    }

    fn put(&self, path: &str, body: impl Into<Vec<u8>>) {
        self.has.lock().unwrap().insert(path.into(), body.into());
    }

    fn asked(&self) -> usize {
        self.asked.lock().unwrap().len()
    }

    /// Makes it a list: (a source's key, its version, where its package is)
    fn list(&self, name: &str, sources: &[(&str, i64, &str)]) {
        let all: Vec<Value> = sources.iter().map(|(key, version, at)| json!({ "id": key, "name": "Try", "version": version, "languages": ["en"], "downloadURL": at })).collect();
        self.put("/index.json", json!({ "name": name, "sources": all }).to_string());
    }
}

fn read_again() {
    shops::read_lists().unwrap();
}

fn list(name: &str) -> i64 {
    shops::lists().unwrap().into_iter().find(|l| l.name == name).unwrap().id
}

fn the_source() -> shops::Here {
    shops::installed().unwrap().into_iter().next().unwrap()
}

fn address(id: i64) -> String {
    shops::settings(id).unwrap().into_iter().find(|k| k.key == "address").unwrap().value
}

/// It has its title, when what it asks answers
fn search(id: i64) -> Result<usize, String> {
    sumidoku::look_in(id, "harbour", 1).map(|(cards, _)| cards.len())
}

#[test]
fn a_stranger_stays_in_its_place() {
    let Some(_tmp) = apart() else { return };
    let (a, b, home) = (Site::new(), Site::new(), Site::new());
    home.put("/komga", "hello");
    a.put("/try.aix", package("en.try", 1));
    a.list("A", &[("en.try", 1, "try.aix")]);
    shops::add_list(&format!("{}/index.json", a.at)).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(folder()).unwrap().permissions().mode() & 0o777, 0o700);
    }

    // a list at home may have its sources beside it
    let id = shops::install(list("A"), "en.try").unwrap();
    assert_eq!(search(id), Ok(1));

    // your own server is asked once you've typed it, and no other
    shops::set(id, "address", &format!("{}/komga", home.at)).unwrap();
    assert_eq!((search(id), home.asked()), (Ok(1), 1));
    let other = Site::new();
    let quietly = |to: &str| ask("PUT", &format!("/api/v1/sources/{id}/settings"), Some(&json!({ "address": to })), "application/json", 1 << 16).unwrap().0;
    assert_eq!(quietly(&other.at), 200);
    let why = search(id).unwrap_err();
    assert!(why.contains("your own network") && why.contains("127.0.0.1"), "{why}");
    assert_eq!(other.asked(), 0);
    // typing something else takes the first one back
    shops::set(id, "address", "https://try.example").unwrap();
    quietly(&home.at);
    assert!(search(id).is_err());
    assert_eq!(home.asked(), 1);
    shops::set(id, "address", &format!("{}/komga", home.at)).unwrap();
    assert_eq!(search(id), Ok(1));

    // another list can't put its own in the place of this one, whatever its version or its capitals
    b.put("/try.aix", package("en.try", 9));
    b.put("/TRY.aix", package("EN.try", 9));
    b.list("B", &[("en.try", 9, "try.aix"), ("EN.try", 9, "TRY.aix"), ("en.away", 1, &format!("{}/away.aix", other.at)), ("../en.up", 1, "try.aix"), ("en.not", 1, "try.aix")]);
    shops::add_list(&format!("{}/index.json", b.at)).unwrap();
    assert!(!the_source().newer);
    assert!(shops::update(id).is_err());
    for key in ["en.try", "EN.try"] {
        assert_eq!(shops::install(list("B"), key).unwrap_err(), "This source is here already, from another list. Remove it first.");
    }
    // nor send Tubcal elsewhere in your network, write outside its folder, or say one name and be another
    for key in ["en.away", "../en.up", "en.not"] {
        assert!(shops::install(list("B"), key).is_err(), "{key}");
    }
    assert_eq!(other.asked(), 0);
    assert_eq!((shops::installed().unwrap().len(), the_source().line.starts_with("Version 1 "), search(id)), (1, true, Ok(1)));

    // a new version that's broken leaves the one that works
    a.list("A", &[("en.try", 2, "two.aix")]);
    for broken in [b"no zip".to_vec(), zip(&[("Payload/source.json", b"{}")]), package("en.other", 2)] {
        a.put("/two.aix", broken);
        read_again();
        assert!(the_source().newer);
        assert!(shops::update(id).is_err());
        assert_eq!((the_source().line.starts_with("Version 1 "), search(id)), (true, Ok(1)));
    }
    a.put("/two.aix", package("en.try", 2));
    shops::update(id).unwrap();
    assert!(the_source().line.starts_with("Version 2 ") && !the_source().newer);
    assert_eq!((address(id), search(id)), (format!("{}/komga", home.at), Ok(1)));
    let left: Vec<String> = std::fs::read_dir(folder().join("sources")).unwrap().flatten().map(|f| f.file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(left, ["en.try.aix"]);

    // once its own list is gone another one may look after it, but gets nothing you told the old one
    let own = |all: Vec<shops::Offer>| all.into_iter().find(|o| o.key == "en.try" && o.list == list("B")).unwrap().id;
    assert_eq!(own(shops::offers("", "").unwrap()), id);
    shops::drop_list(list("A")).unwrap();
    assert_eq!(search(id), Ok(1));
    assert_eq!(own(shops::offers("", "").unwrap()), 0);
    let asked = home.asked();
    assert_eq!(shops::install(list("B"), "en.try").unwrap(), id);
    assert!(the_source().line.starts_with("Version 9 "));
    assert_eq!((address(id).as_str(), search(id)), ("", Ok(1)));
    quietly(&home.at);
    assert!(search(id).is_err());
    assert_eq!(home.asked(), asked);

    // nothing of it is left for the next one, which gets its number
    shops::set(id, "address", &format!("{}/komga", home.at)).unwrap();
    shops::remove(id).unwrap();
    let id = shops::install(list("B"), "en.try").unwrap();
    assert_eq!(address(id), "");
    ask("PUT", &format!("/api/v1/sources/{id}/settings"), Some(&json!({ "address": home.at })), "application/json", 1 << 16).unwrap();
    assert!(search(id).is_err());
    assert_eq!(home.asked(), asked);
}

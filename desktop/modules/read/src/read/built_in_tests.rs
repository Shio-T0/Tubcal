//! The server in this room, through what the room calls: a folder of drawn pages is
//! added, found, read, and taken away again.

use super::super::model::Content;
use super::super::{seek, shops, store, sumidoku, works};
use super::*;
use std::time::Instant;

fn until<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    let from = Instant::now();
    loop {
        if let Some(x) = f() {
            return x;
        }
        assert!(from.elapsed() < Duration::from_secs(30), "{what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// A folder for this test alone, in a process of its own: there's one server in a process. None in the process that
/// starts it, once it went well.
pub(super) fn apart() -> Option<PathBuf> {
    const HERE: &str = "TUBCAL_TRY_BUILT_IN";
    if let Some(tmp) = std::env::var_os(HERE).map(PathBuf::from) {
        #[cfg(phone)]
        local::open(tmp.join("state").to_str().unwrap(), tmp.join("cache").to_str().unwrap());
        assert!(folder().starts_with(&tmp) && downloads().starts_with(&tmp));
        return Some(tmp);
    }
    let name = std::thread::current().name().unwrap().to_string();
    // a name with what a URL would trip over
    let tmp = std::env::temp_dir().join(format!("tubcal 50% built-in? {} {}", std::process::id(), name.replace(':', "")));
    std::fs::create_dir_all(&tmp).unwrap();
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &name, "--nocapture"])
        .env(HERE, &tmp)
        .env("XDG_STATE_HOME", tmp.join("state"))
        .env("XDG_CACHE_HOME", tmp.join("cache"))
        .env("TUBCAL_DATA_DIR", tmp.join("data"))
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&tmp);
    assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    None
}

#[test]
fn a_folder_of_yours_is_read() {
    let Some(tmp) = apart() else { return };
    let mine = tmp.join("My comics");
    for c in 1..=2 {
        let chapter = mine.join(format!("Harbour Lights/Chapter {c}"));
        std::fs::create_dir_all(&chapter).unwrap();
        for n in 1..=3u8 {
            image::RgbImage::from_pixel(60, 90, image::Rgb([n * 40, 90, 120])).save(chapter.join(format!("{n}.png"))).unwrap();
        }
    }

    // nothing starts it but you
    assert!(sumidoku::sources().unwrap().is_empty() && sumidoku::downloads().unwrap().is_empty());
    assert!(!used() && !folder().exists());
    let tag = tag().to_string();
    assert!(shops::installed().unwrap().is_empty(), "it starts with no source");

    shops::add_folder(mine.to_str().unwrap()).unwrap();
    assert!(used());
    assert!(folder().join("sumidoku.db").is_file());
    assert_eq!(std::fs::read_to_string(folder().join("tag")).unwrap(), tag);
    assert!(File::open(folder().join("in-use")).unwrap().try_lock().is_err(), "nobody else starts on this folder");
    let (status, _) = ask("GET", "/api/v1/nowhere", None, "application/json", 1 << 16).unwrap();
    assert_eq!(status, 404);
    assert!(ask("GET", "/api/v1/sources", None, "application/json", 10).is_err(), "too much is said, not cut off");

    let source = shops::installed().unwrap().into_iter().find(|s| s.name == "My comics").expect("the folder's source");
    let folders = shops::settings(source.id).unwrap().into_iter().find(|k| k.key == "paths").unwrap();
    assert_eq!((folders.kind, folders.value.as_str()), ("list", mine.to_str().unwrap()));
    shops::set(source.id, "analyzePages", "false").unwrap();
    assert!(shops::settings(source.id).unwrap().iter().any(|k| k.key == "analyzePages" && k.value == "false"));

    let found = until("the book turns up", || sumidoku::own_files().ok()?.into_iter().next());
    let key = sumidoku::settle(&found.key).unwrap();
    assert!(sumidoku::is_here(&key) && key.starts_with(&format!("sumi:{tag}-")));
    let b = until("its chapters are read", || works::book(&key, 0).ok().filter(|b| b.chapters.len() == 2));
    assert_eq!((b.title.as_str(), b.source.as_str(), b.local), ("Harbour Lights", "My comics", true));
    assert_eq!(b.chapters.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["c1", "c2"]);
    let Content::Pages { pages } = works::chapter(&b, "c1").unwrap() else { panic!("pages") };
    assert_eq!(pages.len(), 3);
    let page = sumidoku::picture(&pages[1].url).unwrap();
    assert_eq!(image::load_from_memory(&page).unwrap().to_rgb8().get_pixel(5, 5).0, [80, 90, 120]);

    // a title of that name is found among the sources, and read from there
    let wanted = seek::Wanted { id: 77, names: vec!["Harbour Lights".into()], ..Default::default() };
    let s = seek::look(&wanted, &sumidoku::sources().unwrap());
    assert_eq!((s.offers.len(), s.offers[0].chapters, s.offers[0].from.as_str(), s.silent.len()), (1, 2, key.as_str(), 0));
    assert_eq!(seek::known(77).unwrap(), s);
    assert!(seek::look(&seek::Wanted { id: 78, names: vec!["Harbour".into()], ..Default::default() }, &sumidoku::sources().unwrap()).offers.is_empty());
    assert_eq!(seek::choose(77, &key).unwrap(), key);
    assert_eq!(store::read(|s| s.from_for(77)), Some(key.clone()));

    // off is off, and away is away
    shops::switch(source.id, false).unwrap();
    assert!(!sumidoku::sources().unwrap().iter().any(|s| s.id == source.id));
    shops::switch(source.id, true).unwrap();
    assert!(shops::add_folder(tmp.join("nowhere").to_str().unwrap()).is_err());
    shops::remove(source.id).unwrap();
    assert!(sumidoku::own_files().unwrap().is_empty());
    assert_eq!(works::book(&key, 0).unwrap_err(), sumidoku::GONE);
    assert!(mine.join("Harbour Lights/Chapter 1/1.png").is_file(), "your own files stay");

    // a phone's copies: a book once they're put there, and gone with the last of them
    #[cfg(phone)]
    {
        let copies = shops::own_folder().unwrap();
        std::fs::rename(mine.join("Harbour Lights"), copies.join("Harbour Lights")).unwrap();
        let key = shops::own_folder_changed("Harbour Lights").unwrap();
        assert_eq!(works::book(&key, 0).unwrap().chapters.len(), 2);
        assert_eq!(shops::own_titles().unwrap().iter().map(|t| t.0.as_str()).collect::<Vec<_>>(), ["Harbour Lights"]);
        shops::own_drop("Harbour Lights").unwrap();
        assert!(!copies.join("Harbour Lights").exists() && shops::installed().unwrap().is_empty());
    }
}

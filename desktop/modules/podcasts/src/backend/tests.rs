use super::*;
use tubcal_core::backend::testing::Temp;
use std::io::{Read, Write};

fn feed_of(items: &[(&str, &str, i64)]) -> feed::Parsed {
    let items = items.iter().map(|(guid, title, at)| feed::Item {
        guid: (*guid).into(),
        title: (*title).into(),
        audio: format!("https://cdn.example/{guid}.mp3"),
        published_at: *at,
        duration: 600.,
        kind: "full".into(),
        notes: format!("<p>About {title}</p>"),
        ..Default::default()
    });
    feed::Parsed {
        title: "Rain".into(),
        items: items.collect(),
        ..Default::default()
    }
}
fn source() -> Source {
    Source {
        feed_url: "https://rain.example/feed".into(),
        at_home: false,
        etag: "e".into(),
        modified: String::new(),
    }
}

#[test]
fn a_gist_is_the_words() {
    assert_eq!(
        gist("<p>Ann &amp; Bo talk.</p><p>----------</p><p>***** Links -- here</p>"),
        "Ann & Bo talk. Links -- here"
    );
    // notes cut off in the middle of a tag
    assert_eq!(gist("<p>Ann talks.</p><a href=\"https://exa"), "Ann talks.");
    assert_eq!(gist(&"word ".repeat(200)).chars().count(), 280);
}

#[test]
fn following_listening_and_finishing() {
    let tmp = Temp::new();
    let app = Shelf::add(&tmp.open()).unwrap();
    let t = now();
    let first = feed_of(&[("b", "Second", t - 100), ("a", "First", t - 200)]);
    let (id, _) = store(&mut app.db(), &source(), None, &first).unwrap();
    assert!(app.podcasts().unwrap().is_empty(), "only looked at");
    app.podcast_follow(id, true).unwrap();
    let new = app.episodes_new().unwrap();
    assert_eq!(new.len(), 1);
    assert_eq!(
        (new[0].title.as_str(), new[0].gist.as_str()),
        ("Second", "About Second")
    );
    let show = &app.podcasts().unwrap()[0];
    assert_eq!((show.episodes, show.unheard, show.fresh), (2, 2, 1));

    // listening
    let b = new[0].id;
    app.episode_progress(b, 120., 610.).unwrap();
    assert!(app.episodes_new().unwrap().is_empty());
    let started = app.episodes_started().unwrap();
    assert_eq!((started[0].position, started[0].duration), (120., 610.));
    app.podcast_queue_set(&[b]).unwrap();
    app.episode_finished(b).unwrap();
    assert!(app.episodes_started().unwrap().is_empty());
    assert!(app.podcast_queue().unwrap().is_empty());
    assert!(app.episode(b).unwrap().heard);

    // the feed again, with one more: what you did stays
    let more = feed_of(&[
        ("c", "Third", t),
        ("b", "Second, corrected", t - 100),
        ("a", "First", t - 200),
    ]);
    let (_, arrived) = store(&mut app.db(), &source(), Some(id), &more).unwrap();
    assert_eq!(arrived.len(), 1);
    let again = app.episode(b).unwrap();
    assert_eq!(again.title, "Second, corrected");
    assert!(again.heard);
    assert_eq!(again.duration, 610., "the player's own measure wins");
    let a = app.episode_by_guid(id, "a").unwrap().unwrap();
    assert_eq!(
        app.episode_after(a).unwrap(),
        Some(arrived[0]),
        "skips the one heard"
    );
    assert_eq!(app.episode_after(arrived[0]).unwrap(), None);

    // the show changed hosts and its guids with it
    let moved = feed_of(&[("x-c", "Third", t), ("x-b", "Second, corrected", t - 100)]);
    let (_, arrived) = store(&mut app.db(), &source(), Some(id), &moved).unwrap();
    assert!(arrived.is_empty());
    assert_eq!(app.podcast(id).unwrap().episodes, 3);
}

#[test]
fn a_private_session_keeps_no_trace_of_listening() {
    let tmp = Temp::new();
    let app = Shelf::add(&tmp.open()).unwrap();
    let p = feed_of(&[("a", "First", now())]);
    let (id, _) = store(&mut app.db(), &source(), None, &p).unwrap();
    let a = app.episode_by_guid(id, "a").unwrap().unwrap();
    app.set_private(true);
    app.episode_progress(a, 50., 600.).unwrap();
    app.episode_finished(a).unwrap();
    let e = app.episode(a).unwrap();
    assert_eq!((e.position, e.played_at, e.heard), (0., 0, false));
    // but what you ask for by hand is done
    app.episodes_heard(&[a], true).unwrap();
    assert!(app.episode(a).unwrap().heard);
}

#[test]
fn lists_queue_and_marks() {
    let tmp = Temp::new();
    let app = Shelf::add(&tmp.open()).unwrap();
    let titles: Vec<String> = (0..30).map(|n| format!("Part {n}")).collect();
    let guids: Vec<String> = (0..30).map(|n| n.to_string()).collect();
    let items: Vec<_> = (0..30)
        .map(|n| (guids[n].as_str(), titles[n].as_str(), 1000 + n as i64))
        .collect();
    let (id, arrived) = store(&mut app.db(), &source(), None, &feed_of(&items)).unwrap();
    assert!(arrived.is_empty(), "old episodes aren't news");
    let mut w = Wanted::default();
    let (page, total) = app.podcast_episodes(id, &w, 10, 5).unwrap();
    assert_eq!((page.len(), total), (5, 30));
    assert_eq!(page[0].title, "Part 19");
    w.oldest_first = true;
    assert_eq!(
        app.podcast_episodes(id, &w, 0, 1).unwrap().0[0].title,
        "Part 0"
    );
    w.words = "part 2".into();
    assert_eq!(app.podcast_episodes(id, &w, 0, 50).unwrap().1, 11);
    w.words = "100%".into();
    assert_eq!(app.podcast_episodes(id, &w, 0, 50).unwrap().1, 0);

    let e = |n: usize| app.episode_by_guid(id, &guids[n]).unwrap().unwrap();
    app.podcast_queue_set(&[e(3), e(1), e(2), 9999]).unwrap();
    let q: Vec<_> = app
        .podcast_queue()
        .unwrap()
        .into_iter()
        .map(|e| e.title)
        .collect();
    assert_eq!(q, ["Part 3", "Part 1", "Part 2"]);

    let m = app.podcast_mark(e(3), 61.5, "It rained").unwrap();
    app.podcast_mark(e(3), 12., "").unwrap();
    app.podcast_mark_note(m, " look this up ").unwrap();
    let marks = app.podcast_marks(Some(e(3))).unwrap();
    assert_eq!((marks[0].at, marks[1].note.as_str()), (12., "look this up"));
    app.podcast_unmark(m).unwrap();
    assert_eq!(app.podcast_marks(None).unwrap().len(), 1);
    app.podcast_remark(&marks[1]).unwrap();
    assert_eq!(app.podcast_marks(Some(e(3))).unwrap(), marks);

    // a show with marks in it outlives its month
    app.change("UPDATE podcasts SET opened_at=1", []).unwrap();
    assert_eq!(app.podcasts_tidy().unwrap(), 0);
    for m in app.podcast_marks(None).unwrap() {
        app.podcast_unmark(m.id).unwrap();
    }
    app.podcast_queue_set(&[]).unwrap();
    assert_eq!(app.podcasts_tidy().unwrap(), 1);
    assert!(app.podcast(id).is_err());
}

/// A tiny host: answers each path, breaking the first answer to `/a.mp3` off
/// half way.
fn host(feed: impl Fn(&str) -> String + Send + 'static) -> String {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let own = base.clone();
    std::thread::spawn(move || {
        let audio: Vec<u8> = (0..200_000u32).map(|n| n as u8).collect();
        let mut broken = false;
        for s in listener.incoming() {
            let Ok(mut s) = s else { return };
            let mut buf = [0; 4096];
            let n = s.read(&mut buf).unwrap_or(0);
            let asked = String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase();
            if asked.starts_with("get /feed") {
                let body = feed(&own);
                let _ = write!(
                    s,
                    "HTTP/1.1 200 OK\r\nContent-Type: text/xml\r\nETag: \"1\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            } else if asked.starts_with("get /a.mp3") {
                let from: usize = asked
                    .split("bytes=")
                    .nth(1)
                    .and_then(|r| r.split('-').next()?.parse().ok())
                    .unwrap_or(0);
                let part = &audio[from..];
                let head = if from > 0 {
                    format!(
                        "206 Partial Content\r\nContent-Range: bytes {from}-{}/{}",
                        audio.len() - 1,
                        audio.len()
                    )
                } else {
                    "200 OK".into()
                };
                let _ = write!(
                    s,
                    "HTTP/1.1 {head}\r\nContent-Type: audio/mpeg\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    part.len()
                );
                let end = if broken { part.len() } else { part.len() / 2 };
                broken = true;
                let _ = s.write_all(&part[..end]);
            } else {
                let _ = s.write_all(
                    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                );
            }
        }
    });
    base
}

#[test]
fn a_show_at_home_from_its_feed_to_a_kept_file() {
    let tmp = Temp::new();
    let app = Shelf::add(&tmp.open()).unwrap();
    let base = host(|base| {
        format!(
            "<rss><channel><title>Home</title><item><title>One: a/b</title><guid>1</guid>
            <enclosure url=\"{base}/a.mp3\" type=\"audio/mpeg\"/><pubDate>Mon, 14 Dec 2026 10:00:00 +0000</pubDate>
            </item></channel></rss>"
        )
    });
    let address = format!("{base}/feed");
    let refused = app.podcast_open(&address, false).unwrap_err();
    assert!(refused.contains("open internet"), "{refused}");
    let id = app.podcast_open(&address, true).unwrap();
    assert_eq!(app.podcast_open(&address, true).unwrap(), id);
    app.podcast_follow(id, true).unwrap();
    assert!(app.podcast_look(id).unwrap().is_empty());
    let e = app.episodes_new().unwrap()[0].id;

    // through the relay
    let link = app.episode_audio(e).unwrap();
    assert!(link.starts_with("http://127.0.0.1:") && !link.starts_with(&base));

    let mut told = (0, 0);
    app.episode_keep(e, false, |a, b| {
        told = (a, b);
        true
    })
    .unwrap();
    assert_eq!(told, (200_000, 200_000));
    let file = app.episode_audio(e).unwrap();
    assert!(file.contains("One a b") && file.ends_with(".mp3"), "{file}");
    let bytes = std::fs::read(&file).unwrap();
    assert!(bytes.len() == 200_000 && bytes.iter().enumerate().all(|(n, b)| *b == n as u8));
    assert!(app.episode(e).unwrap().kept);

    // a show that keeps its newest lets go of what you heard
    app.episode_unkeep(e).unwrap();
    assert!(!Path::new(&file).exists());
    app.podcast_choose(id, &Choice::KeepNewest(3)).unwrap();
    assert_eq!(app.podcasts_keeping().unwrap(), (vec![e], vec![]));
    app.episode_keep(e, true, |_, _| true).unwrap();
    assert_eq!(app.podcasts_keeping().unwrap(), (vec![], vec![]));
    app.episode_finished(e).unwrap();
    assert_eq!(app.podcasts_keeping().unwrap(), (vec![], vec![e]));
    // somebody deleted the file
    std::fs::remove_file(app.episode_audio(e).unwrap()).unwrap();
    app.podcasts_sweep().unwrap();
    assert!(!app.episode(e).unwrap().kept);
    // stopped half way: nothing is left behind
    let stopped = app.episode_keep(e, false, |_, _| false).unwrap_err();
    assert_eq!(stopped, "Stopped.");
    assert!(
        std::fs::read_dir(app.podcasts_folder())
            .unwrap()
            .next()
            .is_none()
    );
}

#[test]
fn opml_both_ways() {
    let tmp = Temp::new();
    let app = Shelf::add(&tmp.open()).unwrap();
    let mut p = feed_of(&[("a", "First", 1)]);
    p.title = "Rain & \"Tea\"".into();
    let (id, _) = store(&mut app.db(), &source(), None, &p).unwrap();
    app.podcast_follow(id, true).unwrap();
    let text = app.podcasts_opml().unwrap();
    assert!(text.contains("Rain &amp; &quot;Tea&quot;"), "{text}");
    assert_eq!(opml_feeds(&text), ["https://rain.example/feed"]);
    assert_eq!(
        opml_feeds(
            "<opml><outline text='a'><outline xmlurl='https://a.example/?a=1&amp;b=2'/><outline xmlUrl='file:///etc'/></outline>"
        ),
        ["https://a.example/?a=1&b=2"]
    );
}

/// Against the real thing: `cargo test -p tubcal-backend podcasts::tests::live -- --ignored --nocapture`.
#[test]
#[ignore = "asks Apple's directory and podcast hosts"]
fn live() {
    let tmp = Temp::new();
    let app = Shelf::add(&tmp.open()).unwrap();
    let found = app.directory_search("changelog", "US").unwrap();
    println!("{} shows, first {:?}", found.len(), found[0]);
    let top = app.directory_top("PT", 1487).unwrap();
    println!("{} in the chart, first {}", top.len(), top[0].title);
    let episodes = app.directory_episodes("hokusai", "US").unwrap();
    println!("{} episodes, first {:?}", episodes.len(), episodes[0]);
    let started = Instant::now();
    let id = app
        .podcast_open("changelog.com/podcast/feed", true)
        .unwrap();
    app.podcast_follow(id, true).unwrap();
    println!("{:?} in {:?}", app.podcast(id).unwrap(), started.elapsed());
    let started = Instant::now();
    let again = app.podcast_look(id).unwrap();
    println!("looked again in {:?}: {}", started.elapsed(), again.len());
    let (list, total) = app.podcast_episodes(id, &Wanted::default(), 0, 60).unwrap();
    println!("{total} episodes");
    let e = list.iter().find(|e| e.transcript).unwrap();
    println!("{e:?}");
    let lines = app.episode_transcript(e.id).unwrap();
    println!("{} lines: {:?}", lines.len(), &lines[..4.min(lines.len())]);
    let chapters = app.episode_chapters(e.id).unwrap();
    println!("{} chapters: {:?}", chapters.len(), chapters.first());
    println!("trouble: {}", app.episode_trouble(e.id));
    assert!(!lines.is_empty() && !chapters.is_empty());
}

#[test]
fn two_computers_in_step() {
    let (one, two) = (Temp::new(), Temp::new());
    let (a, b) = (Shelf::add(&one.open()).unwrap(), Shelf::add(&two.open()).unwrap());
    let t = now();
    let feed = feed_of(&[("b", "Second", t - 100), ("a", "First", t - 200)]);
    let (x, _) = store(&mut a.db(), &source(), None, &feed).unwrap();
    // the other has the episodes under other numbers
    let other = feed_of(&[("z", "Zeroth", t - 300), ("a", "First", t - 200), ("b", "Second", t - 100)]);
    let (y, _) = store(&mut b.db(), &source(), None, &other).unwrap();
    a.podcast_follow(x, true).unwrap();
    a.podcast_choose(x, &Choice::Speed(Some(1.4))).unwrap();
    let first = a.episode_by_guid(x, "a").unwrap().unwrap();
    let second = a.episode_by_guid(x, "b").unwrap().unwrap();
    a.episode_progress(first, 90.4, 600.).unwrap();
    a.podcast_queue_set(&[second, first]).unwrap();
    let m = a.podcast_mark(first, 61.6, "rain on a roof").unwrap();
    a.podcast_mark_note(m, "keep this").unwrap();
    for kind in Shelf::SHARES {
        b.take(kind, &a.shares(kind).unwrap()).unwrap();
        let (mut mine, mut theirs) = (a.shares(kind).unwrap(), b.shares(kind).unwrap());
        for l in [&mut mine, &mut theirs] {
            l.values_mut().for_each(|v| _ = v.as_object_mut().unwrap().remove("at"));
        }
        assert_eq!(mine, theirs, "{kind}");
    }
    assert_eq!(b.podcast(y).unwrap().speed, Some(1.4));
    assert_eq!(b.podcast_queue().unwrap()[0].title, "Second");
    assert_eq!(b.podcast_marks(None).unwrap()[0].note, "keep this");
    // taking the same again changes nothing, and what's gone goes
    let marks = a.shares("podcasts.marks").unwrap();
    b.take("podcasts.marks", &marks).unwrap();
    assert_eq!(b.podcast_marks(None).unwrap().len(), 1);
    let gone = marks.into_iter().map(|(k, _)| (k, Value::Null)).collect();
    b.take("podcasts.marks", &gone).unwrap();
    assert!(b.podcast_marks(None).unwrap().is_empty());
    b.take("podcasts.shows", &[(source().feed_url, Value::Null)].into_iter().collect()).unwrap();
    assert!(b.podcasts().unwrap().is_empty());
    // an episode this one doesn't have isn't made up
    b.take("podcasts.places", &[("https://rain.example/feed\nq".to_string(), json!({ "position": 5 }))].into_iter().collect()).unwrap();
    assert_eq!(b.shares("podcasts.places").unwrap().len(), 1);
}

use super::*;

fn ch(id: i64, number: f64) -> Value {
    json!({ "id": id, "key": format!("/c/{id}"), "title": null, "chapter_number": number, "volume_number": null, "date_uploaded": 1_700_000_000 + id, "scanlators": [], "url": format!("https://example.com/{id}"), "language": "en", "locked": false, "trashed": false, "isDownloaded": false })
}

fn plus(mut c: Value, more: Value) -> Value {
    for (k, v) in more.as_object().unwrap() {
        c[k] = v.clone();
    }
    c
}

fn manga() -> Value {
    json!({ "id": 7, "sourceId": 3, "key": "m", "title": "A  title\u{202e}", "authors": ["Someone"], "artists": null, "cover": "https://example.com/a.jpg", "description": "**Bold** [link](https://x.example) <b>b</b>\n\nTwo", "url": "https://example.com/m", "tags": ["Drama"], "status": "Completed", "content_rating": "Safe", "viewer": "RightToLeft" })
}

fn ids(all: &[Chapter]) -> Vec<&str> {
    all.iter().map(|c| c.id.as_str()).collect()
}

#[test]
fn keys_name_their_server() {
    let tag = built_in::tag();
    assert_eq!(which("0a1b2c3d-7"), Some(("0a1b2c3d", Which::Book(7))));
    let key = "/manga/a:b~c d-é";
    let card = card_of(&json!({ "key": key, "title": "x", "cover": "https://e.example/a.jpg", "sourceId": 3 }), 0).unwrap();
    let id = card.key.strip_prefix("sumi:").unwrap();
    assert!(!id.contains(':'), "a route is taken apart at its colons");
    assert!(is_loose(&card.key) && is_here(&card.key) && !is_here("sumi:ffff-7"));
    assert_eq!(which(id), Some((tag, Which::New(3, key.to_string()))));
    assert_eq!(card.cover, format!("sumi:img:{tag}-3:https://e.example/a.jpg"));
    for bad in ["", "7", "x-7", "-7", "0a1b2c3d-", "0a1b2c3d-0", "0a1b2c3d--1", "0a1b2c3d-new~x~y"] {
        assert_eq!(which(bad), None, "{bad}");
    }
    assert_eq!(SAID.lock().unwrap().get(&card.key).unwrap()["title"], "x", "what the list said goes along when it's opened");
    // one the server has met
    assert_eq!(card_of(&manga(), 0).unwrap().key, format!("sumi:{tag}-7"));
}

#[test]
fn a_book_oldest_first() {
    let chapters = json!([
        ch(1, 1.0),
        ch(2, 2.0),
        plus(ch(3, 3.0), json!({ "isDownloaded": true, "locked": true, "volume_number": 2.0, "date_uploaded": 1_700_000_000_000i64 })),
        plus(ch(5, 4.0), json!({ "trashed": true })),
        plus(ch(8, -1.0), json!({ "chapter_number": null, "title": "An Extra!" })),
        plus(ch(6, 5.0), json!({ "locked": true, "url": "javascript:alert(1)" })),
    ]);
    let b = book_of(&manga(), &chapters);
    assert_eq!((b.key.clone(), b.title.as_str(), b.kind, b.status.as_str()), (key_of(7), "A title", Kind::Manga, "Complete"));
    assert_eq!(b.summary, "Bold link b\n\nTwo");
    assert_eq!(ids(&b.chapters), ["c1", "c2", "c3", "~anextra", "c5"], "one in the server's bin is left out");
    assert!(b.paged && !b.ltr);
    assert!(!b.chapters[2].locked, "it's locked on its site, and it's here");
    assert_eq!(b.downloaded, HashSet::from(["c3".to_string()]));
    assert!(b.chapters[4].locked && b.chapters[4].url.is_empty());
    assert_eq!((b.chapters[2].sid, b.chapters[2].at, b.chapters[2].part.as_str()), (3, 1_700_000_000, ""), "one chapter's volume is no heading");
    assert_eq!((b.chapters[0].title.as_str(), b.chapters[3].title.as_str(), b.chapters[3].number), ("", "An Extra!", 0.0));
    let webtoon = plus(manga(), json!({ "viewer": "Webtoon", "content_rating": "NSFW" }));
    let b = book_of(&webtoon, &json!([ch(1, 1.0)]));
    assert!(b.adult && b.kind == Kind::Webtoon && !b.paged);
}

#[test]
fn one_chapter_to_a_number() {
    let c = |id: i64, n: f64, lang: &str, by: &str| plus(ch(id, n), json!({ "language": lang, "scanlators": [by] }));
    let all = json!([
        c(1, 1.0, "en", "A"), c(2, 1.0, "es", "Z"), c(3, 2.0, "en", "B"), c(4, 2.0, "en", "A"), c(5, 2.0, "es", "Z"), c(6, 3.0, "es", "Z"), c(7, 4.0, "en", "A"),
        plus(c(8, 5.0, "en", "A"), json!({ "locked": true })), c(9, 5.0, "en", "B"), c(10, 2.5, "en", "A"),
    ]);
    let (list, lang, _) = arrange(&all, "x", "de");
    assert_eq!(lang, "en", "English when there's none in yours");
    assert_eq!(list.iter().map(|c| (c.id.as_str(), c.sid)).collect::<Vec<_>>(), [("c1", 1), ("c2", 4), ("c2.5", 10), ("c3", 6), ("c4", 7), ("c5", 9)], "the group that did most, one that's open, and another language where there's no other");
    let (list, lang, _) = arrange(&all, "x", "es");
    assert_eq!((lang.as_str(), list[0].sid, list[4].sid), ("es", 2, 7));
}

#[test]
fn numbers_that_begin_again_with_each_volume() {
    let c = |id: i64, v: f64, n: f64| plus(ch(id, n), json!({ "volume_number": v }));
    let (list, ..) = arrange(&json!([c(1, 1.0, 1.0), c(2, 1.0, 2.0), c(3, 2.0, 1.0), c(4, 2.0, 2.0)]), "x", "en");
    assert_eq!(ids(&list), ["v1c1", "v1c2", "v2c1", "v2c2"]);
    assert_eq!(list[2].part, "Volume 2");
    // the same number in two volumes, once, is only a mistake
    let (list, ..) = arrange(&json!([c(1, 1.0, 1.0), c(2, 1.0, 2.0), c(3, 2.0, 2.0), c(4, 2.0, 3.0), c(5, 2.0, 4.0), c(6, 2.0, 5.0)]), "x", "en");
    assert_eq!(ids(&list), ["c1", "c2", "c3", "c4", "c5"]);
    // volumes and nothing else
    let v = |id: i64, v: f64| plus(ch(id, 0.0), json!({ "chapter_number": null, "volume_number": v }));
    let (list, ..) = arrange(&json!([v(1, 1.0), v(2, 2.0)]), "x", "en");
    assert_eq!(list.iter().map(|c| (c.id.as_str(), c.title.as_str(), c.part.as_str())).collect::<Vec<_>>(), [("v1", "Volume 1", ""), ("v2", "Volume 2", "")]);
    // one file, and no number at all
    let (list, ..) = arrange(&json!([plus(ch(1, 0.0), json!({ "chapter_number": null }))]), "Harbour Lights", "en");
    assert_eq!((list[0].id.as_str(), list[0].title.as_str()), ("~1", "Harbour Lights"));
    let (list, ..) = arrange(&json!([ch(1, 0.0), ch(2, 1.0)]), "x", "en");
    assert_eq!((list[0].id.as_str(), list[0].title.as_str()), ("c0", "Chapter 0"));
}

#[test]
fn volumes_are_headings_without_holes() {
    let c = |id: i64, n: f64, v: Option<f64>| plus(ch(id, n), json!({ "volume_number": v }));
    let (list, ..) = arrange(&json!([c(1, 1.0, Some(1.0)), c(2, 2.0, None), c(3, 3.0, Some(1.0)), c(4, 4.0, Some(2.0)), c(5, 5.0, None)]), "x", "en");
    assert_eq!(list.iter().map(|c| c.part.as_str()).collect::<Vec<_>>(), ["Volume 1", "Volume 1", "Volume 1", "Volume 2", ""]);
}

#[test]
fn pages_and_words() {
    let tag = built_in::tag();
    let v = json!([{ "index": 0, "cacheRevision": 2, "content": { "Url": ["https://x.example/1.jpg", null] }, "width": 800, "height": 1200 }, { "index": 1, "content": { "Local": "2.png" } }]);
    let Content::Pages { pages } = content_of(9, &v).unwrap() else { panic!("pages") };
    assert_eq!((pages[0].url.clone(), pages[0].w, pages[0].h), (format!("sumi:page:{tag}-9:0:2"), 800, 1200));
    assert_eq!((pages[1].url.clone(), pages[1].w), (format!("sumi:page:{tag}-9:1:0"), 0));
    assert!(content_of(9, &json!([])).is_err());

    let words = "# One\n\nShe said *no* and **left**, 2*3*4 snake_case_name. [here](https://x.example)\n\n***\n![](https://x.example/p.jpg)\n<script>alert(1)</script> & `code`\n\u{202e}odd";
    let v = json!([{ "index": 0, "content": { "Text": words } }, { "index": 1, "content": { "Url": ["https://x.example/1.jpg", null] } }]);
    let Content::Text { blocks } = content_of(9, &v).unwrap() else { panic!("words") };
    assert_eq!(blocks[0], Block::Head { text: "One".into() });
    let Block::P { md, plain } = &blocks[1] else { panic!("{:?}", blocks[1]) };
    assert_eq!(plain, "She said no and left, 234 snake_case_name. here");
    assert!(md.starts_with("She said *no* and **left**"), "{md}");
    assert_eq!(blocks[2], Block::Rule);
    assert_eq!(blocks[3], Block::Picture { url: "https://x.example/p.jpg".into() });
    let Block::P { md, plain } = &blocks[4] else { panic!("{:?}", blocks[4]) };
    assert_eq!(plain, "<script>alert(1)</script> & `code`");
    assert!(!md.contains("<script>") && !md.contains(" `code`"), "{md}");
    assert_eq!(blocks[5], Block::P { md: "odd".into(), plain: "odd".into() });
    assert_eq!(blocks[6], Block::Picture { url: format!("sumi:page:{tag}-9:1:0") });

    let v = json!([{ "index": 0, "content": { "Text": "<p>One <em>two</em></p><p>Three</p>" } }]);
    let Content::Text { blocks } = content_of(9, &v).unwrap() else { panic!("words") };
    assert_eq!(blocks.iter().map(|b| if let Block::P { plain, .. } = b { plain.as_str() } else { "" }).collect::<Vec<_>>(), ["One two", "Three"]);
}

#[test]
fn downloads_by_their_book() {
    let d = |id: i64, status: &str| json!({ "chapterId": 1, "mangaId": id, "mangaTitle": format!("M{id}"), "status": status });
    let all = loaded(&json!([d(9, "finished"), d(7, "finished"), d(7, "queued"), d(7, "error")]));
    assert_eq!(all.iter().map(|l| (l.title.as_str(), l.waiting, l.done, l.failed)).collect::<Vec<_>>(), [("M7", 1, 1, 1), ("M9", 0, 1, 0)], "what's still coming first");
    let (cards, more) = in_source(3, &json!({ "entries": [manga(), manga()], "hasNextPage": true }));
    assert_eq!((cards.len(), more), (1, true));
}

#[test]
fn addresses_come_back_whole() {
    for s in ["", "plain", "/a/b?c=d&e=f#g", "a:b~c%20d", "漫画 é"] {
        assert_eq!(dec(&enc(s)), s);
    }
    assert_eq!(dec("a%zz%4"), "a%zz%4");
    assert!(enc("a-b/c").chars().all(|c| c.is_ascii_alphanumeric() || c == '%'));
}

#[test]
fn a_line_made_to_take_for_ever_doesnt() {
    // what's written as it's meant to be comes out as before
    for (md, plain) in [
        ("**Bold** and *slanted* and _so_ too", "Bold and slanted and so too"),
        ("a [link](https://x.example/a) and ![a picture](https://x.example/b.png) here", "a link and a picture here"),
        ("2 * 3 * 4, snake_case_name, [no link], [half](https://x", "2 * 3 * 4, snake_case_name, [no link], [half](https://x"),
        ("[one](a) [two](b) **[three](c)**", "one two three"),
    ] {
        assert_eq!(inline(md).1, plain, "{md}");
    }
    let long = format!("{}**end**", "words with a *mark* here and there, ".repeat(2000));
    assert!(inline(&long).1.ends_with("there, end") && !inline(&long).1.contains('*'));
    let from = std::time::Instant::now();
    for sign in ["*a", "_a ", "[", "![", "[a](", "**a", "\\", "*a _b ", "[a]"] {
        let _ = inline(&sign.repeat(60_000 / sign.len()));
        let _ = description(&sign.repeat(1_000_000));
    }
    let _ = inline(&format!("{}{}", "**a *b ".repeat(4000), " b* a**".repeat(4000)));
    assert!(from.elapsed().as_secs() < 30, "{:?}", from.elapsed());
    println!("{:?}", from.elapsed());
}

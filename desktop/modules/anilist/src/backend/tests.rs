use super::*;
pub(super) use tubcal_core::backend::testing::Temp;

pub(super) fn anilist(tmp: &Temp) -> AniList {
    AniList::add(&tmp.open()).unwrap()
}

#[test]
fn expired_token_is_never_returned_or_used() {
    let dir = Temp::new();
    let app = anilist(&dir);
    app.put(
        "/oauth/anilist/credentials",
        &json!({"client_id":"55","client_secret":"private-value"}),
    )
    .unwrap();
    app.db()
        .execute("UPDATE oauth SET access_token='expired', expires_at=1", [])
        .unwrap();
    let status = app.get("/oauth/status").unwrap();
    assert_eq!(
        status,
        json!({"anilist":{"configured":true,"connected":false}})
    );
    for path in [
        "/anime/reading",
        "/anime/lists",
        "/anime/notifications",
        "/anime/settings",
    ] {
        assert!(app.get(path).unwrap_err().contains("not connected"));
    }
    assert!(
        app.post("/anime/list", &json!({"media_id":1,"progress":2}))
            .is_err()
    );
    app.delete("/oauth/anilist").unwrap();
    assert!(!app.get("/oauth/status").unwrap()["anilist"].b("configured"));
}

#[test]
#[ignore = "contacts AniList with a public, anonymous query"]
fn public_anilist() {
    let dir = Temp::new();
    let app = anilist(&dir);
    let d = app.get("/anime/media/1").unwrap();
    assert_eq!(d["id"], 1);
    assert!(!d.s("title").is_empty());
}

#[test]
#[ignore = "reads public AniList relations and title discussions anonymously"]
fn public_anilist_title_tabs() {
    let dir = Temp::new();
    let app = anilist(&dir);
    let linked = app.get("/anime/relations?ids=16498").unwrap();
    assert!(
        linked
            .list("relations")
            .iter()
            .any(|r| { r.s("relation") == "SEQUEL" && r["media"].s("type") == "ANIME" })
    );
    let threads = app
        .get("/anime/threads?media_id=16498&sort=replies&page=1")
        .unwrap();
    let first = &threads["items"][0];
    let id = first.i("id").unwrap();
    let reader = app.get(&format!("/anime/thread/{id}?page=1")).unwrap();
    assert_eq!(reader["thread"]["id"], id);
    assert!(!reader.list("comments").is_empty());
}

#[test]
#[ignore = "contacts AniList with anonymous social queries"]
fn public_social() {
    let dir = Temp::new();
    let app = anilist(&dir);
    for path in [
        "/anime/activity?page=1&kind=talk",
        "/anime/threads?sort=active&page=1",
    ] {
        let first = app.get_page(path).unwrap();
        assert!(!first.list("items").is_empty());
        assert!(first["items"][0].i("id").is_some());
        assert_eq!(first, app.get_page(path).unwrap());
    }
}

#[test]
#[ignore = "queries AniList for public reading and anime search results"]
fn public_searches() {
    let dir = Temp::new();
    let app = anilist(&dir);
    for path in [
        "/anime/reading/search?q=haikyu",
        "/anime/reading/search?sort=trending",
        "/anime/reading/search?sort=popularity&genres=Romance&year_from=2025",
        "/anime/search?q=haikyu",
        "/anime/discover?kind=trending",
    ] {
        let data = app
            .get(path)
            .unwrap_or_else(|e| panic!("{path} failed: {e}"));
        let items = data.list("items");
        assert!(!items.is_empty(), "{path}");
        assert!(
            items
                .iter()
                .all(|i| !i.b("adult") && !i.s("title").is_empty() && i.s("format") != "NOVEL")
        );
    }
    let one = app.get("/anime/reading/30013").unwrap();
    assert_eq!(one.s("site_url"), "https://anilist.co/manga/30013");
    assert!(one.list("characters").iter().any(|c| c.s("name").contains("Luffy") && !c.s("native").is_empty()));
    assert!(one.list("authors").iter().any(|a| a.s("native") == "尾田栄一郎"));
    assert!(!one.list("recommendations").is_empty() && !one.list("rankings").is_empty());
}

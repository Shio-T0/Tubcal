use super::*;
use crate::cache::Cache;
pub(crate) use crate::testing::Temp;
use std::fs;

#[test]
fn legacy_database_preserved() {
    let tmp = Temp::new();
    let dir = &tmp.0;
    fs::create_dir(dir).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let file = dir.join("tubcal.db");
    let db = rusqlite::Connection::open(&file).unwrap();
    db.execute_batch("CREATE TABLE history(id INTEGER PRIMARY KEY,platform TEXT,item_id TEXT UNIQUE,title TEXT,source_id TEXT,source_name TEXT,thumbnail TEXT,url TEXT,watch_count INTEGER DEFAULT 1,watched_at INTEGER);
        INSERT INTO history(platform,item_id,title,watched_at) VALUES('youtube','yt:old','old title',1);
        CREATE TABLE settings(key TEXT PRIMARY KEY,value TEXT NOT NULL);
        INSERT INTO settings VALUES('fast_mode','true'),('_oauth_state_anilist','\"sensitive\"');
        CREATE TABLE other(important INTEGER); INSERT INTO other VALUES(42);").unwrap();
    drop(db);
    let app = tmp.open();
    let title: String = app
        .db()
        .query_row("SELECT title FROM history", [], |row| row.get(0))
        .unwrap();
    assert_eq!(title, "old title");
    let prefs = app.get("/settings").unwrap();
    assert!(prefs.b("fast_mode"));
    assert!(!prefs.to_string().contains("sensitive"));
    assert_eq!(
        app.db()
            .query_row("SELECT important FROM other", [], |row| row
                .get::<_, i64>(0))
            .unwrap(),
        42
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    }
}
#[test]
fn desktop_only_and_atomic_settings() {
    let dir = Temp::new();
    let app = dir.open();
    for path in [
        "/health",
        "/editor",
        "/github",
        "/oauth/anilist/start",
        "/api/settings",
        "/anime/reviews",
        "/data/restore",
    ] {
        assert!(app.get(path).is_err(), "{path}");
    }
    assert!(
        app.put("/settings", &json!({"fast_mode":true,"unrecognized":true}))
            .is_err()
    );
    assert!(!app.get("/settings").unwrap().b("fast_mode"));
    assert!(app.put("/settings", &json!({"quiet_hours":[7,7]})).is_err());
    app.put(
        "/settings",
        &json!({"player_volume":0.2,"anime_sub_pref":"dub","quiet_hours":[23,7]}),
    )
    .unwrap();
    drop(app);
    assert_eq!(
        dir.open().get("/settings").unwrap()["anime_sub_pref"],
        "dub"
    );
}
#[test]
fn saved_id_escaping_notes_undo_and_links() {
    let dir = Temp::new();
    let app = dir.open();
    let iid = "article:a/b?# 短い%27'";
    let path = format!("/saved/{}", seg(iid));
    app.post("/saved",&json!({"item":{"id":iid,"platform":"news","url":"file:///bad","thumbnail":"//untrusted","title":"A","saved_at":100}})).unwrap();
    let item = app.patch(&path, &json!({"note":"  test  "})).unwrap();
    assert_eq!(item["note"], "test");
    assert!(item.get("url").is_none());
    assert!(item.get("thumbnail").is_none());
    let done = app.patch(&path, &json!({"done":true})).unwrap();
    assert!(done.i("done_at").is_some());
    assert!(app.delete(&path).unwrap().b("removed"));
    app.post("/saved", &json!({"item":done})).unwrap();
    assert_eq!(app.get("/saved").unwrap()["items"][0], done);
}

#[test]
fn refresh_during_fetch_discards_old_result() {
    let cache = Cache::default();
    let result = cache.get("key".into(), 60, || {
        cache.clear();
        Ok(json!("old"))
    });
    assert!(result.is_err());
    assert_eq!(
        cache.get("key".into(), 60, || Ok(json!("new"))).unwrap(),
        "new"
    );
}

#[cfg(unix)]
#[test]
fn database_permissions_and_shared_folder() {
    use std::os::unix::fs::PermissionsExt;
    let dir = Temp::new();
    drop(dir.open());
    let file = dir.0.join("tubcal.db");
    assert_eq!(
        dir.0.metadata().unwrap().permissions().mode() & 0o777,
        0o700
    );
    assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    let alias = dir.0.join("link");
    std::os::unix::fs::symlink(&file, &alias).unwrap();
    assert!(db::open(&alias).is_err());
    fs::set_permissions(&dir.0, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(db::open(&file).is_err());
}

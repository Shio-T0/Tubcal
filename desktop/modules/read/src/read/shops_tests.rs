use super::*;

fn page() -> Value {
    let one = |kind: &str, key: &str, title: &str, value: Value| json!({ "type": kind, "key": key, "title": title, "notification": null, "requires": null, "requires_false": null, "value": value });
    let mut only = one("text", "proxy", "Proxy", json!({ "Text": { "placeholder": "host", "secure": false, "default": "" } }));
    only["requires"] = json!("useProxy");
    let mut told = one("switch", "useProxy", "Use a proxy", json!({ "Toggle": { "subtitle": "Slower", "default": false } }));
    told["notification"] = json!("proxy changed");
    let mut button = one("button", "clear", "Clear", json!("Button"));
    let dead = button.clone();
    button["notification"] = json!("clear");
    json!([
        one("group", "g", "Reading\u{202e}", json!({ "Group": { "footer": "A word.", "items": [
            told,
            only,
            one("select", "quality", "Quality", json!({ "Select": { "values": ["hd", "sd"], "titles": ["High", "Low"], "default": "sd" } })),
            one("multi-select", "langs", "Languages", json!({ "MultiSelect": { "values": ["en", "ja", "de"], "titles": null, "default": ["en"] } })),
        ] } })),
        one("segment", "order", "Order", json!({ "Segment": { "options": ["New", "Old"], "default": 0 } })),
        one("stepper", "count", "Count", json!({ "Stepper": { "minimum_value": 1.0, "maximum_value": 5.0, "step_value": null, "default": 3.0 } })),
        one("link", "site", "Its site", json!({ "Link": { "url": "https://example.com/", "external": true } })),
        one("link", "bad", "Bad", json!({ "Link": { "url": "javascript:alert(1)" } })),
        one("login", "account", "Account", json!({ "Login": { "method": "basic", "use_email": true } })),
        one("list", "paths", "Directories", json!("list")),
        dead,
        button,
    ])
}

fn rows_of(values: Value) -> Vec<Knob> {
    let mut out = Vec::new();
    rows(page().as_array().unwrap(), &values, &mut out);
    out
}

#[test]
fn settings_become_rows() {
    let all = rows_of(json!({ "paths": ["/a", "/b c"] }));
    let kinds: Vec<(&str, &str)> = all.iter().map(|k| (k.kind, k.label.as_str())).collect();
    assert_eq!(
        kinds,
        [("head", "Reading"), ("switch", "Use a proxy"), ("choose", "Quality"), ("many", "Languages"), ("note", "A word."), ("choose", "Order"), ("step", "Count"), ("link", "Its site"), ("signin", "Account"), ("list", "Folders"), ("button", "Clear")]
    );
    let of = |key: &str| all.iter().find(|k| k.key == key).unwrap();
    assert_eq!((of("useProxy").value.as_str(), of("useProxy").hint.as_str()), ("false", "Slower"));
    assert_eq!(of("quality").choices.iter().map(|c| (c.name.as_str(), c.on)).collect::<Vec<_>>(), [("High", false), ("Low", true)]);
    assert_eq!(of("langs").choices.iter().filter(|c| c.on).map(|c| c.value.as_str()).collect::<Vec<_>>(), ["en"]);
    assert_eq!((of("count").value.as_str(), of("count").least, of("count").most, of("count").by), ("3", 1.0, 5.0, 1.0));
    assert_eq!(of("paths").value, "/a\n/b c");
    assert_eq!(of("account").hint, "Email");
}

#[test]
fn a_folders_settings_are_in_plain_words() {
    let pages = json!({ "type": "checkbox", "key": "forceModifiedTime", "title": "Force directory modified time", "value": { "Toggle": { "subtitle": null, "default": false } } });
    let folders = json!({ "type": "list", "key": "paths", "title": "Directories", "value": "list" });
    let said = |all: &[Value]| {
        let mut out = Vec::new();
        rows(all, &json!({}), &mut out);
        out.into_iter().find(|k| k.key == "forceModifiedTime").map(|k| (k.label, !k.about.is_empty())).unwrap()
    };
    assert_eq!(said(&[folders, pages.clone()]), ("Notice replaced files".into(), true));
    // another source may call one of its own the same
    assert_eq!(said(&[pages]), ("Force directory modified time".into(), false));
}

#[test]
fn what_doesnt_count_now_isnt_shown() {
    assert!(!rows_of(json!({})).iter().any(|k| k.key == "proxy"));
    let all = rows_of(json!({ "useProxy": true, "account": "logged_in", "order": 1 }));
    assert!(all.iter().any(|k| k.key == "proxy" && k.kind == "text"));
    assert!(all.iter().any(|k| k.key == "account" && k.kind == "signed"));
    assert!(all.iter().any(|k| k.key == "order" && k.value == "1" && k.choices[1].on));
}

#[test]
fn values_are_kept_as_what_they_are() {
    let page = page();
    let kept = |key: &str, v: &str| as_kept(find(page.as_array().unwrap(), key).unwrap(), v);
    assert_eq!(kept("useProxy", "true").unwrap(), json!(true));
    assert_eq!(kept("quality", "hd").unwrap(), json!("hd"));
    assert_eq!(kept("langs", "en\nja").unwrap(), json!(["en", "ja"]));
    assert_eq!(kept("langs", "").unwrap(), json!([]));
    assert_eq!(kept("order", "1").unwrap(), json!(1));
    assert_eq!(kept("count", "9").unwrap(), json!(5));
    assert_eq!(kept("paths", " /a \n\n/b c").unwrap(), json!(["/a", "/b c"]));
    assert!(kept("count", "many").is_err());
    // its least above its most, and nothing said of either
    let odd = json!({ "key": "n", "value": { "Stepper": { "minimum_value": 9, "maximum_value": 1 } } });
    assert_eq!(as_kept(&odd, "5").unwrap(), json!(1));
    assert_eq!(as_kept(&json!({ "key": "n", "value": { "Stepper": {} } }), "5").unwrap(), json!(5));
}

/// Only words you write yourself can name a server of yours.
#[test]
fn a_choice_isnt_typed() {
    let page = page();
    let hand = |key: &str| by_hand(find(page.as_array().unwrap(), key).unwrap());
    assert!(!hand("quality") && !hand("useProxy") && !hand("langs") && !hand("count"));
    assert!(by_hand(&json!({ "value": { "Text": {} } })) && by_hand(&json!({ "value": { "EditableList": {} } })));
}

#[test]
fn cookies_as_people_have_them() {
    let of = |s: &str| cookies_of(s).map(Value::Object);
    let two = json!({ "a": "1", "b": "x=y" });
    assert_eq!(of("a=1; b=x=y"), Some(two.clone()));
    assert_eq!(of("Cookie: a=1; b=x=y;"), Some(two.clone()));
    assert_eq!(of(r#"{"a":"1","b":"x=y"}"#), Some(two.clone()));
    assert_eq!(of(r#"[{"name":"a","value":"1","domain":".x"},{"name":"b","value":"x=y"}]"#), Some(two));
    for bad in ["", "words", "=1", "[1]", "{", "é"] {
        assert_eq!(of(bad), None, "{bad}");
    }
}

#[test]
fn lists_and_offers() {
    let l = lists_of(&json!([{ "id": 1, "url": "https://e.example/i.json", "name": "", "sourceCount": 1, "fetchError": null }, { "id": 2, "url": "https://f.example", "name": "F", "sourceCount": 3, "fetchError": "timeout" }]));
    assert_eq!((l[0].name.as_str(), l[0].line.as_str(), l[0].failed), ("https://e.example/i.json", "1 source", false));
    assert!(l[1].failed);
    let v = json!([
        { "key": "b", "repoId": 1, "name": "beta", "languages": ["en", "ja"], "contentRating": 2, "installedId": 4 },
        { "key": "a", "repoId": 1, "name": "Alpha", "languages": ["en"], "contentRating": 0, "installedId": null }
    ]);
    let o = offers_of(&v);
    assert_eq!(o.iter().map(|x| (x.name.as_str(), x.line.as_str(), x.id)).collect::<Vec<_>>(), [("Alpha", "English", 0), ("beta", "English, Japanese · Adult", 4)]);
    assert_eq!(spoken(&v).iter().map(|l| (l.code.as_str(), l.name.as_str())).collect::<Vec<_>>(), [("en", "English"), ("ja", "Japanese")]);
    assert_eq!(["pt-BR", "zh-Hant", "es-419", "en-GB", "xx", "multi"].map(language), ["Portuguese (Brazil)", "Chinese (traditional)", "Spanish (Latin America)", "English (GB)", "xx", "Several languages"]);
    let h = here_of(&json!([{ "id": 3, "name": "Mine", "kind": "local", "enabled": true, "updateVersion": null }, { "id": 4, "name": "a", "kind": "wasm", "version": 5, "languages": ["en"], "enabled": false, "updateVersion": 6 }]));
    assert_eq!(h.iter().map(|x| (x.line.as_str(), x.on, x.newer)).collect::<Vec<_>>(), [("Version 5 · English", false, true), ("Your own files", true, false)]);
}

#[test]
fn addresses_are_checked_first() {
    for bad in ["", "ftp://x.example", "file:///etc/passwd"] {
        assert!(add_list(bad).is_err(), "{bad}");
    }
}

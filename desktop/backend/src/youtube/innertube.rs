use super::*;
fn call(endpoint: &str, mut body: Value) -> Result<Value> {
    body["context"] = json!({"client":{"clientName":"WEB","clientVersion":"2.20240401.00.00","hl":"en","gl":"US"}});
    net::post(&format!("{YT}/youtubei/v1/{endpoint}"), &body, None)
}
fn all<'a>(v: &'a Value, k: &str) -> Vec<&'a Value> {
    fn walk<'a>(v: &'a Value, k: &str, found: &mut Vec<&'a Value>) {
        match v {
            Value::Object(o) => {
                for (name, child) in o {
                    if name == k {
                        found.push(child)
                    } else {
                        walk(child, k, found)
                    }
                }
            }
            Value::Array(a) => {
                for child in a {
                    walk(child, k, found)
                }
            }
            _ => {}
        }
    }
    let mut out = vec![];
    walk(v, k, &mut out);
    out
}
fn text(v: &Value) -> &str {
    v["simpleText"]
        .as_str()
        .or_else(|| v["runs"][0]["text"].as_str())
        .unwrap_or_else(|| v.s("content"))
}
fn number(s: &str) -> Option<i64> {
    let s = s.split_whitespace().next()?.replace(',', "");
    let (n, factor) = match s.chars().last()? {
        'M' => (&s[..s.len() - 1], 1e6),
        'B' => (&s[..s.len() - 1], 1e9),
        'K' => (&s[..s.len() - 1], 1e3),
        _ => (s.as_str(), 1.),
    };
    Some((n.parse::<f64>().ok()? * factor) as i64)
}
fn seconds(s: &str) -> Option<i64> {
    s.split(':').try_fold(0i64, |sum, n| {
        sum.checked_mul(60)?.checked_add(n.parse().ok()?)
    })
}
fn published(s: &str) -> Option<i64> {
    let mut parts = s.trim_start_matches("Streamed ").split_whitespace();
    let n = parts.next()?.parse::<i64>().ok()?;
    let mult = match parts.next()?.trim_end_matches('s') {
        "second" => 1,
        "minute" => 60,
        "hour" => 3600,
        "day" => 86400,
        "week" => 604800,
        "month" => 2592000,
        "year" => 31536000,
        _ => return None,
    };
    now().checked_sub(n.checked_mul(mult)?)
}
fn normalize(v: &Value, cid: &str) -> Option<Value> {
    let lockup = v.get("contentId").is_some();
    let id = if lockup {
        v.s("contentId")
    } else {
        v.s("videoId")
    };
    if !video_id(id) {
        return None;
    }
    let md = if lockup {
        &v["metadata"]["lockupMetadataViewModel"]
    } else {
        v
    };
    let title = text(&md["title"]);
    if title.is_empty() {
        return None;
    }
    let parts = md["metadata"]["contentMetadataViewModel"].list("metadataRows");
    let owner = if lockup {
        text(
            &md["metadata"]["contentMetadataViewModel"]["metadataRows"][0]["metadataParts"][0]["text"],
        )
    } else {
        ["ownerText", "shortBylineText", "longBylineText"]
            .iter()
            .map(|k| text(&v[k]))
            .find(|s| !s.is_empty())
            .unwrap_or("")
    };
    let channel = all(md, "browseEndpoint")
        .into_iter()
        .map(|b| b.s("browseId"))
        .find(|s| channel_id(s))
        .unwrap_or(cid);
    let mut row = item(id, title, owner, channel);
    let mut age = published(text(&v["publishedTimeText"]));
    let mut views = number(text(&v["viewCountText"]));
    let mut length = seconds(text(&v["lengthText"]));
    let mut live = all(v, "style")
        .iter()
        .any(|s| s.as_str().is_some_and(|s| s.contains("LIVE")));
    for part in parts.iter().skip(1).flat_map(|r| r.list("metadataParts")) {
        let s = text(&part["text"]);
        if s.contains("view") {
            views = number(s)
        }
        if s.contains("ago") {
            age = published(s)
        }
        if s.contains("watching") {
            live = true
        }
    }
    for badge in all(v, "thumbnailBadgeViewModel") {
        live |= badge.s("badgeStyle").contains("LIVE") || badge.s("text") == "LIVE";
        length = length.or_else(|| seconds(badge.s("text")));
    }
    row["published_at"] = json!(age);
    row["score"] = json!(views);
    row["extra"]["length_seconds"] = json!(length);
    row["extra"]["view_count"] = json!(views);
    if let Ok(t) = v["upcomingEventData"].s("startTime").parse::<i64>() {
        row["extra"]["live_status"] = json!("is_upcoming");
        row["extra"]["scheduled_at"] = json!(t);
    } else if live {
        row["extra"]["live_status"] = json!("is_live");
    }
    Some(row)
}
fn results(d: &Value, cid: &str, skip: &str) -> Value {
    let mut seen = HashSet::new();
    let mut items = vec![];
    for key in [
        "videoRenderer",
        "lockupViewModel",
        "compactVideoRenderer",
        "gridVideoRenderer",
    ] {
        for v in all(d, key) {
            if let Some(row) = normalize(v, cid)
                && row["extra"].s("video_id") != skip
                && seen.insert(row.s("id").to_string())
            {
                items.push(row)
            }
        }
    }
    let token = all(d, "continuationItemRenderer")
        .into_iter()
        .rev()
        .find_map(|r| r["continuationEndpoint"]["continuationCommand"]["token"].as_str());
    json!({"items":items,"continuation":token})
}
pub fn search(query: &str, page: i64, next: &str) -> Result<Value> {
    let body = if next.is_empty() {
        json!({"query":query,"params":"EgIQAQ=="})
    } else {
        json!({"continuation":next})
    };
    let mut out = results(&call("search", body)?, "", "");
    out["page"] = json!(page);
    Ok(out)
}
pub fn find_channel(name: &str) -> Result<String> {
    let d = call("search", json!({"query":name,"params":"EgIQAg=="}))?;
    all(&d, "channelRenderer")
        .into_iter()
        .map(|c| c.s("channelId"))
        .find(|id| channel_id(id))
        .map(str::to_string)
        .ok_or_else(|| anyhow::anyhow!("No matching channel."))
}
pub fn related(id: &str, next: &str) -> Result<Value> {
    ensure!(video_id(id), "Invalid video ID.");
    let body = if next.is_empty() {
        json!({"videoId":id})
    } else {
        json!({"continuation":next})
    };
    let d = call("next", body)?;
    let root = if next.is_empty() {
        all(&d, "secondaryResults").first().copied().unwrap_or(&d)
    } else {
        &d
    };
    Ok(results(root, "", id))
}
pub fn trending() -> Result<Value> {
    let d = call("browse", json!({"browseId":"FEtrending"}))?;
    let out = results(&d, "", "");
    if out.list("items").is_empty() {
        return search("trending videos", 1, "");
    }
    Ok(out)
}
pub fn channel(cid: &str, sort: &str, next: &str) -> Result<Value> {
    let params = if sort == "streams" {
        "EgdzdHJlYW1z8gYECgJ6AA%3D%3D"
    } else {
        "EgZ2aWRlb3PyBgQKAjoA"
    };
    let mut d = call(
        "browse",
        if next.is_empty() {
            json!({"browseId":cid,"params":params})
        } else {
            json!({"continuation":next})
        },
    )?;
    if next.is_empty() && matches!(sort, "popular" | "oldest") {
        let token = all(&d, "chipCloudChipRenderer")
            .into_iter()
            .find(|c| text(&c["text"]).eq_ignore_ascii_case(sort))
            .and_then(|c| all(c, "continuationCommand").first().map(|r| r.s("token")));
        if let Some(token) = token {
            d = call("browse", json!({"continuation":token}))?;
        }
    }
    let out = results(&d, cid, "");
    ensure!(
        !out.list("items").is_empty() || !next.is_empty(),
        "No uploads found."
    );
    Ok(out)
}

use super::*;
fn call(endpoint: &str, mut body: Value) -> Result<Value> {
    body["context"] = json!({"client":{"clientName":"WEB","clientVersion":"2.20240401.00.00","hl":"en","gl":"US"}});
    net::post(&format!("{YT}/youtubei/v1/{endpoint}"), &body)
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
/// All that goes by some words: videos, channels and playlists. `kind` is
/// "channel" or "playlist" for only those.
pub fn find(query: &str, kind: &str) -> Result<Value> {
    let mut body = json!({"query":query});
    match kind {
        "channel" => body["params"] = json!("EgIQAg=="),
        "playlist" => body["params"] = json!("EgIQAw=="),
        _ => {}
    }
    Ok(found(&call("search", body)?))
}
fn found(d: &Value) -> Value {
    let mut out = results(d, "", "");
    // a shelf of "people also watched" repeats channels
    let mut seen = HashSet::new();
    let channels: Vec<Value> = all(d, "channelRenderer")
        .into_iter()
        .filter(|c| channel_id(c.s("channelId")) && seen.insert(c.s("channelId").to_string()))
        .map(|c| {
            // YouTube puts the handle where the count was, and the count where the
            // number of videos was
            let count = [&c["videoCountText"], &c["subscriberCountText"]]
                .into_iter()
                .map(text)
                .find(|t| t.contains("subscriber"))
                .unwrap_or("");
            let about = c["descriptionSnippet"]
                .list("runs")
                .iter()
                .map(|r| r.s("text"))
                .collect::<String>();
            json!({"channel_id":c["channelId"],"title":text(&c["title"]),"subscribers":count,"about":about})
        })
        .collect();
    let playlists: Vec<Value> = all(d, "lockupViewModel")
        .into_iter()
        .filter(|l| l.s("contentType") == "LOCKUP_CONTENT_TYPE_PLAYLIST" && safe_id(l.s("contentId")))
        .map(|l| {
            let md = &l["metadata"]["lockupMetadataViewModel"];
            let by = text(
                &md["metadata"]["contentMetadataViewModel"]["metadataRows"][0]["metadataParts"][0]["text"],
            );
            let count = all(l, "thumbnailBadgeViewModel")
                .into_iter()
                .map(|b| b.s("text"))
                .find(|t| t.contains("video"))
                .unwrap_or("");
            json!({"playlist_id":l["contentId"],"title":text(&md["title"]),"author":by,"count":count})
        })
        .collect();
    out["channels"] = json!(channels);
    out["playlists"] = json!(playlists);
    out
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
/// What asks for a channel's videos in another order: the chips over them, as YouTube
/// writes them now (`chipViewModel`) and as it did.
fn order_token(d: &Value, sort: &str) -> Option<String> {
    let mut chips = all(d, "chipViewModel");
    chips.extend(all(d, "chipCloudChipRenderer"));
    let chip = chips.into_iter().find(|c| c["text"].as_str().unwrap_or_else(|| text(&c["text"])).eq_ignore_ascii_case(sort))?;
    all(chip, "continuationCommand").first().map(|r| r.s("token").to_string()).filter(|t| !t.is_empty())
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
    let mut sorted = true;
    if next.is_empty() && matches!(sort, "popular" | "oldest") {
        match order_token(&d, sort) {
            Some(token) => d = call("browse", json!({"continuation":token}))?,
            None => sorted = false,
        }
    }
    let mut out = results(&d, cid, "");
    // false: these are the newest, whatever order was asked for
    out["sorted"] = json!(sorted);
    ensure!(
        !out.list("items").is_empty() || !next.is_empty(),
        "No uploads found."
    );
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_channel_can_be_put_in_order() {
        let now = json!({"chips":[{"chipViewModel":{"text":"Latest","tapCommand":{"innertubeCommand":{"continuationCommand":{"token":"a"}}}}},{"chipViewModel":{"text":"Popular","tapCommand":{"innertubeCommand":{"continuationCommand":{"token":"b"}}}}}]});
        assert_eq!(order_token(&now, "popular").as_deref(), Some("b"));
        let before = json!({"chipCloudChipRenderer":{"text":{"simpleText":"Oldest"},"navigationEndpoint":{"continuationCommand":{"token":"c"}}}});
        assert_eq!(order_token(&before, "oldest").as_deref(), Some("c"));
        assert_eq!(order_token(&json!({}), "popular"), None);
    }

    #[test]
    fn a_search_tells_channels_and_playlists_apart() {
        let cid = "UC0123456789012345678901";
        let row = |t: &str| json!({"metadataParts":[{"text":{"content":t}}]});
        let d = json!({"contents":[
            {"channelRenderer":{"channelId":cid,"title":{"simpleText":"Clay"},"subscriberCountText":{"simpleText":"@clay"},
                "videoCountText":{"simpleText":"21.5K subscribers"},"descriptionSnippet":{"runs":[{"text":"Pots "},{"text":"and pans"}]}}},
            {"channelRenderer":{"channelId":cid,"title":{"simpleText":"Clay"}}},
            {"lockupViewModel":{"contentType":"LOCKUP_CONTENT_TYPE_PLAYLIST","contentId":"PL0123456789ab","metadata":{"lockupMetadataViewModel":
                {"title":{"content":"Glazes"},"metadata":{"contentMetadataViewModel":{"metadataRows":[row("Clay")]}}}},
                "contentImage":{"thumbnailBadgeViewModel":{"text":"24 videos"}}}},
            {"videoRenderer":{"videoId":"abcdefghijk","title":{"runs":[{"text":"A bowl"}]},"ownerText":{"runs":[{"text":"Clay"}]},"lengthText":{"simpleText":"10:32"}}}
        ]});
        let v = found(&d);
        assert_eq!(v["channels"], json!([{"channel_id":cid,"title":"Clay","subscribers":"21.5K subscribers","about":"Pots and pans"}]));
        assert_eq!(v["playlists"], json!([{"playlist_id":"PL0123456789ab","title":"Glazes","author":"Clay","count":"24 videos"}]));
        assert_eq!(v["items"][0]["extra"]["length_seconds"], 632);
        assert_eq!(v.list("items").len(), 1);
    }
}

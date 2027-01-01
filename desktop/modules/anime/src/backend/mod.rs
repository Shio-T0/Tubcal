//! HiAnime / ZokoAnime adapter. See THIRD_PARTY_NOTICES.md for ani-cli credit.
use base64::{
    Engine,
    engine::general_purpose::{STANDARD_NO_PAD, URL_SAFE},
};
use regex::Regex;
use tubcal_core::backend::kit::*;
const SITE: &str = "https://hianime.at/";
const EMBED: &str = "https://zokoanime.video/";
/// A debug build can be given episodes of its own, to be tried without the site:
/// "<address>/<MyAnimeList id>/<episode>/<sub|dub>/master.m3u8".
fn stand_in() -> Option<String> {
    std::env::var("TUBCAL_EPISODES_AT")
        .ok()
        .filter(|at| cfg!(debug_assertions) && at.starts_with("http://127.0.0.1:"))
}
fn decode(s: &str) -> Result<Value> {
    let mut bytes = STANDARD_NO_PAD.decode(s.trim_end_matches('='))?;
    let key = b"otaku-embed-v1";
    for (i, b) in bytes.iter_mut().enumerate() {
        *b ^= key[i % key.len()];
    }
    Ok(serde_json::from_slice(&bytes)?)
}
fn config(url: &str) -> Result<Value> {
    ensure!(url.starts_with(EMBED), "Unknown episode provider.");
    let html = net::text(url, SITE)?;
    let re = Regex::new(r#"window\.__P\s*=\s*"([^"]+)""#)?;
    let data = decode(
        &re.captures(&html)
            .ok_or_else(|| anyhow::anyhow!("Episode unavailable."))?[1],
    )?;
    ensure!(data.s("src").contains(".m3u8"), "Missing episode playlist.");
    net::validate(data.s("src"))?;
    Ok(data)
}
fn key(data: &Value, lang: &str) -> String {
    let mut d = data.clone();
    d["l"] = json!(lang);
    URL_SAFE.encode(d.to_string())
}
fn listing(slug: &str) -> Result<Vec<(f64, i64)>> {
    ensure!(
        slug.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'),
        "Invalid title."
    );
    let n = id(slug.rsplit('-').next().unwrap_or_default())?;
    let page: Value = serde_json::from_str(&net::text(
        &format!("{SITE}api/theme/episode/list/{n}"),
        SITE,
    )?)?;
    let mut eps = vec![];
    let num = Regex::new(r#"data-number="([0-9.]+)""#)?;
    let eid = Regex::new(r#"data-id="([0-9]+)""#)?;
    for tag in Regex::new(r"<a[^>]*\bep-item\b[^>]*>")?.find_iter(page.s("html")) {
        let s = tag.as_str();
        if s.contains(&format!("/watch/{slug}"))
            && let (Some(a), Some(b)) = (num.captures(s), eid.captures(s))
            && let (Ok(n), Ok(i)) = (a[1].parse::<f64>(), b[1].parse::<i64>())
            && n.is_finite()
        {
            eps.push((n, i));
        }
    }
    eps.sort_by(|a, b| a.0.total_cmp(&b.0));
    ensure!(!eps.is_empty(), "No episodes listed.");
    Ok(eps)
}
fn search(m: &Value) -> Result<String> {
    let names = ["title_romaji", "title", "title_native"].map(|k| m.s(k).to_lowercase());
    let re = Regex::new(r#"<h3 class="film-name">\s*<a href="[^"]*/([^"/]+)"\s*title="([^"]*)""#)?;
    for title in names.iter().filter(|n| !n.is_empty()) {
        let text = net::text(&format!("{SITE}search?keyword={}", seg(title)), SITE)?;
        let mut best = (0., String::new());
        for cap in re
            .captures_iter(text.split("id=\"main-sidebar\"").next().unwrap_or_default())
            .take(60)
        {
            let t = html_escape::decode_html_entities(&cap[2]).to_lowercase();
            if t.len() > 1024 {
                continue;
            }
            for name in &names {
                let score = strsim::normalized_levenshtein(name, &t);
                if score > best.0 {
                    best = (score, cap[1].into());
                }
            }
        }
        if best.0 >= 0.8 {
            return Ok(best.1);
        }
    }
    bail!("No matching episode source.")
}
fn site_streams(slug: &str, ep: f64) -> Result<HashMap<String, String>> {
    let (_, eid) = listing(slug)?
        .into_iter()
        .find(|x| x.0 == ep)
        .ok_or_else(|| anyhow::anyhow!("No such episode."))?;
    let page: Value = serde_json::from_str(&net::text(
        &format!("{SITE}api/theme/episode/servers?episodeId={eid}"),
        SITE,
    )?)?;
    let mut out = HashMap::new();
    let attr = Regex::new(r#"(data-[a-z-]+)="([^"]*)""#)?;
    for tag in Regex::new(r"<[^>]*\bserver-item\b[^>]*>")?.find_iter(page.s("html")) {
        let attrs: Query = attr
            .captures_iter(tag.as_str())
            .map(|x| (x[1].to_owned(), x[2].to_owned()))
            .collect();
        if attrs.arg("data-server-name") == "ZokoAnime"
            && let Ok(raw) = STANDARD_NO_PAD.decode(attrs.arg("data-hash").trim_end_matches('='))
            && let Ok(s) = String::from_utf8(raw)
            && s.starts_with(EMBED)
        {
            out.insert(attrs.arg("data-type").to_owned(), s);
        }
    }
    Ok(out)
}
fn language(label: &str) -> &'static str {
    match label
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "english" => "en",
        "japanese" => "ja",
        "portuguese" => "pt",
        "german" => "de",
        "french" => "fr",
        "spanish" => "es",
        "italian" => "it",
        "arabic" => "ar",
        "russian" => "ru",
        "indonesian" => "id",
        "thai" => "th",
        "vietnamese" => "vi",
        "malay" => "ms",
        "chinese" => "zh",
        "korean" => "ko",
        "polish" => "pl",
        "turkish" => "tr",
        "hindi" => "hi",
        _ => "und",
    }
}
/// The Anime room's own requests: a title's episodes, and one to play.
#[derive(Default)]
pub struct Episodes {
    known: Cache,
}
/// The database is open.
pub fn open(app: &'static Backend) -> Result<(), String> {
    app.add("", Arc::new(Episodes::default()))
}
impl Service for Episodes {
    fn answer(
        &self,
        app: &Backend,
        method: &str,
        parts: &[&str],
        _q: &Query,
        _b: &Value,
    ) -> Option<Result<Value>> {
        Some(match (method, parts) {
            ("GET", ["anime", "episodes", media]) => {
                id(media).and_then(|aid| self.episodes(app, aid))
            }
            ("GET", ["anime", "stream", key]) => stream(app, key),
            _ => return None,
        })
    }
    fn forget(&self, scope: &str) {
        if scope == "anime" {
            self.known.clear();
        }
    }
}
fn title(app: &Backend, aid: i64) -> Result<Value> {
    app.get(&format!("/anime/media/{aid}"))
        .map_err(anyhow::Error::msg)
}
impl Episodes {
    fn episodes(&self, app: &Backend, aid: i64) -> Result<Value> {
        let m = title(app, aid)?;
        let pref = app.get("/settings").map_err(anyhow::Error::msg)?;
        let lang = pref.s("anime_sub_pref");
        self.known
            .get(format!("episodes/{aid}/{lang}"), 1800, || {
                let count = m
                    .i("next_episode")
                    .map(|n| n.saturating_sub(1))
                    .or_else(|| {
                        if matches!(m.s("status"), "FINISHED" | "CANCELLED") {
                            m.i("episodes")
                        } else {
                            None
                        }
                    });
                let (ident, numbers) = if let (Some(mal), Some(n @ 1..=10000)) =
                    (m.i("id_mal"), count)
                    && (stand_in().is_some()
                        || ["sub", "dub"]
                            .iter()
                            .any(|a| config(&format!("{EMBED}stream/mal/{mal}/1/{a}")).is_ok()))
                {
                    (
                        format!("mal:{mal}"),
                        (1..=n).map(|i| i as f64).collect::<Vec<_>>(),
                    )
                } else {
                    let slug = search(&m)?;
                    (
                        format!("slug:{slug}"),
                        listing(&slug)?.into_iter().map(|x| x.0).collect(),
                    )
                };
                let eps = numbers
                    .iter()
                    .map(|n| {
                        let data = json!({"p":"hianime","i":ident,"e":n,"aid":aid});
                        json!({"key":key(&data,lang),"number":n,"title":format!("Episode {n}")})
                    })
                    .collect::<Vec<_>>();
                Ok(json!({"episodes":eps,"total":eps.len(),"provider":"hianime"}))
            })
    }
}
fn stream(app: &Backend, encoded: &str) -> Result<Value> {
    let data: Value = serde_json::from_slice(&URL_SAFE.decode(encoded)?)?;
    let ep = data
        .f("e")
        .filter(|n| n.is_finite() && *n > 0.)
        .ok_or_else(|| anyhow::anyhow!("Invalid episode."))?;
    let aid = data
        .i("aid")
        .filter(|n| *n > 0)
        .ok_or_else(|| anyhow::anyhow!("Invalid title."))?;
    let ident = data.s("i");
    if let (Some(at), Some(mal)) = (stand_in(), ident.strip_prefix("mal:")) {
        let audio = if data.s("l") == "dub" { "dub" } else { "sub" };
        return Ok(json!({"streams":[{"kind":"hls","itag":"auto","quality":"auto","url":format!("{at}/{mal}/{ep}/{audio}/master.m3u8")}],
            "subtitles":[],"skip":null,"audio":audio,"audio_options":["sub","dub"],"audio_keys":{"sub":key(&data,"sub"),"dub":key(&data,"dub")},"provider":"stand-in"}));
    }
    let mut sources = HashMap::new();
    if let Some(mal) = ident.strip_prefix("mal:").and_then(|n| id(n).ok()) {
        for a in ["sub", "dub"] {
            if let Ok(v) = config(&format!("{EMBED}stream/mal/{mal}/{ep}/{a}")) {
                sources.insert(a, v);
            }
        }
    }
    if sources.is_empty() {
        let slug = match ident.strip_prefix("slug:") {
            Some(s) => s.to_string(),
            None => search(&title(app, aid)?)?,
        };
        let urls = site_streams(&slug, ep)?;
        for a in ["sub", "dub"] {
            if let Some(url) = urls.get(a)
                && let Ok(v) = config(url)
            {
                sources.insert(a, v);
            }
        }
    }
    let options = ["sub", "dub"]
        .into_iter()
        .filter(|a| sources.contains_key(*a))
        .collect::<Vec<_>>();
    let audio = if sources.contains_key(data.s("l")) {
        data.s("l")
    } else {
        *options
            .first()
            .ok_or_else(|| anyhow::anyhow!("No playable episode."))?
    };
    let cfg = &sources[audio];
    let (url, master) = app.media().master(cfg.s("src"), EMBED)?;
    let mut subs = vec![];
    for s in cfg.list("subtitles").iter().take(64) {
        if !s.s("src").contains(".vtt") {
            continue;
        }
        let label = s.s("label").split('(').next().unwrap_or("").trim();
        if let Ok(local) = app.media().register(s.s("src"), EMBED, false) {
            subs.push(json!({"src":local,"lang":language(label),"label":label,"default":s.b("default")}));
        }
    }
    subs.sort_by_key(|s| !s.b("default"));
    Ok(
        json!({"streams":[{"kind":"hls","itag":"auto","quality":"auto","url":url}],"master":master,"subtitles":subs,"skip":cfg["skip"],"audio":audio,
        "audio_options":options,"audio_keys":{"sub":key(&data,"sub"),"dub":key(&data,"dub")},"provider":"hianime"}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use tubcal_core::backend::testing::Temp;

    #[test]
    fn a_broken_key_never_reaches_a_site() {
        let tmp = Temp::new();
        let app = tmp.open();
        app.add("", Arc::new(Episodes::default())).unwrap();
        assert!(app.get("/anime/stream/!").is_err());
    }
}

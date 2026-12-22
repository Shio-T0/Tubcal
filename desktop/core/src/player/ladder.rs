//! An episode's picture sizes, and the choice between them.
//!
//! An anime source hands over one HLS master that lists the same episode at
//! several sizes (on hianime: 360p, 720p and 1080p). Each size is a rung. A
//! rung plays from its own playlist: mpv then opens one playlist instead of
//! the master, where ffmpeg would open and probe every size before the first
//! frame (about 0.4 s more). A variant whose sound comes from a separate audio
//! playlist can't play alone, so that rung opens the master and tells mpv
//! which variant to take (`hls-bitrate`).

#[derive(Clone, Debug, PartialEq)]
pub struct Rung {
    /// Picture height, 0 when the source doesn't say.
    pub height: i64,
    /// Bits a second, as the master declares it (the peak, not the average).
    pub bandwidth: i64,
    /// What mpv opens.
    pub url: String,
    /// Some: `url` is the master, and mpv picks the variant with this bitrate.
    pub hls_bitrate: Option<i64>,
}

impl Rung {
    pub fn label(&self) -> String {
        if self.height > 0 {
            format!("{}p", self.height)
        } else if self.bandwidth > 0 {
            self.rate()
        } else {
            "Source".into()
        }
    }

    /// "5.3 Mb/s"
    pub fn rate(&self) -> String {
        if self.bandwidth <= 0 {
            return String::new();
        }
        let mb = self.bandwidth as f64 / 1_000_000.0;
        if mb >= 10.0 { format!("{mb:.0} Mb/s") } else { format!("{mb:.1} Mb/s") }
    }
}

/// The quality you asked for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Want {
    /// The best the source has, one rung lower at a time when the connection
    /// can't keep up.
    Auto,
    /// The tallest picture up to this height, and it stays there.
    Max(i64),
}

impl Want {
    /// As kept in desktop.json: "auto", or a height.
    pub fn from_setting(v: &serde_json::Value) -> Want {
        match v.as_i64() {
            Some(h) if h > 0 => Want::Max(h),
            _ => match v.as_str().and_then(|s| s.trim_end_matches('p').parse::<i64>().ok()) {
                Some(h) if h > 0 => Want::Max(h),
                _ => Want::Auto,
            },
        }
    }
}

/// `KEY=value,KEY="quoted, with commas"` → pairs.
fn attributes(list: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = list.trim();
    while !rest.is_empty() {
        let Some(eq) = rest.find('=') else { break };
        let key = rest[..eq].trim().to_ascii_uppercase();
        rest = &rest[eq + 1..];
        let value;
        if let Some(r) = rest.strip_prefix('"') {
            let end = r.find('"').unwrap_or(r.len());
            value = r[..end].to_string();
            rest = r.get(end + 1..).unwrap_or("");
        } else {
            let end = rest.find(',').unwrap_or(rest.len());
            value = rest[..end].trim().to_string();
            rest = &rest[end..];
        }
        rest = rest.trim_start_matches(',').trim_start();
        out.push((key, value));
    }
    out
}

fn attr<'a>(attrs: &'a [(String, String)], key: &str) -> Option<&'a str> {
    attrs.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

/// A playlist's address, made absolute against the master's.
fn absolute(base: &str, uri: &str) -> Option<String> {
    let base = url::Url::parse(base).ok()?;
    let u = base.join(uri.trim()).ok()?;
    matches!(u.scheme(), "http" | "https").then(|| u.to_string())
}

/// The master's variants, best first, one per height. Empty when `text` isn't
/// a master (a media playlist has no variants: it is the only rung).
pub fn parse_master(text: &str, base: &str) -> Vec<Rung> {
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    if !lines.first().is_some_and(|l| l.starts_with("#EXTM3U")) {
        return Vec::new();
    }
    // audio groups that come from a playlist of their own
    let separate_audio: Vec<String> = lines
        .iter()
        .filter_map(|l| l.strip_prefix("#EXT-X-MEDIA:"))
        .map(attributes)
        .filter(|a| attr(a, "TYPE") == Some("AUDIO") && attr(a, "URI").is_some_and(|u| !u.is_empty()))
        .filter_map(|a| attr(&a, "GROUP-ID").map(str::to_string))
        .collect();
    let mut rungs = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        if let Some(list) = lines[i].strip_prefix("#EXT-X-STREAM-INF:") {
            let a = attributes(list);
            // the URI is the next line that isn't a tag or blank
            let uri = lines[i + 1..].iter().find(|l| !l.is_empty() && !l.starts_with('#'));
            if let Some(uri) = uri {
                let bandwidth = attr(&a, "BANDWIDTH")
                    .or(attr(&a, "AVERAGE-BANDWIDTH"))
                    .and_then(|b| b.parse::<i64>().ok())
                    .unwrap_or(0);
                let height = attr(&a, "RESOLUTION")
                    .and_then(|r| r.split(['x', 'X']).nth(1))
                    .and_then(|h| h.trim().parse::<i64>().ok())
                    .unwrap_or(0);
                let own_audio = attr(&a, "AUDIO").is_none_or(|g| !separate_audio.iter().any(|s| s == g));
                let url = if own_audio { absolute(base, uri) } else { Some(base.to_string()) };
                if let Some(url) = url {
                    rungs.push(Rung { height, bandwidth, url, hls_bitrate: (!own_audio).then_some(bandwidth) });
                }
            }
        }
        i += 1;
    }
    rungs.sort_by(|a, b| b.height.cmp(&a.height).then(b.bandwidth.cmp(&a.bandwidth)));
    // one per height (the richest); sizes the master doesn't give stay apart by bitrate
    rungs.dedup_by(|b, a| if a.height > 0 { a.height == b.height } else { b.height == 0 && a.bandwidth == b.bandwidth });
    rungs
}

/// The rung to start on. `cap`: the height Auto stepped down to lately.
pub fn pick(rungs: &[Rung], want: Want, cap: Option<i64>) -> usize {
    let limit = match want {
        Want::Auto => cap,
        Want::Max(h) => Some(h),
    };
    // without heights there's nothing to measure a choice against
    let Some(limit) = limit.filter(|_| rungs.iter().any(|r| r.height > 0)) else { return 0 };
    rungs
        .iter()
        .position(|r| r.height > 0 && r.height <= limit)
        .unwrap_or(rungs.len().saturating_sub(1))
}

/// One size down from `from`, None on the smallest. One at a time: early in
/// a stop the video reaches mpv in bursts (a key frame is one big chunk), so a
/// few seconds' measure of the connection can read far too low, and a jump
/// straight to the smallest picture would throw away a size that keeps up.
pub fn step_down(rungs: &[Rung], from: usize) -> Option<usize> {
    (from + 1 < rungs.len()).then_some(from + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = "http://127.0.0.1:5000/api/anime/hls/KEY/auto.m3u8";

    const HIANIME: &str = "#EXTM3U
#EXT-X-VERSION:4
#EXT-X-STREAM-INF:BANDWIDTH=900000,RESOLUTION=640x360
/api/anime/hls/pl?u=MzYw&r=cg==
#EXT-X-STREAM-INF:BANDWIDTH=3000000,RESOLUTION=1280x720
/api/anime/hls/pl?u=NzIw&r=cg==
#EXT-X-STREAM-INF:BANDWIDTH=5300000,RESOLUTION=1920x1080
/api/anime/hls/pl?u=MTA4MA==&r=cg==
";

    #[test]
    fn hianime_master_best_first() {
        let r = parse_master(HIANIME, BASE);
        assert_eq!(r.iter().map(Rung::label).collect::<Vec<_>>(), ["1080p", "720p", "360p"]);
        assert_eq!(r[0].url, "http://127.0.0.1:5000/api/anime/hls/pl?u=MTA4MA==&r=cg==");
        assert_eq!(r[0].bandwidth, 5_300_000);
        assert_eq!(r[0].rate(), "5.3 Mb/s");
        assert!(r.iter().all(|x| x.hls_bitrate.is_none()));
    }

    #[test]
    fn media_playlist_has_no_rungs() {
        let media = "#EXTM3U\n#EXT-X-TARGETDURATION:10\n#EXTINF:4.0,\n/seg?u=1\n#EXT-X-ENDLIST\n";
        assert!(parse_master(media, BASE).is_empty());
        assert!(parse_master("<!doctype html>", BASE).is_empty());
    }

    #[test]
    fn quoted_commas_and_relative_uris() {
        let m = "#EXTM3U
#EXT-X-STREAM-INF:CODECS=\"avc1.64001f,mp4a.40.2\",RESOLUTION=1280x720,BANDWIDTH=2500000
720/index.m3u8
#EXT-X-I-FRAME-STREAM-INF:BANDWIDTH=90000,URI=\"iframes.m3u8\"
#EXT-X-STREAM-INF:BANDWIDTH=6000000,AVERAGE-BANDWIDTH=4100000,RESOLUTION=1920x1080,FRAME-RATE=23.976
https://cdn.example/1080/index.m3u8
";
        let r = parse_master(m, "https://cdn.example/v/master.m3u8");
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].height, 1080);
        assert_eq!(r[0].bandwidth, 6_000_000);
        assert_eq!(r[1].url, "https://cdn.example/v/720/index.m3u8");
    }

    #[test]
    fn separate_audio_plays_through_the_master() {
        let m = "#EXTM3U
#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"aud\",NAME=\"Japanese\",DEFAULT=YES,URI=\"audio/ja.m3u8\"
#EXT-X-STREAM-INF:BANDWIDTH=5000000,RESOLUTION=1920x1080,AUDIO=\"aud\"
v1080.m3u8
#EXT-X-STREAM-INF:BANDWIDTH=1500000,RESOLUTION=854x480,AUDIO=\"aud\"
v480.m3u8
";
        let r = parse_master(m, BASE);
        assert_eq!(r[0].url, BASE);
        assert_eq!(r[0].hls_bitrate, Some(5_000_000));
        assert_eq!(r[1].hls_bitrate, Some(1_500_000));
    }

    #[test]
    fn one_rung_per_height() {
        let m = "#EXTM3U
#EXT-X-STREAM-INF:BANDWIDTH=3000000,RESOLUTION=1280x720
a.m3u8
#EXT-X-STREAM-INF:BANDWIDTH=4000000,RESOLUTION=1280x720
b.m3u8
#EXT-X-STREAM-INF:BANDWIDTH=800000
c.m3u8
";
        let r = parse_master(m, BASE);
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].bandwidth, 4_000_000);
        assert_eq!(r[1].label(), "0.8 Mb/s");
    }

    fn ladder() -> Vec<Rung> {
        parse_master(HIANIME, BASE)
    }

    #[test]
    fn picking() {
        let r = ladder();
        assert_eq!(pick(&r, Want::Auto, None), 0);
        assert_eq!(pick(&r, Want::Auto, Some(720)), 1);
        assert_eq!(pick(&r, Want::Max(1080), None), 0);
        assert_eq!(pick(&r, Want::Max(900), None), 1);
        assert_eq!(pick(&r, Want::Max(480), None), 2);
        // nothing that small: the smallest there is
        assert_eq!(pick(&r, Want::Max(240), None), 2);
        assert_eq!(pick(&[], Want::Max(720), None), 0);
    }

    #[test]
    fn stepping_down() {
        let r = ladder();
        assert_eq!(step_down(&r, 0), Some(1));
        assert_eq!(step_down(&r, 1), Some(2));
        assert_eq!(step_down(&r, 2), None);
        assert_eq!(step_down(&[], 0), None);
    }

    #[test]
    fn settings() {
        use serde_json::json;
        assert_eq!(Want::from_setting(&json!("auto")), Want::Auto);
        assert_eq!(Want::from_setting(&serde_json::Value::Null), Want::Auto);
        assert_eq!(Want::from_setting(&json!(720)), Want::Max(720));
        assert_eq!(Want::from_setting(&json!("1080p")), Want::Max(1080));
    }
}

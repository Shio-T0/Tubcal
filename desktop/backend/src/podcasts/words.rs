//! What comes beside the sound: chapters (a file the feed names, or the times
//! listed in an episode's notes) and transcripts (WebVTT, SRT, Podcasting
//! 2.0's JSON, HTML or plain text), as lines that follow the voice.
use super::*;
use std::sync::LazyLock;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Chapter {
    pub start: f64,
    pub title: String,
    pub link: String,
}

/// A few sentences of a transcript. `start` is negative when the transcript
/// has no times.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Line {
    pub start: f64,
    pub end: f64,
    /// Who speaks, on the first line of their turn.
    pub who: String,
    pub text: String,
}

fn tidy(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

// ── chapters ────────────────────────────────────────────────────────────────

pub(super) fn chapters_json(body: &[u8]) -> Vec<Chapter> {
    let v: Value = serde_json::from_slice(body).unwrap_or_default();
    let list = v.list("chapters").iter().filter(|c| c["toc"] != false);
    let list = list.filter_map(|c| {
        let start = c.f("startTime").filter(|t| t.is_finite() && *t >= 0.)?;
        let link = c.s("url");
        Some(Chapter {
            start,
            title: tidy(c.s("title")),
            link: fetch::web(link).map(|_| link.into()).unwrap_or_default(),
        })
    });
    ordered(list.take(500).collect())
}

fn ordered(mut list: Vec<Chapter>) -> Vec<Chapter> {
    list.sort_by(|a, b| a.start.total_cmp(&b.start));
    list.dedup_by(|a, b| (a.start - b.start).abs() < 0.5);
    list.retain(|c| !c.title.is_empty());
    list
}

pub(super) fn chapters_store(list: &[Chapter]) -> String {
    let rows = list.iter().map(|c| json!([c.start, c.title, c.link]));
    Value::Array(rows.collect()).to_string()
}

pub(super) fn chapters_load(text: &str) -> Vec<Chapter> {
    let v: Value = serde_json::from_str(text).unwrap_or_default();
    let rows = v.as_array().map(Vec::as_slice).unwrap_or_default();
    let rows = rows.iter().map(|c| Chapter {
        start: c[0].as_f64().unwrap_or(0.),
        title: c[1].as_str().unwrap_or_default().into(),
        link: c[2].as_str().unwrap_or_default().into(),
    });
    rows.collect()
}

/// The lines of an episode's notes, without their markup.
pub fn plain(html: &str) -> String {
    static BREAK: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?i)<\s*(?:br|/p|/div|/li|/h[1-6]|/tr)\b[^>]*>").unwrap()
    });
    static TAG: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"(?s)<[^>]*>").unwrap());
    let text = BREAK.replace_all(html, "\n");
    let text = TAG.replace_all(&text, "");
    html_escape::decode_html_entities(&text).into_owned()
}

/// Chapters written out in the notes: at least three lines that begin with a
/// time, each later than the one before.
pub(super) fn chapters_in_notes(notes: &str) -> Vec<Chapter> {
    static LINE: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
            r"^[\s\-•*–—(\[]*((?:\d{1,2}:)?\d{1,2}:\d{2})\s*[)\]]?[\s\-–—:|.]*(\S.*)$",
        )
        .unwrap()
    });
    let mut out: Vec<Chapter> = Vec::new();
    for line in plain(notes).lines() {
        let Some(m) = LINE.captures(line) else {
            continue;
        };
        let start = feed::seconds(&m[1]);
        if out.last().is_some_and(|last| start <= last.start) {
            return Vec::new();
        }
        let title: String = tidy(&m[2]).chars().take(160).collect();
        out.push(Chapter {
            start,
            title,
            link: String::new(),
        });
    }
    if out.len() >= 3 { out } else { Vec::new() }
}

// ── transcripts ─────────────────────────────────────────────────────────────

pub(super) fn transcript(kind: &str, body: &[u8]) -> Vec<Line> {
    let text = String::from_utf8_lossy(body);
    let text = text.trim_start_matches('\u{feff}').trim();
    let cues = if text.starts_with('{') {
        json_cues(text)
    } else if text.starts_with("WEBVTT") || text.contains(" --> ") {
        cues(text)
    } else if kind.contains("html") || text.starts_with('<') {
        html_cues(text)
    } else {
        let parts = text.split("\n\n").map(tidy).filter(|t| !t.is_empty());
        return parts
            .map(|text| Line {
                start: -1.,
                end: -1.,
                who: String::new(),
                text,
            })
            .collect();
    };
    if cues.iter().any(|c| c.start < 0.) {
        return cues;
    }
    gathered(cues)
}

/// "Anna: Good morning" → who, and what they say.
fn speaker(text: &str) -> (String, String) {
    if let Some((who, rest)) = text.split_once(": ") {
        let words = who.split_whitespace().count();
        let name = who.chars().next().is_some_and(char::is_uppercase)
            && who
                .chars()
                .all(|c| c.is_alphanumeric() || " .'’-".contains(c));
        if (1..=3).contains(&words) && who.len() <= 40 && name {
            return (who.to_owned(), rest.to_owned());
        }
    }
    (String::new(), text.to_owned())
}

/// WebVTT and SRT: a line of times, then words until an empty line.
fn cues(text: &str) -> Vec<Line> {
    static VOICE: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"<v(?:\.[^ >]*)?\s+([^>]+)>").unwrap());
    let mut out = Vec::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        let Some((from, to)) = line.split_once("-->") else {
            continue;
        };
        let time = |s: &str| {
            let s = s.split_whitespace().next().unwrap_or_default();
            feed::seconds(&s.replace(',', "."))
        };
        let (start, end) = (time(from), time(to));
        let mut raw = String::new();
        for l in lines.by_ref() {
            if l.trim().is_empty() {
                break;
            }
            raw.push_str(l);
            raw.push(' ');
        }
        let voice = VOICE.captures(&raw).map(|m| tidy(&m[1]));
        let said = tidy(&plain(&raw));
        let (who, text) = match voice {
            Some(v) => (v, said),
            None => speaker(&said),
        };
        if !text.is_empty() {
            out.push(Line {
                start,
                end: end.max(start),
                who,
                text,
            });
        }
    }
    out
}

fn json_cues(text: &str) -> Vec<Line> {
    let v: Value = serde_json::from_str(text).unwrap_or_default();
    let list = v.list("segments").iter().filter_map(|s| {
        let start = s.f("startTime").filter(|t| t.is_finite() && *t >= 0.)?;
        Some(Line {
            start,
            end: s.f("endTime").unwrap_or(start).max(start),
            who: tidy(s.s("speaker")),
            text: tidy(s.s("body")),
        })
    });
    list.filter(|l| !l.text.is_empty()).collect()
}

/// `<cite>Anna:</cite> <time>0:00</time> <p>Good morning</p>`, or just
/// paragraphs.
fn html_cues(text: &str) -> Vec<Line> {
    static PART: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
            r"(?is)<(cite|time|p)\b[^>]*>(.*?)</\s*(?:cite|time|p)\s*>|<\s*(script|style)\b.*?</",
        )
        .unwrap()
    });
    let mut out = Vec::new();
    let (mut who, mut start) = (String::new(), -1.);
    for m in PART.captures_iter(text) {
        let Some(kind) = m.get(1) else { continue };
        let said = tidy(&plain(&m[2]));
        match kind.as_str().to_ascii_lowercase().as_str() {
            "cite" => who = said.trim_end_matches(':').to_owned(),
            "time" => start = feed::seconds(&said),
            _ if !said.is_empty() => out.push(Line {
                start,
                end: start,
                who: std::mem::take(&mut who),
                text: said,
            }),
            _ => {}
        }
    }
    out
}

/// Captions come a few words at a time. Put them together into sentences:
/// a line ends at a full stop once it has some length, at a pause, when
/// somebody else speaks, or when it's long enough.
fn gathered(cues: Vec<Line>) -> Vec<Line> {
    let mut out: Vec<Line> = Vec::new();
    let mut speaking = String::new();
    let mut open = false;
    for c in cues {
        let turn = !c.who.is_empty() && c.who != speaking;
        if turn {
            speaking = c.who.clone();
        }
        if let Some(last) = out.last_mut().filter(|_| open && !turn) {
            let size = last.text.chars().count();
            let stopped = last
                .text
                .ends_with(['.', '?', '!', '…', '。', '？', '！', '"', '”']);
            let pause = c.start - last.end > 2.5;
            if !(pause || stopped && size > 90 || size > 320) {
                last.text.push(' ');
                last.text.push_str(&c.text);
                last.end = c.end.max(last.end);
                continue;
            }
        }
        out.push(Line {
            who: if turn { c.who } else { String::new() },
            ..c
        });
        open = true;
    }
    out
}

pub(super) fn transcript_store(lines: &[Line]) -> String {
    let rows = lines.iter().map(|l| json!([l.start, l.end, l.who, l.text]));
    Value::Array(rows.collect()).to_string()
}

pub(super) fn transcript_load(text: &str) -> Vec<Line> {
    let v: Value = serde_json::from_str(text).unwrap_or_default();
    let rows = v.as_array().map(Vec::as_slice).unwrap_or_default();
    let rows = rows.iter().map(|l| Line {
        start: l[0].as_f64().unwrap_or(-1.),
        end: l[1].as_f64().unwrap_or(-1.),
        who: l[2].as_str().unwrap_or_default().into(),
        text: l[3].as_str().unwrap_or_default().into(),
    });
    rows.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chapters_from_a_file_and_from_notes() {
        let list = chapters_json(
            br#"{"chapters":[{"startTime":60,"title":"Two","url":"javascript:x"},{"startTime":0,"title":"One","url":"https://a.example/"},{"startTime":30,"title":"An ad","toc":false}]}"#,
        );
        assert_eq!(list.len(), 2);
        assert_eq!((list[0].start, list[0].title.as_str()), (0., "One"));
        assert_eq!(list[1].link, "");
        assert_eq!(chapters_load(&chapters_store(&list)), list);
        let notes = "<p>Hello</p><p>Chapters:<br>(00:00) Marketing &amp; Fuji<br/>• 01:25 - Blue</p><ul><li>1:02:32 Legacy</li></ul>";
        let list = chapters_in_notes(notes);
        assert_eq!(list.len(), 3);
        assert_eq!(list[0].title, "Marketing & Fuji");
        assert_eq!(list[1].title, "Blue");
        assert_eq!(list[2].start, 3752.);
        // two times, or times out of order, aren't chapters
        assert!(chapters_in_notes("0:00 a\n1:00 b").is_empty());
        assert!(chapters_in_notes("5:00 a\n1:00 b\n2:00 c").is_empty());
    }

    #[test]
    fn captions_become_sentences() {
        let vtt = "WEBVTT\n\nNOTE made by hand\n\n1\n00:00:01.000 --> 00:00:03.000\n<v Anna>Good\nmorning &amp;\n\n00:00:03.000 --> 00:00:04.000\n<v Anna>welcome.\n\n00:05.000 --> 00:06.500 align:start\n<v Bo>Hello.\n\n00:20.000 --> 00:21.000\nLater on.\n";
        let l = transcript("text/vtt", vtt.as_bytes());
        assert_eq!(l.len(), 3, "{l:?}");
        assert_eq!(l[0].text, "Good morning & welcome.");
        assert_eq!((l[0].who.as_str(), l[0].start, l[0].end), ("Anna", 1., 4.));
        assert_eq!((l[1].who.as_str(), l[1].start), ("Bo", 5.));
        assert_eq!((l[2].who.as_str(), l[2].text.as_str()), ("", "Later on."));
        assert_eq!(transcript_load(&transcript_store(&l)), l);
        let srt = "1\r\n00:00:01,500 --> 00:00:03,000\r\nAnna: Good morning\r\n\r\n2\r\n00:00:03,000 --> 00:00:05,000\r\nIt began in 1999: rain\r\n";
        let l = transcript("application/srt", srt.as_bytes());
        assert_eq!(l[0].start, 1.5);
        assert_eq!(l[0].who, "Anna");
        assert_eq!(l[0].text, "Good morning It began in 1999: rain");
    }

    #[test]
    fn other_transcripts() {
        let l = transcript(
            "application/json",
            br#"{"version":"1.0.0","segments":[{"speaker":"Bo","startTime":0.5,"endTime":1,"body":"One"},{"speaker":"Bo","startTime":1,"endTime":2,"body":"two."}]}"#,
        );
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].text, "One two.");
        let l = transcript(
            "text/html",
            b"<cite>Anna:</cite><time>1:05</time><p>Good <b>morning</b></p>",
        );
        assert_eq!((l[0].who.as_str(), l[0].start), ("Anna", 65.));
        assert_eq!(l[0].text, "Good morning");
        let l = transcript("text/plain", b"First part\nruns on.\n\nSecond.");
        assert_eq!(l.len(), 2);
        assert_eq!(
            (l[0].start, l[0].text.as_str()),
            (-1., "First part runs on.")
        );
    }
}

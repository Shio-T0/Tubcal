//! What the room reads: a title with its chapters, and a chapter's content, which is
//! pictures (pages, or a webtoon's strip) and with some sources words (blocks).

use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Kind {
    #[default]
    Manga,
    /// Read down one long strip.
    Webtoon,
    /// A novel you had here from before Read was for manga only.
    #[serde(alias = "WebNovel")]
    Novel,
}

impl Kind {
    pub fn key(self) -> &'static str {
        match self {
            Kind::Manga => "manga",
            Kind::Webtoon => "webtoon",
            Kind::Novel => "novel",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Chapter {
    /// By its number (`c12`, `c12.5`, `v2c1`, `~extra`), so that it's the same chapter in
    /// every source and on every device. Never with a `:` in it.
    pub id: String,
    /// The source's own, to ask for it.
    #[serde(default)]
    pub sid: i64,
    pub title: String,
    /// Its number, for AniList (0: it has none, an extra or a notice).
    pub number: f64,
    /// When it came out (unix seconds; 0 unknown).
    pub at: i64,
    /// The volume it's in: a heading in the contents.
    #[serde(default)]
    pub part: String,
    /// Listed, but the site wants to be paid for it.
    #[serde(default)]
    pub locked: bool,
    /// Its page on the site.
    #[serde(default)]
    pub url: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Book {
    /// `anilist:30013`, or `sumi:<tag>-<id>` for a book of your own files.
    pub key: String,
    /// The source's book its chapters are from: `sumi:<tag>-<id>`.
    #[serde(default)]
    pub from: String,
    /// What that source is called, and its id.
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub source_id: i64,
    pub title: String,
    /// The title in its own script, when that's another one.
    #[serde(default)]
    pub native: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub cover: String,
    pub kind: Kind,
    /// About it, plain text; paragraphs apart by a blank line.
    #[serde(default)]
    pub summary: String,
    /// "Ongoing", "Complete", "On hiatus", or nothing.
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub tags: Vec<String>,
    /// Its page on the site.
    #[serde(default)]
    pub url: String,
    /// "en" or "ja".
    #[serde(default)]
    pub lang: String,
    #[serde(default)]
    pub adult: bool,
    /// Oldest first, as a contents page reads.
    #[serde(default)]
    pub chapters: Vec<Chapter>,
    /// The chapters that are on this device.
    #[serde(default)]
    pub downloaded: HashSet<String>,
    /// Its pages are read left to right.
    #[serde(default)]
    pub ltr: bool,
    /// Its source says it has pages, not one long strip.
    #[serde(default)]
    pub paged: bool,
    /// Its files are your own: there's nothing to download.
    #[serde(default)]
    pub local: bool,
}

impl Book {
    pub fn chapter(&self, id: &str) -> Option<(usize, &Chapter)> {
        self.chapters.iter().enumerate().find(|(_, c)| c.id == id)
    }

    /// The chapters you can read here.
    pub fn open_chapters(&self) -> impl Iterator<Item = &Chapter> {
        self.chapters.iter().filter(|c| !c.locked)
    }
}

/// A book as a list shows it, before its page is read.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Card {
    pub key: String,
    pub title: String,
    #[serde(default)]
    pub native: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub cover: String,
    pub kind: Kind,
    /// A short line: genre, figures, how many chapters.
    #[serde(default)]
    pub line: String,
    #[serde(default)]
    pub adult: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Page {
    pub url: String,
    pub w: u32,
    pub h: u32,
}

/// A piece of a chapter's text.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "k")]
pub enum Block {
    /// A paragraph: Markdown, and the same words plain.
    P { md: String, plain: String },
    Head { text: String },
    Picture { url: String },
    Rule,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "k")]
pub enum Content {
    Pages { pages: Vec<Page> },
    Text { blocks: Vec<Block> },
}

impl Content {
    pub fn words(&self) -> usize {
        match self {
            Content::Pages { .. } => 0,
            Content::Text { blocks } => blocks
                .iter()
                .map(|b| match b {
                    Block::P { plain, .. } => count_words(plain),
                    Block::Head { text } => count_words(text),
                    _ => 0,
                })
                .sum(),
        }
    }
}

/// Words in English, and characters / 2 in Japanese (a reader takes in about
/// 500 characters a minute, as against 250 words).
pub fn count_words(s: &str) -> usize {
    let cjk = s.chars().filter(|c| is_cjk(*c)).count();
    s.split_whitespace().count() + cjk / 2
}

pub fn is_cjk(c: char) -> bool {
    matches!(c as u32, 0x3040..=0x30ff | 0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xf900..=0xfaff | 0xff66..=0xff9f | 0xac00..=0xd7af)
}

/// Whether a piece of text is mostly in Japanese (or Chinese, or Korean).
pub fn mostly_cjk(s: &str) -> bool {
    let letters = s.chars().filter(|c| c.is_alphabetic()).count();
    letters > 0 && s.chars().filter(|c| is_cjk(*c)).count() * 3 >= letters
}

/// A chapter's number from its name: "#012", "Chapter 12", "Episode 12.5",
/// "第12話", "12. Good Morning". 0 when there's none.
pub fn number_in(name: &str) -> f64 {
    let s = name.trim();
    if let Some(rest) = s.strip_prefix('#') {
        return lead_number(rest);
    }
    // a word for it, then the number
    let lower = s.to_lowercase();
    for word in ["chapter", "episode", "ep.", "ep ", "ch.", "ch ", "part"] {
        for (at, _) in lower.match_indices(word) {
            // a word of its own ("deep 3" isn't an episode)
            if lower[..at].chars().next_back().is_some_and(char::is_alphabetic) {
                continue;
            }
            let n = lead_number(lower[at + word.len()..].trim_start_matches([' ', '.', ':']));
            if n > 0.0 {
                return n;
            }
        }
    }
    // 第12話, 第十二話 isn't read
    if let Some(at) = s.find('第') {
        let n = lead_number(&s[at + '第'.len_utf8()..]);
        if n > 0.0 {
            return n;
        }
    }
    lead_number(s)
}

fn lead_number(s: &str) -> f64 {
    let s: String = s
        .chars()
        .map(|c| match c {
            '０'..='９' => char::from_u32(c as u32 - '０' as u32 + '0' as u32).unwrap_or(c),
            '．' => '.',
            c => c,
        })
        .collect();
    let digits: String = s.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    let digits = digits.trim_end_matches('.');
    if digits.is_empty() || digits.starts_with('.') {
        return 0.0;
    }
    digits.parse().unwrap_or(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chapter_numbers() {
        assert_eq!(number_in("#001"), 1.0);
        assert_eq!(number_in("#1201"), 1201.0);
        assert_eq!(number_in("Chapter 12: Shuri"), 12.0);
        assert_eq!(number_in("Episode 7.5"), 7.5);
        assert_eq!(number_in("12. Good Morning Brother"), 12.0);
        assert_eq!(number_in("第１２話　人類の救世主"), 12.0);
        assert_eq!(number_in("Prologue"), 0.0);
        assert_eq!(number_in("Ex"), 0.0);
        assert_eq!(number_in("S2 Ep. 3"), 3.0);
    }

    #[test]
    fn reading_time_counts_japanese_by_characters() {
        assert_eq!(count_words("one two three"), 3);
        assert_eq!(count_words("「これでわかったでしょう？」"), 6);
        assert!(mostly_cjk("そんな事実はありません"));
        assert!(!mostly_cjk("Mother of Learning"));
    }
}

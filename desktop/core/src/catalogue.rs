//! Every module there is, whether or not it's on this computer: what it's
//! called, what it does, what it needs, and what it keeps, so it can all go
//! when it's taken off.

use crate::Icons;
use slint::Image;

type Icon = fn(&Icons<'static>) -> Image;

/// Something you can pick.
pub struct Choice {
    pub id: &'static str,
    pub name: &'static str,
    /// What it does, in a sentence.
    pub words: &'static str,
    pub icon: Icon,
    /// Where its room opens; empty for something that isn't a room.
    pub home: &'static str,
    /// The room it adds to, which comes with it.
    pub needs: &'static [&'static str],
    /// The parts it's made of besides its own library. Rooms share these; one
    /// is on this computer while a room here uses it.
    pub parts: &'static [&'static str],
    /// What it keeps, in words, for when it's taken off.
    pub keeps: &'static str,
    pub kept: Kept,
}

/// Where a module's things are, to delete when you ask for that.
#[derive(Default)]
pub struct Kept {
    /// In the state folder.
    pub state: &'static [&'static str],
    /// Beside the database.
    pub data: &'static [&'static str],
    /// In the cache folder. This goes with the module either way.
    pub cache: &'static [&'static str],
    /// Keys in desktop.json.
    pub choices: &'static [&'static str],
    /// Statements for the database. One that fails (the table was never made)
    /// is passed over.
    pub sql: &'static [&'static str],
}

pub const ROOMS: &[Choice] = &[
    Choice {
        id: "videos",
        name: "Videos",
        words: "YouTube channels you follow, search and live streams.",
        icon: |i| i.get_monitor_play(),
        home: "today",
        needs: &[],
        parts: &["player", "mpv", "youtube-tools"],
        keeps: "The channels you follow, what you've watched, and your YouTube sign-in.",
        kept: Kept {
            state: &[],
            data: &["youtube-login"],
            cache: &[],
            choices: &["seen", "autoplay", "hide_watched", "video_fallback"],
            sql: &[
                "DELETE FROM history WHERE platform='youtube'",
                "DELETE FROM settings WHERE key IN ('notify_live','quiet_hours')",
                "DROP TABLE subscriptions",
            ],
        },
    },
    Choice {
        id: "anime",
        name: "Anime",
        words: "The airing schedule, your AniList and episodes to watch.",
        icon: |i| i.get_tv(),
        home: "anime",
        needs: &[],
        parts: &["player", "mpv", "anilist"],
        keeps: "Your place in episodes, and how the room is set. Your list stays on AniList.",
        kept: Kept {
            state: &[],
            data: &[],
            cache: &["upscaling"],
            choices: &["anime", "anime_quality", "anime_upscale", "browse", "profile_edit", "watch_party"],
            sql: &["DELETE FROM history WHERE platform='anime'", "DELETE FROM settings WHERE key IN ('anime_sub_pref','anime_auto_skip')"],
        },
    },
    Choice {
        id: "films",
        name: "Films & Series",
        words: "Films and series from Stremio add-ons, free films and your own files.",
        icon: |i| i.get_film(),
        home: "films",
        needs: &[],
        parts: &["player", "mpv"],
        keeps: "Your lists, ratings, places and add-ons. Files in your folders are never touched.",
        kept: Kept {
            state: &["films.json", "films-old.json", "movies.json"],
            data: &[],
            cache: &["films"],
            choices: &["film_quality"],
            sql: &["DELETE FROM history WHERE platform='film'"],
        },
    },
    Choice {
        id: "p2p",
        name: "P2P streams",
        words: "Plays films and series from other people's computers (BitTorrent). They can see your IP address while one plays.",
        icon: |i| i.get_layers(),
        home: "",
        needs: &["films"],
        parts: &[],
        keeps: "",
        kept: Kept { state: &[], data: &[], cache: &["p2p"], choices: &[], sql: &[] },
    },
    Choice {
        id: "read",
        name: "Read",
        words: "Manga and webtoons, found on AniList and read from sources you add or your own files.",
        icon: |i| i.get_book_open(),
        home: "read",
        needs: &[],
        parts: &["anilist"],
        keeps: "The titles on your desk, your place in each, your sources, and downloads.",
        kept: Kept { state: &["read.json", "read-before.json", "read-broken.json", "read-server.json", "sumidoku"], data: &["sumidoku"], cache: &["read", "read-pages", "sumidoku"], choices: &["read", "read_source"], sql: &[] },
    },
    Choice {
        id: "podcasts",
        name: "Podcasts",
        words: "Shows you follow, bookmarks inside episodes and offline downloads.",
        icon: |i| i.get_waves(),
        home: "podcasts",
        needs: &[],
        parts: &["mpv"],
        keeps: "Your shows, your places, the moments you marked, and downloaded episodes.",
        kept: Kept {
            state: &[],
            data: &["podcasts"],
            cache: &[],
            choices: &["podcasts"],
            sql: &[
                "DROP TABLE podcast_queue",
                "DROP TABLE podcast_marks",
                "DROP TABLE podcast_transcripts",
                "DROP TABLE podcast_episodes",
                "DROP TABLE podcasts",
            ],
        },
    },
    Choice {
        id: "news",
        name: "News",
        words: "RSS, Atom and JSON feeds with a reader.",
        icon: |i| i.get_newspaper(),
        home: "news",
        needs: &[],
        parts: &[],
        keeps: "Your feeds and what you've read.",
        kept: Kept { state: &["news.json"], data: &[], cache: &["news-stories.json", "news-pages"], choices: &["news"], sql: &[] },
    },
    Choice {
        id: "mail",
        name: "Mail",
        words: "Proton Mail (through Bridge), Gmail, Outlook, or any IMAP account.",
        icon: |i| i.get_mail(),
        home: "mail",
        needs: &[],
        parts: &[],
        keeps: "Your accounts, their passwords, drafts, and the copies of your mail on this computer. Your mail stays on its server.",
        kept: Kept { state: &["mail"], data: &[], cache: &["mail-files"], choices: &["mail"], sql: &[] },
    },
    Choice {
        id: "calendar",
        name: "Calendar",
        words: "Your days in one place: Google, iCloud, Outlook, Notion and others, or only on this computer. With tasks.",
        icon: |i| i.get_calendar_days(),
        home: "calendar",
        needs: &[],
        parts: &[],
        keeps: "The calendars that are only on this computer, your accounts, and the copies of the calendars they hold. What's on a server stays there.",
        kept: Kept { state: &["calendar"], data: &[], cache: &[], choices: &["calendar"], sql: &[] },
    },
    Choice {
        id: "chat",
        name: "Chat",
        words: "Encrypted conversations over Matrix, on any server.",
        icon: |i| i.get_message_square(),
        home: "chat",
        needs: &[],
        parts: &["mpv"],
        keeps: "Your sign-ins, the keys to your encrypted messages, and the copies of your conversations on this computer. Without a recovery key, old encrypted messages can't be read again.",
        kept: Kept { state: &["chat"], data: &[], cache: &["chat", "chat-open"], choices: &["chat", "chat_emoji"], sql: &[] },
    },
    Choice {
        id: "calls",
        name: "Calls",
        words: "Voice and video calls in Chat, encrypted, with your screen if you share it. The server that carries a call sees your IP address.",
        icon: |i| i.get_phone(),
        home: "",
        needs: &["chat"],
        parts: &[],
        keeps: "",
        kept: Kept { state: &[], data: &[], cache: &[], choices: &["calls"], sql: &[] },
    },
    Choice {
        id: "games",
        name: "Minigames",
        words: "Chess with friends or against the computer, and puzzles.",
        icon: |i| i.get_origami(),
        home: "games",
        needs: &[],
        parts: &[],
        keeps: "Your games, the puzzles you've solved, and your Lichess sign-in. Games on Lichess stay there.",
        kept: Kept { state: &["games"], data: &[], cache: &[], choices: &["games"], sql: &[] },
    },
    Choice {
        id: "assistant",
        name: "Assistant",
        words: "A local AI you can write or talk to. It searches your other rooms and asks before it sends anything.",
        icon: |i| i.get_enso(),
        home: "assistant",
        needs: &[],
        parts: &["speech"],
        keeps: "Your conversations with it, and the models Tubcal downloaded for it. Models in an Ollama of your own stay there.",
        kept: Kept { state: &["assistant"], data: &[], cache: &["assistant"], choices: &["assistant"], sql: &[] },
    },
    Choice {
        id: "phone",
        name: "Phone",
        words: "Links Tubcal for Android to this computer: your things stay the same on both, and the phone can ask the Assistant here.",
        icon: |i| i.get_smartphone(),
        home: "",
        needs: &[],
        parts: &[],
        keeps: "The phones you've linked. They have to be linked again afterwards.",
        kept: Kept { state: &["phone"], data: &[], cache: &[], choices: &[], sql: &[] },
    },
];

/// The parts rooms share, before the rooms: a room can use them as it starts.
const SHARED: [&str; 2] = ["anilist", "player"];

/// What a shared part keeps, gone with the last room that used it.
pub const ANILIST_KEPT: &[&str] = &["DELETE FROM oauth WHERE provider='anilist'"];

pub fn choice(id: &str) -> Option<&'static Choice> {
    ROOMS.iter().find(|r| r.id == id)
}

/// Where a module stands among the others. What the last ones lay over the window
/// covers the rest: the player, and over it a call.
pub fn place(id: &str) -> usize {
    // what's laid over what: a sheet of the mail under Videos', and so on
    const ORDER: [&str; 16] = ["anilist", "phone", "mail", "calendar", "chat", "games", "videos", "anime", "films", "p2p", "read", "podcasts", "news", "player", "assistant", "calls"];
    ORDER.iter().position(|x| *x == id).unwrap_or(ORDER.len())
}

/// Every part these choices are made of, shared ones first, each once.
pub fn parts_of<'a>(chosen: impl IntoIterator<Item = &'a str>) -> Vec<&'static str> {
    let mut rooms: Vec<&'static Choice> = Vec::new();
    for id in chosen {
        let Some(c) = choice(id) else { continue };
        for id in c.needs.iter().chain([&c.id]) {
            if let Some(c) = choice(id)
                && !rooms.iter().any(|r| r.id == c.id)
            {
                rooms.push(c);
            }
        }
    }
    let mut parts: Vec<&'static str> = Vec::new();
    for part in rooms.iter().flat_map(|c| c.parts.iter()).chain(rooms.iter().map(|c| &c.id)) {
        if !parts.contains(part) {
            parts.push(part);
        }
    }
    parts.sort_by_key(|p| (choice(p).is_some(), SHARED.iter().position(|s| s == p)));
    parts
}

/// A part that's a library with a `Module` in it. The others are files.
pub fn is_library(part: &str) -> bool {
    choice(part).is_some() || SHARED.contains(&part)
}

/// A section of Settings.
pub struct SectionOf {
    pub key: &'static str,
    pub name: &'static str,
    pub icon: Icon,
    /// The window's own: always there.
    pub own: bool,
    pub apart: bool,
}

const fn section(key: &'static str, name: &'static str, icon: Icon) -> SectionOf {
    SectionOf { key, name, icon, own: false, apart: false }
}

pub const SECTIONS: &[SectionOf] = &[
    SectionOf { key: "appearance", name: "Appearance", icon: |i| i.get_palette(), own: true, apart: false },
    section("playback", "Playback", |i| i.get_circle_play()),
    section("subtitles", "Subtitles", |i| i.get_captions()),
    section("videos", "Videos", |i| i.get_monitor_play()),
    section("anime", "Anime", |i| i.get_tv()),
    section("news", "News", |i| i.get_newspaper()),
    section("films", "Films & Series", |i| i.get_film()),
    section("read", "Read", |i| i.get_book_open()),
    section("podcasts", "Podcasts", |i| i.get_waves()),
    section("mail", "Mail", |i| i.get_mail()),
    section("calendar", "Calendar", |i| i.get_calendar_days()),
    section("chat", "Chat", |i| i.get_message_square()),
    section("games", "Minigames", |i| i.get_origami()),
    section("assistant", "Assistant", |i| i.get_enso()),
    section("phone", "Phone", |i| i.get_smartphone()),
    SectionOf { key: "modules", name: "Modules", icon: |i| i.get_layers(), own: true, apart: true },
    SectionOf { key: "keys", name: "Keys", icon: |i| i.get_keyboard(), own: true, apart: false },
    SectionOf { key: "about", name: "About", icon: |i| i.get_info(), own: true, apart: false },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_room_brings_only_what_it_uses() {
        assert_eq!(parts_of(["news"]), ["news"]);
        assert_eq!(parts_of(["podcasts"]), ["mpv", "podcasts"]);
        // P2P comes with the room it adds to, and a shared part comes once
        let films = parts_of(["p2p"]);
        assert!(films.contains(&"films") && films.contains(&"p2p") && films.contains(&"player") && !films.contains(&"youtube-tools"));
        let both = parts_of(["anime", "read"]);
        assert_eq!(both.iter().filter(|p| **p == "anilist").count(), 1);
        // a library is loaded after the parts it leans on
        let at = |p: &str| both.iter().position(|x| *x == p).unwrap();
        assert!(at("anilist") < at("anime") && at("player") < at("anime"));
        assert!(parts_of(["nothing"]).is_empty());
    }

    #[test]
    fn every_choice_is_known_to_the_rest() {
        for c in ROOMS {
            assert!(place(c.id) < 16, "{} has a place", c.id);
            assert!(c.needs.iter().all(|n| choice(n).is_some()));
            assert!(c.home.is_empty() || SECTIONS.iter().any(|s| s.key == c.id), "{}'s settings", c.id);
        }
        for (i, s) in SECTIONS.iter().enumerate() {
            assert!(SECTIONS[i + 1..].iter().all(|t| t.key != s.key));
        }
    }
}

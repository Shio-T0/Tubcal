//! Telling you that somebody wrote, while you're elsewhere.

use super::*;
use crate::matrix::engine::Notice;
use tubcal_core::desk;

/// What a notice says: nothing of the message unless you asked for it.
fn words(n: &Notice, show: bool) -> (String, String) {
    if n.invite {
        let title = if n.direct { format!("{} wants to write to you", n.who) } else { format!("{} invites you", n.who) };
        return (title, if n.direct { String::new() } else { n.room_name.clone() });
    }
    let title = if n.direct { n.who.clone() } else { format!("{} · {}", n.who, n.room_name) };
    (title, if show { n.words.clone() } else { "A new message".into() })
}

pub fn came(n: Notice) {
    let p = prefs::prefs();
    if p.notify == "none" {
        return;
    }
    let c = list::card(&list::key(&n.account, &n.room));
    let named = c.as_ref().is_some_and(|c| c.mentions > 0);
    if p.notify == "people" && !n.direct && !named && !n.invite {
        return;
    }
    // you're looking at it
    if desk::in_front() && nav::current().starts_with("chat") && (n.invite || open_key() == Some(list::key(&n.account, &n.room))) {
        return;
    }
    let (title, body) = words(&n, p.notify_words);
    desk::notice("mail-unread", &title, &body);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_notice_keeps_the_message_to_itself() {
        let n = Notice { account: "a".into(), room: "!r".into(), room_name: "Tea".into(), who: "Anna".into(), direct: false, words: "the secret".into(), invite: false };
        assert_eq!(words(&n, false), ("Anna · Tea".into(), "A new message".into()));
        assert_eq!(words(&n, true).1, "the secret");
        assert_eq!(words(&Notice { direct: true, ..n.clone() }, false).0, "Anna");
        assert_eq!(words(&Notice { invite: true, ..n }, false), ("Anna invites you".into(), "Tea".into()));
    }
}

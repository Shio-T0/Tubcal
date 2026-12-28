//! Telling you that somebody wrote, while you're elsewhere.

use super::gather;
use super::*;
use crate::matrix::engine::Notice;
use tubcal_core::desk;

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
    let (title, body) = gather::notice(&n, p.notify_words);
    desk::notice("mail-unread", &title, &body);
}

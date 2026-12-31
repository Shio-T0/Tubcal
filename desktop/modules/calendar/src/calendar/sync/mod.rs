//! The servers. Each kind reads its calendars into iCalendar's text and writes your
//! changes back in its own way; the store and the pages know nothing of it.

pub mod caldav;
mod dav;
pub mod feed;
pub mod google;
pub mod graph;
pub mod notion;

use super::net::{Res, Trouble, away};
use super::oauth::{self, SECRETS};
use super::store::{Account, Cal, Kept, Kind};
use rusqlite::Connection;

pub trait Remote {
    /// The account's calendars, as they are there.
    fn calendars(&self) -> Res<Vec<Cal>>;
    /// Reads what's new in one since the last look into the store, and says where the
    /// next one starts. `seen` marks what was met in a whole look. `Gone`: the place
    /// the last one left off is too old, and it has to be read from the start.
    fn look(&self, c: &Connection, cal: &Cal, seen: i64) -> Res<String>;
    /// Sends one change of yours, and puts down in the store how it is there now.
    fn send(&self, c: &Connection, cal: &Cal, k: &Kept) -> Res<()>;
}

/// The way to an account, signed in.
pub fn of(a: &Account) -> Res<Box<dyn Remote>> {
    Ok(match a.kind {
        Kind::Caldav => {
            let password = SECRETS.get(&a.id, "password").ok_or_else(|| Trouble::SignIn("The password is missing.".into()))?;
            Box::new(caldav::Caldav { a: a.clone(), password })
        }
        Kind::Google => Box::new(google::Google { a: a.clone(), token: oauth::access(a)? }),
        Kind::Outlook => Box::new(graph::Graph { a: a.clone(), token: oauth::access(a)? }),
        Kind::Notion => Box::new(notion::Notion::new(a.clone(), oauth::access(a)?)?),
    })
}

/// Who's signed in, and what else is to be known before the first look.
pub fn meet(a: &mut Account) -> Res<()> {
    match a.kind {
        Kind::Caldav => {
            let password = SECRETS.get(&a.id, "password").ok_or_else(|| away("The password is missing."))?;
            caldav::meet(a, &password)
        }
        Kind::Google => google::meet(a),
        Kind::Outlook => graph::meet(a),
        Kind::Notion => {
            a.sends = true;
            Ok(())
        }
    }
}

#[cfg(test)]
mod live;

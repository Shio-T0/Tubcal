//! Two changes to the same event: yours here, and somebody's on the server. What
//! you changed is laid over theirs, line by line, so both stay unless they're about
//! the same thing; then yours does.

use super::event::{Item, key};
use super::ics::{Comp, Prop};

const STAMPS: [&str; 4] = ["DTSTAMP", "LAST-MODIFIED", "SEQUENCE", "CREATED"];

/// `mine`, which came from `base`, over `theirs`.
pub fn over(mine: &Item, base: &Item, theirs: &Item) -> Item {
    let id = |it: &Item, i: usize| it.events[i].rid.as_ref().map(key).unwrap_or_default();
    let find = |it: &Item, k: &str| (0..it.events.len()).find(|i| id(it, *i) == k);
    let mut tree = theirs.tree.clone();
    let at = |tree: &Comp, k: &str| {
        tree.comps.iter().position(|c| c.name != "VTIMEZONE" && c.prop("RECURRENCE-ID").and_then(Prop::when).as_ref().map(key).unwrap_or_default() == k)
    };
    for i in 0..mine.events.len() {
        let k = id(mine, i);
        let m = mine.comp(i);
        match (find(base, &k), at(&tree, &k)) {
            // both have it: what I changed goes over
            (Some(b), Some(t)) => lay(m, base.comp(b), &mut tree.comps[t]),
            // they took a day out that I changed: it stays out unless I did change it
            (Some(b), None) => {
                if m.props.iter().filter(|p| !STAMPS.contains(&p.name.as_str())).ne(base.comp(b).props.iter().filter(|p| !STAMPS.contains(&p.name.as_str()))) {
                    tree.comps.push(m.clone());
                }
            }
            (None, Some(t)) => tree.comps[t] = m.clone(),
            (None, None) => tree.comps.push(m.clone()),
        }
    }
    // the days I put back as they were
    for i in 0..base.events.len() {
        let k = id(base, i);
        if find(mine, &k).is_none()
            && let Some(t) = at(&tree, &k)
        {
            tree.comps.remove(t);
        }
    }
    // zones my times name
    for z in mine.tree.comps.iter().filter(|c| c.name == "VTIMEZONE") {
        if !tree.comps.iter().any(|c| c.name == "VTIMEZONE" && c.text("TZID") == z.text("TZID")) {
            tree.comps.insert(0, z.clone());
        }
    }
    Item::of(tree).unwrap_or_else(|| mine.clone())
}

fn lay(mine: &Comp, base: &Comp, theirs: &mut Comp) {
    let mut names: Vec<&str> = mine.props.iter().chain(&base.props).map(|p| p.name.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    let of = |c: &Comp, n: &str| c.props.iter().filter(|p| p.name == n).cloned().collect::<Vec<Prop>>();
    for n in names {
        if STAMPS.contains(&n) {
            continue;
        }
        let (m, b, t) = (of(mine, n), of(base, n), of(theirs, n));
        if m == b || m == t {
            continue;
        }
        if matches!(n, "ATTENDEE" | "EXDATE" | "RDATE") {
            // lists: who and what I added or took away
            for p in &b {
                if !m.contains(p) {
                    theirs.props.retain(|x| x != p);
                }
            }
            for p in m.iter().filter(|p| !b.contains(p)) {
                theirs.props.retain(|x| x.name != n || !x.value.eq_ignore_ascii_case(&p.value));
                theirs.props.push(p.clone());
            }
            continue;
        }
        let i = theirs.props.iter().position(|p| p.name == n).unwrap_or(theirs.props.len());
        theirs.drop(n);
        for (j, p) in m.into_iter().enumerate() {
            theirs.props.insert((i + j).min(theirs.props.len()), p);
        }
    }
    let bells = |c: &Comp| c.comps.iter().filter(|a| a.name == "VALARM").cloned().collect::<Vec<_>>();
    if bells(mine) != bells(base) {
        theirs.comps.retain(|a| a.name != "VALARM");
        theirs.comps.extend(bells(mine));
    }
    let n = |c: &Comp| c.text("SEQUENCE").parse::<u32>().unwrap_or(0);
    let most = n(mine).max(n(theirs));
    if most > 0 {
        theirs.set(Prop::new("SEQUENCE", most.to_string()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn it(props: &str) -> Item {
        Item::read_all(&format!("BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:a\nDTSTART:20261224T100000Z\n{props}\nEND:VEVENT\nEND:VCALENDAR")).remove(0)
    }

    #[test]
    fn both_changes_stay() {
        let base = it("SUMMARY:Tea\nLOCATION:Home\nATTENDEE:mailto:a@x\nATTENDEE:mailto:b@x");
        let mine = it("SUMMARY:Tea and cake\nLOCATION:Home\nATTENDEE:mailto:a@x\nATTENDEE:mailto:c@x");
        let theirs = it("SUMMARY:Tea\nLOCATION:Garden\nDESCRIPTION:Bring a hat\nATTENDEE;PARTSTAT=ACCEPTED:mailto:a@x\nATTENDEE:mailto:b@x");
        let m = over(&mine, &base, &theirs);
        let e = &m.events[0];
        assert_eq!((e.title.as_str(), e.place.as_str(), e.notes.as_str()), ("Tea and cake", "Garden", "Bring a hat"));
        let who: Vec<&str> = e.guests.iter().map(|g| g.email.as_str()).collect();
        assert_eq!(who, ["a@x", "c@x"]);
        assert_eq!(e.guests[0].answer, super::super::event::Answer::Yes);
    }

    #[test]
    fn about_the_same_thing_yours_stays() {
        let m = over(&it("SUMMARY:Mine"), &it("SUMMARY:Before"), &it("SUMMARY:Theirs"));
        assert_eq!(m.events[0].title, "Mine");
        // something taken away is a change too
        let m = over(&it("SUMMARY:x"), &it("SUMMARY:x\nLOCATION:Here"), &it("SUMMARY:x\nLOCATION:Here\nURL:https://a.test/"));
        assert_eq!((m.events[0].place.as_str(), m.events[0].link.as_str()), ("", "https://a.test/"));
    }
}

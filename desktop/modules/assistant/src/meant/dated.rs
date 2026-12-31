//! What's asked of a calendar in so many words: "what do I have tomorrow", "add dentist
//! tuesday 3pm to my calendar", "remind me to call Ana at five", "move the dentist to
//! friday". Which days are meant, and which thing, the calendar says itself.

use super::{Said, plainly, sentences};
use tubcal_core::ask::sound::{number, ordinal};

#[derive(Clone, Debug, PartialEq)]
pub enum Dated {
    /// What's on, or whether there's time.
    Days,
    /// Something new, as it was said; `task` is something to do.
    New { line: String, task: bool, calendar: String },
    /// Every way it can be taken apart into what's moved and to when.
    Move(Vec<(String, String)>),
    Delete(String),
    Done(String),
    /// All there is to do.
    Tasks,
    /// To see the calendar at some days: which.
    Show(String),
    /// When, where or with whom something is, by its name.
    About(String),
}

const WEEKDAYS: &str = " monday mondays tuesday tuesdays wednesday wednesdays thursday thursdays friday fridays saturday saturdays sunday sundays mon tue wed thu fri sat sun ";
const MONTHS: &str = " january february march april may june july august september october november december ";
const TIMES: &str = " today tonight tomorrow yesterday week weeks weekend month morning afternoon evening night noon midnight day days year hour hours today's tomorrow's week's ";
/// Words that speak of a calendar, whatever the day.
const CALENDAR: &str = " calendar calendars schedule agenda diary appointment appointments meeting meetings event events ";
/// All the others there can be in such a question. One that isn't here is about something,
/// and then it's looked for.
const REST: &str = " and or like on in at for the this that coming upcoming up to do doing have got having been going planned scheduled booked arranged set plans plan between until till from after before around about still else left rest of my i i'm i've we our me a an any anything something there there's is are be will would look looks looking time free busy available open full am pm a.m p.m o'clock next last following past early late later all whole entire only just \
 task tasks thing things what what's whats which when when's how how's do does tell show read give see now not my o clock much ";

fn among(all: &str, w: &str) -> bool {
    all.contains(&format!(" {w} "))
}

/// The days, when nothing else is in the question.
fn days(s: &Said, q: &str) -> bool {
    let first = s.low[0].as_str();
    let asks = q.contains('?') || matches!(first, "what" | "what's" | "whats" | "when" | "when's" | "how" | "how's" | "do" | "have" | "am" | "are" | "is" | "anything" | "tell" | "read" | "which" | "any" | "show");
    // "show me my calendar" is to see it
    let shown = first == "show" && !(0..s.low.len()).any(|i| super::is(&s.low[i..], "what i have"));
    let digits = |w: &str| w.starts_with(|c: char| c.is_ascii_digit());
    let known = |i: usize| {
        let w = s.low[i].as_str();
        among(WEEKDAYS, w) || among(MONTHS, w) || among(TIMES, w) || among(CALENDAR, w) || among(REST, w) || digits(w) || ordinal(w).is_some() || number(&s.low[i..]).is_some()
            || w == "and" && s.has("between")
    };
    let timed = s.low.iter().any(|w| among(WEEKDAYS, w) || among(MONTHS, w) && w != "may" || among(TIMES, w) || digits(w));
    let of_mine = s.low.iter().any(|w| matches!(w.as_str(), "i" | "i'm" | "i've" | "my" | "me" | "we" | "our"));
    let calendar = s.low.iter().any(|w| among(CALENDAR, w));
    // "what do I do today?" is as good as any other question of the day
    let of_a_day = s.low.iter().any(|w| matches!(w.as_str(), "have" | "got" | "free" | "busy" | "available" | "doing" | "on" | "planned" | "scheduled" | "plans" | "day" | "week" | "look" | "do" | "time" | "going"));
    asks && !shown && (0..s.low.len()).all(known) && (calendar && (timed || of_mine) || timed && of_mine && of_a_day)
}

/// "What's on my to-do list?", "what do I still have to do?", without a day.
fn tasks(s: &Said) -> bool {
    const OF: &str = " what what's whats which are is my the a tasks task to-do to-dos todo todos to do list lists open left still have got i i've on any pending all tell show me read out outstanding need needs anything something else there there's things thing be done now give list ";
    let of_tasks = s.low.iter().any(|w| matches!(w.as_str(), "task" | "tasks" | "to-do" | "to-dos" | "todo" | "todos")) || s.has("i") && s.low.windows(2).any(|w| w[0] == "to" && w[1] == "do") && (s.has("have") || s.has("need"));
    of_tasks && s.low.iter().all(|w| among(OF, w)) && matches!(s.low[0].as_str(), "what" | "what's" | "whats" | "which" | "tell" | "read" | "list" | "give" | "do" | "any" | "are" | "is")
}

/// "Show me my calendar for february": what to open.
fn show(all: &Said) -> Option<Dated> {
    let mut s = Said { raw: all.raw.clone(), low: all.low.clone() };
    s.front(&["show me", "show", "open up", "open", "bring up", "pull up", "display", "go to", "take me to", "let me see"]).then_some(())?;
    while s.front(&["my", "the", "our"]) {}
    let known = (0..s.low.len()).all(|i| {
        let w = s.low[i].as_str();
        among(WEEKDAYS, w) || among(MONTHS, w) || among(TIMES, w) || among(CALENDAR, w) || matches!(w, "for" | "on" | "in" | "of" | "at" | "next" | "last" | "this" | "the" | "coming") || w.starts_with(|c: char| c.is_ascii_digit()) || ordinal(w).is_some()
    });
    let timed = s.low.iter().any(|w| among(WEEKDAYS, w) || among(MONTHS, w) || among(TIMES, w));
    let calendar = s.low.iter().any(|w| matches!(w.as_str(), "calendar" | "schedule" | "agenda"));
    if !(known && timed && calendar) {
        return None;
    }
    for i in (0..s.low.len()).rev().filter(|i| among(CALENDAR, &all.low[all.low.len() - s.low.len() + i])).collect::<Vec<_>>() {
        s.cut(i, 1);
    }
    s.front(&["for", "on", "in", "of", "at"]);
    Some(Dated::Show(s.text()))
}

/// Not the name of anything: "add it to my calendar" is for the model to make out.
fn nameless(s: &Said) -> bool {
    const IT: &[&str] = &["it", "that", "this", "them", "these", "those", "one", "everything", "all", "both"];
    s.low.is_empty() || IT.contains(&s.low[0].as_str()) || s.low.iter().any(|w| matches!(w.as_str(), "you" | "mentioned" | "invite" | "inviting" | "it" | "them"))
        || s.low.len() < 3 && s.only(&["a", "an", "the", "new", "event", "appointment", "meeting", "task", "reminder", "something"])
}

/// "to my work calendar", "in the calendar": taken out, with the calendar's name.
fn calendar_named(s: &mut Said) -> Option<String> {
    for i in 0..s.low.len() {
        if !matches!(s.low[i].as_str(), "to" | "in" | "into" | "on" | "onto" | "from" | "off" | "out") {
            continue;
        }
        let mut j = i + 1;
        if s.low[i] == "out" && s.low.get(j).is_some_and(|w| w == "of") {
            j += 1;
        }
        if s.low.get(j).is_some_and(|w| matches!(w.as_str(), "my" | "the" | "our")) {
            j += 1;
        }
        // the name before it is one or two words
        if let Some(n) = (0..3).find(|n| s.low.get(j + n).is_some_and(|w| matches!(w.as_str(), "calendar" | "schedule" | "agenda" | "diary"))) {
            let name = s.raw[j..j + n].join(" ");
            s.cut(i, j + n + 1 - i);
            return Some(name);
        }
    }
    None
}

fn new(all: &Said) -> Option<Dated> {
    let mut s = Said { raw: all.raw.clone(), low: all.low.clone() };
    let event = |s: Said, task: bool, calendar: String| (!nameless(&s)).then(|| Dated::New { line: s.text(), task, calendar });
    if s.front(&["remind me", "set a reminder", "set me a reminder", "add a reminder", "create a reminder", "make a reminder", "new reminder"]) {
        // "remind me what I said" asks, and "an hour before the dentist" is about the dentist
        if matches!(s.low[0].as_str(), "what" | "who" | "when" | "where" | "why" | "how" | "which" | "if" | "of" | "that") || s.has("before") || s.has("when") {
            return None;
        }
        let name = calendar_named(&mut s).unwrap_or_default();
        while s.front(&["to", "for", "about", "that i have to", "that i need to"]) {}
        return event(s, true, name);
    }
    let verb = ["add", "put", "enter", "write", "note down", "note", "save", "book", "schedule", "create", "make", "set up", "set", "plan", "arrange", "new"].iter().find(|v| super::is(&s.low, v)).copied()?;
    s.cut(0, super::count(verb));
    if s.low.is_empty() {
        return None;
    }
    // "add milk to my to-do list"
    let list = s.out(&["to my to-do list", "to my todo list", "to my to do list", "to my task list", "to my tasks", "to the to-do list", "to the todo list", "to the task list", "to my list of tasks", "on my to-do list", "on my todo list", "on my to do list", "on my task list"]);
    let calendar = calendar_named(&mut s);
    while s.front(&["me", "a", "an", "the", "another", "new"]) {}
    let kind = |s: &Said, all: &[&str]| all.iter().find(|p| super::is(&s.low, p)).map(|p| super::count(p));
    let mut task = list;
    // "plan a trip from the 10th to the 13th of january"
    let when = |w: &String| among(WEEKDAYS, w) || among(MONTHS, w) || matches!(w.as_str(), "tomorrow" | "today" | "tonight");
    // "add dentist on friday at 9"
    let hour = |i: usize| s.low[i] == "at" && s.low.get(i + 1).is_some_and(|w| w.starts_with(|c: char| c.is_ascii_digit()) || number(&[w.clone()]).is_some());
    let timed = s.low.iter().any(when) && (verb == "plan" || (0..s.low.len()).any(hour));
    let mut named = list || calendar.is_some() || verb == "schedule" || timed;
    if let Some(n) = kind(&s, &["task", "to-do", "todo", "to do", "reminder"]) {
        s.cut(0, n);
        (task, named) = (true, true);
    } else if let Some(n) = kind(&s, &["calendar event", "calendar entry", "event", "entry"]) {
        s.cut(0, n);
        named = true;
    } else if kind(&s, &["appointment", "meeting"]).is_some() {
        named = true;
    }
    if !named {
        return None;
    }
    while s.front(&["called", "named", "titled", "to", "for", "about", "that says", "a", "an", "the"]) {}
    event(s, task, calendar.unwrap_or_default())
}

/// "The dentist friday at 9 and the haircut at 11": what each is, when every part of it
/// has a name; none when one hasn't.
pub fn several(line: &str) -> Vec<String> {
    let mut out = vec![];
    for part in line.split(" and ") {
        let mut s = Said { raw: part.split_whitespace().map(str::to_string).collect(), low: part.split_whitespace().map(|w| w.to_lowercase()).collect() };
        while s.front(&["also", "then", "to", "add", "put", "remind me to", "remind me", "a", "an", "the", "another"]) {}
        let named = s.low.iter().any(|w| {
            let w = w.trim_matches(|c: char| !c.is_alphanumeric());
            !w.is_empty() && !w.starts_with(|c: char| c.is_ascii_digit()) && number(&[w.to_string()]).is_none() && ordinal(w).is_none() && ![WEEKDAYS, MONTHS, TIMES, REST].iter().any(|l| among(l, w))
        });
        if !named {
            return vec![];
        }
        out.push(s.text());
    }
    out
}

fn done(all: &Said) -> Option<Dated> {
    let mut s = Said { raw: all.raw.clone(), low: all.low.clone() };
    let what = if s.front(&["tick off", "check off", "cross off"]) {
        s
    } else {
        s.front(&["mark", "tick", "check", "cross", "set"]).then_some(())?;
        let ends = ["as done", "as finished", "as complete", "as completed", "off my list", "off", "done"];
        s.back(&ends).then_some(s)?
    };
    let mut s = what;
    s.back(&["off my list", "from my list", "from my to-do list", "on my to-do list", "task"]);
    s.front(&["the task", "my task", "the", "my"]);
    (!nameless(&s)).then(|| Dated::Done(s.text()))
}

/// Things of other rooms, that are deleted and moved as well.
const OTHERS: &[&str] = &["mail", "email", "emails", "mails", "message", "messages", "chat", "download", "downloads", "video", "episode", "film", "piece", "pawn", "knight", "bishop", "rook", "queen", "king", "folder", "every", "all", "note"];

fn delete(all: &Said) -> Option<Dated> {
    let mut s = Said { raw: all.raw.clone(), low: all.low.clone() };
    s.front(&["cancel", "delete", "remove", "take out", "take", "clear", "drop"]).then_some(())?;
    calendar_named(&mut s);
    s.back(&["out", "off"]);
    s.front(&["the", "my", "our"]);
    (!nameless(&s) && !s.low.iter().any(|w| OTHERS.contains(&w.as_str()))).then(|| Dated::Delete(s.text()))
}

fn moved(all: &Said) -> Option<Dated> {
    let mut s = Said { raw: all.raw.clone(), low: all.low.clone() };
    // "make the lesson half an hour longer", "extend it by an hour"
    let by = |w: &str| matches!(w, "later" | "earlier" | "longer" | "shorter");
    let (more, less) = (s.front(&["extend", "lengthen", "prolong"]), s.front(&["shorten"]));
    let make = s.low.iter().any(|w| by(w)) && s.front(&["make", "start", "begin", "let"]);
    (more || less || make || s.front(&["move", "reschedule", "shift", "postpone", "push back", "push", "bring forward", "delay", "change"])).then_some(())?;
    let way = if more { "longer" } else if less { "shorter" } else { "later" };
    calendar_named(&mut s);
    s.front(&["the", "my", "our"]);
    if s.low.iter().any(|w| OTHERS.contains(&w.as_str())) {
        return None;
    }
    let mut ways = vec![];
    for i in 1..s.low.len() {
        let cut = |a: usize, b: usize| (s.raw[..a].join(" "), s.raw[b..].join(" "));
        let w = s.low[i].as_str();
        if matches!(w, "to" | "until" | "till" | "for" | "by" | "from") && i + 1 < s.low.len() {
            // "from tuesday to friday" is cut at the second
            if w != "from" {
                let (what, when) = cut(i, i + 1);
                ways.push((what, if w == "by" && !when.split(' ').any(by) { format!("{when} {way}") } else { when }));
            }
        } else if s.low[i..].iter().any(|w| by(w)) && (matches!(w, "a" | "an" | "half") || number(&s.low[i..]).is_some() || w.starts_with(|c: char| c.is_ascii_digit())) {
            ways.push(cut(i, i));
        }
    }
    ways.retain(|(what, when)| !what.is_empty() && !when.is_empty() && !matches!(what.to_lowercase().as_str(), "it" | "that" | "this" | "them"));
    (!ways.is_empty()).then_some(Dated::Move(ways))
}

/// "When is my dentist appointment", "where's the tea lesson", "what time is the dinner".
fn about(all: &Said) -> Option<Dated> {
    let mut s = Said { raw: all.raw.clone(), low: all.low.clone() };
    while s.back(&["and where is it", "and where", "and when is it", "and when", "and who is coming", "and how long is it", "and how long"]) {}
    // "is the budget meeting still on?"
    let still = s.back(&["still on", "still happening", "still planned", "cancelled", "canceled", "still at"]) && s.front(&["is", "are", "was"]);
    (still || s.front(&["when is", "when's", "when are", "what day is", "what time is", "what time's", "at what time is", "where is", "where's", "how long is", "how often is", "how often do i have", "who comes to", "who will be at", "who's at", "how long does", "who is coming to", "who's coming to", "when do i have", "what time do i have", "when does", "what time does"])).then_some(())?;
    s.back(&["start", "begin", "end", "take", "last", "next"]);
    s.front(&["my next", "the next", "my", "the", "our"]);
    (!nameless(&s)).then(|| Dated::About(s.text()))
}

fn one(q: &str) -> Option<Dated> {
    let s = plainly(q);
    if s.low.is_empty() {
        return None;
    }
    if days(&s, q) {
        return Some(Dated::Days);
    }
    if tasks(&s) {
        return Some(Dated::Tasks);
    }
    if let Some(d) = about(&s).or_else(|| show(&s)) {
        return Some(d);
    }
    if q.contains('?') && !["can you", "could you", "would you", "will you"].iter().any(|p| q.to_lowercase().contains(p)) {
        return None;
    }
    new(&s).or_else(|| done(&s)).or_else(|| delete(&s)).or_else(|| moved(&s))
}

/// What's asked of a calendar, when it's plain, and only one thing.
pub fn dated(question: &str) -> Option<Dated> {
    // "at 10.30": the point ends no sentence
    let mut q: Vec<char> = question.trim().chars().collect();
    for i in 1..q.len().saturating_sub(1) {
        if q[i] == '.' && q[i - 1].is_ascii_digit() && q[i + 1].is_ascii_digit() {
            q[i] = ':';
        }
    }
    let q: String = q.into_iter().collect();
    let words = q.split_whitespace().count();
    if words == 0 || words > 28 {
        return None;
    }
    let all = sentences(&q);
    let each: Vec<Option<Dated>> = all.iter().map(|s| one(s)).collect();
    if all.iter().zip(&each).any(|(s, d)| d.is_none() && plainly(s).low.len() > 2) {
        return None;
    }
    let mut told = each.into_iter().flatten();
    told.next().filter(|_| told.next().is_none())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(q: &str) -> (String, bool, String) {
        match dated(q) {
            Some(Dated::New { line, task, calendar }) => (line, task, calendar),
            m => panic!("{q}: {m:?}"),
        }
    }

    #[test]
    fn the_days_are_asked_for() {
        for q in [
            "What do I have tomorrow?", "what's on my calendar today", "Am I free on Tuesday afternoon?", "Do I have anything on friday evening?", "What's my day like?", "How does my week look?", "what does my schedule look like next week?", "When am I free this week?",
            "What's my next appointment?", "Do I have time on Friday between 3 and 5?", "Hey Tubcal, what do I have on for the weekend?", "am i busy at 3pm tomorrow", "What have I got planned for the 14th of January?", "Tell me what I have today.", "What am I doing on Saturday?", "Anything on my calendar tonight?",
            "Show me what I have tomorrow", "what's in my calendar for january", "Good morning! What do I have today?",
        ] {
            assert_eq!(dated(q), Some(Dated::Days), "{q}");
        }
        for q in [
            "What time is it?", "What day is it today?", "What did I watch yesterday?", "What's new today?", "What's on tonight?", "Do I have any new mail today?", "What do I have to watch this week?", "Show me my calendar", "What's my next episode?",
            "What was I listening to yesterday?", "Which episodes come out this week?", "Is there anything new in my mail?", "What is next?", "how are you today",
        ] {
            assert_eq!(dated(q), None, "{q}");
        }
    }

    #[test]
    fn one_thing_is_asked_about() {
        let a = |q: &str| match dated(q) {
            Some(Dated::About(w)) => w,
            m => panic!("{q}: {m:?}"),
        };
        assert_eq!([a("When is my dentist appointment?"), a("Where's the tea lesson?"), a("what time does the dinner with Ana start"), a("when is mum's birthday")], ["dentist appointment", "tea lesson", "dinner with Ana", "mum's birthday"]);
        assert_eq!([a("Is the budget meeting still on?"), a("When does the school play start, and where is it?")], ["budget meeting", "school play"]);
        assert_eq!(dated("When is my next appointment?"), Some(Dated::Days));
        assert_eq!(dated("Where is it?"), None);
        for q in ["What do I have on my to-do list?", "What tasks do I have open?", "what do I still have to do?", "What are my tasks?", "do I have any open tasks"] {
            assert_eq!(dated(q), Some(Dated::Tasks), "{q}");
        }
        assert_eq!(dated("What do I have to do today?"), Some(Dated::Days));
        assert_eq!(dated("What does a taskmaster do?"), None);
        assert_eq!(dated("Show me my calendar for February"), Some(Dated::Show("February".into())));
        assert_eq!(dated("open my calendar on friday the 8th"), Some(Dated::Show("friday the 8th".into())));
    }

    #[test]
    fn something_goes_in() {
        let l = |q: &str| line(q);
        assert_eq!(l("Add dentist tuesday 3pm to my calendar"), ("dentist tuesday 3pm".into(), false, "".into()));
        assert_eq!(l("Can you put lunch with Ana in my calendar for friday at one?"), ("lunch with Ana for friday at one".into(), false, "".into()));
        assert_eq!(l("add to my work calendar a review on monday at 10.30"), ("review on monday at 10:30".into(), false, "work".into()));
        assert_eq!(l("Schedule a haircut on saturday at 11"), ("haircut on saturday at 11".into(), false, "".into()));
        assert_eq!(l("make an appointment with the vet on 8 january at 9"), ("appointment with the vet on 8 january at 9".into(), false, "".into()));
        assert_eq!(l("Create an event called Trip to Kyoto from 3 to 12 april").0, "Trip to Kyoto from 3 to 12 april");
        assert_eq!(l("schedule a meeting with Marco tomorrow 14:00 to 15:30").0, "meeting with Marco tomorrow 14:00 to 15:30");
        assert_eq!(l("Remind me to call the bank tomorrow at ten."), ("call the bank tomorrow at ten".into(), true, "".into()));
        assert_eq!(l("remind me in 20 minutes to look at the oven"), ("in 20 minutes to look at the oven".into(), true, "".into()));
        assert_eq!(l("Add milk to my to-do list"), ("milk".into(), true, "".into()));
        assert_eq!(l("add a task to pay the rent on friday"), ("pay the rent on friday".into(), true, "".into()));
        assert_eq!(l("Thanks. Now add choir every monday 19:30 to my calendar please.").0, "choir every monday 19:30");
        assert!(matches!(dated("Add dentist on friday at 9 and haircut on friday at 11"), Some(Dated::New { line, .. }) if line == "dentist on friday at 9 and haircut on friday at 11"));
        for q in ["Add the wednesday episode to my list", "Add it to my calendar", "put that in my calendar for friday", "Add the flight you found to my calendar", "Remind me what I said about Kyoto", "remind me an hour before the dentist", "add One Piece to my list", "put on some music", "Make a good film list", "schedule", "write a mail to Ana", "Add a new event", "What's my schedule?", "Remind me when One Piece comes out", "schedule lunch with Ana and invite her", "save this"] {
            assert!(!matches!(dated(q), Some(Dated::New { .. })), "{q}: {:?}", dated(q));
        }
    }

    #[test]
    fn two_things_in_one_sentence() {
        assert_eq!(several("dentist on friday at 9 and haircut on friday at 11"), ["dentist on friday at 9", "haircut on friday at 11"]);
        assert_eq!(several("call mum tonight and to buy flowers tomorrow"), ["call mum tonight", "buy flowers tomorrow"]);
        for one in ["lunch on friday and saturday", "gym from 5 to 6 and 7 to 8"] {
            assert!(several(one).is_empty(), "{one}");
        }
    }

    #[test]
    fn something_is_moved_or_taken_out() {
        let m = |q: &str| match dated(q) {
            Some(Dated::Move(w)) => w,
            m => panic!("{q}: {m:?}"),
        };
        assert_eq!(m("Move my dentist appointment to friday at 4"), [("dentist appointment".into(), "friday at 4".to_string())]);
        assert_eq!(m("move the tea lesson an hour later"), [("tea lesson".into(), "an hour later".to_string())]);
        assert_eq!(m("Push the team meeting back by 30 minutes").last().unwrap().1, "30 minutes later");
        assert_eq!(m("Make the tea lesson half an hour longer")[0], ("tea lesson".into(), "half an hour longer".to_string()));
        assert_eq!(m("extend the tea lesson by 30 minutes"), [("tea lesson".into(), "30 minutes longer".to_string())]);
        assert_eq!(m("shorten the tea lesson by an hour").last().unwrap().1, "an hour shorter");
        assert_eq!(m("reschedule the walk to the park to sunday").len(), 2);
        assert_eq!(dated("Cancel my dentist appointment."), Some(Dated::Delete("dentist appointment".into())));
        assert_eq!(dated("delete the meeting with Ana from my calendar"), Some(Dated::Delete("meeting with Ana".into())));
        assert_eq!(dated("Mark pay the rent as done"), Some(Dated::Done("pay the rent".into())));
        assert_eq!(dated("tick off the kettle"), Some(Dated::Done("kettle".into())));
        assert!(matches!(dated("Plan a trip to Porto from the 10th to the 13th of January"), Some(Dated::New { line, .. }) if line == "trip to Porto from the 10th to the 13th of January"));
        for q in ["plan a trip to Porto", "make the text longer please and louder", "delete the mail from Anna", "move the knight to f3", "cancel that", "cancel it", "move forward", "move it to friday", "delete all my meetings", "Change the volume"] {
            assert_eq!(dated(q), None, "{q}");
        }
    }
}

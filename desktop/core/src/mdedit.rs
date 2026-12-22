//! Writing in a text box that takes Markdown: what each button of a toolbar
//! does to the words and the selection. The bio desk and the mail composer
//! share it.

/// A text and its selection: `anchor` where it began, `cursor` where it ends
/// (bytes, as the editor counts them).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Sel {
    pub text: String,
    pub anchor: usize,
    pub cursor: usize,
}

pub fn sel(text: String, anchor: usize, cursor: usize) -> Sel {
    Sel { text, anchor, cursor }
}

/// An offset made safe: inside the text, on a character's edge.
fn edge(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

pub fn span(text: &str, anchor: usize, cursor: usize) -> (usize, usize) {
    let (a, c) = (edge(text, anchor), edge(text, cursor));
    (a.min(c), a.max(c))
}

/// `body` in place of `s..e`, with `pick` (inside body) selected.
pub fn replace(text: &str, s: usize, e: usize, body: &str, pick: (usize, usize)) -> Sel {
    sel(format!("{}{body}{}", &text[..s], &text[e..]), s + pick.0, s + pick.1)
}

/// Marks around the selection, or taken off when it already wears them. With
/// nothing selected, `hint` goes between them, selected, to be typed over.
fn wrap(text: &str, anchor: usize, cursor: usize, open: &str, close: &str, hint: &str) -> Sel {
    let (s, e) = span(text, anchor, cursor);
    let inner = &text[s..e];
    // marks just outside it, and only those (`_` isn't half of a `__`)
    let first = open.chars().next().unwrap_or(' ');
    let last = close.chars().next_back().unwrap_or(' ');
    let before = text[..s].strip_suffix(open).filter(|r| !r.ends_with(first));
    let after = text[e..].strip_prefix(close).filter(|r| !r.starts_with(last));
    if before.is_some() && after.is_some() {
        let out = format!("{}{inner}{}", &text[..s - open.len()], &text[e + close.len()..]);
        return sel(out, s - open.len(), e - open.len());
    }
    if inner.len() >= open.len() + close.len() && inner.starts_with(open) && inner.ends_with(close) {
        let body = &inner[open.len()..inner.len() - close.len()];
        return replace(text, s, e, body, (0, body.len()));
    }
    let body = if inner.trim().is_empty() { hint } else { inner };
    // spaces selected at either end stay outside the marks
    let lead = if inner.trim().is_empty() { 0 } else { body.len() - body.trim_start().len() };
    let trail = if inner.trim().is_empty() { 0 } else { body.len() - body.trim_end().len() };
    let core = &body[lead..body.len() - trail];
    let out = format!("{}{open}{core}{close}{}", &body[..lead], &body[body.len() - trail..]);
    let at = lead + open.len();
    replace(text, s, e, &out, (at, at + core.len()))
}

/// The whole lines the selection touches.
fn lines(text: &str, s: usize, e: usize) -> (usize, usize) {
    let ls = text[..s].rfind('\n').map_or(0, |i| i + 1);
    // a selection that ends where a line starts doesn't take that line
    let e = if e > s && text[..e].ends_with('\n') { e - 1 } else { e };
    let le = text[e..].find('\n').map_or(text.len(), |i| e + i);
    (ls, le.max(ls))
}

/// Each line of the selection changed by `f`; the cursor stays on its words
/// when nothing was selected, else the lines are selected.
pub fn each_line(text: &str, anchor: usize, cursor: usize, f: impl Fn(&str) -> String) -> Sel {
    let (s, e) = span(text, anchor, cursor);
    let (ls, le) = lines(text, s, e);
    let block = &text[ls..le];
    let body = block.split('\n').map(&f).collect::<Vec<_>>().join("\n");
    if s == e && !block.contains('\n') {
        let at = (s as isize + body.len() as isize - block.len() as isize).max(ls as isize) as usize;
        let out = format!("{}{body}{}", &text[..ls], &text[le..]);
        let at = edge(&out, at.min(ls + body.len()));
        return sel(out, at, at);
    }
    replace(text, ls, le, &body, (0, body.len()))
}

/// A mark at the start of each line (`> `, `- `), or taken off when every line
/// with words on it has it.
fn prefix(text: &str, anchor: usize, cursor: usize, mark: &str) -> Sel {
    let (s, e) = span(text, anchor, cursor);
    let (ls, le) = lines(text, s, e);
    let block = &text[ls..le];
    let many = block.contains('\n');
    let filled: Vec<&str> = block.split('\n').filter(|l| !l.trim().is_empty()).collect();
    let all = !filled.is_empty() && filled.iter().all(|l| l.starts_with(mark));
    each_line(text, anchor, cursor, |l| {
        if all {
            l.strip_prefix(mark).unwrap_or(l).to_string()
        } else if l.starts_with(mark) || (many && l.trim().is_empty()) {
            l.to_string()
        } else {
            format!("{mark}{l}")
        }
    })
}

/// How deep a line's `#` heading is (0: not one).
fn head_level(line: &str) -> usize {
    let n = line.chars().take_while(|c| *c == '#').count();
    if n > 0 && n <= 5 && line[n..].starts_with(' ') { n } else { 0 }
}

/// Headings: none, then #, ##, ###, then none again.
fn heading(text: &str, anchor: usize, cursor: usize) -> Sel {
    let (s, e) = span(text, anchor, cursor);
    let (ls, _) = lines(text, s, e);
    let first = text[ls..].split('\n').next().unwrap_or("");
    let next = match head_level(first) {
        0 => 1,
        1 => 2,
        2 => 3,
        _ => 0,
    };
    each_line(text, anchor, cursor, |l| {
        let n = head_level(l);
        let words = if n > 0 { &l[n + 1..] } else { l };
        if next == 0 || words.trim().is_empty() && l.trim().is_empty() {
            words.to_string()
        } else {
            format!("{} {words}", "#".repeat(next))
        }
    })
}

/// `body` on lines of its own at `at`; `apart` keeps a blank line either side
/// (a rule right under words would make them a heading). The cursor goes on
/// past it.
pub fn own_lines(text: &str, at: usize, body: &str, apart: bool) -> Sel {
    let at = edge(text, at);
    // from the end of the line the cursor is on
    let at = if text[at..].starts_with('\n') || at == text.len() { at } else { text[at..].find('\n').map_or(text.len(), |i| at + i) };
    let (before, after) = (&text[..at], &text[at..]);
    let need = |have: usize, want: usize| "\n".repeat(want.saturating_sub(have));
    let lead = if before.is_empty() { String::new() } else { need(before.len() - before.trim_end_matches('\n').len(), if apart { 2 } else { 1 }) };
    let trail = need(after.len() - after.trim_start_matches('\n').len(), if apart && !after.trim().is_empty() { 2 } else { 1 });
    let out = format!("{before}{lead}{body}{trail}{after}");
    let to = before.len() + lead.len() + body.len() + 1;
    sel(out, to, to)
}

/// What a button does to the text.
pub fn act(what: &str, text: &str, anchor: usize, cursor: usize) -> Sel {
    let (s, e) = span(text, anchor, cursor);
    let many = text[s..e].contains('\n');
    match what {
        "bold" => wrap(text, anchor, cursor, "**", "**", "bold words"),
        "italic" => wrap(text, anchor, cursor, "_", "_", "slanted words"),
        "strike" => wrap(text, anchor, cursor, "~~", "~~", "struck words"),
        "spoiler" => wrap(text, anchor, cursor, "~!", "!~", "what gives it away"),
        "centre" if many => {
            let (ls, le) = lines(text, s, e);
            let body = format!("~~~\n{}\n~~~", &text[ls..le]);
            replace(text, ls, le, &body, (0, body.len()))
        }
        "centre" => wrap(text, anchor, cursor, "~~~", "~~~", "centred words"),
        "tint" => wrap(text, anchor, cursor, "<a>", "</a>", "words in your colour"),
        "code" if many => {
            let (ls, le) = lines(text, s, e);
            let body = format!("```\n{}\n```", &text[ls..le]);
            replace(text, ls, le, &body, (0, body.len()))
        }
        "code" => wrap(text, anchor, cursor, "`", "`", "code"),
        "heading" => heading(text, anchor, cursor),
        "quote" => prefix(text, anchor, cursor, "> "),
        "list" => prefix(text, anchor, cursor, "- "),
        "rule" => own_lines(text, e, "---", true),
        _ => sel(text.to_string(), anchor, cursor),
    }
}

/// `[words](address)` in place of the selection.
pub fn link(text: &str, anchor: usize, cursor: usize, url: &str, words: &str) -> Sel {
    let (s, e) = span(text, anchor, cursor);
    let url = url.trim();
    let words = if words.trim().is_empty() { url } else { words.trim() };
    let body = format!("[{words}]({url})");
    replace(text, s, e, &body, (body.len(), body.len()))
}

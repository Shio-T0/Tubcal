//! WebDAV's XML: read into a small tree, by the names alone (every server has its
//! own prefixes).

use super::super::net::{Res, away};
use quick_xml::events::Event;

#[derive(Default, Debug, Clone)]
pub struct Node {
    pub name: String,
    pub text: String,
    pub attrs: Vec<(String, String)>,
    pub kids: Vec<Node>,
}

impl Node {
    pub fn kid(&self, name: &str) -> Option<&Node> {
        self.kids.iter().find(|k| k.name == name)
    }
    pub fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Node> {
        self.kids.iter().filter(move |k| k.name == name)
    }
    /// The first one of a name, however deep.
    pub fn find(&self, name: &str) -> Option<&Node> {
        self.kids.iter().find_map(|k| if k.name == name { Some(k) } else { k.find(name) })
    }
    pub fn attr(&self, name: &str) -> &str {
        self.attrs.iter().find(|(k, _)| k == name).map_or("", |(_, v)| v)
    }
}

pub fn read(bytes: &[u8]) -> Res<Node> {
    let bad = || away("The server's answer can't be read.");
    let mut r = quick_xml::Reader::from_reader(bytes);
    // no entities but XML's own: a server can't make a small answer grow without end
    let mut stack = vec![Node::default()];
    let mut buf = Vec::new();
    let node = |e: &quick_xml::events::BytesStart| Node {
        name: e.local_name().as_ref().to_ascii_lowercase(),
        attrs: e.attributes().flatten().map(|a| (a.key.local_name().as_ref().to_ascii_lowercase(), a.value.to_string())).collect(),
        ..Default::default()
    };
    loop {
        match r.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                if stack.len() > 60 {
                    return Err(bad());
                }
                stack.push(node(&e));
            }
            Ok(Event::Empty(e)) => {
                let n = node(&e);
                stack.last_mut().ok_or_else(bad)?.kids.push(n);
            }
            Ok(Event::End(_)) => {
                let n = stack.pop().ok_or_else(bad)?;
                stack.last_mut().ok_or_else(bad)?.kids.push(n);
            }
            Ok(Event::Text(t)) => {
                let s = t.to_string();
                if let Some(n) = stack.last_mut() {
                    n.text.push_str(&s);
                }
            }
            Ok(Event::CData(t)) => {
                if let Some(n) = stack.last_mut() {
                    n.text.push_str(&t);
                }
            }
            Ok(Event::GeneralRef(t)) => {
                let s = t.to_string();
                let c = match s.as_str() {
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "quot" => Some('"'),
                    "apos" => Some('\''),
                    n => n.strip_prefix('#').and_then(|n| n.strip_prefix('x').map_or_else(|| n.parse().ok(), |h| u32::from_str_radix(h, 16).ok())).and_then(char::from_u32),
                };
                if let (Some(n), Some(c)) = (stack.last_mut(), c) {
                    n.text.push(c);
                }
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(_) => return Err(bad()),
        }
        buf.clear();
    }
    if stack.len() != 1 {
        return Err(bad());
    }
    Ok(stack.remove(0))
}

/// One thing in a "multistatus": where it is, whether it's there, and what's known of it.
#[derive(Debug, Default)]
pub struct Row {
    pub href: String,
    pub status: u16,
    pub props: Node,
}

pub fn rows(n: &Node) -> Vec<Row> {
    let Some(m) = n.kid("multistatus") else { return vec![] };
    let code = |n: Option<&Node>| n.and_then(|s| s.text.split_whitespace().nth(1)).and_then(|c| c.parse::<u16>().ok()).unwrap_or(0);
    m.all("response")
        .map(|r| {
            let mut out = Row { href: r.kid("href").map(|h| h.text.trim().to_string()).unwrap_or_default(), status: code(r.kid("status")), ..Default::default() };
            for p in r.all("propstat") {
                if matches!(code(p.kid("status")), 0 | 200..=299)
                    && let Some(props) = p.kid("prop")
                {
                    out.props.kids.extend(props.kids.iter().cloned());
                    out.status = 200;
                }
            }
            out
        })
        .collect()
}

pub fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_multistatus() {
        let x = br#"<?xml version="1.0"?><d:multistatus xmlns:d="DAV:" xmlns:cal="urn:x"><d:response><d:href>/a%20b/</d:href><d:propstat><d:prop><d:displayname>Home &amp; <![CDATA[work]]> &#233;</d:displayname><cal:comp-set><cal:comp name="VEVENT"/></cal:comp-set></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat><d:propstat><d:prop><d:getctag/></d:prop><d:status>HTTP/1.1 404 Not Found</d:status></d:propstat></d:response><d:response><d:href>/gone.ics</d:href><d:status>HTTP/1.1 404 Not Found</d:status></d:response><d:sync-token>t1</d:sync-token></d:multistatus>"#;
        let n = read(x).unwrap();
        let r = rows(&n);
        assert_eq!(r[0].props.kid("displayname").unwrap().text, "Home & work é");
        assert_eq!(r[0].props.find("comp").unwrap().attr("name"), "VEVENT");
        assert!(r[0].props.kid("getctag").is_none());
        assert_eq!((r[1].href.as_str(), r[1].status), ("/gone.ics", 404));
        assert!(read(b"<a><b></a>").is_err() || read(b"<a>").is_err());
    }
}

//! AniList's answers as values. The replies of a forum thread come one inside
//! the other, and in a long one deeper than serde_json reads.
use super::*;
use anyhow::Context;

/// serde_json's own bound is 128, and what's made of an answer is a little deeper.
const PLAIN: usize = 100;
/// Beyond this it's no thread.
const MOST: usize = 4000;
/// How deep replies stay inside each other. Those further in follow each other there.
const REPLIES: usize = 24;

/// How deep the brackets of a JSON text go.
fn depth(json: &[u8]) -> usize {
    let (mut now, mut most, mut quoted, mut skip) = (0usize, 0, false, false);
    for b in json {
        match b {
            _ if skip => skip = false,
            b'\\' if quoted => skip = true,
            b'"' => quoted = !quoted,
            b'{' | b'[' if !quoted => {
                now += 1;
                most = most.max(now);
            }
            b'}' | b']' if !quoted => now = now.saturating_sub(1),
            _ => {}
        }
    }
    most
}

pub fn read(json: Vec<u8>) -> Result<Value> {
    let unread = "AniList's answer could not be read.";
    let deep = depth(&json);
    if deep <= PLAIN {
        return serde_json::from_slice(&json).context(unread);
    }
    ensure!(deep <= MOST, unread);
    // every level takes some of the stack
    std::thread::Builder::new()
        .stack_size(64 * 1024 * 1024)
        .spawn(move || {
            let mut from = serde_json::Deserializer::from_slice(&json);
            from.disable_recursion_limit();
            let mut v = from.into_iter::<Value>().next()?.ok()?;
            raise(&mut v);
            (depth(v.to_string().as_bytes()) <= PLAIN).then_some(v)
        })?
        .join()
        .ok()
        .flatten()
        .context(unread)
}

/// Bring up the replies that are too far in, wherever there are some.
fn raise(v: &mut Value) {
    match v {
        Value::Array(a) => a.iter_mut().for_each(raise),
        Value::Object(o) => {
            for (k, v) in o {
                match v {
                    Value::Array(a) if k == "childComments" => replies(a, 1),
                    v => raise(v),
                }
            }
        }
        _ => {}
    }
}

fn replies(list: &mut Vec<Value>, level: usize) {
    if level < REPLIES {
        for c in list {
            if let Some(Value::Array(a)) = c.get_mut("childComments") {
                replies(a, level + 1);
            }
        }
        return;
    }
    // the next one to take is last
    let mut left: Vec<Value> = std::mem::take(list);
    left.reverse();
    while let Some(mut c) = left.pop() {
        if let Some(Value::Array(a)) = c.get_mut("childComments") {
            left.extend(std::mem::take(a).into_iter().rev());
        }
        list.push(c);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count(list: &Value) -> usize {
        list.as_array().map_or(0, |a| a.iter().map(|c| 1 + count(&c["childComments"])).sum())
    }

    #[test]
    fn a_very_long_exchange_is_read_whole() {
        let inside = |n: usize| {
            let mut s = String::from("[]");
            for i in (0..n).rev() {
                s = format!(r#"[{{"id":{i},"comment":"[{{\"[","childComments":{s}}}]"#);
            }
            format!(r#"{{"data":{{"Page":{{"threadComments":{s}}}}}}}"#).into_bytes()
        };
        for n in [3, 140, 1000] {
            let v = read(inside(n)).unwrap();
            assert_eq!(count(&v["data"]["Page"]["threadComments"]), n);
            // it can be written down and read again as any other
            serde_json::from_str::<Value>(&v.to_string()).unwrap();
        }
        let v = read(inside(40)).unwrap();
        assert_eq!(count(&v["data"]["Page"]["threadComments"]), 40);
        assert!(read(inside(5000)).is_err());
    }

    #[test]
    fn replies_brought_up_keep_their_order() {
        let mut list = vec![json!({"id":1,"childComments":[{"id":2,"childComments":[{"id":3,"childComments":[]}]},{"id":4,"childComments":[]}]}), json!({"id":5,"childComments":[]})];
        replies(&mut list, REPLIES);
        assert_eq!(list.iter().map(|c| c["id"].as_i64().unwrap()).collect::<Vec<_>>(), [1, 2, 3, 4, 5]);
    }
}

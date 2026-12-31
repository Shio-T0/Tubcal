//! One answer: the model writes, asks for something to be looked up, gets it, and
//! goes on, until it has said what it had to.

use super::host::{Host, KEEP, Model, Stop};
use super::models::reach;
use crate::honest::{self, Asked, Did, Lie};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

/// A tool it wants used. Whoever gets it answers once, or lets go of it.
pub struct Call {
    pub name: String,
    pub args: Value,
    pub answer: Sender<String>,
}

pub enum Step {
    /// More of the answer.
    Words(String),
    /// What came so far wasn't the answer yet: it looks something up first.
    Aside,
    Call(Call),
    /// It's done. The messages it added: what it asked for, what it got, what it
    /// said.
    Done(Result<Vec<Value>, String>),
}

pub struct Question {
    pub host: Host,
    pub model: Model,
    pub messages: Vec<Value>,
    pub tools: Value,
    /// What to do first when the model would answer without a tool: look for words of
    /// the question that a room has something on, or open what it was told to open.
    pub hint: Receiver<Value>,
    /// What was asked for so plainly that it's done before the model says a word.
    pub first: Option<Value>,
    /// It's about the user's own things, which nobody knows without looking.
    pub own: Option<Value>,
    /// What it asks, to hold the answer against.
    pub asked: Asked,
    /// What a tool wants to know from the user can be asked as it stands: it's in the
    /// language that's spoken.
    pub direct: bool,
}

/// An answer's first words are held back this long, to see what they claim.
const HELD: usize = 220;

/// Rounds of looking before it has to answer with what it has.
const ROUNDS: usize = 6;

/// Roughly how many tokens: a word of Latin letters is one or two, a character of
/// Japanese is one.
pub fn weight(v: &Value) -> usize {
    let s = v["content"].as_str().unwrap_or_default();
    let wide = s.chars().filter(|c| *c as u32 > 0x2e80).count();
    let more = v["tool_calls"].as_array().map_or(0, |c| c.iter().map(|c| c.to_string().len() / 3).sum());
    8 + wide + (s.chars().count() - wide) * 10 / 36 + more
}

/// What was looked up first is shortened when there's no room for all of it: the
/// question and the latest result have to stay whole.
fn fit(all: &mut [Value], from: usize, reach: u64) {
    let most = (reach as usize).saturating_sub(1500 + 900);
    let last = all.len().saturating_sub(1);
    for i in 0..last {
        if all.iter().map(weight).sum::<usize>() <= most {
            return;
        }
        if all[i]["role"] == "tool" && weight(&all[i]) > 120 {
            let keep = if i < from { 160 } else { 500 };
            let s = all[i]["content"].as_str().unwrap_or_default();
            all[i]["content"] = json!(format!("{} (…)", s.chars().take(keep).collect::<String>()));
        }
    }
}

/// Asks on a thread of its own; `on` is called there.
pub fn ask(q: Question, stop: Arc<Stop>, on: impl Fn(Step) + Send + 'static) {
    let _ = std::thread::Builder::new().name("tubcal-assistant".into()).spawn(move || {
        let res = answer(q, &stop, &on);
        if !stop.stopped() {
            on(Step::Done(res));
        }
    });
}

fn answer(q: Question, stop: &Stop, on: &impl Fn(Step)) -> Result<Vec<Value>, String> {
    let mut all = q.messages;
    let from = all.len();
    let mut asked: Vec<(String, String)> = Vec::new();
    let mut silent = false;
    // what each tool was asked for, and what it said
    let mut did: Vec<(String, String)> = Vec::new();
    // said to the model for one round, and not kept
    let mut nudge: Option<String> = None;
    let mut nudged = false;
    // whether the conversation has anything to answer from
    let had = all.iter().any(|m| m["role"] == "tool");
    if let Some(call) = q.first.filter(|_| q.model.tools) {
        let name = call["function"]["name"].as_str().unwrap_or_default().to_string();
        let args = call["function"]["arguments"].clone();
        all.push(json!({ "role": "assistant", "content": "", "tool_calls": [call] }));
        asked.push((name.clone(), args.to_string()));
        let said = use_tool(name.clone(), args, stop, on);
        if stop.stopped() {
            return Ok(Vec::new());
        }
        // it waits for a yes, and how to ask for that is known
        let ask = honest::question(&said).filter(|_| q.direct).map(str::to_string);
        did.push((name.clone(), said.clone()));
        all.push(json!({ "role": "tool", "tool_name": name, "content": said }));
        if let Some(ask) = ask {
            on(Step::Words(ask.clone()));
            all.push(json!({ "role": "assistant", "content": ask }));
            return Ok(all.split_off(from));
        }
    }
    for round in 0..=ROUNDS + 2 {
        fit(&mut all, from, reach(&q.model));
        let mut said_to = all.clone();
        said_to.extend(nudge.take().map(|n| json!({ "role": "user", "content": format!("(Not from the user, but from Tubcal: {n})") })));
        let mut body = json!({
            "model": q.model.name,
            "messages": said_to,
            "stream": true,
            "keep_alive": KEEP,
            "options": { "num_ctx": reach(&q.model), "temperature": 0.2, "num_predict": 1200 },
        });
        if q.model.thinks {
            // thinking first makes it slow to answer, and these are short questions
            body["think"] = json!(false);
        }
        if q.model.tools && round < ROUNDS && q.tools.as_array().is_some_and(|t| !t.is_empty()) {
            body["tools"] = q.tools.clone();
        }
        let mut text = String::new();
        let mut shown = 0;
        let mut calls: Vec<Value> = Vec::new();
        let mut blind = None;
        let mut lie = None;
        let looks = q.model.tools && !q.tools.as_array().is_none_or(Vec::is_empty);
        let claims = |text: &str| honest::untrue(text, &did.iter().map(|(name, said)| Did { name, said }).collect::<Vec<_>>(), q.asked).filter(|_| looks);
        // told to look, it still doesn't: then the look is taken for it
        let dodges = |text: &str, nudged: bool, did: &[(String, String)]| looks && nudged && did.is_empty() && q.own.is_some() && (!had || honest::untrue(text, &[], q.asked).is_some());
        q.host.chat(&body, stop, &mut |v| {
            let m = &v["message"];
            if let Some(c) = m["tool_calls"].as_array() {
                calls.extend(c.iter().cloned());
            }
            if let Some(w) = m["content"].as_str() {
                text.push_str(w);
                // a small model sometimes writes the call itself
                let end = hidden_from(&text);
                if end > shown {
                    if did.is_empty() && !nudged && shown == 0 && q.model.tools {
                        blind = blind.take().or_else(|| q.hint.recv_timeout(Duration::from_millis(250)).ok());
                        if blind.is_some() {
                            return false;
                        }
                    }
                    // "I've opened it": first see whether that's so
                    if shown == 0 && looks && !sentence(&text[..end]) && end < HELD {
                        return !stop.stopped();
                    }
                    if dodges(&text[..end], nudged, &did) {
                        blind = q.own.clone();
                        return false;
                    }
                    lie = claims(&text[..end]).or_else(|| (looks && q.own.is_some() && did.is_empty()).then_some(Lie::new(honest::OWN, false))).filter(|l| !nudged || l.never);
                    if lie.is_some() {
                        return false;
                    }
                    on(Step::Words(text[shown..end].to_string()));
                    shown = end;
                }
            }
            !stop.stopped()
        })?;
        if stop.stopped() {
            return Ok(Vec::new());
        }
        if calls.is_empty() && blind.is_none() && shown == 0 && dodges(&text, nudged, &did) {
            blind = q.own.clone();
        }
        if let Some(call) = blind {
            text.clear();
            calls = vec![call];
        }
        if calls.is_empty() && lie.is_none() && shown < text.len() && hidden_from(&text) == text.len() {
            lie = claims(&text).filter(|l| !nudged || l.never);
        }
        if calls.is_empty() && lie.is_none() && looks && q.own.is_some() && did.is_empty() && !nudged {
            lie = Some(Lie::new(honest::OWN, false));
        }
        if let Some(Lie { why, never, instead }) = lie.filter(|l| calls.is_empty() && (!nudged || l.never)) {
            if tubcal_core::driven() {
                eprintln!("assistant: untrue: {text}");
            }
            on(Step::Aside);
            if instead.is_some() || nudged && never {
                // it says so again: better that nothing was done than that it was
                let say = instead.unwrap_or_else(|| honest::SORRY.into());
                on(Step::Words(say.clone()));
                all.push(json!({ "role": "assistant", "content": say }));
                return Ok(all.split_off(from));
            }
            nudged = true;
            nudge = Some(why.into());
            continue;
        }
        if calls.is_empty() && shown < text.len() {
            calls.extend(written(&text));
            // at the end nothing's looked up any more: it has to say it
            if round >= ROUNDS && !calls.is_empty() {
                on(Step::Aside);
                calls.clear();
                text.clear();
                shown = 0;
            }
            // one that can't be read isn't an answer either
            if calls.is_empty() && ["<tool", "<function="].iter().any(|t| text[shown..].contains(t)) {
                text.truncate(shown);
            }
        }
        // a small model now and then has nothing to say to what it got
        if calls.is_empty() && text.trim().is_empty() && !silent && all.last().is_some_and(|m| m["role"] == "tool") {
            silent = true;
            nudge = Some("tell the user in a sentence, in the language they speak, with what you have.".into());
            continue;
        }
        if calls.is_empty() {
            if shown < text.len() {
                on(Step::Words(text[shown..].to_string()));
            }
            all.push(json!({ "role": "assistant", "content": text.trim() }));
            return Ok(all.split_off(from));
        }
        on(Step::Aside);
        all.push(json!({ "role": "assistant", "content": text[..shown].trim(), "tool_calls": calls }));
        for c in calls.iter().take(4) {
            let name = c["function"]["name"].as_str().unwrap_or_default().to_string();
            let args = match &c["function"]["arguments"] {
                Value::String(s) => serde_json::from_str(s).unwrap_or_default(),
                v => v.clone(),
            };
            let key = (name.clone(), args.to_string());
            let said = if asked.contains(&key) {
                "You asked for exactly this already; the result is above. Answer the user with what you have.".to_string()
            } else {
                asked.push(key);
                let said = use_tool(name.clone(), args, stop, on);
                did.push((name.clone(), said.clone()));
                said
            };
            if stop.stopped() {
                return Ok(Vec::new());
            }
            all.push(json!({ "role": "tool", "tool_name": name, "content": said }));
        }
    }
    Ok(all.split_off(from))
}

fn use_tool(name: String, args: Value, stop: &Stop, on: &impl Fn(Step)) -> String {
    let (tx, rx) = channel();
    on(Step::Call(Call { name, args, answer: tx }));
    let mut waited = 0;
    loop {
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(s) => return s,
            Err(RecvTimeoutError::Timeout) if !stop.stopped() && waited < 200 => waited += 1,
            Err(_) => return "That didn't work.".into(),
        }
    }
}

/// A sentence of it is there whole.
fn sentence(text: &str) -> bool {
    let t = text.trim_start();
    t.char_indices().any(|(i, c)| matches!(c, '。' | '！' | '？' | '\n') || matches!(c, '.' | '!' | '?' | ':') && i > 12 && t[i + 1..].starts_with([' ', '\n']))
}

/// Where an answer turns into a call written out by hand, or may be about to: that
/// part isn't for anybody to see.
fn hidden_from(text: &str) -> usize {
    let begins = text.trim_start();
    if begins.is_empty() || begins.starts_with('{') || begins.starts_with("```json") {
        return 0;
    }
    let tag = ["<tool", "<function"].iter().filter_map(|t| text.find(t)).min();
    tag.unwrap_or_else(|| {
        // "…<too": the rest of it is still to come
        let last = text.rfind('<').filter(|i| ["<tool", "<function"].iter().any(|t| t.starts_with(&text[*i..])));
        last.unwrap_or(text.len())
    })
}

/// A call written out as text: {"name": "look", "arguments": {…}}, alone or between
/// tags, or <function=look><parameter=words>…</parameter></function>.
fn written(text: &str) -> Vec<Value> {
    let mut out = Vec::new();
    for f in text.split("<function=").skip(1) {
        let Some((name, rest)) = f.split_once('>') else { continue };
        let mut args = serde_json::Map::new();
        for p in rest.split("</function>").next().unwrap_or_default().split("<parameter=").skip(1) {
            let Some((key, v)) = p.split_once('>') else { continue };
            let v = v.split("</parameter>").next().unwrap_or_default().trim();
            // a number or a list is one, and any other word is itself
            args.insert(key.trim().into(), serde_json::from_str(v).unwrap_or_else(|_| json!(v)));
        }
        out.push(json!({ "function": { "name": name.trim(), "arguments": args } }));
    }
    if !out.is_empty() {
        return out;
    }
    let mut rest = text;
    while let Some(i) = rest.find('{') {
        let mut s = serde_json::Deserializer::from_str(&rest[i..]).into_iter::<Value>();
        match s.next() {
            Some(Ok(v)) => {
                rest = &rest[i + s.byte_offset()..];
                let args = if v["arguments"].is_object() { &v["arguments"] } else { &v["parameters"] };
                if let (Some(name), true) = (v["name"].as_str(), args.is_object()) {
                    out.push(json!({ "function": { "name": name, "arguments": args } }));
                }
            }
            _ => break,
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_look_leaves_room_for_the_question() {
        let tool = |n: usize| json!({ "role": "tool", "content": "word ".repeat(n) });
        let mut all = vec![json!({"role":"system","content":"s"}), json!({"role":"user","content":"why?"}), tool(2500), tool(2500), tool(2500)];
        fit(&mut all, 2, 8192);
        assert_eq!(all[1]["content"], "why?");
        assert!(weight(&all[2]) < 200 && weight(&all[4]) > 3000);
        assert!(all.iter().map(weight).sum::<usize>() <= 8192 - 2400 || weight(&all[3]) < 200);
    }

    #[test]
    fn the_first_sentence_is_waited_for() {
        assert!(sentence("I've opened the page. It") && sentence("はい。") && sentence("Here they are:\n"));
        assert!(!sentence("I've opened") && !sentence("Mr. Robot is") && !sentence("It costs 3.50 euros, and"));
    }

    #[test]
    fn a_call_written_as_text_is_not_shown() {
        let seen = |t: &str| t[..hidden_from(t)].to_string();
        assert_eq!(seen("One moment. <tool_call>{\"name\""), "One moment. ");
        assert_eq!(seen("One moment. <too"), "One moment. ");
        assert_eq!(seen("2 < 3 and <b"), "2 < 3 and <b");
        assert_eq!(seen("{\"name\": \"look\""), "");
    }

    #[test]
    fn a_call_written_as_text_is_a_call() {
        let c = written("<tool_call>\n{\"name\": \"look\", \"arguments\": {\"words\": \"flight\"}}\n</tool_call>");
        assert_eq!(c[0]["function"]["arguments"]["words"], "flight");
        let c = written("One moment.\n<tool_call>\n<function=read>\n<parameter=n>\n3\n</parameter>\n<parameter=about>\nthe cast\n</parameter>\n</function>\n</tool_call>");
        assert_eq!(c[0]["function"], json!({ "name": "read", "arguments": { "n": 3, "about": "the cast" } }));
        assert!(written("{\"a\": 1}").is_empty() && written("Use {curly} braces").is_empty());
    }
}

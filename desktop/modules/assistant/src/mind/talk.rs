//! One answer: the model writes, asks for something to be looked up, gets it, and
//! goes on, until it has said what it had to.

use super::host::{Host, KEEP, Model, Stop};
use super::models::reach;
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
    /// Words of the question that a room has something on, if one has. It's for when
    /// the model would answer without having looked: then it's shown that first.
    pub hint: Receiver<String>,
}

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
    for round in 0..=ROUNDS {
        fit(&mut all, from, reach(&q.model));
        let mut body = json!({
            "model": q.model.name,
            "messages": all,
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
        q.host.chat(&body, stop, &mut |v| {
            let m = &v["message"];
            if let Some(c) = m["tool_calls"].as_array() {
                calls.extend(c.iter().cloned());
            }
            if let Some(w) = m["content"].as_str() {
                text.push_str(w);
                // a small model sometimes writes the call itself
                let begins = text.trim_start();
                if !(begins.is_empty() || begins.starts_with('{') || begins.starts_with("<tool") || begins.starts_with("```json")) {
                    if round == 0 && shown == 0 && q.model.tools {
                        blind = q.hint.recv_timeout(Duration::from_millis(250)).ok();
                        if blind.is_some() {
                            return false;
                        }
                    }
                    on(Step::Words(text[shown..].to_string()));
                    shown = text.len();
                }
            }
            !stop.stopped()
        })?;
        if stop.stopped() {
            return Ok(Vec::new());
        }
        if let Some(words) = blind {
            text.clear();
            calls = vec![json!({ "function": { "name": "look", "arguments": { "words": words } } })];
        }
        if calls.is_empty() && shown == 0 {
            calls.extend(written(&text));
        }
        // a small model now and then has nothing to say to what it got
        if calls.is_empty() && text.trim().is_empty() && !silent && all.last().is_some_and(|m| m["role"] == "tool") {
            silent = true;
            all.push(json!({ "role": "user", "content": "(Tell me in a sentence, in the language I speak.)" }));
            continue;
        }
        if calls.is_empty() {
            if shown == 0 && !text.trim().is_empty() {
                on(Step::Words(text.clone()));
            }
            all.push(json!({ "role": "assistant", "content": text.trim() }));
            return Ok(all.split_off(from));
        }
        on(Step::Aside);
        all.push(json!({ "role": "assistant", "content": if shown > 0 { text.trim() } else { "" }, "tool_calls": calls }));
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
                use_tool(name.clone(), args, stop, on)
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

/// A call written out as text: {"name": "look", "arguments": {…}}, alone or between
/// tags.
fn written(text: &str) -> Vec<Value> {
    let mut out = Vec::new();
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
    fn a_call_written_as_text_is_a_call() {
        let c = written("<tool_call>\n{\"name\": \"look\", \"arguments\": {\"words\": \"flight\"}}\n</tool_call>");
        assert_eq!(c[0]["function"]["arguments"]["words"], "flight");
        assert!(written("{\"a\": 1}").is_empty() && written("Use {curly} braces").is_empty());
    }
}

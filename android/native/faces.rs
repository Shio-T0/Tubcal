//! For the rooms that run on the phone as they do on the desktop (games/, calendar/):
//! their properties, lists and callbacks are the desktop's. This reads the names and
//! kinds of them from the room's `ui/data.slint` and writes them out in Rust, over the
//! stand-in for Slint (slint/). What Kotlin sees of them is in `faces`.
//!
//! A crate's `build.rs` takes it by `#[path]`.

use std::fmt::Write;
use std::path::Path;

/// `data` is the desktop's file, from the crate's folder. Writes `data.rs`.
pub fn make(data: &str) {
    println!("cargo::rustc-cfg=phone");
    println!("cargo::rustc-check-cfg=cfg(phone)");
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=../faces.rs");
    println!("cargo::rerun-if-changed={data}");
    let text = std::fs::read_to_string(data).expect("the desktop's data.slint");
    let out = std::env::var("OUT_DIR").expect("cargo says where");
    std::fs::write(Path::new(&out).join("data.rs"), made(&text)).expect("data.rs");
}

/// Without its comments; none of the strings there has two slashes in it.
fn plain(text: &str) -> String {
    text.lines().map(|l| l.split("//").next().unwrap_or("")).collect::<Vec<_>>().join("\n")
}

/// What's between the braces after `head`, and what comes after them.
fn block(text: &str) -> Option<(&str, &str)> {
    let from = text.find('{')?;
    let mut deep = 0;
    for (i, c) in text[from..].char_indices() {
        match c {
            '{' => deep += 1,
            '}' => deep -= 1,
            _ => {}
        }
        if deep == 0 {
            return Some((&text[from + 1..from + i], &text[from + i + 1..]));
        }
    }
    None
}

fn snake(name: &str) -> String {
    name.trim().replace('-', "_")
}

fn kind(t: &str) -> String {
    let t = t.trim();
    match t {
        "int" => "i32".into(),
        "float" | "length" => "f32".into(),
        "bool" => "bool".into(),
        "string" => "SharedString".into(),
        "image" => "slint::Image".into(),
        _ => match t.strip_prefix('[').and_then(|t| t.strip_suffix(']')) {
            Some(inner) => format!("ModelRc<{}>", kind(inner)),
            None => t.into(),
        },
    }
}

/// Kotlin can set the plain ones.
fn simple(t: &str) -> bool {
    matches!(t.trim(), "int" | "float" | "length" | "bool" | "string")
}

/// A property's first value. Only plain ones have one that matters here.
fn first(t: &str, value: Option<&str>) -> String {
    match (t.trim(), value.map(str::trim)) {
        ("string", Some(v)) => format!("Prop::new({v}.into())"),
        ("float", Some(v)) => format!("Prop::new({v} as f32)"),
        ("int" | "bool", Some(v)) => format!("Prop::new({v})"),
        _ => "Prop::default()".into(),
    }
}

fn made(text: &str) -> String {
    let text = plain(text);
    // (a list of choices is the core's own on the desktop, so here too)
    let mut o = String::from("use slint::{ModelRc, SharedString, Shown as _};\n#[allow(unused_imports)]\nuse tubcal_core::Choice;\n");
    let mut globals = vec![];
    let mut rest = text.as_str();
    while let Some(at) = rest.find("export ") {
        rest = &rest[at + 7..];
        let (what, name) = {
            let head = rest.split('{').next().unwrap_or("");
            let mut w = head.split_whitespace();
            (w.next().unwrap_or(""), w.next().unwrap_or("").to_string())
        };
        let Some((inside, after)) = block(rest) else { break };
        match what {
            "struct" => a_struct(&mut o, &name, inside),
            "global" => {
                a_global(&mut o, &name, inside);
                globals.push(name);
            }
            _ => {}
        }
        rest = after;
    }
    assert!(!globals.is_empty(), "data.slint reads differently now");
    writeln!(o, "/// All of them for Kotlin: by name, what's new or everything.\npub fn faces(anyway: bool) -> serde_json::Map<String, serde_json::Value> {{\n    let mut out = serde_json::Map::new();").unwrap();
    for g in &globals {
        writeln!(o, "    {{ let m = {g}::now().news(anyway); if !m.is_empty() {{ out.insert({g:?}.into(), m.into()); }} }}").unwrap();
    }
    writeln!(o, "    out\n}}\n/// A callback's name and what it's given. False: there's none like it.\npub fn pressed(of: &str, name: &str, a: &[serde_json::Value]) -> bool {{\n    match of {{").unwrap();
    for g in &globals {
        writeln!(o, "        {g:?} => {g}::now().press(name, a).is_some(),").unwrap();
    }
    writeln!(o, "        _ => false,\n    }}\n}}\npub fn given(of: &str, name: &str, v: &serde_json::Value) -> bool {{\n    match of {{").unwrap();
    for g in &globals {
        writeln!(o, "        {g:?} => {g}::now().give(name, v).is_some(),").unwrap();
    }
    writeln!(o, "        _ => false,\n    }}\n}}").unwrap();
    o
}

fn a_struct(o: &mut String, name: &str, inside: &str) {
    let fields: Vec<(String, String)> = inside.split(',').filter_map(|f| f.split_once(':')).map(|(n, t)| (snake(n), kind(t))).collect();
    writeln!(o, "#[derive(Clone, Default, PartialEq)]\npub struct {name} {{").unwrap();
    for (n, t) in &fields {
        writeln!(o, "    pub {n}: {t},").unwrap();
    }
    writeln!(o, "}}\nimpl slint::Shown for {name} {{\n    fn json(&self) -> serde_json::Value {{\n        let mut m = serde_json::Map::new();").unwrap();
    for (n, _) in &fields {
        writeln!(o, "        m.insert({n:?}.into(), self.{n}.json());").unwrap();
    }
    writeln!(o, "        m.into()\n    }}\n}}").unwrap();
}

/// The statements of a global, each up to its own semicolon.
fn statements(inside: &str) -> Vec<String> {
    let (mut out, mut one, mut quoted) = (vec![], String::new(), false);
    for c in inside.chars() {
        match c {
            '"' => quoted = !quoted,
            ';' if !quoted => {
                out.push(std::mem::take(&mut one).split_whitespace().collect::<Vec<_>>().join(" "));
                continue;
            }
            _ => {}
        }
        one.push(c);
    }
    out
}

fn a_global(o: &mut String, name: &str, inside: &str) {
    // name, Slint's kind, first value
    let mut props: Vec<(String, String, String)> = vec![];
    // name, what it's given, what it gives back
    let mut calls: Vec<(String, Vec<String>, Option<String>)> = vec![];
    for s in statements(inside) {
        if let Some(at) = s.find("property <") {
            let s = &s[at + 10..];
            let (t, s) = s.split_once('>').expect("a property's kind");
            let (n, v) = s.split_once(':').map_or((s, None), |(n, v)| (n, Some(v)));
            props.push((snake(n), t.into(), first(t, v)));
        } else if let Some(at) = s.find("callback ") {
            let s = &s[at + 9..];
            let (n, s) = s.split_once('(').expect("a callback's brackets");
            let (a, back) = s.split_once(')').expect("a callback's brackets");
            let back = back.split_once("->").map(|(_, t)| t.trim().to_string());
            calls.push((snake(n), a.split(',').map(str::trim).filter(|a| !a.is_empty()).map(String::from).collect(), back));
        }
    }
    let shape = |a: &[String], back: &Option<String>| {
        let a = a.iter().map(|t| kind(t)).collect::<Vec<_>>().join(", ");
        format!("Fn({a}){}", back.as_ref().map(|t| format!(" -> {}", kind(t))).unwrap_or_default())
    };
    writeln!(o, "pub struct {name}Kept {{").unwrap();
    for (n, t, _) in &props {
        writeln!(o, "    {n}: slint::Prop<{}>,", kind(t)).unwrap();
    }
    for (n, a, b) in &calls {
        writeln!(o, "    on_{n}: slint::Call<dyn {}>,", shape(a, b)).unwrap();
    }
    writeln!(o, "}}\nimpl Default for {name}Kept {{\n    fn default() -> Self {{\n        use slint::Prop;\n        {name}Kept {{").unwrap();
    for (n, _, v) in &props {
        writeln!(o, "            {n}: {v},").unwrap();
    }
    for (n, _, _) in &calls {
        writeln!(o, "            on_{n}: slint::Call::default(),").unwrap();
    }
    writeln!(o, "        }}\n    }}\n}}\n#[derive(Clone, Copy)]\npub struct {name}<'a>(&'a {name}Kept);\nimpl slint::Global<'static> for {name}<'static> {{\n    fn here() -> Self {{\n        thread_local!(static KEPT: &'static {name}Kept = Box::leak(Box::default()));\n        {name}(KEPT.with(|k| *k))\n    }}\n}}").unwrap();
    writeln!(o, "impl {name}<'static> {{\n    pub fn now() -> Self {{\n        <Self as slint::Global>::here()\n    }}\n}}\nimpl {name}<'_> {{").unwrap();
    for (n, t, _) in &props {
        let k = kind(t);
        writeln!(o, "    pub fn get_{n}(&self) -> {k} {{ self.0.{n}.get() }}\n    pub fn set_{n}(&self, v: {k}) {{ self.0.{n}.set(v); }}").unwrap();
    }
    for (n, a, b) in &calls {
        let shape = shape(a, b);
        let takes = a.iter().enumerate().map(|(i, t)| format!(", a{i}: {}", kind(t))).collect::<String>();
        let gives = (0..a.len()).map(|i| format!("a{i}")).collect::<Vec<_>>().join(", ");
        let back = b.as_ref().map(|t| format!(" -> {}", kind(t))).unwrap_or_default();
        writeln!(o, "    pub fn on_{n}(&self, f: impl {shape} + 'static) {{ self.0.on_{n}.on(std::rc::Rc::new(f)); }}").unwrap();
        writeln!(o, "    pub fn invoke_{n}(&self{takes}){back} {{ self.0.on_{n}.get().map(|f| f({gives})).unwrap_or_default() }}").unwrap();
    }
    writeln!(o, "    fn news(&self, anyway: bool) -> serde_json::Map<String, serde_json::Value> {{\n        let mut m = serde_json::Map::new();").unwrap();
    for (n, t, _) in &props {
        if !t.contains("image") {
            writeln!(o, "        if let Some(v) = self.0.{n}.news(anyway) {{ m.insert({n:?}.into(), v); }}").unwrap();
        }
    }
    writeln!(o, "        m\n    }}\n    fn press(&self, name: &str, a: &[serde_json::Value]) -> Option<()> {{\n        match name {{").unwrap();
    for (n, a, _) in &calls {
        let gives = (0..a.len()).map(|i| format!("slint::Given::read(a.get({i})?)?")).collect::<Vec<_>>().join(", ");
        writeln!(o, "            {n:?} => {{ self.invoke_{n}({gives}); }}").unwrap();
    }
    writeln!(o, "            _ => return None,\n        }}\n        Some(())\n    }}\n    fn give(&self, name: &str, v: &serde_json::Value) -> Option<()> {{\n        match name {{").unwrap();
    for (n, t, _) in &props {
        if simple(t) {
            writeln!(o, "            {n:?} => self.set_{n}(slint::Given::read(v)?),").unwrap();
        }
    }
    writeln!(o, "            _ => return None,\n        }}\n        Some(())\n    }}\n}}").unwrap();
}

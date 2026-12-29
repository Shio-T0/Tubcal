//! AniList GraphQL documents and the desktop's card, list and social models.
//! Only fixed selections and argument names enter documents. User data is
//! always supplied separately in variables.
use chrono::Datelike;
use queries::*;
use sha2::{Digest, Sha256};
use shape::*;
mod account;
mod browse;
mod queries;
mod shape;
mod social;
mod oauth;
mod deep;
mod wire;
pub use oauth::redirect_uri;
pub use tubcal_core::backend::kit::*;

/// AniList, as the rooms and Settings ask for it.
#[derive(Clone)]
pub struct AniList {
    app: Backend,
    s: Arc<State>,
}
#[derive(Default)]
pub struct State {
    anime: Cache,
    oauth: oauth::Login,
    sync: Mutex<std::collections::HashSet<(i64, i64)>>,
}
impl std::ops::Deref for AniList {
    type Target = Backend;
    fn deref(&self) -> &Backend {
        &self.app
    }
}
impl AniList {
    pub fn add(app: &Backend) -> Result<Self, String> {
        let s = Arc::new(State::default());
        app.add(include_str!("schema.sql"), Arc::new(Answers(s.clone())))?;
        Ok(Self {
            app: app.clone(),
            s,
        })
    }
}
struct Answers(Arc<State>);
impl Answers {
    fn with(&self, app: &Backend) -> AniList {
        AniList {
            app: app.clone(),
            s: self.0.clone(),
        }
    }
}
impl Service for Answers {
    fn answer(
        &self,
        app: &Backend,
        method: &str,
        parts: &[&str],
        q: &Query,
        b: &Value,
    ) -> Option<Result<Value>> {
        match parts {
            ["oauth", rest @ ..] => Some(self.with(app).oauth(method, rest, b)),
            // the episodes themselves are the Anime module's
            ["anime", "episodes" | "stream", ..] => None,
            ["anime", rest @ ..] => Some(self.with(app).anilist(method, rest, q, b)),
            _ => None,
        }
    }
    fn forget(&self, scope: &str) {
        if scope == "anime" {
            self.0.anime.clear();
        }
    }
    fn watched(&self, app: &Backend, item: &str, position: f64, duration: f64) {
        if item.starts_with("anime:") && duration > 0. && position / duration >= 0.8 {
            self.with(app).sync_episode(item);
        }
    }
}

struct Client<'a> {
    app: &'a AniList,
    token: Option<String>,
}
impl AniList {
    /// Whose account is linked, for Settings.
    pub fn account(&self) -> Result<Value, String> {
        let token = self.token().map_err(|e| e.to_string())?;
        Client { app: self, token }.viewer().map_err(|e| e.to_string())
    }
    fn anilist(&self, method: &str, p: &[&str], q: &Query, b: &Value) -> Result<Value> {
        let c = Client {
            app: self,
            token: self.token()?,
        };
        if method != "GET" {
            if method == "POST" && p == ["markdown"] {
                return Ok(c.send(
                    RENDER_MARKDOWN,
                    json!({"md":b.s("text").chars().take(20000).collect::<String>()}),
                )?["Markdown"]
                    .take());
            }
            c.auth()?;
            return c.write(method, p, b);
        }
        match p {
            ["settings"] => c.settings(),
            ["lists"] | ["reading"] => c.lists(p[0] == "reading"),
            ["media", n] | ["reading", n] if *n != "search" => {
                let d = c.get(
                    if p[0] == "media" {
                        MEDIA
                    } else {
                        READING_MEDIA
                    },
                    json!({"id":id(n)?}),
                )?;
                ensure!(visible(&d["Media"]), "Title unavailable.");
                Ok(detail(&d["Media"]))
            }
            ["crew", n] => {
                let d = c.get(CREW, json!({"id":id(n)?}))?;
                let all = ["a", "b", "c", "d"].iter().flat_map(|k| d["Media"][k].list("edges"));
                Ok(json!({"staff":all.map(|e| json!({"id":e["node"]["id"],"name":e["node"]["name"]["userPreferred"],"role":e["role"]})).collect::<Vec<_>>()}))
            }
            ["media_cards"] => {
                let ids: Vec<i64> = q
                    .arg("ids")
                    .split(',')
                    .filter_map(|s| id(s).ok())
                    .take(25)
                    .collect();
                if ids.is_empty() {
                    return Ok(json!([]));
                }
                let d = c.get(MEDIA_CARDS, json!({"ids":ids}))?;
                Ok(Value::Array(
                    ids.iter()
                        .filter_map(|id| {
                            d["Page"]
                                .list("media")
                                .iter()
                                .find(|m| m.i("id") == Some(*id) && visible(m))
                                .map(card)
                        })
                        .collect(),
                ))
            }
            ["discover"] | ["browse"] | ["search"] | ["reading", "search"] => c.discover(p, q),
            ["genres"] => c.genres(),
            ["schedule"] | ["season"] => c.calendar(p[0], q),
            ["relations"] => {
                let ids = q
                    .arg("ids")
                    .split(',')
                    .map(id)
                    .collect::<Result<Vec<_>>>()?;
                ensure!(ids.len() <= 25, "Too many titles in one request.");
                let d = c.get(RELATIONS_BATCH, json!({"ids":ids}))?;
                let links = d["Page"]
                    .list("media")
                    .iter()
                    .filter(|m| visible(m) && m.s("type") == "ANIME")
                    .flat_map(relations)
                    .collect::<Vec<_>>();
                Ok(json!({"relations":links}))
            }
            ["sequels"] => c.sequels(),
            ["people"] | ["find"] | ["birthdays"] | ["staff", _] | ["character", _] | ["studio", _] => {
                c.people(p, q)
            }
            _ => c.social(p, q),
        }
    }
    fn sync_episode(&self, item: &str) {
        let Some((mid, ep)) = item.strip_prefix("anime:").and_then(|s| s.split_once(':')) else {
            return;
        };
        let (Ok(mid), Ok(ep)) = (id(mid), id(ep)) else {
            return;
        };
        let Ok(Some(token)) = self.token() else {
            return;
        };
        if !self.s.sync.lock().unwrap().insert((mid, ep)) {
            return;
        }
        let this = self.clone();
        std::thread::spawn(move || {
            let c = Client {
                app: &this,
                token: Some(token),
            };
            let synced = (|| -> Result<()> {
                let d = c.send(MARK_EPISODE_WATCHED, json!({"id":mid}))?;
                let media = &d["Media"];
                if !media.is_null()
                    && ep > media["mediaListEntry"].i("progress").unwrap_or(0)
                    && !this.private()
                    && this.token()? == c.token
                {
                    let status = if media.i("episodes").is_some_and(|n| ep >= n) {
                        "COMPLETED"
                    } else {
                        "CURRENT"
                    };
                    c.save_entry(&json!({"media_id":mid,"progress":ep,"status":status}))?;
                }
                Ok(())
            })();
            if synced.is_err() {
                this.s.sync.lock().unwrap().remove(&(mid, ep));
            }
        });
    }
}
impl Client<'_> {
    fn auth(&self) -> Result<()> {
        ensure!(
            self.token.is_some(),
            "AniList is not connected. Link it in Settings."
        );
        Ok(())
    }
    fn send(&self, doc: &str, vars: Value) -> Result<Value> {
        let mut d = wire::post(
            &json!({"query":doc,"variables":vars}),
            self.token.as_deref(),
        )?;
        ensure!(
            d["data"].is_object() && d.list("errors").is_empty(),
            "AniList could not complete that request."
        );
        if doc.trim_start().starts_with("mutation") {
            self.app.s.anime.clear();
        }
        Ok(d["data"].take())
    }
    fn cache_key(&self, doc: &str, vars: &Value) -> Result<String> {
        Ok(format!(
            "{:?}",
            Sha256::digest(serde_json::to_vec(&(doc, vars, &self.token))?)
        ))
    }
    fn get(&self, doc: &str, vars: Value) -> Result<Arc<Value>> {
        let key = self.cache_key(doc, &vars)?;
        self.app.s.anime.shared(key, 120, || self.send(doc, vars))
    }
    fn lists(&self, read: bool) -> Result<Value> {
        let v = self.viewer()?;
        let d = self.get(
            if read { READING_LISTS } else { USER_LISTS },
            json!({"userId":v["id"]}),
        )?;
        Ok(json!({"viewer":v,"lists":lists(&d["MediaListCollection"],read)}))
    }
}
/// Fixed GraphQL names, with only the fields supplied in this operation.
#[derive(Default)]
struct Args {
    decl: Vec<String>,
    args: Vec<String>,
    vars: Value,
}
impl Args {
    fn add(&mut self, k: &str, t: &str, v: Value) {
        if v.is_null() {
            return;
        }
        self.decl.push(format!("${k}:{t}"));
        self.args.push(format!("{k}:${k}"));
        self.vars[k] = v;
    }
    fn mutation(self, c: &Client, op: &str, fields: &str) -> Result<Value> {
        ensure!(!self.args.is_empty(), "Nothing to update.");
        let doc = format!(
            "mutation({}){{ {op}({}){{ {fields} }} }}",
            self.decl.join(","),
            self.args.join(",")
        );
        Ok(c.send(&doc, self.vars)?[op].take())
    }
    fn page_query(mut self, q: &Query, field: &str, fields: &str) -> (String, Value) {
        self.decl.push("$page:Int".into());
        self.vars["page"] = json!(q.page());
        let doc = format!(
            "query({}){{Page(page:$page,perPage:30){{pageInfo{{hasNextPage}} {field}({}){{ {fields} }} }} }}",
            self.decl.join(","),
            self.args.join(",")
        );
        (doc, self.vars)
    }
    fn page(self, c: &Client, q: &Query, field: &str, fields: &str) -> Result<Value> {
        let (doc, vars) = self.page_query(q, field, fields);
        Ok(c.get(&doc, vars)?["Page"].clone())
    }
}
fn page(pg: &Value, items: Vec<Value>) -> Value {
    let mut out = json!({"has_next":pg["pageInfo"]["hasNextPage"],"total":pg["pageInfo"]["total"]});
    out["items"] = Value::Array(items);
    out
}

#[cfg(test)]
mod tests;

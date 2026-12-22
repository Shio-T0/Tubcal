use super::*;
use std::cmp::Reverse;
use std::collections::BTreeMap;

// Social rows only need the small picture and title, never the full
// title or profile model. Keep the cached pages cheap to copy into Slint.
fn social_media(m: &Value) -> Value {
    if !visible(m) {
        return Value::Null;
    }
    let title = ["english", "romaji", "native"]
        .iter()
        .map(|k| m["title"].s(k))
        .find(|t| !t.is_empty())
        .unwrap_or("Untitled");
    json!({"id":m["id"], "type":m["type"], "title":title, "cover":m["coverImage"]["large"]})
}

fn author(u: &Value) -> Value {
    if u.is_null() {
        return Value::Null;
    }
    json!({"id":u["id"], "name":u["name"], "avatar":u["avatar"]["large"],
           "color":u["options"]["profileColor"], "is_following":u["isFollowing"], "is_follower":u["isFollower"]})
}

fn post(v: &Value) -> Value {
    let msg = v.s("__typename") == "MessageActivity";
    let mut row = json!({"id":v["id"],"kind":v["__typename"],"created_at":v["createdAt"],"likes":v["likeCount"],"liked":v["isLiked"],"replies":v["replyCount"],
    "status":v["status"],"progress":v["progress"],"media":social_media(&v["media"]),"user":author(&v[if msg{"messenger"}else{"user"}]),"text":v[if msg{"message"}else{"text"}],"private":v["isPrivate"],"recipient":author(&v["recipient"])});
    if v["comment"].is_string() {
        row["comment"] = v["comment"].clone();
        row["children"] = Value::Array(v.list("childComments").iter().map(post).collect());
    }
    row
}
fn thread(t: &Value) -> Value {
    let title = t.s("title").to_lowercase();
    json!({"id":t["id"],"title":t["title"],"body":t["body"],"snippet":t.s("body").chars().take(200).collect::<String>(),"replies":t["replyCount"],
    "views":t["viewCount"],"replied_at":t["repliedAt"],"created_at":t["createdAt"],"sticky":t["isSticky"],"locked":t["isLocked"],"categories":t["categories"],
    "media":social_media(&t["mediaCategories"][0]),"spoiler":title.contains("spoiler")||title.contains("~!")||title.contains("episode "),
    "likes":t["likeCount"],"liked":t["isLiked"],"subscribed":t["isSubscribed"],"user":author(&t["user"]),"reply_user":author(&t["replyUser"]),"site_url":t["siteUrl"]})
}
fn profile(u: &Value, counts: &Value) -> Value {
    let mut out = user(u);
    let fav = &u["favourites"];
    out["about"] = u["about"].clone();
    out["about_html"] = u["aboutHtml"].clone();
    out["donator_badge"] = u["donatorBadge"].clone();
    out["previous_names"] = Value::Array(
        u.list("previousNames")
            .iter()
            .map(|n| n["name"].clone())
            .collect(),
    );
    out["following_count"] = counts["a"]["pageInfo"]["total"].clone();
    out["followers_count"] = counts["b"]["pageInfo"]["total"].clone();
    out["favourites"] = Value::Array(fav["anime"].list("nodes").iter().map(card).collect());
    out["favourite_characters"] =
        Value::Array(fav["characters"].list("nodes").iter().map(person).collect());
    out["favourite_staff"] = Value::Array(fav["staff"].list("nodes").iter().map(person).collect());
    out["favourite_studios"] = fav["studios"]["nodes"].clone();
    out
}
fn stats(u: &Value) -> Value {
    let a = &u["statistics"]["anime"];
    let mut out = json!({"score_format":u["mediaListOptions"]["scoreFormat"],"count":a["count"],"mean":a["meanScore"]});
    for (field, key, dest) in [
        ("scores", "score", "scores"),
        ("lengths", "length", "lengths"),
        ("releaseYears", "releaseYear", "release_years"),
        ("startYears", "startYear", "start_years"),
        ("countries", "country", "countries"),
        ("tags", "tag", "tags"),
        ("studios", "studio", "studios"),
        ("voiceActors", "voiceActor", "voice_actors"),
        ("staff", "staff", "staff"),
    ] {
        let mut rows=a.list(field).iter().filter(|r|!r[key].b("isAdult")).map(|r|{
            let p=&r[key];
            json!({"key":if key=="tag"{&p["name"]}else{p},"id":p["id"],"name":if key=="studio"{&p["name"]}else{&p["name"]["userPreferred"]},"image":p["image"]["large"],
                "role":p.list("primaryOccupations").iter().take(2).filter_map(Value::as_str).collect::<Vec<_>>().join(", "),"category":p["category"],"count":r["count"],"mean":r["meanScore"],"minutes":r["minutesWatched"]})
        }).collect::<Vec<_>>();
        if matches!(field, "scores" | "releaseYears" | "startYears") {
            rows.sort_by_key(|r| r.i("key"))
        }
        out[dest] = Value::Array(rows);
    }
    out
}
const GROUPS: &[(&str, &str)] = &[
    ("airing", "AIRING"),
    (
        "activity",
        "ACTIVITY_MESSAGE ACTIVITY_REPLY ACTIVITY_MENTION ACTIVITY_LIKE ACTIVITY_REPLY_LIKE ACTIVITY_REPLY_SUBSCRIBED",
    ),
    (
        "forum",
        "THREAD_COMMENT_MENTION THREAD_SUBSCRIBED THREAD_COMMENT_REPLY THREAD_LIKE THREAD_COMMENT_LIKE",
    ),
    ("follows", "FOLLOWING"),
    (
        "media",
        "RELATED_MEDIA_ADDITION MEDIA_DATA_CHANGE MEDIA_MERGE MEDIA_DELETION",
    ),
];
fn notice(v: &Value) -> Value {
    let t = v.s("type");
    let group = GROUPS
        .iter()
        .find(|(_, types)| types.split_whitespace().any(|k| k == t))
        .map(|g| g.0);
    let media = card(&v["media"]);
    let text = match t {
        "AIRING" => Some(format!(
            "Episode {} of {} aired.",
            v["episode"],
            media.s("title")
        )),
        "MEDIA_DELETION" => Some(format!("{} was deleted.", v.s("deletedMediaTitle"))),
        "MEDIA_MERGE" => Some(format!("Titles were merged into {}.", media.s("title"))),
        _ => None,
    };
    json!({"id":v["id"],"type":t,"group":group,"created_at":v["createdAt"],"user":user(&v["user"]),"media":media,"thread":v["thread"],"activity_id":v["activityId"],"context":v["context"],"reason":v["reason"],"episode":v["episode"],"text":text})
}
impl Client<'_> {
    // Cache the finished rows instead of rebuilding each one on every tab switch.
    fn social_page(
        &self,
        doc: &str,
        vars: Value,
        field: &str,
        shape: fn(&Value) -> Value,
    ) -> Result<Value> {
        let key = format!("social:{}", self.cache_key(doc, &vars)?);
        self.app.s.anime.page(key, 120, || {
            let d = self.send(doc, vars)?;
            let pg = &d["Page"];
            Ok(page(pg, pg.list(field).iter().map(shape).collect()))
        })
    }

    pub(super) fn social(&self, p: &[&str], q: &Query) -> Result<Value> {
        match p {
            ["social", n] => {
                self.auth()?;
                let viewer = id(n)?;
                let d = self.get(SOCIAL_SIDEBAR, json!({"id":viewer}))?;
                ensure!(
                    d["Viewer"].i("id") == Some(viewer),
                    "AniList account changed."
                );
                Ok(json!({
                    "following_count": d["circle"]["pageInfo"]["total"],
                    "followers_count": d["fans"]["pageInfo"]["total"],
                    "unread": d["Viewer"]["unreadNotificationCount"],
                    "circle": d["circle"].list("following").iter().map(user).collect::<Vec<_>>()
                }))
            }
            ["user", name] => {
                let d = self.get(USER_PROFILE, json!({"n":name}))?;
                let u = &d["User"];
                ensure!(u.is_object(), "User unavailable.");
                let counts = self
                    .get(USER_PROFILE_COUNTS, json!({"id":u["id"]}))
                    .unwrap_or_default();
                Ok(profile(u, &counts))
            }
            ["user", name, "list"] => {
                let d = self.get(USER_LIST, json!({"n":name}))?;
                let col = &d["MediaListCollection"];
                Ok(json!({"user":user(&col["user"]),"lists":lists(col,false)}))
            }
            ["user", name, "stats"] => Ok(stats(&self.get(USER_STATS, json!({"n":name}))?["User"])),
            ["compare", name] => {
                let me = self.lists(false)?;
                let them = self.social(&["user", name, "list"], q)?;
                Ok(compare(&me, &them))
            }
            ["writing", n] => {
                let d = self.get(USER_WRITING, json!({"id":id(n)?}))?;
                let reviews=d["r"].list("reviews").iter().map(|r|json!({"id":r["id"],"summary":r["summary"],"score":r["score"],"created_at":r["createdAt"],"rating":r["rating"],"votes":r["ratingAmount"],"site_url":r["siteUrl"],"media":card(&r["media"])})).collect();
                let comments=d["c"].list("threadComments").iter().map(|r|json!({"id":r["id"],"text":r["comment"],"likes":r["likeCount"],"created_at":r["createdAt"],"thread":r["thread"],"spoiler":thread(&r["thread"])["spoiler"]})).collect();
                Ok(
                    json!({"reviews":page(&d["r"],reviews),"threads":page(&d["t"],d["t"].list("threads").iter().map(thread).collect()),"comments":page(&d["c"],comments)}),
                )
            }
            ["follows", n] => {
                let field = if q.arg("which") == "followers" {
                    "followers"
                } else {
                    "following"
                };
                self.social_page(
                    &FOLLOWS.replace("FIELD", field),
                    json!({"id":id(n)?,"page":q.page()}),
                    field,
                    user,
                )
            }
            ["activity"] => {
                let mut a = Args::default();
                a.decl.push("$page:Int,$perPage:Int".into());
                a.vars = json!({"page":q.page(),"perPage":25});
                a.args.push("sort:ID_DESC".into());
                a.args.push(
                    match q.arg("kind") {
                        "text" => "type:TEXT",
                        "list" => "type:ANIME_LIST",
                        _ if q.number("user_id").is_some() => "type_in:[TEXT,ANIME_LIST,MESSAGE]",
                        _ => "type_in:[TEXT,ANIME_LIST]",
                    }
                    .into(),
                );
                if q.arg("kind") == "talk" {
                    a.args.push("hasRepliesOrTypeText:true".into());
                }
                if q.arg("following") == "1" {
                    self.auth()?;
                    a.args.push("isFollowing:true".into());
                }
                a.add("userId", "Int", json!(q.number("user_id")));
                a.add("mediaId", "Int", json!(q.number("media_id")));
                let doc = ACTIVITY_FEED
                    .replace("DECL", &a.decl.join(","))
                    .replace("FILTER", &a.args.join(","));
                self.social_page(&doc, a.vars, "activities", post)
            }
            ["activity", n] => Ok(post(&self.get(ACTIVITY, json!({"id":id(n)?}))?["Activity"])),
            ["activity", n, "replies"] => self.social_page(
                ACTIVITY_REPLIES,
                json!({"id":id(n)?}),
                "activityReplies",
                post,
            ),
            ["threads"] => {
                let mut a = Args::default();
                a.args.push(
                    match q.arg("sort") {
                        "new" => "sort:[ID_DESC]",
                        "replies" => "sort:[REPLY_COUNT_DESC]",
                        "views" => "sort:[VIEW_COUNT_DESC]",
                        _ => "sort:[IS_STICKY,REPLIED_AT_DESC]",
                    }
                    .into(),
                );
                if q.arg("subscribed") == "1" {
                    self.auth()?;
                    a.args.push("subscribed:true".into());
                }
                if !q.arg("q").is_empty() {
                    a.add("search", "String", json!(q.arg("q")));
                }
                a.add("categoryId", "Int", json!(q.number("category")));
                a.add("mediaCategoryId", "Int", json!(q.number("media_id")));
                let (doc, vars) = a.page_query(q, "threads", THREAD_ROW_FIELDS);
                let mut out = self.social_page(&doc, vars, "threads", thread)?;
                if let Some(items) = out["items"].as_array_mut() {
                    items.retain(|r| match q.arg("spoiler") {
                        "safe" => !r.b("spoiler"),
                        "only" => r.b("spoiler"),
                        _ => true,
                    });
                }
                Ok(out)
            }
            ["thread", n] => {
                let d = self.get(THREAD, json!({"id":id(n)?,"page":q.page(),"perPage":40}))?;
                Ok(
                    json!({"thread":thread(&d["Thread"]),"comments":d["Page"].list("threadComments").iter().map(post).collect::<Vec<_>>(),"has_next":d["Page"]["pageInfo"]["hasNextPage"],"page":q.page()}),
                )
            }
            ["notifications", "count"] => {
                self.auth()?;
                Ok(
                    json!({"unread":self.send("query { Viewer { unreadNotificationCount } }",json!({}))?["Viewer"]["unreadNotificationCount"]}),
                )
            }
            ["notifications"] => {
                self.auth()?;
                let mut a = Args::default();
                a.add(
                    "resetNotificationCount",
                    "Boolean",
                    json!(q.arg("reset") == "1"),
                );
                if let Some((_, types)) = GROUPS.iter().find(|g| g.0 == q.arg("group")) {
                    a.add(
                        "type_in",
                        "[NotificationType]",
                        json!(types.split_whitespace().collect::<Vec<_>>()),
                    );
                }
                let pg = a.page(self, q, "notifications", NOTIFICATION_SELECTION_FIELDS)?;
                Ok(page(
                    &pg,
                    pg.list("notifications").iter().map(notice).collect(),
                ))
            }
            _ => bail!("Unknown AniList request."),
        }
    }
}

fn watched(v: &Value) -> BTreeMap<i64, &Value> {
    v.list("lists")
        .iter()
        .flat_map(|l| l.list("entries"))
        .filter(|e| e.s("status") != "PLANNING")
        .filter_map(|e| Some((e["media"].i("id")?, e)))
        .collect()
}
fn genres(m: &BTreeMap<i64, &Value>) -> HashMap<String, f64> {
    let mut g = HashMap::new();
    for genre in m
        .values()
        .flat_map(|e| e["media"].list("genres"))
        .filter_map(Value::as_str)
    {
        *g.entry(genre.to_owned()).or_default() += 1.;
    }
    g
}
fn picks(a: &BTreeMap<i64, &Value>, b: &BTreeMap<i64, &Value>) -> Vec<Value> {
    let mut rows = a
        .iter()
        .filter(|(k, e)| !b.contains_key(k) && e.i("score_100").unwrap_or(0) >= 75)
        .map(|(_, e)| json!({"media":e["media"],"score":e["score_100"]}))
        .collect::<Vec<_>>();
    rows.sort_by_key(|r| Reverse(r.i("score")));
    rows.truncate(12);
    rows
}
fn compare(me: &Value, them: &Value) -> Value {
    let a = watched(me);
    let b = watched(them);
    let (mut shared, mut x, mut y, mut xx, mut yy, mut xy, mut diff) = (0, 0., 0., 0., 0., 0., 0.);
    let mut rows = vec![];
    for (k, v) in &a {
        let Some(other) = b.get(k) else { continue };
        shared += 1;
        let (s, t) = (
            v.f("score_100").unwrap_or(0.),
            other.f("score_100").unwrap_or(0.),
        );
        if s <= 0. || t <= 0. {
            continue;
        }
        x += s;
        y += t;
        xx += s * s;
        yy += t * t;
        xy += s * t;
        diff += (s - t).abs();
        rows.push(json!({"media":v["media"],"mine":s,"theirs":t,"diff":(s-t).abs()}));
    }
    let n = rows.len() as f64;
    let norm = ((n * xx - x * x) * (n * yy - y * y)).sqrt();
    let mut loves = rows
        .iter()
        .filter(|r| r.i("mine") >= Some(80) && r.i("theirs") >= Some(80))
        .cloned()
        .collect::<Vec<_>>();
    loves.sort_by_key(|r| Reverse(r.i("mine").unwrap_or(0) + r.i("theirs").unwrap_or(0)));
    loves.truncate(8);
    rows.retain(|r| r.i("diff") > Some(0));
    rows.sort_by_key(|r| Reverse(r.i("diff")));
    rows.truncate(6);
    let (g, h) = (genres(&a), genres(&b));
    let dot = g
        .iter()
        .map(|(k, v)| v * h.get(k).copied().unwrap_or(0.))
        .sum::<f64>();
    let length = |v: &HashMap<String, f64>| v.values().map(|x| x * x).sum::<f64>().sqrt();
    let len = length(&g) * length(&h);
    let mut common = g.keys().filter(|k| h.contains_key(*k)).collect::<Vec<_>>();
    common.sort_by_key(|k| Reverse((g[*k] + h[*k]) as i64));
    common.truncate(6);
    json!({"affinity":(n>=3.&&norm>0.).then(||(100.*(n*xy-x*y)/norm).round()),"pairs":n as usize,"shared":shared,"mean_diff":(n>0.).then(||diff/n),
        "genre_similarity":(len>0.).then(||(100.*dot/len).round()),"shared_genres":common,"shared_loves":loves,"disagreements":rows,"my_picks":picks(&a,&b),"their_picks":picks(&b,&a)})
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::tests::Temp;

    #[test]
    fn sidebar_requires_the_current_viewer_and_scopes_cache_by_account() {
        let dir = Temp::new();
        let app = super::super::tests::anilist(&dir);
        assert!(app.get("/anime/social/7").is_err());
        assert!(app.get("/anime/activity?following=1").is_err());
        let client = Client {
            app: &app,
            token: Some("test-account".into()),
        };
        let other = Client {
            app: &app,
            token: Some("other-account".into()),
        };
        for requested in [7, 8] {
            let vars = json!({"id": requested});
            let key = client.cache_key(SOCIAL_SIDEBAR, &vars).unwrap();
            assert_ne!(key, other.cache_key(SOCIAL_SIDEBAR, &vars).unwrap());
            app.s.anime.get(key, 120, || Ok(json!({
                "Viewer": {"id": 7, "unreadNotificationCount": 4},
                "circle": {"pageInfo":{"total":25}, "following":[{"id":12,"name":"Example"}]},
                "fans": {"pageInfo":{"total":10}}
            }))).unwrap();
        }
        let sidebar = client.social(&["social", "7"], &Query::default()).unwrap();
        assert_eq!(sidebar["following_count"], 25);
        assert_eq!(sidebar["followers_count"], 10);
        assert_eq!(sidebar["unread"], 4);
        assert_eq!(sidebar["circle"][0]["name"], "Example");
        assert!(client.social(&["social", "8"], &Query::default()).is_err());
    }

    #[test]
    fn compact_social_rows_keep_the_fields_used_by_the_reader() {
        let row = post(&json!({
            "id": 34, "__typename": "ListActivity", "status": "completed",
            "user":{"id":12, "avatar":{"large":"avatar"}, "options":{"profileColor":"green"}},
            "media":{"id":10,"title":{"romaji":"Example"},"coverImage":{"large":"cover"}}
        }));
        assert_eq!(row["user"]["color"], "green");
        assert_eq!(row["user"]["avatar"], "avatar");
        assert_eq!(row["media"]["title"], "Example");
        assert_eq!(row["media"]["cover"], "cover");
        assert!(social_media(&json!({"id":1,"isAdult":true})).is_null());
    }
}

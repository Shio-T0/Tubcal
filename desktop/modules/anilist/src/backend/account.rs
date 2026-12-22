use super::*;
use anyhow::Context;
const SETTINGS: &[(&str, &str, &str)] = &[
    ("about", "about", "String"),
    ("score_format", "scoreFormat", "ScoreFormat"),
    ("title_language", "titleLanguage", "UserTitleLanguage"),
    ("profile_color", "profileColor", "String"),
    ("airing_notifications", "airingNotifications", "Boolean"),
    (
        "staff_name_language",
        "staffNameLanguage",
        "UserStaffNameLanguage",
    ),
    (
        "restrict_messages",
        "restrictMessagesToFollowing",
        "Boolean",
    ),
    ("activity_merge_time", "activityMergeTime", "Int"),
    (
        "notification_options",
        "notificationOptions",
        "[NotificationOptionInput]",
    ),
    (
        "disabled_list_activity",
        "disabledListActivity",
        "[ListActivityOptionInput]",
    ),
    ("row_order", "rowOrder", "String"),
    ("timezone", "timezone", "String"),
    ("donator_badge", "donatorBadge", "String"),
];
const LIST: &[(&str, &str)] = &[
    ("custom_lists", "customLists"),
    ("advanced_scoring", "advancedScoring"),
    ("advanced_scoring_enabled", "advancedScoringEnabled"),
    ("split_completed", "splitCompletedSectionByFormat"),
    ("section_order", "sectionOrder"),
];

fn discussion_args(b: &Value) -> Result<Args> {
    let mid = b.i("media_id").context("Missing anime ID.")?;
    let title = b.s("title").trim();
    let text = b.s("text").trim();
    ensure!((1..=i32::MAX as i64).contains(&mid), "Invalid anime ID.");
    ensure!(
        (6..=120).contains(&title.chars().count()),
        "AniList needs a title of 6 to 120 characters."
    );
    ensure!(
        (1..=30000).contains(&text.chars().count()),
        "AniList needs a message of 1 to 30,000 characters."
    );
    let mut args = Args::default();
    args.add("title", "String", json!(title));
    args.add("body", "String", json!(text));
    args.add("categories", "[Int]", json!([1])); // Anime
    args.add("mediaCategories", "[Int]", json!([mid]));
    Ok(args)
}

fn comment_args(thread: &str, b: &Value) -> Result<Args> {
    let text = b.s("text").trim();
    ensure!(
        (1..=12000).contains(&text.chars().count()),
        "AniList comments need 1 to 12,000 characters."
    );
    let mut args = Args::default();
    args.add("threadId", "Int", json!(id(thread)?));
    args.add("parentCommentId", "Int", b["parent_id"].clone());
    args.add("comment", "String", json!(text));
    Ok(args)
}

impl Client<'_> {
    pub(super) fn viewer(&self) -> Result<Value> {
        self.auth()?;
        let d = self.get(VIEWER, json!({}))?;
        let v = &d["Viewer"];
        ensure!(v.i("id").is_some(), "AniList needs you to reconnect.");
        let mut u = user(v);
        let l = &v["mediaListOptions"]["animeList"];
        u["custom_lists"] = l["customLists"].clone();
        if l.b("advancedScoringEnabled") {
            u["advanced_scoring"] = l["advancedScoring"].clone();
        }
        Ok(u)
    }
    pub(super) fn settings(&self) -> Result<Value> {
        self.auth()?;
        let d = self.get(VIEWER_SETTINGS, json!({}))?;
        let v = &d["Viewer"];
        let mut u = user(v);
        u["donator_tier"] = v["donatorTier"].clone();
        for &(name, k, _) in SETTINGS {
            u[name] = v
                .get(k)
                .or_else(|| v["options"].get(k))
                .unwrap_or(&v["mediaListOptions"][k])
                .clone();
        }
        for &(name, k) in LIST {
            u[name] = v["mediaListOptions"]["animeList"][k].clone();
        }
        Ok(u)
    }
    fn update(&self, b: &Value) -> Result<Value> {
        let mut args = Args::default();
        for &(name, k, t) in SETTINGS {
            args.add(k, t, b[name].clone())
        }
        let mut opts = Value::Null;
        for &(name, k) in LIST {
            if !b[name].is_null() {
                opts[k] = b[name].clone()
            }
        }
        args.add("animeListOptions", "MediaListOptionsInput", opts);
        args.mutation(self, "UpdateUser", "id")?;
        self.settings()
    }
    pub(super) fn save_entry(&self, b: &Value) -> Result<Value> {
        let mut args = Args::default();
        ensure!(b.i("media_id").is_some_and(|n| n > 0), "Missing media ID.");
        args.add("mediaId", "Int", b["media_id"].clone());
        for (k, arg, t) in [
            ("status", "status", "MediaListStatus"),
            ("progress", "progress", "Int"),
            ("score", "score", "Float"),
            ("repeat", "repeat", "Int"),
            ("notes", "notes", "String"),
            ("private", "private", "Boolean"),
            ("hidden", "hiddenFromStatusLists", "Boolean"),
            ("custom_lists", "customLists", "[String]"),
            ("progress_volumes", "progressVolumes", "Int"),
        ] {
            args.add(arg, t, b[k].clone());
        }
        for (k, arg) in [("started_at", "startedAt"), ("completed_at", "completedAt")] {
            if let Some(s) = b[k].as_str() {
                let date = if s.is_empty() {
                    json!({"year":null,"month":null,"day":null})
                } else {
                    let d = chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d")?;
                    json!({"year":d.year(),"month":d.month(),"day":d.day()})
                };
                args.add(arg, "FuzzyDateInput", date);
            }
        }
        if b["advanced_scores"].is_object() {
            let v = self.viewer()?;
            let scores = v
                .list("advanced_scoring")
                .iter()
                .filter_map(Value::as_str)
                .map(|k| b["advanced_scores"].f(k).unwrap_or(0.))
                .collect::<Vec<_>>();
            if !scores.is_empty() {
                args.add("advancedScores", "[Float]", json!(scores));
            }
        }
        ensure!(args.args.len() > 1, "Nothing to update.");
        Ok(entry(&args.mutation(
            self,
            "SaveMediaListEntry",
            ENTRY_ECHO_FIELDS,
        )?))
    }
    pub(super) fn write(&self, method: &str, p: &[&str], b: &Value) -> Result<Value> {
        let text = b.s("text").trim();
        match (method, p) {
            ("POST", ["settings"]) => self.update(b),
            ("POST", ["list"]) => self.save_entry(b),
            ("DELETE", ["list", n]) => Ok(
                self.send(DELETE_LIST_ENTRY, json!({"id":id(n)?}))?["DeleteMediaListEntry"].take(),
            ),
            ("POST", ["customlists"]) => {
                let name = b.s("name").trim();
                let mut lists = self.settings()?.list("custom_lists").to_vec();
                ensure!(
                    !name.is_empty() && !lists.iter().any(|v| v == name),
                    "Enter a new list name."
                );
                lists.push(json!(name));
                self.update(&json!({"custom_lists":lists}))
            }
            ("DELETE", ["customlists", name]) => {
                self.send(DELETE_CUSTOM_LIST, json!({"n":name}))?;
                self.settings()
            }
            ("POST", ["favourite"] | ["favourites", "order"]) => {
                let kind = b.s("kind");
                let root = match kind {
                    "anime" => "Media",
                    "character" => "Character",
                    "staff" => "Staff",
                    "studio" => "Studio",
                    _ => bail!("Unknown favourite type."),
                };
                let mut a = Args::default();
                if p.len() == 2 {
                    let ids = b.list("ids");
                    ensure!(!ids.is_empty(), "Missing favourites.");
                    a.add(&format!("{kind}Ids"), "[Int]", json!(ids));
                    a.add(
                        &format!("{kind}Order"),
                        "[Int]",
                        json!((1..=ids.len()).collect::<Vec<_>>()),
                    );
                    a.mutation(self, "UpdateFavouriteOrder", "anime { pageInfo { total } }")?;
                    return Ok(json!({"ids":ids}));
                }
                a.add(&format!("{kind}Id"), "Int", b["id"].clone());
                a.mutation(self, "ToggleFavourite", "anime { pageInfo { total } }")?;
                let d = self.get(
                    &format!("query($id:Int){{ {root}(id:$id){{isFavourite favourites}} }}"),
                    json!({"id":b["id"]}),
                )?;
                Ok(
                    json!({"is_favourite":d[root]["isFavourite"],"favourites":d[root]["favourites"]}),
                )
            }
            ("POST", ["follow"]) => Ok(user(
                &self.send(TOGGLE_FOLLOW, json!({"id":b["user_id"]}))?["ToggleFollow"],
            )),
            ("POST", ["like"]) => self.send(TOGGLE_LIKE, json!({"id":b["id"],"t":b["type"]})),
            ("POST", ["threads"]) => discussion_args(b)?.mutation(self, "SaveThread", "id"),
            ("POST", ["thread", n, "subscribe"]) => self.send(
                TOGGLE_THREAD_SUBSCRIPTION,
                json!({"id":id(n)?,"s":b["subscribe"]}),
            ),
            ("POST", ["thread", n, "comment"]) => comment_args(n, b)?.mutation(
                self,
                "SaveThreadComment",
                "id comment(asHtml:true) createdAt",
            ),
            ("POST", ["activity"]) if !text.is_empty() => {
                Ok(self.send(SAVE_TEXT_ACTIVITY, json!({"t":text}))?["SaveTextActivity"].take())
            }
            ("POST", ["activity", n, "reply"]) if !text.is_empty() => Ok(self
                .send(SAVE_ACTIVITY_REPLY, json!({"id":id(n)?,"t":text}))?["SaveActivityReply"]
                .take()),
            _ => bail!("Invalid AniList update."),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_targets_its_parent_but_a_new_comment_only_targets_the_thread() {
        let mut body = json!({"text":"  First thought  "});
        assert_eq!(
            comment_args("73", &body).unwrap().vars,
            json!({"threadId":73,"comment":"First thought"})
        );
        body["parent_id"] = json!(101);
        assert_eq!(
            comment_args("73", &body).unwrap().vars,
            json!({"threadId":73,"comment":"First thought","parentCommentId":101})
        );
        assert!(comment_args("73", &json!({"text":" "})).is_err());
        assert!(comment_args("73", &json!({"text":"a".repeat(12001)})).is_err());
    }

    #[test]
    fn new_discussions_are_tagged_with_the_title_and_require_an_account() {
        let body = json!({"media_id":42,"title":"  好きな場面は？ ","text":" A thought "});
        let args = discussion_args(&body).unwrap();
        assert_eq!(
            args.vars,
            json!({
                "categories":[1], "mediaCategories":[42], "title":"好きな場面は？", "body":"A thought"
            })
        );
        let dir = super::super::tests::Temp::new();
        let app = super::super::tests::anilist(&dir);
        assert!(
            app.post("/anime/threads", &body)
                .unwrap_err()
                .contains("not connected")
        );
        assert!(app.post("/anime/thread/1/comment", &body).is_err());
        for (field, invalid) in [
            ("media_id", json!(0)),
            ("title", json!("short")),
            ("title", json!("a".repeat(121))),
            ("text", json!("   ")),
            ("text", json!("a".repeat(30001))),
        ] {
            let mut bad = body.clone();
            bad[field] = invalid;
            assert!(discussion_args(&bad).is_err());
        }
    }
}

use super::*;
const SEASONS: [&str; 4] = ["WINTER", "SPRING", "SUMMER", "FALL"];
fn season() -> (&'static str, i32) {
    let d = chrono::Utc::now();
    (SEASONS[d.month0() as usize / 3], d.year())
}
fn sort(s: &str) -> &'static str {
    match s {
        "trending" => "TRENDING_DESC",
        "score" => "SCORE_DESC",
        "newest" => "START_DATE_DESC",
        "oldest" => "START_DATE",
        "title" => "TITLE_ROMAJI",
        "favourites" => "FAVOURITES_DESC",
        _ => "POPULARITY_DESC",
    }
}
impl Client<'_> {
    pub(super) fn discover(&self, p: &[&str], q: &Query) -> Result<Value> {
        let mut a = Args::default();
        let read = p[0] == "reading";
        let search = q.arg("q");
        let kind = q.arg("kind");
        let tags = q
            .arg("tags")
            .split(',')
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>();
        let mut fields = MEDIA_FIELDS.to_owned();
        a.args.push("isAdult:false".into());
        if !search.is_empty() {
            a.add("search", "String", json!(search));
        }
        if read {
            fields = format!(
                "{READ_MEDIA_FIELDS} mediaListEntry {{ id status progress progressVolumes score updatedAt repeat }}"
            );
            a.args.push("type:MANGA".into());
            let order = if search.is_empty() { sort(q.arg("sort")) } else { "SEARCH_MATCH" };
            a.add("sort", "[MediaSort]", json!([order]));
            // Read has manga: a novel only when it's asked for
            match q.arg("format") {
                "" => a.args.push("format_not_in:[NOVEL]".into()),
                f => a.add("format", "MediaFormat", json!(f)),
            }
            if !q.arg("genres").is_empty() {
                a.add("genre_in", "[String]", json!(q.arg("genres").split(',').collect::<Vec<_>>()));
            }
            if let Some(y) = q.number("year_from").filter(|n| (1800..=2500).contains(n)) {
                a.add("startDate_greater", "FuzzyDateInt", json!(y * 10000 - 1));
            }
        } else {
            a.args.push("type:ANIME".into());
            let order = if p[0] == "search" {
                "SEARCH_MATCH"
            } else if kind == "trending" {
                "TRENDING_DESC"
            } else {
                sort(q.arg("sort"))
            };
            a.add("sort", "[MediaSort]", json!([order]));
            if kind == "seasonal" {
                let (s, y) = season();
                a.add("season", "MediaSeason", json!(s));
                a.add("seasonYear", "Int", json!(y));
            }
            for (key, arg, t) in [
                ("genres", "genre_in", "[String]"),
                ("tags", "tag_in", "[String]"),
                ("statuses", "status_in", "[MediaStatus]"),
                ("formats", "format_in", "[MediaFormat]"),
            ] {
                if !q.arg(key).is_empty() {
                    a.add(arg, t, json!(q.arg(key).split(',').collect::<Vec<_>>()));
                }
            }
            if !tags.is_empty() {
                fields.push_str(" tags { name rank }");
                // how much of it a title has to have, in percent
                if let Some(n) = q.number("tag_rank") {
                    a.add("minimumTagRank", "Int", json!(n.clamp(1, 100)));
                }
            }
            if !q.arg("season").is_empty() {
                a.add("season", "MediaSeason", json!(q.arg("season")));
            }
            if let Some(y) = q.number("season_year") {
                a.add("seasonYear", "Int", json!(y));
            }
            if !q.arg("country").is_empty() {
                a.add("countryOfOrigin", "CountryCode", json!(q.arg("country")));
            }
            if self.token.is_some() && matches!(q.arg("on_list"), "1" | "0") {
                a.add("onList", "Boolean", json!(q.arg("on_list") == "1"));
            }
            for (key, arg, delta) in [
                ("score_min", "averageScore_greater", -1),
                ("popularity_min", "popularity_greater", -1),
                ("episodes_min", "episodes_greater", -1),
                ("episodes_max", "episodes_lesser", 1),
            ] {
                if let Some(n) = q.number(key) {
                    a.add(arg, "Int", json!(n.saturating_add(delta)));
                }
            }
            for (key, arg, delta) in [
                ("year_from", "startDate_greater", -1),
                ("year_to", "startDate_lesser", 10000),
            ] {
                if let Some(y) = q.number(key).filter(|n| (1800..=2500).contains(n)) {
                    a.add(arg, "FuzzyDateInt", json!(y * 10000 + delta));
                }
            }
        }
        let pg = a.page(self, q, "media", &fields)?;
        let mut items=pg.list("media").iter().filter(|m|visible(m)).map(|m|{
            let mut item=card(m);
            if !tags.is_empty(){
                let ranks=tags.iter().map(|name|m.list("tags").iter().find(|t|t.s("name")==*name).and_then(|t|t.i("rank")).unwrap_or(0)).collect::<Vec<_>>();
                item["tag_match"]=json!({"min":ranks.iter().min(),"mean":ranks.iter().sum::<i64>()/ranks.len() as i64});
            }
            item
        }).collect::<Vec<_>>();
        if q.arg("sort") == "match" {
            items.sort_by_key(|x| {
                std::cmp::Reverse((x["tag_match"].i("min"), x["tag_match"].i("mean")))
            });
        }
        Ok(page(&pg, items))
    }
    pub(super) fn genres(&self) -> Result<Value> {
        let d = self.get(GENRE_COLLECTION, json!({}))?;
        Ok(
            json!({"genres":d.list("GenreCollection").iter().filter(|g|*g!="Hentai").collect::<Vec<_>>(),"tags":d.list("MediaTagCollection").iter().filter(|g|!g.b("isAdult")).collect::<Vec<_>>() }),
        )
    }
    pub(super) fn calendar(&self, kind: &str, q: &Query) -> Result<Value> {
        let (s, y) = season();
        let which = if q.arg("season").is_empty() {
            s
        } else {
            q.arg("season")
        };
        let year = q.number("year").unwrap_or(y.into());
        let schedule = kind == "schedule";
        let start = q.number("start").unwrap_or_else(now);
        let end = q.number("end").unwrap_or(start.saturating_add(604800));
        ensure!(
            (1..=691200).contains(&end.saturating_sub(start)) && start > 0,
            "Invalid schedule."
        );
        let current = which == s && year == y as i64;
        let mut items = vec![];
        let mut partial = false;
        for pg in 1..=12 {
            let result = if schedule {
                self.get(
                    AIRING_SCHEDULE,
                    json!({"start":start-1,"end":end,"page":pg}),
                )
            } else {
                self.get(Q_MAIN, json!({"season":which,"year":year,"page":pg}))
            };
            let d = match result {
                Ok(d) => d,
                Err(_) if !items.is_empty() => {
                    partial = true;
                    break;
                }
                Err(e) => return Err(e),
            };
            let page = &d["Page"];
            if schedule {
                items.extend(page.list("airingSchedules").iter().filter(|a|visible(&a["media"])).map(|a|json!({"id":a["id"],"episode":a["episode"],"airing_at":a["airingAt"],"media":card(&a["media"])})));
            } else {
                items.extend(page.list("media").iter().filter(|m| visible(m)).map(card));
            }
            if !page["pageInfo"].b("hasNextPage") {
                break;
            }
        }
        let mut leftovers = vec![];
        if current && !schedule {
            let month = SEASONS.iter().position(|k| *k == s).unwrap() * 3 + 1;
            let before = y * 10000 + month as i32 * 100 + 1;
            let after = before - if month <= 6 { 9400 } else { 600 } - 1;
            if let Ok(d) = self.get(Q_LEFT, json!({"page":1,"after":after,"before":before})) {
                leftovers.extend(
                    d["Page"]
                        .list("media")
                        .iter()
                        .filter(|m| visible(m))
                        .map(card),
                );
            }
        }
        Ok(
            json!({"season":which,"year":year,"current":current,"now":{"season":s,"year":y},"partial":partial,"items":items,"leftovers":leftovers}),
        )
    }
    pub(super) fn sequels(&self) -> Result<Value> {
        let data = self.lists(false)?;
        let mut all = HashMap::new();
        for e in data.list("lists").iter().flat_map(|l| l.list("entries")) {
            if let Some(id) = e["media"].i("id") {
                all.insert(id, e);
            }
        }
        let mut seeds = all
            .iter()
            .filter(|(_, e)| matches!(e.s("status"), "COMPLETED" | "REPEATING"))
            .collect::<Vec<_>>();
        seeds.sort_by_key(|(_, e)| std::cmp::Reverse(e.i("updated_at")));
        let mut found = std::collections::HashSet::new();
        let mut rows = vec![];
        for chunk in seeds.chunks(25).take(12) {
            // The desktop row shows twelve picks from the most recent watches.
            if rows.len() >= 12 {
                break;
            }
            let d = self.get(
                RELATIONS_BATCH,
                json!({"ids":chunk.iter().map(|x|x.0).collect::<Vec<_>>()}),
            )?;
            for m in d["Page"].list("media") {
                for edge in m["relations"].list("edges") {
                    let n = &edge["node"];
                    let kind = match edge.s("relationType") {
                        "SEQUEL" => "sequel",
                        "SIDE_STORY" | "SPIN_OFF" => "side",
                        _ => continue,
                    };
                    let Some(mid) = n.i("id") else { continue };
                    if visible(n)
                        && n.s("type") == "ANIME"
                        && matches!(n.s("status"), "RELEASING" | "FINISHED")
                        && n.s("format") != "MUSIC"
                        && !all.contains_key(&mid)
                        && found.insert(mid)
                    {
                        rows.push(json!({"media":card(n),"kind":kind,"after":[card(m)]}));
                    }
                }
            }
        }
        rows.sort_by_key(|r| {
            (
                r.s("kind") != "sequel",
                std::cmp::Reverse(r["media"].s("start_date").to_owned()),
            )
        });
        Ok(json!({"out_now":rows}))
    }
    pub(super) fn people(&self, p: &[&str], q: &Query) -> Result<Value> {
        match p {
            ["people"] => {
                let kind = q.arg("kind");
                let fields = match kind {
                    "characters" => {
                        "id name { userPreferred native } image { large } favourites media(perPage:1,sort:[POPULARITY_DESC]){nodes{id type title{romaji english}}}"
                    }
                    "staff" => {
                        "id name { userPreferred native } image { large } favourites primaryOccupations languageV2"
                    }
                    "studios" => {
                        "id name isAnimationStudio favourites media(isMain:true,sort:[POPULARITY_DESC],perPage:4){nodes{id isAdult title{romaji english} coverImage{large color}}}"
                    }
                    "users" => {
                        "id name avatar{large} bannerImage options{profileColor} donatorTier isFollowing isFollower statistics{anime{count meanScore minutesWatched}}"
                    }
                    _ => bail!("Unknown search type."),
                };
                let mut a = Args::default();
                if !q.arg("q").is_empty() {
                    a.add("search", "String", json!(q.arg("q")));
                } else if kind == "users" {
                    return Ok(json!({"items":[]}));
                } else {
                    a.args.push("sort:[FAVOURITES_DESC]".into());
                }
                let pg = a.page(self, q, kind, fields)?;
                Ok(page(&pg,pg.list(kind).iter().map(|v|match kind{
                    "users"=>user(v),"studios"=>json!({"id":v["id"],"name":v["name"],"animation":v["isAnimationStudio"],"favourites":v["favourites"],"works":v["media"].list("nodes").iter().filter(|m|visible(m)).map(card).collect::<Vec<_>>()}),_=>person(v)
                }).collect()))
            }
            ["find"] => {
                let d = self.get(BY_NAME, json!({"q":q.arg("q")}))?;
                let titles = d["titles"].list("media").iter().filter(|m| visible(m)).map(|m| {
                    let mut c = card(m);
                    c["synonyms"] = m["synonyms"].clone();
                    c
                });
                Ok(json!({"titles":titles.collect::<Vec<_>>(),"characters":d["chars"].list("characters").iter().map(person).collect::<Vec<_>>(),
                    "staff":d["folks"].list("staff").iter().map(person).collect::<Vec<_>>(),"studios":d["houses"].list("studios")}))
            }
            ["birthdays"] => {
                let d = self.get(BIRTHDAYS, json!({}))?;
                Ok(
                    json!({"characters":d["chars"].list("characters").iter().map(person).collect::<Vec<_>>(),"staff":d["folks"].list("staff").iter().map(person).collect::<Vec<_>>() }),
                )
            }
            ["studio", n] => {
                let args = format!(
                    "sort:[{}],page:$page,perPage:40{}",
                    sort(q.arg("sort")),
                    if q.arg("main") == "1" {
                        ",isMain:true"
                    } else {
                        ""
                    }
                );
                let d = self.get(
                    &STUDIO.replace("ARGS", &args),
                    json!({"id":id(n)?,"page":q.page()}),
                )?;
                let v = &d["Studio"];
                let pg = &v["media"];
                let mut out = page(
                    pg,
                    pg.list("edges")
                        .iter()
                        .filter(|e| visible(&e["node"]))
                        .map(|e| {
                            let mut m = card(&e["node"]);
                            m["main"] = e["isMainStudio"].clone();
                            m
                        })
                        .collect(),
                );
                out["studio"] = json!({"id":v["id"],"name":v["name"],"animation":v["isAnimationStudio"],"favourites":v["favourites"],"is_favourite":v["isFavourite"],"site_url":v["siteUrl"],"total":pg["pageInfo"]["total"]});
                Ok(out)
            }
            [kind, n] => {
                let (doc, key) = if *kind == "staff" {
                    (STAFF, "Staff")
                } else {
                    (CHARACTER, "Character")
                };
                Ok(bio(&self.get(doc, json!({"id":id(n)?}))?[key]))
            }
            _ => bail!("Unknown person."),
        }
    }
}

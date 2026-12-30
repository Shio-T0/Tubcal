use super::*;
pub(super) fn visible(m: &Value) -> bool {
    m.i("id").is_some() && !m.b("isAdult")
}
fn date(d: &Value) -> Option<String> {
    Some(format!(
        "{:04}-{:02}-{:02}",
        d.i("year")?,
        d.i("month").unwrap_or(1),
        d.i("day").unwrap_or(1)
    ))
}
pub(super) fn entry(e: &Value) -> Value {
    if e.is_null() {
        return Value::Null;
    }
    let custom = e
        .list("customLists")
        .iter()
        .filter(|l| l.b("enabled"))
        .map(|l| l.s("name"))
        .collect::<Vec<_>>();
    json!({"entry_id":e["id"],"id":e["id"],"score":e["score"],"status":e["status"],"progress":e.i("progress").unwrap_or(0),
        "repeat":e["repeat"],"notes":e["notes"],"started_at":date(&e["startedAt"]),"completed_at":date(&e["completedAt"]),
        "private":e["private"],"hidden":e["hiddenFromStatusLists"],"updated_at":e.i("updatedAt").unwrap_or(0),"created_at":e["createdAt"],
        "custom_lists":custom,"advanced_scores":e["advancedScores"],"score_100":e["score100"],"score_10":e["score10"],"volumes":e["progressVolumes"]})
}
pub(super) fn lists(coll: &Value, read: bool) -> Vec<Value> {
    coll.list("lists").iter().filter(|l|!read||!l.b("isCustomList")).map(|l|{
        let entries=l.list("entries").iter().filter(|e|visible(&e["media"])).map(|e|{
            let mut item=card(&e["media"]);
            let mut row=entry(e);
            if read{item["entry"]=row;item}else{row["media"]=item;row}
        }).collect::<Vec<_>>();
        json!({"name":l["name"],"status":l["status"],"custom":l["isCustomList"],"entries":entries})
    }).collect()
}
pub(super) fn card(m: &Value) -> Value {
    if !visible(m) {
        return Value::Null;
    }
    let t = &m["title"];
    let title = ["english", "romaji", "native"]
        .iter()
        .map(|k| t.s(k))
        .find(|s| !s.is_empty())
        .unwrap_or("Untitled");
    let cover = &m["coverImage"];
    let xl = cover["extraLarge"]
        .as_str()
        .unwrap_or_else(|| cover.s("large"));
    let studios = m["studios"].list("nodes");
    let refs = m
        .list("externalLinks")
        .iter()
        .filter(|l| !l.s("url").is_empty())
        .collect::<Vec<_>>();
    let streams = refs
        .iter()
        .filter(|l| l.s("type") == "STREAMING")
        .collect::<Vec<_>>();
    let sd = &m["startDate"];
    let mut row = json!({"id":m["id"],"id_mal":m["idMal"],"type":m["type"],"title":title,"title_romaji":t["romaji"],"title_native":t["native"],
        "cover":cover["large"],"cover_xl":xl,"banner":m["bannerImage"],"color":cover["color"],"score":m["averageScore"],"adult":false,
        "year":m["seasonYear"],"start_year":sd["year"],"start_date":date(sd),"end_date":date(&m["endDate"]),"country":m["countryOfOrigin"],
        "studios":studios.iter().map(|s|s.s("name")).collect::<Vec<_>>(),"studio_refs":studios,
        "next_episode":m["nextAiringEpisode"]["episode"],"next_airing_at":m["nextAiringEpisode"]["airingAt"],"list_entry":entry(&m["mediaListEntry"]),
        "is_favourite":m["isFavourite"],"streams":streams,"start_exact":sd.i("day").is_some(),"start_month":sd.i("month").is_some(),"end_month":m["endDate"].i("month").is_some()});
    for k in [
        "description",
        "format",
        "status",
        "episodes",
        "duration",
        "genres",
        "popularity",
        "favourites",
        "season",
        "source",
        "trailer",
        "hashtag",
    ] {
        row[k] = m[k].clone();
    }
    if m.s("type") == "MANGA" {
        for k in ["chapters", "volumes"] {
            row[k] = m[k].clone();
        }
        row["cover"] = json!(xl);
        row["year"] = sd["year"].clone();
        row["synonyms"] = json!(m.list("synonyms"));
        row["links"] = json!(refs);
        row["site_url"] = m["siteUrl"].clone();
        row["entry"] = entry(&m["mediaListEntry"]);
        row["authors"] = Value::Array(
            m["staff"]
                .list("edges")
                .iter()
                .map(|e| json!({"name":e["node"]["name"].s("full"),"native":e["node"]["name"].s("native"),"role":e.s("role")}))
                .collect(),
        );
    }
    row
}
pub(super) fn person(v: &Value) -> Value {
    let n = &v["name"];
    json!({"id":v["id"],"name":n["userPreferred"].as_str().unwrap_or_else(||n.s("full")),"native":n["native"],"image":v["image"]["large"],
        "aliases":n["alternative"],"spoiler_aliases":n["alternativeSpoiler"],"description":v["description"],"language":v["languageV2"],
        "occupations":v["primaryOccupations"],"gender":v["gender"],"age":v["age"],"home_town":v["homeTown"],"blood_type":v["bloodType"],
        "birth":v["dateOfBirth"],"death":v["dateOfDeath"],"years_active":{"start":v["yearsActive"][0],"end":v["yearsActive"][1]},
        "favourites":v["favourites"],"is_favourite":v["isFavourite"],"site_url":v["siteUrl"],"from":card(&v["media"]["nodes"][0])})
}
fn voices(e: &Value) -> Value {
    Value::Array(
        e.list("voiceActorRoles")
            .iter()
            .filter(|r| r["voiceActor"].is_object())
            .map(|r| {
                let mut va = person(&r["voiceActor"]);
                va["notes"] = r["roleNotes"].clone();
                va["dub_group"] = r["dubGroup"].clone();
                va
            })
            .collect(),
    )
}
pub(super) fn relations(m: &Value) -> impl Iterator<Item = Value> + '_ {
    m["relations"]
        .list("edges")
        .iter()
        .filter(|e| visible(&e["node"]))
        .map(|e| json!({"relation":e["relationType"],"media":card(&e["node"])}))
}
pub(super) fn detail(m: &Value) -> Value {
    let mut row = card(m);
    row["characters"] = Value::Array(
        m["characters"]
            .list("edges")
            .iter()
            .map(|e| {
                let mut c = person(&e["node"]);
                c["role"] = e["role"].clone();
                c["voices"] = voices(e);
                c
            })
            .collect(),
    );
    row["staff"] = Value::Array(
        m["staff"]
            .list("edges")
            .iter()
            .map(|e| json!({"id":e["node"]["id"],"name":e["node"]["name"]["userPreferred"],"native":e["node"]["name"]["native"],"image":e["node"]["image"]["large"],"role":e["role"]}))
            .collect(),
    );
    row["rankings"] = m["rankings"].clone();
    row["tags"] = Value::Array(
        m.list("tags")
            .iter()
            .filter(|t| !t.b("isMediaSpoiler"))
            .cloned()
            .collect(),
    );
    row["relations"] = Value::Array(relations(m).collect());
    row["recommendations"] = Value::Array(
        m["recommendations"]
            .list("nodes")
            .iter()
            .filter(|r| visible(&r["mediaRecommendation"]))
            .map(|r| json!({"media":card(&r["mediaRecommendation"]),"rating":r["rating"]}))
            .collect(),
    );
    row["external_links"] = row["streams"].clone();
    static EPISODE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?i)\b(?:episode|ep\.?)\s*(\d+)\b").unwrap()
    });
    let mut episodes = m.list("streamingEpisodes").to_vec();
    for episode in &mut episodes {
        if let Some(number) = EPISODE
            .captures(episode.s("title"))
            .and_then(|c| c[1].parse::<u32>().ok())
        {
            episode["number"] = json!(number);
        }
    }
    row["streaming"] = Value::Array(episodes);
    row["next_airing"] = json!({"episode":row["next_episode"],"airing_at":row["next_airing_at"]});
    row
}
pub(super) fn bio(v: &Value) -> Value {
    let mut row = person(v);
    for (field, key) in [("characterMedia", "roles"), ("media", "appearances")] {
        row[key]=Value::Array(v[field].list("edges").iter().filter(|e|visible(&e["node"])).map(|e|json!({
            "role":e["characterRole"],"media":card(&e["node"]),"voices":voices(e),"characters":e.list("characters").iter().map(person).collect::<Vec<_>>()
        })).collect());
    }
    let mut credits = Vec::<Value>::new();
    for e in v["staffMedia"]
        .list("edges")
        .iter()
        .filter(|e| visible(&e["node"]))
    {
        let at = credits
            .iter()
            .position(|c| c["media"]["id"] == e["node"]["id"])
            .unwrap_or_else(|| {
                credits.push(json!({"media":card(&e["node"]),"roles":[]}));
                credits.len() - 1
            });
        credits[at]["roles"]
            .as_array_mut()
            .unwrap()
            .push(e["staffRole"].clone());
    }
    row["credits"] = Value::Array(credits);
    row
}
pub(super) fn user(u: &Value) -> Value {
    if u.is_null() {
        return Value::Null;
    }
    let a = &u["statistics"]["anime"];
    json!({"id":u["id"],"name":u["name"],"avatar":u["avatar"]["large"],"avatar_url":u["avatar"]["large"],"banner":u["bannerImage"],"color":u["options"]["profileColor"],"donator":u["donatorTier"],
        "is_following":u["isFollowing"],"is_follower":u["isFollower"],"site_url":u["siteUrl"],"created_at":u["createdAt"],"score_format":u["mediaListOptions"]["scoreFormat"],
        "stats":{"count":a["count"],"mean":a["meanScore"],"mean_score":a["meanScore"],"minutes":a["minutesWatched"],"episodes":a["episodesWatched"],"std_dev":a["standardDeviation"],"genres":a["genres"],"statuses":a["statuses"],"formats":a["formats"]}})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cards_and_reading_entries() {
        let m = json!({"id":4,"title":{"romaji":"Example"},"startDate":{"year":2024},"coverImage":{"large":"small","extraLarge":"big"},"nextAiringEpisode":{"episode":7,"airingAt":90},"mediaListEntry":{"progress":4}});
        let c = card(&m);
        assert_eq!(c["title"], "Example");
        assert_eq!(c["start_date"], "2024-01-01");
        assert_eq!(c["next_episode"], 7);
        assert_eq!(c["list_entry"]["progress"], 4);
        let details =
            detail(&json!({"id":4,"streamingEpisodes":[{"title":"Episode 12 - Summer"}]}));
        assert_eq!(details["streaming"][0]["number"], 12);
        let mut book = m;
        book["type"] = json!("MANGA");
        let d = json!({"lists":[{"entries":[{"media":book,"status":"CURRENT","progress":3}]}]});
        let rows = lists(&d, true);
        assert_eq!(rows[0]["entries"][0]["entry"]["progress"], 3);
        assert_eq!(rows[0]["entries"][0]["cover"], "big");
    }
}

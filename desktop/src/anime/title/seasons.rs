//! Follow the main story in both directions. Each request expands only the
//! titles we haven't visited yet, so the timeline can be read while it grows.
use super::{S, here, tv};
use crate::anime::{self, shape};
use crate::api::{Get, api};
use crate::{SeasonRelease, images, nav, pool};
use chrono::{Datelike, NaiveDate};
use serde_json::Value;
use slint::{ModelRc, VecModel};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

#[derive(Default)]
pub(super) struct Series {
    titles: BTreeMap<i64, Value>,
    pending: BTreeSet<i64>,
}

impl Series {
    fn add(&mut self, m: &Value) {
        let Some(id) = m.i("id").filter(|id| *id > 0) else { return };
        if let std::collections::btree_map::Entry::Vacant(slot) = self.titles.entry(id) {
            slot.insert(m.clone());
            self.pending.insert(id);
        }
    }

    fn extend(&mut self, visited: &[i64], page: &Value) {
        for id in visited {
            self.pending.remove(id);
        }
        for edge in page.list("relations") {
            let m = edge.at("media");
            if matches!(edge.s("relation"), "PREQUEL" | "SEQUEL") && m.s("type") == "ANIME" && m.s("format") != "MUSIC" && !m.b("adult") {
                self.add(m);
            }
        }
    }

    fn ordered(&self) -> Vec<&Value> {
        let mut titles: Vec<_> = self.titles.values().collect();
        titles.sort_by_key(|m| release_key(m));
        titles
    }
}

fn release_key(m: &Value) -> (i64, u32, u32, Option<i64>) {
    let date = NaiveDate::parse_from_str(m.s("start_date"), "%Y-%m-%d").ok();
    let year = m.i("start_year").or(m.i("year")).unwrap_or(i64::MAX);
    let month = match m.s("season") {
        "WINTER" => 1,
        "SPRING" => 4,
        "SUMMER" => 7,
        "FALL" => 10,
        _ => 13,
    };
    (
        year,
        date.filter(|_| m.b("start_month")).map_or(month, |d| d.month()),
        date.filter(|_| m.b("start_exact")).map_or(32, |d| d.day()),
        m.i("id"),
    )
}

fn premiere(m: &Value) -> (String, String) {
    // The card's ISO string pads partial dates with 01. Only print known parts.
    let year = m.i("start_year").or(m.i("year")).map(|y| y.to_string()).unwrap_or_default();
    let label = match NaiveDate::parse_from_str(m.s("start_date"), "%Y-%m-%d") {
        Ok(d) if m.b("start_exact") && m.b("start_month") => d.format("%-d %B").to_string(),
        Ok(d) if m.b("start_month") => d.format("%B").to_string(),
        _ if !shape::season_word(m.s("season")).is_empty() => shape::season_word(m.s("season")).to_owned(),
        _ => "Date TBA".into(),
    };
    (year, label)
}

fn row(m: &Value) -> SeasonRelease {
    anime::remember_known(m);
    let (year, date) = premiere(m);
    let mut info = vec![shape::format_word(m.s("format"))];
    match m.i("episodes") {
        Some(1) if m.s("format") != "MOVIE" => info.push("1 episode".into()),
        Some(n) if n > 1 => info.push(format!("{n} episodes")),
        _ => {}
    }
    if let Some(mins) = m.i("duration").filter(|n| *n > 0) {
        let each = if m.i("episodes") > Some(1) { " each" } else { "" };
        info.push(format!("{mins} min{each}"));
    }
    info.retain(|s| !s.is_empty());
    SeasonRelease {
        show: anime::show_for(m, true),
        year: year.into(),
        date: date.into(),
        status: shape::status_word(m.s("status")).into(),
        info: info.join("  ·  ").into(),
    }
}

pub(super) fn show() {
    let id = here();
    if tv().get_seasons_loading() || nav::current() != format!("title:{id}") || tv().get_section() != "seasons" {
        return;
    }
    let (epoch, ids, rows) = S.with(|s| {
        let mut s = s.borrow_mut();
        let series = &mut s.series;
        if series.titles.is_empty() {
            if let Some(m) = anime::detail_of(id) {
                series.add(&m);
                series.extend(&[id], &m);
            } else if let Some(m) = anime::media(id) {
                series.add(&m);
            }
        }
        let ids = series.pending.iter().copied().take(25).collect::<Vec<_>>();
        let rows = series.ordered().into_iter().map(row).collect::<Vec<_>>();
        (s.epoch, ids, rows)
    });
    let model = Rc::new(VecModel::from(rows));
    images::watch_model(&model, |r: &mut SeasonRelease, url, img| anime::set_cover_pub(&mut r.show, url, img));
    tv().set_seasons(ModelRc::from(model));
    tv().set_seasons_error("".into());
    if ids.is_empty() {
        return;
    }
    tv().set_seasons_loading(true);
    let batch = ids.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
    pool::bg(
        move || api().get(&format!("/anime/relations?ids={batch}")),
        move |res| {
            if S.with(|s| s.borrow().epoch) != epoch {
                return;
            }
            tv().set_seasons_loading(false);
            match res {
                Ok(page) => {
                    S.with(|s| s.borrow_mut().series.extend(&ids, &page));
                    show();
                }
                Err(e) => tv().set_seasons_error(format!("The timeline may be incomplete. {}", anime::social::error_words(&e)).into()),
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn both_directions_cross_films_and_stop_at_duplicates_and_side_stories() {
        let edge = |kind, id, format| json!({"relation":kind, "media":{"id":id,"type":"ANIME","format":format}});
        let mut series = Series::default();
        series.add(&json!({"id":3}));
        series.extend(
            &[3],
            &json!({"relations":[
                edge("PREQUEL",2,"MOVIE"), edge("SEQUEL",4,"TV"), edge("SEQUEL",4,"TV"),
                edge("SIDE_STORY",5,"TV"), edge("SEQUEL",6,"MUSIC"),
                {"relation":"PREQUEL","media":{"id":7,"type":"MANGA"}}
            ]}),
        );
        assert_eq!(series.pending, BTreeSet::from([2, 4]));
        series.extend(&[2, 4], &json!({"relations":[edge("SEQUEL",3,"TV"),edge("PREQUEL",1,"TV")]}));
        assert_eq!(series.pending, BTreeSet::from([1]));
        series.extend(&[1], &json!({"relations":[edge("SEQUEL",2,"MOVIE")]}));
        assert!(series.pending.is_empty());
        assert_eq!(series.titles.len(), 4);
    }

    #[test]
    fn premieres_keep_the_precision_anilist_gave_them_and_sort_unknown_dates_last() {
        let mut series = Series::default();
        for m in [
            json!({"id":1}),
            json!({"id":2,"year":2024,"season":"FALL","start_date":"2024-01-01"}),
            json!({"id":3,"start_year":2024,"start_date":"2024-04-01","start_month":true}),
            json!({"id":4,"start_year":2023,"start_date":"2023-01-02","start_month":true,"start_exact":true}),
        ] {
            series.add(&m);
        }
        let dates = series.ordered().into_iter().map(|m| premiere(m).1).collect::<Vec<_>>();
        assert_eq!(dates, ["2 January", "April", "Autumn", "Date TBA"]);
    }
}

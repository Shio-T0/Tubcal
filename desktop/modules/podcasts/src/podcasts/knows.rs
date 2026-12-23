//! What Podcasts can tell somebody who asks: the shows you follow, their
//! episodes and notes, the transcripts kept here, and the moments you marked.

use super::*;
use crate::backend::Episode;
use tubcal_core::ask::{Ask, Done, Found, Source, around, fit, ranked, short};

pub struct Knows;

fn found(e: &Episode, words: String, score: f32) -> Found {
    Found {
        id: e.id.to_string(),
        title: short(&e.title, 140),
        from: e.show.clone(),
        at: e.published_at,
        words,
        note: if e.heard {
            "heard".into()
        } else if e.position > 30.0 && e.duration > 0.0 {
            format!("{} left", fmt::span((e.duration - e.position).max(0.0)))
        } else if e.fresh {
            "new".into()
        } else {
            String::new()
        },
        score,
    }
}

fn number(id: &str) -> Result<i64, String> {
    id.parse().map_err(|_| "That isn't an episode.".to_string())
}

impl Source for Knows {
    fn dated(&self) -> &'static str {
        "published "
    }
    fn holds(&self) -> &'static str {
        "podcasts: the shows they follow, episodes, what was said in them, marked moments"
    }
    fn find(&self, ask: Ask, done: Done<Vec<Found>>) {
        pool::interactive(
            move || {
                let hits = api().episodes_about(&ask.words, ask.since, ask.most * 3)?;
                Ok(ranked(hits.iter().map(|(e, text)| found(e, around(&ask.words, text, 240), fit(&ask.words, &e.title, &e.show, text))).collect(), &ask))
            },
            done,
        );
    }
    fn latest(&self, ask: Ask, done: Done<Vec<Found>>) {
        pool::interactive(
            move || {
                // the one you were hearing, then what's new
                let mut all = api().episodes_started()?;
                all.truncate(2);
                for e in api().episodes_new()? {
                    if !all.iter().any(|x| x.id == e.id) && e.published_at >= ask.since {
                        all.push(e);
                    }
                }
                all.truncate(ask.most);
                Ok(all.iter().map(|e| found(e, short(&e.gist, 140), 1.0)).collect())
            },
            done,
        );
    }
    fn read(&self, id: &str, done: Done<String>) {
        let id = id.to_string();
        pool::interactive(
            move || {
                let id = number(&id)?;
                let e = api().episode(id)?;
                let mut out = format!("{} ({}), {}, {}\n\n{}", e.title, e.show, fmt::date(e.published_at), fmt::span(e.duration), crate::backend::plain(&api().episode_notes(id)?.0));
                for m in api().podcast_marks(Some(id))? {
                    out.push_str(&format!("\n\nYou marked {}: {} {}", fmt::length(m.at), m.note, m.said));
                }
                // only a transcript that's kept here already
                if let Some(words) = api().transcript_kept(id)? {
                    out.push_str(&format!("\n\nWhat was said:\n{words}"));
                }
                Ok(out)
            },
            done,
        );
    }
    fn open(&self, id: &str) -> Result<(), String> {
        nav::go(&format!("listening:{}", number(id)?));
        Ok(())
    }
    fn play(&self, id: &str) -> Result<(), String> {
        sound::play(number(id)?, None);
        Ok(())
    }
}

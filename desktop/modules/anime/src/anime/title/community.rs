//! A title has its own paged list. Opening a conversation uses the forum's
//! existing reader, including spoiler handling, nested comments and replies.
use super::{S, here, tv};
use crate::anime::{self, social};
use crate::api::{Get, api, query};
use crate::{Topic, fmt, nav, pool, toast};
use serde_json::json;
use slint::{ComponentHandle, Model, ModelRc};
use std::collections::HashSet;

#[derive(Default)]
pub(super) struct Discussions {
    request: u64,
    page: i64,
    loaded: i64,
}

fn view() -> crate::Community<'static> {
    crate::ui().global::<crate::Community>()
}

pub(super) fn init() {
    let t = view();
    t.on_open_discussion(|id| social::open_discussion(id as i64));
    t.on_post_discussion(post);
    t.on_sort_discussions(|sort| {
        view().set_discussion_sort(sort);
        first_page();
    });
    t.on_more_discussions(load);
}

pub(super) fn reset() {
    let t = view();
    social::close_discussion();
    social::clear_draft("thread");
    t.set_subject("".into());
    t.set_composing(false);
    t.set_posting(false);
    t.set_discussion_sort("active".into());
    S.with(|s| s.borrow_mut().discussions = Discussions::default());
    t.set_discussions(ModelRc::default());
    t.set_discussions_error("".into());
    t.set_discussions_loading(false);
    t.set_discussions_more(false);
}

pub(super) fn show() {
    if !view().get_discussions_loading() && S.with(|s| fmt::now() - s.borrow().discussions.loaded >= 120) {
        first_page();
    }
}

pub(super) fn first_page() {
    S.with(|s| {
        let mut s = s.borrow_mut();
        s.discussions.page = 0;
        s.discussions.loaded = 0;
    });
    view().set_discussions(ModelRc::default());
    view().set_discussions_more(false);
    load();
}

fn path(id: i64, page: i64, sort: &str) -> String {
    format!(
        "/anime/threads{}",
        query(&[("media_id", &id.to_string()), ("page", &page.to_string()), ("sort", sort)])
    )
}

fn load() {
    let (epoch, request, page) = S.with(|s| {
        let mut s = s.borrow_mut();
        s.discussions.request += 1;
        (s.epoch, s.discussions.request, s.discussions.page + 1)
    });
    let path = path(here(), page, &view().get_discussion_sort());
    view().set_discussions_error("".into());
    view().set_discussions_loading(true);
    pool::interactive(
        move || api().get_page(&path),
        move |res| {
            if S.with(|s| {
                let s = s.borrow();
                s.epoch != epoch || s.discussions.request != request
            }) {
                return;
            }
            let t = view();
            t.set_discussions_loading(false);
            let data = match res {
                Ok(data) => data,
                Err(e) => {
                    let mut message = social::error_words(&e.message);
                    if let Some(wait) = e.retry_after {
                        message.push_str(&format!(" Try again in {} s.", wait.as_secs()));
                    }
                    t.set_discussions_error(message.into());
                    return;
                }
            };
            let mut rows: Vec<Topic> = t.get_discussions().iter().collect();
            let mut seen: HashSet<_> = rows.iter().map(|t| t.id).collect();
            for thread in data.list("items") {
                let mut row = social::topic_of(thread);
                if row.id > 0 && seen.insert(row.id) {
                    if thread.at("reply_user").s("name").is_empty() {
                        row.last = row.started.clone();
                    }
                    // Raw forum snippets may include AniList spoiler markup.
                    row.spoiler |= row.snippet.contains("~!") || thread.list("categories").iter().any(|c| c.i("id") == Some(5));
                    rows.push(row);
                }
            }
            S.with(|s| {
                let mut s = s.borrow_mut();
                s.discussions.page = page;
                if page == 1 {
                    s.discussions.loaded = fmt::now();
                }
            });
            t.set_discussions_more(data.b("has_next"));
            t.set_discussions(social::topics_model(rows));
        },
    );
}

fn post() {
    let t = view();
    if t.get_posting() || !anime::connected() || !t.get_composing() {
        return;
    }
    let epoch = S.with(|s| s.borrow().epoch);
    let mid = here();
    let body = json!({"media_id":mid,"title":t.get_subject().as_str(),"text":t.get_message().as_str()});
    t.set_posting(true);
    pool::bg(
        move || api().post("/anime/threads", &body),
        move |res| {
            if S.with(|s| s.borrow().epoch != epoch) {
                return;
            }
            let t = view();
            t.set_posting(false);
            match res {
                Ok(v) => {
                    t.set_composing(false);
                    t.set_subject("".into());
                    social::clear_draft("thread");
                    t.set_discussion_sort("new".into());
                    first_page();
                    toast::say("Discussion posted on AniList.");
                    if nav::current() == format!("title:{mid}")
                        && tv().get_section() == "community"
                        && let Some(id) = v.i("id")
                    {
                        social::open_discussion(id);
                    }
                }
                Err(e) => toast::bad(&social::error_words(&e)),
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_page_and_sort_stays_on_the_selected_anime() {
        assert_eq!(path(42, 3, "replies"), "/anime/threads?media_id=42&page=3&sort=replies");
    }
}

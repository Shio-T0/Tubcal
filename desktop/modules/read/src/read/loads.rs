//! Downloads: the titles with chapters on this computer or on their way, looked at again
//! while something is coming.

use super::*;
use crate::ReadLoad;

thread_local! {
    static ALL: RefCell<Vec<sumidoku::Loaded>> = const { RefCell::new(Vec::new()) };
    static CLOCK: slint::Timer = slint::Timer::default();
}

pub fn init() {
    let g = r();
    g.on_open_load(|from| nav::go(&format!("book:{}", works::title_for(&from))));
    g.on_load_again(|from| {
        let from = from.to_string();
        change(move || sumidoku::download_again(&from));
    });
    g.on_drop_load(|from| {
        let Some(l) = ALL.with(|a| a.borrow().iter().find(|l| l.from == from.as_str()).cloned()) else { return };
        toast::offer(&format!("Delete the downloads of {}?", name(&l).0), "Delete", move || change(move || sumidoku::undownload_all(&l.from)));
    });
}

fn change(job: impl FnOnce() -> Result<(), String> + Send + 'static) {
    pool::interactive(job, |res| {
        if let Err(e) = res {
            toast::bad(&e);
        }
        show();
    });
}

pub fn show() {
    pool::bg(sumidoku::downloads, |res| {
        let g = r();
        match res {
            Ok(all) => {
                let coming = all.iter().any(|l| l.waiting > 0);
                g.set_loads_error(ss(""));
                if !g.get_loads_known() || ALL.with(|a| *a.borrow() != all) {
                    ALL.with(|a| *a.borrow_mut() = all);
                    fill();
                }
                g.set_loads_known(true);
                if coming && page_now() == "read-downloads" {
                    CLOCK.with(|t| t.start(slint::TimerMode::SingleShot, Duration::from_millis(1500), show));
                }
            }
            Err(e) => g.set_loads_error(ss(e)),
        }
    });
}

/// A title's name and cover: AniList's when it was loaded for a title.
fn name(l: &sumidoku::Loaded) -> (String, String) {
    let key = works::title_for(&l.from);
    store::read(|s| s.get(&key).map(|k| (k.title.clone(), k.cover.clone())))
        .or_else(|| works::known(store::media_of(&key)).map(|f| (f.card.title, f.card.cover)))
        .map(|(t, c)| (t, if c.is_empty() { l.cover.clone() } else { c }))
        .unwrap_or_else(|| (l.title.clone(), l.cover.clone()))
}

fn line(l: &sumidoku::Loaded) -> String {
    let mut out = Vec::new();
    if l.done > 0 {
        out.push(chapters_of(l.done));
    }
    if l.waiting > 0 {
        out.push(format!("{} on the way", l.waiting));
    }
    if l.failed > 0 {
        out.push(format!("{} didn't arrive", l.failed));
    }
    out.join(" · ")
}

fn fill() {
    let rows: Vec<ReadLoad> = ALL.with(|a| {
        a.borrow()
            .iter()
            .map(|l| {
                let (title, cover) = name(l);
                ReadLoad {
                    from: ss(&l.from),
                    title: ss(title),
                    line: ss(line(l)),
                    cover: images::get(&cover, Size::Thumb),
                    cover_url: ss(&cover),
                    coming: l.waiting > 0,
                    failed: l.failed > 0 && l.waiting == 0,
                    through: l.done as f32 / (l.done + l.waiting).max(1) as f32,
                    hue: hue_of(&l.from),
                }
            })
            .collect()
    });
    let m = Rc::new(VecModel::from(rows));
    images::watch_model(&m, |b: &mut ReadLoad, url, img| {
        let mine = b.cover_url == url && !url.is_empty();
        if mine {
            b.cover = img.clone();
        }
        mine
    });
    r().set_loads(ModelRc::from(m));
}

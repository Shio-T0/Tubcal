//! A short line at the bottom of the window, sometimes with one button (Undo).

use crate::{AppState, ui};
use slint::ComponentHandle;
use std::cell::RefCell;
use std::time::Duration;

thread_local! {
    static ACTION: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
    static TIMER: slint::Timer = slint::Timer::default();
}

fn show(msg: &str, bad: bool, action: &str, secs: u64) {
    let s = ui().global::<AppState>();
    s.set_toast(msg.into());
    s.set_toast_bad(bad);
    s.set_toast_action(action.into());
    s.set_toast_shown(true);
    TIMER.with(|t| {
        t.start(slint::TimerMode::SingleShot, Duration::from_secs(secs), || {
            ui().global::<AppState>().set_toast_shown(false);
            ACTION.with(|a| a.borrow_mut().take());
        })
    });
}

pub fn say(msg: &str) {
    ACTION.with(|a| a.borrow_mut().take());
    show(msg, false, "", 3);
}

pub fn bad(msg: &str) {
    ACTION.with(|a| a.borrow_mut().take());
    show(msg, true, "", 6);
}

/// A line with a button: `f` runs if it's pressed while the line is shown.
pub fn offer(msg: &str, label: &str, f: impl FnOnce() + 'static) {
    ACTION.with(|a| *a.borrow_mut() = Some(Box::new(f)));
    show(msg, false, label, 7);
}

/// Takes the line away, when what it said no longer holds.
pub fn clear() {
    ACTION.with(|a| a.borrow_mut().take());
    TIMER.with(|t| t.stop());
    ui().global::<AppState>().set_toast_shown(false);
}

pub fn init() {
    ui().global::<AppState>().on_toast_act(|| {
        let f = ACTION.with(|a| a.borrow_mut().take());
        ui().global::<AppState>().set_toast_shown(false);
        if let Some(f) = f {
            f();
        }
    });
}

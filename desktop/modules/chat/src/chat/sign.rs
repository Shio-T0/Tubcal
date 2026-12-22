//! Signing in: the server first, then the way it offers.

use super::*;
use crate::SignIn;

fn g() -> SignIn<'static> {
    ui().global::<SignIn>()
}

/// Opens the page. `user`: an account that has to sign in again.
pub fn begin(user: Option<String>) {
    let g = g();
    g.set_first(ui().global::<Chat>().get_accounts().row_count() == 0);
    g.set_step("server".into());
    g.set_password("".into());
    g.set_trouble("".into());
    g.set_busy(false);
    g.set_shown(true);
    if let Some(u) = user {
        g.set_server(ss(u));
        look();
    } else {
        g.set_server("".into());
    }
    nav::replace("chat");
}

/// Another page of the room was opened.
pub fn leave() {
    let g = g();
    if g.get_shown() {
        g.set_shown(false);
        g.set_password("".into());
        engine::go(account::give_up());
    }
}

/// "anna" of "@anna:example.org"; nothing of a server's name.
fn name_in(typed: &str) -> String {
    typed.trim().strip_prefix('@').and_then(|t| t.split_once(':')).map(|(n, _)| n.to_string()).unwrap_or_default()
}

fn look() {
    let g = g();
    let typed = g.get_server().trim().to_string();
    if typed.is_empty() || g.get_busy() {
        return;
    }
    g.set_busy(true);
    g.set_trouble("".into());
    g.set_user(ss(name_in(&typed)));
    engine::ask(account::look(typed), |r| {
        let g = ui().global::<SignIn>();
        g.set_busy(false);
        match r {
            Ok(d) => {
                g.set_home(ss(url::Url::parse(&d.homeserver).ok().and_then(|u| u.host_str().map(String::from)).unwrap_or(d.homeserver)));
                g.set_by_browser(d.browser);
                g.set_by_password(d.password);
                g.set_step("doors".into());
                g.set_shown(true);
            }
            Err(e) => g.set_trouble(ss(e)),
        }
    });
}

fn came(r: Result<String, String>) {
    let g = g();
    g.set_busy(false);
    // it isn't kept a moment longer than it takes
    g.set_password("".into());
    match r {
        Ok(id) => {
            g.set_shown(false);
            g.set_step("server".into());
            g.set_server("".into());
            accounts();
            tubcal_core::take_keys();
            ask_to_confirm(&id, 0);
        }
        Err(e) => {
            if g.get_step() == "browser" {
                g.set_step("doors".into());
            }
            g.set_trouble(ss(e));
        }
    }
}

/// A new device is confirmed best at once, while the other one is at hand.
/// What the account has isn't known for a moment after signing in.
fn ask_to_confirm(id: &str, tries: u32) {
    let id = id.to_string();
    slint::Timer::single_shot(std::time::Duration::from_millis(700), move || {
        let Some(l) = engine::live(&id) else { return };
        match l.verified.lock().map(|v| *v).unwrap_or("") {
            "no" => proof::confirm(&id),
            "" if tries < 20 => ask_to_confirm(&id, tries + 1),
            _ => {}
        }
    });
}

fn enter() {
    let g = g();
    let (u, p) = (g.get_user().trim().to_string(), g.get_password().to_string());
    if u.is_empty() || p.is_empty() || g.get_busy() {
        return;
    }
    g.set_busy(true);
    g.set_trouble("".into());
    engine::ask(account::password(u, p), came);
}

pub fn init() {
    let g = g();
    g.on_look(look);
    g.on_enter(enter);
    g.on_browser(|| {
        let g = ui().global::<SignIn>();
        g.set_step("browser".into());
        g.set_trouble("".into());
        engine::ask(account::browser(), |r| {
            // cancelled: the page has moved on by itself
            if ui().global::<SignIn>().get_step() == "browser" || r.is_ok() {
                came(r);
            }
        });
    });
    g.on_back(|| {
        let g = ui().global::<SignIn>();
        g.set_trouble("".into());
        g.set_password("".into());
        g.set_busy(false);
        g.set_step("server".into());
        engine::go(account::give_up());
    });
    g.on_close(|| {
        if !ui().global::<SignIn>().get_first() {
            leave();
            tubcal_core::take_keys();
        }
    });
}

#[cfg(debug_assertions)]
pub fn drive(arg: &str) {
    // "<server> <name> <password>"
    let w: Vec<&str> = arg.split_whitespace().collect();
    let [server, user, password] = w[..] else { return begin(None) };
    let (user, password) = (user.to_string(), password.to_string());
    engine::ask(account::look(server.to_string()), move |r| match r {
        Ok(_) => engine::ask(account::password(user, password), came),
        Err(e) => eprintln!("chat: {e}"),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_taken_from_a_whole_address_only() {
        assert_eq!([name_in("@anna:example.org"), name_in("example.org"), name_in("https://example.org:8448")], ["anna", "", ""]);
    }
}

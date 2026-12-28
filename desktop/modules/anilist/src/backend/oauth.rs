//! One callback, bound before opening the browser and closed on success,
//! cancellation, credential change or expiry. No local OAuth start endpoint.
use super::*;
use rusqlite::{OptionalExtension, params};
use std::io::Write;
use std::net::{TcpListener, TcpStream};
use subtle::ConstantTimeEq;

const CALLBACK: &str = "/api/oauth/anilist/callback";
#[derive(Default)]
pub(super) struct Login(Mutex<Option<String>>);
pub fn redirect_uri() -> String {
    let port = std::env::var("TUBCAL_PORT")
        .ok()
        .and_then(|v| v.parse::<u16>().ok())
        .filter(|p| *p > 0)
        .unwrap_or(5000);
    format!("http://127.0.0.1:{port}{CALLBACK}")
}
fn code(path: &str, state: &str) -> Result<String> {
    let (route, q) = split(path);
    ensure!(
        route == CALLBACK
            && bool::from(state.as_bytes().ct_eq(q.arg("state").as_bytes()))
            && !q.arg("code").is_empty(),
        "Invalid callback."
    );
    Ok(q.arg("code").into())
}
impl AniList {
    /// The sign-in, for a phone linked to this computer. The app's secret stays here.
    pub fn lend(&self) -> Option<Value> {
        self.db()
            .query_row("SELECT client_id,access_token,expires_at FROM oauth WHERE provider='anilist' AND expires_at>unixepoch()+60 AND length(access_token)>0", [], |r| {
                Ok(json!({ "client": r.get::<_, Option<String>>(0)?.unwrap_or_default(), "token": r.get::<_, String>(1)?, "until": r.get::<_, i64>(2)? }))
            })
            .ok()
    }
    pub(super) fn token(&self) -> Result<Option<String>> {
        Ok(self.db().query_row("SELECT access_token FROM oauth WHERE provider='anilist' AND expires_at>unixepoch()+60 AND length(access_token)>0",[],|r|r.get(0)).optional()?)
    }
    pub(super) fn oauth(&self, method: &str, p: &[&str], b: &Value) -> Result<Value> {
        match (method, p) {
            ("GET", ["status"]) => {
                let configured=self.db().query_row("SELECT EXISTS(SELECT 1 FROM oauth WHERE provider='anilist' AND length(client_id)>0)",[],|r|r.get::<_,bool>(0))?;
                Ok(json!({"anilist":{"configured":configured,"connected":self.token()?.is_some()}}))
            }
            ("PUT", ["anilist", "credentials"]) => {
                let (client, key) = (b.s("client_id").trim(), b.s("client_secret").trim());
                ensure!(
                    client.parse::<u64>().is_ok() && !key.is_empty() && key.len() <= 4096,
                    "Check the AniList ID and secret."
                );
                self.cancel_login();
                self.db().execute("INSERT OR REPLACE INTO oauth(provider,client_id,client_secret) VALUES('anilist',?,?)",params![client,key])?;
                self.s.anime.clear();
                Ok(json!({"saved":true}))
            }
            ("DELETE", ["anilist"]) => {
                self.cancel_login();
                self.db()
                    .execute("DELETE FROM oauth WHERE provider='anilist'", [])?;
                self.s.anime.clear();
                self.s.sync.lock().unwrap().clear();
                Ok(json!({"disconnected":true}))
            }
            _ => bail!("Unknown account request."),
        }
    }
    pub fn cancel_login(&self) {
        self.s.oauth.0.lock().unwrap().take();
    }
    pub fn login(&self) -> Result<String, String> {
        self.start_login().map_err(|e| e.to_string())
    }
    fn start_login(&self) -> Result<String> {
        let uri = redirect_uri();
        let addr = uri
            .strip_prefix("http://")
            .unwrap()
            .trim_end_matches(CALLBACK)
            .to_owned();
        let client: String = self.db().query_row(
            "SELECT client_id FROM oauth WHERE provider='anilist'",
            [],
            |r| r.get(0),
        )?;
        let state = secret()?;
        let auth = format!(
            "https://anilist.co/api/v2/oauth/authorize{}",
            query(&[
                ("client_id", &client),
                ("redirect_uri", &uri),
                ("response_type", "code"),
                ("state", &state)
            ])
        );
        let listener = TcpListener::bind(&addr).map_err(|_| {
            anyhow::anyhow!(
                "The AniList callback port is busy. Close the old server or change TUBCAL_PORT."
            )
        })?;
        listener.set_nonblocking(true)?;
        *self.s.oauth.0.lock().unwrap() = Some(state.clone());
        let this = self.clone();
        std::thread::Builder::new()
            .name("anilist-login".into())
            .spawn(move || {
                let start = Instant::now();
                let pending = || this.s.oauth.0.lock().unwrap().as_ref() == Some(&state);
                while pending() && start.elapsed() < Duration::from_secs(300) {
                    let Ok((mut s, peer)) = listener.accept() else {
                        std::thread::sleep(Duration::from_millis(100));
                        continue;
                    };
                    if !peer.ip().is_loopback() {
                        continue;
                    }
                    let Ok(code) =
                        media::request(&mut s, &addr, true).and_then(|r| code(&r.path, &state))
                    else {
                        let _ = media::reject(&mut s);
                        continue;
                    };
                    drop(listener);
                    let ok = start.elapsed() < Duration::from_secs(300)
                        && pending()
                        && this.exchange(&client, &uri, &code, &state).is_ok();
                    let _ = finish(&mut s, ok);
                    break;
                }
                let mut active = this.s.oauth.0.lock().unwrap();
                if active.as_ref() == Some(&state) {
                    *active = None;
                }
            })?;
        Ok(auth)
    }
    fn exchange(&self, client: &str, uri: &str, code: &str, state: &str) -> Result<()> {
        let key: String = self.db().query_row(
            "SELECT client_secret FROM oauth WHERE provider='anilist' AND client_id=?",
            [client],
            |r| r.get(0),
        )?;
        let data = net::post(
            "https://anilist.co/api/v2/oauth/token",
            &json!({"grant_type":"authorization_code","client_id":client,"client_secret":key,"redirect_uri":uri,"code":code}),
        )?;
        ensure!(!data.s("access_token").is_empty(), "No token.");
        let active = self.s.oauth.0.lock().unwrap();
        ensure!(active.as_deref() == Some(state), "Login cancelled.");
        self.db().execute("UPDATE oauth SET access_token=?,expires_at=? WHERE provider='anilist' AND client_id=? AND client_secret=?",params![data.s("access_token"),now()+data.i("expires_in").unwrap_or(3600).clamp(0,366*86400),client,key])?;
        self.s.anime.clear();
        Ok(())
    }
}
fn finish(s: &mut TcpStream, ok: bool) -> std::io::Result<()> {
    let msg = if ok {
        "AniList connected. Return to Tubcal."
    } else {
        "Could not connect AniList. Please try again in Tubcal."
    };
    write!(
        s,
        "HTTP/1.1 200 OK\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'none'\r\nContent-Type: text/plain\r\nConnection: close\r\n\r\n{msg}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_callback_and_state() {
        let path = format!("{CALLBACK}?state=correct&code=ok");
        assert_eq!(code(&path, "correct").unwrap(), "ok");
        assert!(code(&path, "wrong").is_err());
        assert!(code("/?state=correct&code=ok", "correct").is_err());
        assert!(code(CALLBACK, "correct").is_err());
    }
}

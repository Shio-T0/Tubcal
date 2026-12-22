//! A Firefox profile created exclusively for this opt-in session. Firefox
//! handles the Google sign-in. Only yt-dlp consumes the session, in memory.
use super::*;
use std::fs;
use std::process::{Command, Stdio};

const OWNER: &[u8] = b"Tubcal YouTube profile v1";
const SIGN_IN_URL: &str = "https://accounts.google.com/ServiceLogin?service=youtube&continue=https%3A%2F%2Fwww.youtube.com%2F";

// Keep signed media and its local relay separate from anonymous playback.
// Dropping the session also retires its cached links.
#[derive(Default)]
pub(super) struct Session {
    pub(super) videos: Cache,
    pub(super) media: media::Relay,
}

pub(crate) struct Login {
    dir: PathBuf,
    active: Mutex<Option<Arc<Session>>>,
}

fn firefox() -> Result<PathBuf> {
    let exe = if cfg!(windows) {
        "firefox.exe"
    } else {
        "firefox"
    };
    let mut places: Vec<PathBuf> =
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
            .filter(|dir| dir.is_absolute())
            .map(|dir| dir.join(exe))
            .collect();
    if cfg!(target_os = "macos") {
        places.push("/Applications/Firefox.app/Contents/MacOS/firefox".into());
    }
    if cfg!(windows) {
        for key in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
            if let Some(dir) = std::env::var_os(key) {
                places.push(PathBuf::from(dir).join("Mozilla Firefox").join(exe));
            }
        }
    }
    places.into_iter().find(|p| p.is_file()).ok_or_else(|| {
        anyhow::anyhow!(
            "Install Firefox to sign in to YouTube. Anonymous playback is still available."
        )
    })
}

impl Login {
    pub(crate) fn open(data: &Path) -> Self {
        let dir = data.join("youtube-login");
        let saved = Self::owned(&dir) && dir.join("connected").is_file();
        Self {
            dir,
            active: Mutex::new(saved.then(Arc::default)),
        }
    }

    fn owned(dir: &Path) -> bool {
        let marker = dir.join("owner");
        !dir.is_symlink()
            && marker
                .symlink_metadata()
                .is_ok_and(|m| m.is_file() && m.len() == OWNER.len() as u64)
            && fs::read(marker).is_ok_and(|bytes| bytes == OWNER)
    }

    // Keep a second instance from removing an open sign-in profile.
    fn begin_change(&self) -> Result<fs::File> {
        let lock = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.dir.with_extension("lock"))?;
        lock.try_lock()
            .map_err(|_| anyhow::anyhow!("A YouTube sign-in is already in progress."))?;
        Ok(lock)
    }

    fn remove(&self) -> Result<()> {
        if self.dir.try_exists()? {
            ensure!(
                Self::owned(&self.dir),
                "The YouTube sign-in folder belongs to another application."
            );
            fs::remove_dir_all(&self.dir).map_err(|_| {
                anyhow::anyhow!(
                    "Close the YouTube sign-in window and try removing the session again."
                )
            })?;
        }
        Ok(())
    }

    fn create(&self) -> Result<()> {
        ensure!(
            !self.dir.join("connected").exists(),
            "Sign out before changing accounts."
        );
        self.remove()?;
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(&self.dir)?;
        fs::write(self.dir.join("owner"), OWNER)?;
        let profile = self.dir.join("firefox");
        builder.create(&profile)?;
        fs::write(
            profile.join("user.js"),
            concat!(
                "user_pref(\"browser.shell.checkDefaultBrowser\", false);\n",
                "user_pref(\"browser.aboutwelcome.enabled\", false);\n",
                "user_pref(\"signon.rememberSignons\", false);\n",
                "user_pref(\"identity.fxaccounts.enabled\", false);\n",
            ),
        )?;
        Ok(())
    }

    // The helper accepts profile names and glob patterns as well as paths.
    // Only pass an exact absolute path inside the owned directory.
    fn profile(&self) -> Result<PathBuf> {
        let profile = std::path::absolute(self.dir.join("firefox"))?;
        ensure!(
            Self::owned(&self.dir)
                && profile.is_dir()
                && !profile.is_symlink()
                && !profile.join("cookies.sqlite").is_symlink()
                && profile
                    .to_str()
                    .is_some_and(|p| !p.contains(['*', '?', '[', ']']) && !p.contains("::")),
            "The separate Firefox profile is unavailable. Sign out and reconnect in Settings → Videos."
        );
        Ok(profile)
    }

    pub(super) fn session_profile(&self) -> Result<PathBuf> {
        let profile = self.profile()?;
        ensure!(
            profile.join("cookies.sqlite").is_file(),
            "No YouTube session found. Finish signing in before closing Firefox."
        );
        Ok(profile)
    }
}

impl State {
    /// Forget every page and stream that was fetched.
    pub(super) fn clear(&self) {
        self.videos.clear();
        if let Some(session) = self.login.active.lock().unwrap().as_ref() {
            session.videos.clear();
        }
    }
}
impl YouTube {
    pub fn youtube_connected(&self) -> bool {
        self.s.login.active.lock().unwrap().is_some()
    }

    pub(super) fn youtube_session(&self) -> Option<Arc<Session>> {
        if self.private() {
            return None;
        }
        self.s.login.active.lock().unwrap().clone()
    }

    /// Run off the UI thread. The user finishes by closing the separate window.
    pub fn sign_in_youtube(&self) -> Result<(), String> {
        firefox()
            .and_then(|exe| self.connect_youtube(&exe))
            .map_err(|e| e.to_string())
    }

    fn connect_youtube(&self, exe: &Path) -> Result<()> {
        let login = &self.s.login;
        ensure!(!self.private(), "Turn off private mode to sign in.");
        ensure!(
            self.s.ytdlp.is_absolute() && self.s.ytdlp.is_file(),
            "Install yt-dlp before signing in."
        );
        let _guard = login.begin_change()?;
        ensure!(
            !self.youtube_connected(),
            "Sign out before changing accounts."
        );
        login.create()?;
        let result = self.check_youtube_login(exe);
        if result.is_err() {
            login.remove()?;
        }
        result
    }

    fn check_youtube_login(&self, exe: &Path) -> Result<()> {
        let login = &self.s.login;
        let profile = login.profile()?;
        let mut browser = Command::new(exe);
        #[cfg(windows)]
        browser.arg("--wait-for-browser");
        let status = browser
            .args(["--new-instance", "--profile"])
            .arg(&profile)
            .arg(SIGN_IN_URL)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|_| anyhow::anyhow!("Could not open Firefox."))?;
        ensure!(status.success(), "Firefox closed before sign-in finished.");
        ensure!(!self.private(), "Sign-in cancelled in private mode.");
        // The helper's subscriptions shortcut requires login. Check one flat
        // entry at most and discard the response without importing the feed.
        let verified = self
            .run_extractor(":ytsubs", &["--flat-playlist", "--playlist-end", "1"], true)
            .is_ok_and(|(data, issue)| issue.is_none() && data.s("_type") == "playlist");
        ensure!(
            verified,
            "Couldn’t confirm sign-in. Finish signing in on YouTube before closing Firefox."
        );
        ensure!(!self.private(), "Sign-in cancelled in private mode.");
        fs::write(login.dir.join("connected"), b"")?;
        *login.active.lock().unwrap() = Some(Arc::default());
        Ok(())
    }

    pub fn sign_out_youtube(&self) -> Result<(), String> {
        let login = &self.s.login;
        let _guard = login.begin_change().map_err(|e| e.to_string())?;
        login.remove().map_err(|e| e.to_string())?;
        login.active.lock().unwrap().take();
        Ok(())
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use super::super::tests::{Temp, youtube};
    use std::os::unix::fs::{PermissionsExt, symlink};

    fn executable(file: &Path, script: &str) {
        fs::write(file, format!("#!/bin/sh\nset -eu\n{script}")).unwrap();
        fs::set_permissions(file, fs::Permissions::from_mode(0o700)).unwrap();
    }

    // Both programs are fixtures. Never open a user's browser or contact Google.
    fn fixture() -> (Temp, YouTube, PathBuf) {
        let tmp = Temp::new();
        let browser = tmp.0.join("firefox");
        let helper = tmp.0.join("yt-dlp");
        let app = youtube(&tmp, helper.clone());
        executable(
            &browser,
            r#"
[ "$1" = --new-instance ]
[ "$2" = --profile ]
[ "$3" = "$(dirname "$0")/youtube-login/firefox" ]
[ -f "$3/user.js" ]
case "$4" in https://accounts.google.com/*) ;; *) exit 1 ;; esac
touch "$3/cookies.sqlite"
"#,
        );
        executable(
            &helper,
            r#"
dir=$(dirname "$0")
case " $* " in
    *" --no-cookies --cookies-from-browser firefox:$dir/youtube-login/firefox --no-mark-watched "*) mode=connected ;;
    *" --no-cookies --no-cookies-from-browser --no-mark-watched "*) mode=anonymous ;;
    *) exit 1 ;;
esac
for last in "$@"; do :; done
if [ "$last" = :ytsubs ]; then
    [ "$mode" = connected ]
    echo '{"_type":"playlist","entries":[]}'
elif [ -e "$dir/expired" ]; then
    echo 'Sign in to confirm. Sensitive diagnostic' >&2
    exit 1
else
    printf '{"title":"%s","comments":[{"text":"%s"}],"formats":[{"height":360,"vcodec":"avc1","acodec":"aac","protocol":"https","url":"https://example.org/video"}]}' "$mode" "$mode"
fi
"#,
        );
        (tmp, app, browser)
    }

    #[test]
    fn playback_only_session_survives_restart_and_signs_out_locally() {
        let (tmp, app, browser) = fixture();
        let path = "/youtube/stream/abcdefghijk";
        assert!(!app.youtube_connected());
        let anonymous = app.get(path).unwrap();
        assert_eq!(anonymous["title"], "anonymous");
        app.connect_youtube(&browser).unwrap();
        assert!(app.youtube_connected());
        let signed = app.get(path).unwrap();
        assert_eq!(signed["title"], "connected");
        assert_eq!(app.get(path).unwrap(), signed);
        assert_eq!(
            app.get("/youtube/comments/abcdefghijk").unwrap()["comments"][0]["body_html"],
            "anonymous"
        );
        assert_eq!(
            app.extract(YT, &["--flat-playlist"]).unwrap()["title"],
            "anonymous"
        );
        app.post("/refresh?scope=youtube", &json!({})).unwrap();
        let fresh = app.get(path).unwrap();
        assert_ne!(fresh["streams"][0]["url"], signed["streams"][0]["url"]);
        app.set_private(true);
        assert_eq!(app.get(path).unwrap()["title"], "anonymous");
        assert!(app.youtube_session().is_none());
        drop(app);
        let app = youtube(&tmp, tmp.0.join("yt-dlp"));
        assert!(app.youtube_connected());
        assert_eq!(app.get(path).unwrap()["title"], "connected");
        let session = Arc::downgrade(&app.youtube_session().unwrap());
        app.sign_out_youtube().unwrap();
        assert!(session.upgrade().is_none());
        assert!(!tmp.0.join("youtube-login").exists());
        assert_eq!(app.get(path).unwrap()["title"], "anonymous");
        assert!(!youtube(&tmp, PathBuf::new()).youtube_connected());
    }

    #[test]
    fn failed_or_cancelled_login_leaves_no_session() {
        let (tmp, app, browser) = fixture();
        let dir = tmp.0.join("youtube-login");
        app.set_private(true);
        assert!(app.connect_youtube(&browser).is_err());
        assert!(!dir.exists());
        app.set_private(false);
        assert!(app.connect_youtube(&tmp.0.join("missing")).is_err());
        assert!(!dir.exists());
        executable(
            &tmp.0.join("yt-dlp"),
            "echo 'Login details are needed' >&2; exit 1",
        );
        assert!(app.connect_youtube(&browser).is_err());
        assert!(!dir.exists());
        assert!(!app.youtube_connected());
    }

    #[test]
    fn expired_session_offers_reconnect_without_showing_diagnostics() {
        let (tmp, app, browser) = fixture();
        app.connect_youtube(&browser).unwrap();
        fs::write(tmp.0.join("expired"), "").unwrap();
        assert_eq!(
            app.get("/youtube/stream/abcdefghijk").unwrap_err(),
            "YouTube couldn’t verify this session. Sign out and sign in again under Settings → Videos."
        );
    }

    #[test]
    fn never_adopt_or_remove_an_unrelated_profile() {
        let (tmp, app, browser) = fixture();
        let other = tmp.0.join("unrelated");
        fs::create_dir(&other).unwrap();
        fs::write(other.join("owner"), OWNER).unwrap();
        symlink(&other, tmp.0.join("youtube-login")).unwrap();
        assert!(app.connect_youtube(&browser).is_err());
        assert!(app.sign_out_youtube().is_err());
        assert!(other.join("owner").exists());
        assert!(!other.join("firefox").exists());
    }
}

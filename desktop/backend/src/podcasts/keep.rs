//! Episodes kept on this computer: audio files in `podcasts/`, beside the
//! database that knows them. A file is written under another name first and
//! takes its own only when it's whole.
use super::*;
use std::io::{Read, Write};
use ureq::ResponseExt;

/// Room left on the disk for everything else.
const SPARE: u64 = 500 * 1024 * 1024;
const FILE_MAX: u64 = 6 * 1024 * 1024 * 1024;

/// A name a person can read and every system can store.
fn name(s: &str) -> String {
    let clean: String = s
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || " -_,'()".contains(c) {
                c
            } else {
                ' '
            }
        })
        .collect();
    let mut out = String::new();
    for word in clean.split_whitespace() {
        if out.len() + word.len() > 90 {
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    if out.is_empty() {
        "Podcast".into()
    } else {
        out
    }
}

fn extension(url: &str, kind: &str) -> &'static str {
    let path = url.split(['?', '#']).next().unwrap_or_default();
    let ext = path.rsplit('.').next().unwrap_or_default();
    let ext = ext.to_ascii_lowercase();
    if let Some(e) = EXTENSIONS.iter().find(|e| **e == ext) {
        return e;
    }
    match kind {
        k if k.contains("mp4") || k.contains("m4a") => "m4a",
        k if k.contains("opus") => "opus",
        k if k.contains("ogg") => "ogg",
        k if k.contains("aac") => "aac",
        k if k.contains("flac") => "flac",
        k if k.contains("wav") => "wav",
        _ => "mp3",
    }
}

/// How large the file is in all, from the answer to a part of it.
fn whole(r: &ureq::http::Response<ureq::Body>, from: u64) -> u64 {
    let header = |n: &str| r.headers().get(n).and_then(|v| v.to_str().ok());
    header("content-range")
        .and_then(|v| v.rsplit('/').next()?.parse().ok())
        .or_else(|| Some(from + header("content-length")?.parse::<u64>().ok()?))
        .unwrap_or(0)
}

/// Fetch a file into `out`, taking the thread up again where it broke.
/// `told` hears how much is here and how much there is; false stops it.
fn fetch_into(
    out: &mut std::fs::File,
    url: &str,
    home: Option<&str>,
    told: &mut dyn FnMut(u64, u64) -> bool,
) -> Result<u64> {
    let (mut have, mut total) = (0u64, 0u64);
    // where the redirects led: the same file for every part of it
    let mut address = url.to_owned();
    let mut tries = 0;
    let mut buf = vec![0; 128 * 1024];
    loop {
        let range = if have > 0 {
            format!("bytes={have}-")
        } else {
            String::new()
        };
        let mut r = match fetch::audio(&address, home, &range) {
            Ok(r) => r,
            Err(e) if have == 0 || tries >= 5 => return Err(e),
            Err(_) => {
                tries += 1;
                std::thread::sleep(Duration::from_secs(2 * tries));
                continue;
            }
        };
        if have > 0 && r.status().as_u16() != 206 {
            // it only gives the whole thing: from the top
            out.set_len(0)?;
            std::io::Seek::rewind(out)?;
            have = 0;
        }
        address = r.get_uri().to_string();
        total = whole(&r, have).max(total);
        ensure!(total <= FILE_MAX, "The file is too big to keep.");
        let mut body = r.body_mut().as_reader();
        let broke = loop {
            match body.read(&mut buf) {
                Ok(0) => break total > 0 && have < total,
                Ok(n) => {
                    out.write_all(&buf[..n]).map_err(|_| {
                        anyhow::anyhow!("The file couldn't be written. Is the disk full?")
                    })?;
                    have += n as u64;
                    ensure!(have <= FILE_MAX, "The file is too big to keep.");
                    ensure!(told(have, total.max(have)), "Stopped.");
                }
                Err(_) => break true,
            }
        };
        if !broke {
            ensure!(have > 0, "The podcast's host sent an empty file.");
            return Ok(have);
        }
        tries += 1;
        ensure!(
            tries <= 5,
            "The connection to the podcast's host kept breaking."
        );
        std::thread::sleep(Duration::from_secs(tries));
    }
}

impl Backend {
    /// The folder kept episodes are in.
    pub fn podcasts_folder(&self) -> PathBuf {
        let data = self.0.file.parent().unwrap_or(Path::new("."));
        data.join("podcasts")
    }

    pub(super) fn kept_file(&self, id: i64) -> Option<PathBuf> {
        let file: String = self
            .db()
            .query_row("SELECT file FROM podcast_episodes WHERE id=?", [id], |r| {
                r.get(0)
            })
            .ok()?;
        self.inside(&file)
    }

    /// A stored name as a path, only ever inside the folder.
    fn inside(&self, file: &str) -> Option<PathBuf> {
        let path = Path::new(file);
        let plain = path
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)));
        (!file.is_empty() && plain).then(|| self.podcasts_folder().join(path))
    }

    /// Keep an episode on this computer. `by_show`: because its show keeps its
    /// newest. `told` hears the progress in bytes; false stops it.
    pub fn episode_keep(
        &self,
        id: i64,
        by_show: bool,
        mut told: impl FnMut(u64, u64) -> bool,
    ) -> Result<(), String> {
        self.keep(id, by_show, &mut told).map_err(|e| e.to_string())
    }
    fn keep(&self, id: i64, by_show: bool, told: &mut dyn FnMut(u64, u64) -> bool) -> Result<()> {
        if let Some(f) = self.kept_file(id).filter(|f| f.is_file()) {
            // it's here already: remember that you asked for it yourself
            if !by_show && f.is_file() {
                self.db().execute(
                    "UPDATE podcast_episodes SET kept_by_show=0 WHERE id=?",
                    [id],
                )?;
            }
            return Ok(());
        }
        let (_, _, _, url, home) = self.beside(id)?;
        let (title, kind, bytes, day, show_id, show): (String, String, i64, i64, i64, String) =
            self.db().query_row(
                "SELECT e.title, e.audio_type, e.audio_bytes, e.published_at, p.id, p.title
                 FROM podcast_episodes e JOIN podcasts p ON p.id=e.podcast_id WHERE e.id=?",
                [id],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                    ))
                },
            )?;
        let day = chrono::DateTime::from_timestamp(day, 0)
            .filter(|_| day > 0)
            .map(|d| d.format("%Y-%m-%d ").to_string())
            .unwrap_or_default();
        let folder = format!("{} {show_id}", name(&show));
        let file = format!("{day}{} {id}.{}", name(&title), extension(&url, &kind));
        let dir = self.podcasts_folder().join(&folder);
        std::fs::create_dir_all(&dir)
            .map_err(|_| anyhow::anyhow!("The folder for podcasts couldn't be made."))?;
        if let Ok(free) = fs4::available_space(&dir) {
            ensure!(
                free > SPARE + bytes.max(0) as u64,
                "There isn't enough room on the disk."
            );
        }
        let part = dir.join(format!("{id}.part"));
        let done = (|| -> Result<u64> {
            let mut out = std::fs::File::create(&part)
                .map_err(|_| anyhow::anyhow!("The file couldn't be written."))?;
            let n = fetch_into(&mut out, &url, home.as_deref(), told)?;
            out.sync_all()?;
            drop(out);
            std::fs::rename(&part, dir.join(&file))?;
            Ok(n)
        })();
        if done.is_err() {
            let _ = std::fs::remove_file(&part);
            let _ = std::fs::remove_dir(&dir);
        }
        let n = done?;
        self.db().execute(
            "UPDATE podcast_episodes SET file=?, file_bytes=?, kept_at=unixepoch(), kept_by_show=?
             WHERE id=?",
            params![format!("{folder}/{file}"), n as i64, by_show, id],
        )?;
        Ok(())
    }

    /// Take an episode's file off this computer. The episode itself stays.
    pub fn episode_unkeep(&self, id: i64) -> Result<(), String> {
        if let Some(path) = self.kept_file(id) {
            match std::fs::remove_file(&path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    return Err("The file couldn't be removed. Is something using it?".into());
                }
                _ => {}
            }
            if let Some(dir) = path.parent() {
                let _ = std::fs::remove_dir(dir); // when it's empty
            }
        }
        self.change(
            "UPDATE podcast_episodes SET file='', file_bytes=0, kept_at=0, kept_by_show=0
             WHERE id=?",
            [id],
        )
        .map(|_| ())
    }

    /// What to fetch for the shows that keep their newest episodes, and which
    /// of the files kept that way have had their turn.
    pub fn podcasts_keeping(&self) -> Result<(Vec<i64>, Vec<i64>), String> {
        let newest = "SELECT e.id, e.file<>'', e.kept_by_show, p.keep_newest>0
                AND row_number() OVER (PARTITION BY e.podcast_id
                    ORDER BY e.published_at DESC, e.id DESC)<=p.keep_newest
            FROM podcast_episodes e JOIN podcasts p ON p.id=e.podcast_id
            WHERE p.followed_at IS NOT NULL AND e.kind<>'trailer' AND e.heard_at=0";
        let rows: Vec<(i64, bool, bool, bool)> = self.many(newest, [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })?;
        let wanted = rows.iter().filter(|r| r.3).map(|r| r.0);
        let fetch = rows.iter().filter(|r| r.3 && !r.1).map(|r| r.0).collect();
        let wanted: std::collections::HashSet<i64> = wanted.collect();
        let kept: Vec<i64> = self.many(
            "SELECT id FROM podcast_episodes WHERE file<>'' AND kept_by_show=1 AND position=0",
            [],
            |r| r.get(0),
        )?;
        let drop = kept.into_iter().filter(|id| !wanted.contains(id)).collect();
        Ok((fetch, drop))
    }

    /// Files the database doesn't know: half a file from a stopped run, or one
    /// whose episode is gone. And episodes whose file somebody took away.
    pub fn podcasts_sweep(&self) -> Result<(), String> {
        let known: Vec<(i64, String)> = self.many(
            "SELECT id, file FROM podcast_episodes WHERE file<>''",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        for (id, file) in &known {
            if self.inside(file).is_none_or(|p| !p.is_file()) {
                self.episode_unkeep(*id)?;
            }
        }
        let Ok(dirs) = std::fs::read_dir(self.podcasts_folder()) else {
            return Ok(());
        };
        for dir in dirs.flatten() {
            let Ok(files) = std::fs::read_dir(dir.path()) else {
                continue;
            };
            for f in files.flatten() {
                if f.path().extension().is_some_and(|e| e == "part") {
                    let _ = std::fs::remove_file(f.path());
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(name("What is \"rain\"? / part 2"), "What is rain part 2");
        assert_eq!(name("///"), "Podcast");
        assert_eq!(name("雨の音"), "雨の音");
        assert!(name(&"word ".repeat(60)).len() <= 91);
        assert_eq!(extension("https://a.example/x.M4A?y=1.mp3", ""), "m4a");
        assert_eq!(extension("https://a.example/play", "audio/ogg"), "ogg");
        assert_eq!(extension("https://a.example/play.php", "audio/mpeg"), "mp3");
    }
}

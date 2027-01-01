//! Linux: the AppImage in the app menu.
//!
//! The release's AppImage is one file that runs wherever it's kept and updates
//! itself in place (update.rs), but nothing installs it. So the app puts itself in
//! the app menu, as the Windows installer puts it in the Start menu: a .desktop
//! file and an icon under ~/.local/share. The entry follows the file when it moves,
//! hides itself once the file is gone (TryExec), and one you delete stays deleted.

use crate::local;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const ICON: &[u8] = include_bytes!("../ui/app-icon.png");
/// The entry's and the icon's name: apart from desktop/linux/install.sh's
/// `tubcal-desktop`, a copy built from the repository.
const ID: &str = "tubcal-appimage";

fn data_home() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| local::home().join(".local/share"))
}

/// The AppImage this process runs from: `$APPIMAGE`, when this program sits in a
/// release's AppImage (beside Velopack's updater), not merely started by another.
pub fn appimage() -> Option<PathBuf> {
    let image = PathBuf::from(std::env::var_os("APPIMAGE")?);
    let here = std::env::current_exe().ok()?.parent()?.to_path_buf();
    (image.is_file() && here.join("UpdateNix").is_file()).then_some(image)
}

pub fn menu_entry() {
    let Some(image) = appimage() else { return };
    let Some(text) = desktop_file(&image) else { return };
    let apps = data_home().join("applications");
    let entry = apps.join(format!("{ID}.desktop"));
    if local::get("menu_entry").as_bool() == Some(true) && !entry.exists() {
        return; // taken out of the menu by hand
    }
    let icons = data_home().join("icons/hicolor");
    let icon = icons.join(format!("256x256/apps/{ID}.png"));
    // An update can replace the icon without changing the desktop entry.
    if std::fs::read_to_string(&entry).is_ok_and(|t| t == text)
        && std::fs::read(&icon).is_ok_and(|bytes| bytes == ICON)
    {
        return;
    }
    let wrote = (|| -> std::io::Result<()> {
        std::fs::create_dir_all(icon.parent().unwrap())?;
        std::fs::write(&icon, ICON)?;
        std::fs::create_dir_all(&apps)?;
        let tmp = apps.join(format!(".{ID}.desktop.tmp"));
        std::fs::write(&tmp, &text)?;
        std::fs::rename(&tmp, &entry)
    })();
    if wrote.is_err() {
        return;
    }
    local::set("menu_entry", json!(true));
    // menus that read caches see it at once; the others on their next look
    std::thread::spawn(move || {
        quiet(Command::new("update-desktop-database").arg("-q").arg(&apps));
        // a theme folder with a cache is looked up through the cache
        if icons.join("icon-theme.cache").is_file() {
            quiet(Command::new("gtk-update-icon-cache").args(["-q", "-t"]).arg(&icons));
        }
    });
}

fn quiet(cmd: &mut Command) {
    let _ = cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
}

fn desktop_file(image: &Path) -> Option<String> {
    let path = image.to_str()?;
    if path.chars().any(char::is_control) {
        return None;
    }
    Some(format!(
        "[Desktop Entry]
Type=Application
Version=1.5
Name=Tubcal
GenericName=Videos and Anime
Comment=YouTube, anime, news, films, reading and mail, in a window of its own
TryExec={try_exec}
Exec={exec}
Icon={ID}
Terminal=false
StartupNotify=false
StartupWMClass=tubcal-desktop
Categories=AudioVideo;Video;Player;
Keywords=youtube;anime;anilist;videos;mpv;news;films;manga;mail;
",
        try_exec = path.replace('\\', "\\\\"),
        exec = exec_arg(path),
    ))
}

/// A path as one argument of an Exec line (the Desktop Entry spec): quoted when it
/// has anything but plain characters, with the quoting's escapes and then the
/// string's (a backslash doubled), and % doubled.
fn exec_arg(path: &str) -> String {
    if path.chars().all(|c| c.is_ascii_alphanumeric() || "/._-+,@".contains(c)) {
        return path.to_string();
    }
    let mut quoted = String::from("\"");
    for c in path.chars() {
        if matches!(c, '"' | '`' | '$' | '\\') {
            quoted.push('\\');
        }
        quoted.push(c);
    }
    quoted.push('"');
    quoted.replace('\\', "\\\\").replace('%', "%%")
}

#[cfg(test)]
mod tests {
    use super::exec_arg;

    #[test]
    fn exec_lines() {
        assert_eq!(exec_arg("/home/a/Apps/Tubcal.AppImage"), "/home/a/Apps/Tubcal.AppImage");
        assert_eq!(exec_arg("/home/a/My Apps/Tubcal.AppImage"), "\"/home/a/My Apps/Tubcal.AppImage\"");
        assert_eq!(exec_arg("/home/a/$x/100%"), "\"/home/a/\\\\$x/100%%\"");
        assert_eq!(exec_arg("/a\\b"), "\"/a\\\\\\\\b\"");
    }
}

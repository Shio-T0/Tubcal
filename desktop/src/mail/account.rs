//! Your mail accounts: where each one's mail is (IMAP), where it's sent
//! through (SMTP), how it signs in, and what it's called here.
//!
//! Kept in `state/mail/accounts.json` (only your account can read it). The
//! passwords and sign-in tokens aren't in it: those are in `secret`.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Any IMAP server, with a password.
    #[default]
    Imap,
    /// Proton Mail, through Proton Mail Bridge on this computer.
    Proton,
    /// Gmail, with an app password.
    Gmail,
    /// Outlook, Hotmail, Live: Microsoft's sign-in in the browser.
    Outlook,
}

impl Kind {
    pub fn key(self) -> &'static str {
        match self {
            Kind::Imap => "imap",
            Kind::Proton => "proton",
            Kind::Gmail => "gmail",
            Kind::Outlook => "outlook",
        }
    }

    pub fn from_key(k: &str) -> Kind {
        match k {
            "proton" => Kind::Proton,
            "gmail" => Kind::Gmail,
            "outlook" => Kind::Outlook,
            _ => Kind::Imap,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::Imap => "Mail",
            Kind::Proton => "Proton Mail",
            Kind::Gmail => "Gmail",
            Kind::Outlook => "Outlook",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Security {
    /// TLS from the first byte (993, 465).
    #[default]
    Tls,
    /// Plain first, then STARTTLS (143, 587, Bridge's 1143 and 1025).
    Starttls,
    /// No encryption: only allowed to this computer.
    None,
}

impl Security {
    pub fn key(self) -> &'static str {
        match self {
            Security::Tls => "tls",
            Security::Starttls => "starttls",
            Security::None => "none",
        }
    }

    pub fn from_key(k: &str) -> Security {
        match k {
            "starttls" => Security::Starttls,
            "none" => Security::None,
            _ => Security::Tls,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
pub struct Server {
    pub host: String,
    pub port: u16,
    #[serde(default)]
    pub security: Security,
}

impl Server {
    pub fn new(host: &str, port: u16, security: Security) -> Server {
        Server { host: host.to_string(), port, security }
    }

    /// This computer: 127.0.0.1, ::1, localhost.
    pub fn local(&self) -> bool {
        let h = self.host.trim().trim_matches(['[', ']']).to_ascii_lowercase();
        h == "localhost" || h.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback())
    }
}

/// Another address you send as (an alias, a forwarded address).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
pub struct Identity {
    pub address: String,
    #[serde(default)]
    pub name: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Account {
    pub id: String,
    #[serde(default)]
    pub kind: Kind,
    pub address: String,
    /// The name your mail goes out under.
    #[serde(default)]
    pub name: String,
    /// What the sidebar calls it, when there's more than one.
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub imap: Server,
    #[serde(default)]
    pub smtp: Server,
    /// The name to sign in with: usually the address.
    #[serde(default)]
    pub login: String,
    /// Put a copy of what you send in Sent. Gmail, Outlook and Bridge do it
    /// themselves; a second copy would show twice.
    #[serde(default = "yes")]
    pub save_sent: bool,
    #[serde(default)]
    pub signature: String,
    #[serde(default)]
    pub aliases: Vec<Identity>,
    /// The SHA-256 of a certificate you trusted (a server on this computer
    /// with its own certificate, as Bridge has), as hex. Never used for a
    /// server elsewhere.
    #[serde(default)]
    pub pin_imap: String,
    #[serde(default)]
    pub pin_smtp: String,
    /// Outlook: the client id of the app registration you made.
    #[serde(default)]
    pub client_id: String,
    /// One of the five inks the sidebar marks accounts with.
    #[serde(default)]
    pub tint: usize,
    /// Off: not checked, not shown (kept, with its mail).
    #[serde(default = "yes")]
    pub on: bool,
}

fn yes() -> bool {
    true
}

impl Account {
    pub fn login_name(&self) -> &str {
        if self.login.trim().is_empty() { self.address.trim() } else { self.login.trim() }
    }

    pub fn shown_name(&self) -> String {
        if !self.label.trim().is_empty() {
            return self.label.trim().to_string();
        }
        self.address.trim().to_string()
    }

    /// Every address this account sends as, its own first.
    pub fn identities(&self) -> Vec<Identity> {
        let mut out = vec![Identity { address: self.address.trim().to_string(), name: self.name.trim().to_string() }];
        for a in &self.aliases {
            let addr = a.address.trim();
            if !addr.is_empty() && !out.iter().any(|o| o.address.eq_ignore_ascii_case(addr)) {
                out.push(Identity { address: addr.to_string(), name: if a.name.trim().is_empty() { self.name.trim().to_string() } else { a.name.trim().to_string() } });
            }
        }
        out
    }

    pub fn is_mine(&self, addr: &str) -> bool {
        self.identities().iter().any(|i| i.address.eq_ignore_ascii_case(addr.trim()))
    }

    pub fn oauth(&self) -> bool {
        self.kind == Kind::Outlook
    }
}

/// What an address's domain tells about its servers.
pub struct Preset {
    pub kind: Kind,
    pub imap: Server,
    pub smtp: Server,
    pub save_sent: bool,
    /// A word for the form about the password to use.
    pub note: &'static str,
}

pub fn domain_of(address: &str) -> String {
    address.trim().rsplit_once('@').map(|(_, d)| d.trim().to_ascii_lowercase()).unwrap_or_default()
}

pub fn preset(address: &str) -> Preset {
    let d = domain_of(address);
    let p = |kind, ih: &str, ip, is, sh: &str, sp, sec, save, note| Preset {
        kind,
        imap: Server::new(ih, ip, is),
        smtp: Server::new(sh, sp, sec),
        save_sent: save,
        note,
    };
    use Security::*;
    match d.as_str() {
        "gmail.com" | "googlemail.com" => p(
            Kind::Gmail,
            "imap.gmail.com",
            993,
            Tls,
            "smtp.gmail.com",
            465,
            Tls,
            false,
            "An app password from your Google account (Security, then 2-Step Verification, then App passwords).",
        ),
        "outlook.com" | "hotmail.com" | "live.com" | "msn.com" | "hotmail.co.uk" | "outlook.fr" | "hotmail.fr" | "live.co.uk" | "outlook.de"
        | "hotmail.de" | "outlook.jp" | "hotmail.it" | "outlook.it" | "outlook.es" | "hotmail.es" => p(
            Kind::Outlook,
            "outlook.office365.com",
            993,
            Tls,
            "smtp-mail.outlook.com",
            587,
            Starttls,
            false,
            "Microsoft's own sign-in, in your browser.",
        ),
        "proton.me" | "protonmail.com" | "protonmail.ch" | "pm.me" => p(
            Kind::Proton,
            "127.0.0.1",
            1143,
            Starttls,
            "127.0.0.1",
            1025,
            Starttls,
            false,
            "The password Proton Mail Bridge shows for this address (not your Proton password).",
        ),
        "fastmail.com" | "fastmail.fm" => p(Kind::Imap, "imap.fastmail.com", 993, Tls, "smtp.fastmail.com", 465, Tls, true, "An app password from Fastmail's settings."),
        "icloud.com" | "me.com" | "mac.com" => p(
            Kind::Imap,
            "imap.mail.me.com",
            993,
            Tls,
            "smtp.mail.me.com",
            587,
            Starttls,
            true,
            "An app-specific password from your Apple account.",
        ),
        "yahoo.com" | "ymail.com" | "yahoo.co.uk" | "yahoo.fr" => {
            p(Kind::Imap, "imap.mail.yahoo.com", 993, Tls, "smtp.mail.yahoo.com", 465, Tls, false, "An app password from Yahoo's account security page.")
        }
        "aol.com" => p(Kind::Imap, "imap.aol.com", 993, Tls, "smtp.aol.com", 465, Tls, false, "An app password from AOL's account security page."),
        "gmx.com" | "gmx.net" | "gmx.de" => p(Kind::Imap, "imap.gmx.net", 993, Tls, "mail.gmx.net", 587, Starttls, true, "Your GMX password (IMAP has to be switched on in GMX's settings)."),
        "web.de" => p(Kind::Imap, "imap.web.de", 993, Tls, "smtp.web.de", 587, Starttls, true, "Your WEB.DE password (IMAP has to be switched on in its settings)."),
        "posteo.de" | "posteo.net" => p(Kind::Imap, "posteo.de", 993, Tls, "posteo.de", 465, Tls, true, "Your Posteo password."),
        "mailbox.org" => p(Kind::Imap, "imap.mailbox.org", 993, Tls, "smtp.mailbox.org", 465, Tls, true, "Your mailbox.org password."),
        "zoho.com" | "zohomail.com" => p(Kind::Imap, "imap.zoho.com", 993, Tls, "smtp.zoho.com", 465, Tls, true, "An app password from Zoho's security settings."),
        _ if d.is_empty() => p(Kind::Imap, "", 993, Tls, "", 465, Tls, true, ""),
        _ => p(
            Kind::Imap,
            &format!("imap.{d}"),
            993,
            Tls,
            &format!("smtp.{d}"),
            465,
            Tls,
            true,
            "Your mail password, or an app password if your provider gives those.",
        ),
    }
}

// ── on disk ─────────────────────────────────────────────────────────────────

pub fn dir() -> PathBuf {
    crate::local::state_dir().join("mail")
}

/// The folder, made if it isn't there, readable only by you.
pub fn ensure_dir() -> PathBuf {
    let d = dir();
    let _ = std::fs::create_dir_all(&d);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(crate::local::state_dir(), std::fs::Permissions::from_mode(0o700));
        let _ = std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700));
    }
    d
}

/// Written beside, then moved over: a crash never leaves half a file. Only
/// your account can read it.
pub fn write_private(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    ensure_dir();
    let tmp = path.with_extension("tmp");
    {
        use std::io::Write;
        let mut o = std::fs::OpenOptions::new();
        o.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            o.mode(0o600);
        }
        let mut f = o.open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, path)
}

fn path() -> PathBuf {
    dir().join("accounts.json")
}

pub fn load() -> Vec<Account> {
    std::fs::read(path())
        .ok()
        .and_then(|b| serde_json::from_slice::<Vec<Account>>(&b).ok())
        .unwrap_or_default()
        .into_iter()
        .filter(|a| !a.id.is_empty() && a.address.contains('@'))
        .collect()
}

pub fn save(all: &[Account]) {
    if let Ok(b) = serde_json::to_vec_pretty(all) {
        let _ = write_private(&path(), &b);
    }
}

/// A short id nobody else has: from the clock and the address.
pub fn new_id(address: &str, taken: &[Account]) -> String {
    use sha2::{Digest, Sha256};
    for n in 0u32.. {
        let mut h = Sha256::new();
        h.update(address.as_bytes());
        h.update(crate::fmt::now().to_le_bytes());
        h.update(n.to_le_bytes());
        let id: String = h.finalize().iter().take(4).map(|b| format!("{b:02x}")).collect();
        if !taken.iter().any(|a| a.id == id) {
            return id;
        }
    }
    unreachable!()
}

/// Whether a string looks like one address: something@domain.tld, no spaces.
pub fn plausible(address: &str) -> bool {
    let a = address.trim();
    let Some((local, domain)) = a.rsplit_once('@') else { return false };
    !local.is_empty() && domain.contains('.') && !domain.starts_with('.') && !domain.ends_with('.') && !a.chars().any(|c| c.is_whitespace() || c == ',' || c == '<' || c == '>')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_follow_the_domain() {
        assert_eq!(preset("me@gmail.com").kind, Kind::Gmail);
        assert_eq!(preset("Me@Hotmail.com").kind, Kind::Outlook);
        let p = preset("a@proton.me");
        assert_eq!(p.kind, Kind::Proton);
        assert!(p.imap.local() && p.imap.port == 1143 && p.imap.security == Security::Starttls);
        let o = preset("x@example.org");
        assert_eq!(o.imap.host, "imap.example.org");
        assert!(o.save_sent);
    }

    #[test]
    fn local_hosts() {
        assert!(Server::new("127.0.0.1", 1, Security::Tls).local());
        assert!(Server::new("localhost", 1, Security::Tls).local());
        assert!(Server::new("[::1]", 1, Security::Tls).local());
        assert!(!Server::new("imap.gmail.com", 1, Security::Tls).local());
        assert!(!Server::new("192.168.1.2", 1, Security::Tls).local());
    }

    #[test]
    fn addresses() {
        assert!(plausible("anna@example.org"));
        assert!(!plausible("anna@example"));
        assert!(!plausible("an na@example.org"));
        assert!(!plausible("@example.org"));
    }

    #[test]
    fn identities_have_no_repeats() {
        let a = Account {
            address: "me@x.org".into(),
            name: "Me".into(),
            aliases: vec![Identity { address: "ME@x.org".into(), name: String::new() }, Identity { address: "other@x.org".into(), name: String::new() }],
            ..Default::default()
        };
        let ids = a.identities();
        assert_eq!(ids.len(), 2);
        assert_eq!(ids[1].name, "Me");
        assert!(a.is_mine("Other@x.org"));
    }
}

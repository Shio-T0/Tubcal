//! Sending (SMTP): to your provider's server, signed in as you, over TLS
//! from the start or after STARTTLS. Only a server on this computer
//! (Bridge) may be reached without encryption.

use super::account::{Account, Security};
use super::net::{self, MailError, Stream, Trouble};
use base64::Engine;
use std::io::{Read, Write};

struct Conn {
    s: Stream,
    /// What EHLO said the server can do.
    ext: Vec<String>,
}

struct Reply {
    code: u16,
    lines: Vec<String>,
}

impl Reply {
    fn text(&self) -> String {
        super::imap::short(&self.lines.join(" "))
    }
}

fn b64(s: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(s)
}

impl Conn {
    fn line(&mut self) -> Result<String, MailError> {
        let mut out = Vec::new();
        let mut b = [0u8; 1];
        while out.len() < 4096 {
            match self.s.read(&mut b) {
                Ok(0) => break,
                Ok(_) => {
                    out.push(b[0]);
                    if b[0] == b'\n' {
                        break;
                    }
                }
                Err(e) => return Err(MailError::network(format!("The mail server stopped answering ({e})."))),
            }
        }
        if out.is_empty() {
            return Err(MailError::network("The mail server closed the connection."));
        }
        Ok(String::from_utf8_lossy(&out).trim_end().to_string())
    }

    fn reply(&mut self) -> Result<Reply, MailError> {
        let mut lines = Vec::new();
        loop {
            let l = self.line()?;
            let code = l.get(..3).and_then(|c| c.parse::<u16>().ok()).ok_or_else(|| MailError::server(format!("The mail server said something odd: {}", super::imap::short(&l))))?;
            let more = l.as_bytes().get(3) == Some(&b'-');
            lines.push(l.get(4..).unwrap_or("").to_string());
            if !more {
                return Ok(Reply { code, lines });
            }
        }
    }

    fn send(&mut self, line: &str) -> Result<Reply, MailError> {
        self.s.write_all(line.as_bytes()).and_then(|_| self.s.write_all(b"\r\n")).and_then(|_| self.s.flush()).map_err(|e| MailError::network(format!("The connection broke ({e}).")))?;
        self.reply()
    }

    fn expect(&mut self, line: &str, ok: u16, what: &str) -> Result<Reply, MailError> {
        let r = self.send(line)?;
        if r.code != ok {
            return Err(MailError::server(format!("{what}: {}", r.text())));
        }
        Ok(r)
    }

    fn ehlo(&mut self) -> Result<(), MailError> {
        let r = self.send("EHLO [127.0.0.1]")?;
        if r.code != 250 {
            let h = self.send("HELO [127.0.0.1]")?;
            if h.code != 250 {
                return Err(MailError::server(format!("The mail server wouldn't greet back: {}", h.text())));
            }
            self.ext.clear();
            return Ok(());
        }
        self.ext = r.lines.iter().skip(1).map(|l| l.to_ascii_uppercase()).collect();
        Ok(())
    }

    fn has(&self, word: &str) -> bool {
        self.ext.iter().any(|e| e == word || e.starts_with(&format!("{word} ")) || e.starts_with(&format!("{word}=")))
    }

    fn auth_kinds(&self) -> Vec<String> {
        self.ext.iter().filter_map(|e| e.strip_prefix("AUTH ").or_else(|| e.strip_prefix("AUTH="))).flat_map(|s| s.split_whitespace().map(str::to_string)).collect()
    }
}

fn open(a: &Account) -> Result<Conn, MailError> {
    net::plain_allowed(&a.smtp)?;
    let tcp = net::tcp(&a.smtp)?;
    let s = match a.smtp.security {
        Security::Tls => net::tls(tcp, &a.smtp, &a.pin_smtp)?,
        _ => Stream::Plain(tcp),
    };
    let mut c = Conn { s, ext: Vec::new() };
    let hello = c.reply()?;
    if cfg!(phone) && a.smtp.local() && hello.code == 421 {
        return Err(MailError::network(hello.text()));
    }
    if hello.code != 220 {
        return Err(MailError::network(format!("The mail server won't take mail now: {}", hello.text())));
    }
    c.ehlo()?;
    if a.smtp.security == Security::Starttls {
        if !c.has("STARTTLS") {
            return Err(MailError::server("The mail server doesn't offer a secure connection (STARTTLS). Try TLS on port 465."));
        }
        c.expect("STARTTLS", 220, "The mail server wouldn't switch to a secure connection")?;
        let Stream::Plain(tcp) = c.s else { unreachable!() };
        c = Conn { s: net::tls(tcp, &a.smtp, &a.pin_smtp)?, ext: Vec::new() };
        c.ehlo()?;
    }
    sign_in(&mut c, a)?;
    Ok(c)
}

fn sign_in(c: &mut Conn, a: &Account) -> Result<(), MailError> {
    let user = a.login_name().to_string();
    let refused = |r: &Reply, a: &Account| -> MailError {
        let said = r.text();
        let words = match a.kind {
            super::account::Kind::Gmail => format!("Gmail wouldn't let Tubcal send ({said}). It wants an app password, not your usual one."),
            super::account::Kind::Outlook => format!("Outlook wouldn't let Tubcal send ({said}). Sign in again from Settings → Mail; if it goes on, SMTP sending may be off for this mailbox."),
            super::account::Kind::Proton => format!("Bridge wouldn't let Tubcal send ({said}). Use the password Bridge shows."),
            super::account::Kind::Imap => format!("The mail server turned the sign-in down ({said})."),
        };
        MailError::new(Trouble::SignIn, words)
    };
    if a.oauth() {
        let token = super::oauth::access_token(a)?;
        let r = c.send(&format!("AUTH XOAUTH2 {}", b64(format!("user={user}\x01auth=Bearer {token}\x01\x01").as_bytes())))?;
        if r.code == 334 {
            // the error, in JSON: answer empty to hear the final word
            let r2 = c.send("")?;
            return Err(refused(&r2, a));
        }
        if r.code != 235 {
            return Err(refused(&r, a));
        }
        return Ok(());
    }
    let Some(pw) = super::secret::get(&a.id, "password") else {
        return Err(MailError::new(Trouble::SignIn, "There's no password saved for this account. Add it in Settings → Mail."));
    };
    let kinds = c.auth_kinds();
    if kinds.is_empty() && a.smtp.local() {
        return Ok(());
    }
    if kinds.iter().any(|k| k == "PLAIN") || !kinds.iter().any(|k| k == "LOGIN") {
        let r = c.send(&format!("AUTH PLAIN {}", b64(format!("\0{user}\0{pw}").as_bytes())))?;
        if r.code != 235 {
            return Err(refused(&r, a));
        }
    } else {
        let r = c.send("AUTH LOGIN")?;
        if r.code != 334 {
            return Err(refused(&r, a));
        }
        let r = c.send(&b64(user.as_bytes()))?;
        if r.code != 334 {
            return Err(refused(&r, a));
        }
        let r = c.send(&b64(pw.as_bytes()))?;
        if r.code != 235 {
            return Err(refused(&r, a));
        }
    }
    Ok(())
}

/// Dot-stuffed, CRLF line ends, ending with `.`.
fn data_of(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len() + 64);
    let mut at_start = true;
    let mut prev = 0u8;
    for &b in raw {
        if b == b'\n' && prev != b'\r' {
            out.push(b'\r');
        }
        if at_start && b == b'.' {
            out.push(b'.');
        }
        out.push(b);
        at_start = b == b'\n';
        prev = b;
    }
    if !out.ends_with(b"\r\n") {
        out.extend_from_slice(b"\r\n");
    }
    out.extend_from_slice(b".\r\n");
    out
}

/// Sends one mail. `rcpt` is every address it goes to, Bcc included (the
/// mail itself carries no Bcc line).
pub fn send(a: &Account, from: &str, rcpt: &[String], raw: &[u8]) -> Result<(), MailError> {
    if rcpt.is_empty() {
        return Err(MailError::server("There's no one to send it to."));
    }
    let mut c = open(a)?;
    let size = if c.has("SIZE") { format!(" SIZE={}", raw.len()) } else { String::new() };
    let eight = if c.has("8BITMIME") && raw.iter().any(|b| *b >= 0x80) { " BODY=8BITMIME" } else { "" };
    let utf8 = if c.has("SMTPUTF8") && (!from.is_ascii() || rcpt.iter().any(|r| !r.is_ascii())) { " SMTPUTF8" } else { "" };
    let r = c.send(&format!("MAIL FROM:<{from}>{size}{eight}{utf8}"))?;
    if r.code != 250 {
        let words = if r.code == 552 || r.text().to_lowercase().contains("size") {
            format!("The mail is too big for the server ({}).", r.text())
        } else {
            format!("The server won't send from {from}: {}", r.text())
        };
        return Err(MailError::server(words));
    }
    let mut refused = Vec::new();
    for to in rcpt {
        let r = c.send(&format!("RCPT TO:<{to}>"))?;
        if r.code != 250 && r.code != 251 {
            refused.push(format!("{to} ({})", r.text()));
        }
    }
    if !refused.is_empty() {
        let _ = c.send("RSET");
        let _ = c.send("QUIT");
        return Err(MailError::server(format!("The server wouldn't take {}. Nothing was sent.", refused.join(", "))));
    }
    c.expect("DATA", 354, "The server wouldn't take the mail")?;
    c.s.write_all(&data_of(raw)).and_then(|_| c.s.flush()).map_err(|e| MailError::network(format!("The connection broke while sending ({e}).")))?;
    let r = c.reply()?;
    if r.code != 250 {
        return Err(MailError::server(format!("The server didn't accept the mail: {}", r.text())));
    }
    let _ = c.send("QUIT");
    c.s.shutdown();
    Ok(())
}

/// Signs in and leaves, to check the settings.
pub fn check(a: &Account) -> Result<(), MailError> {
    let mut c = open(a)?;
    let _ = c.send("QUIT");
    c.s.shutdown();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dots_are_stuffed_and_lines_end_right() {
        assert_eq!(data_of(b"a\n.b\r\n..c"), b"a\r\n..b\r\n...c\r\n.\r\n");
        assert_eq!(data_of(b".start"), b"..start\r\n.\r\n");
    }
}

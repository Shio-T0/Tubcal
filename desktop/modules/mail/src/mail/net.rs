//! The way to a mail server: TCP, then TLS (from the start, or after
//! STARTTLS), checked against the usual roots of trust.
//!
//! One exception, for servers on this computer only (Proton Mail Bridge has
//! a certificate of its own): a certificate you trusted once, by its SHA-256,
//! is accepted from then on. A server elsewhere is never let off the check,
//! and no server elsewhere is reached without encryption.

use super::account::{Security, Server};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, ClientConnection, DigitallySignedStruct, RootCertStore, SignatureScheme, StreamOwned};
use sha2::{Digest, Sha256};
use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const CONNECT: Duration = Duration::from_secs(15);
pub const READ: Duration = Duration::from_secs(90);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trouble {
    /// No answer, or the connection broke: try again later.
    Network,
    /// The server turned the name or password down.
    SignIn,
    /// The certificate isn't one to trust. With `local`, it can be trusted
    /// by its fingerprint.
    Certificate { fingerprint: String, local: bool },
    /// Anything else the server said no to.
    Server,
}

#[derive(Debug, Clone)]
pub struct MailError {
    pub trouble: Trouble,
    pub words: String,
}

impl MailError {
    pub fn new(trouble: Trouble, words: impl Into<String>) -> MailError {
        MailError { trouble, words: words.into() }
    }
    pub fn network(words: impl Into<String>) -> MailError {
        MailError::new(Trouble::Network, words)
    }
    pub fn server(words: impl Into<String>) -> MailError {
        MailError::new(Trouble::Server, words)
    }
}

impl std::fmt::Display for MailError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.words)
    }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A fingerprint as people compare them: AB:CD:… in pairs.
pub fn shown_fingerprint(hex: &str) -> String {
    hex.as_bytes().chunks(2).map(|c| String::from_utf8_lossy(c).to_uppercase()).collect::<Vec<_>>().join(":")
}

pub enum Stream {
    Plain(TcpStream),
    Tls(Box<StreamOwned<ClientConnection, TcpStream>>),
}

impl Stream {
    fn tcp(&self) -> &TcpStream {
        match self {
            Stream::Plain(t) => t,
            Stream::Tls(s) => &s.sock,
        }
    }

    pub fn line(&self) -> Option<TcpStream> {
        self.tcp().try_clone().ok()
    }

    pub fn shutdown(&self) {
        let _ = self.tcp().shutdown(std::net::Shutdown::Both);
    }
}

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Stream::Plain(t) => t.read(buf),
            Stream::Tls(s) => s.read(buf),
        }
    }
}

impl Write for Stream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Stream::Plain(t) => t.write(buf),
            Stream::Tls(s) => s.write(buf),
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        match self {
            Stream::Plain(t) => t.flush(),
            Stream::Tls(s) => s.flush(),
        }
    }
}

impl imap::extensions::idle::SetReadTimeout for Stream {
    fn set_read_timeout(&mut self, timeout: Option<Duration>) -> imap::Result<()> {
        self.tcp().set_read_timeout(timeout).map_err(imap::Error::Io)
    }
}

pub fn tcp(server: &Server) -> Result<TcpStream, MailError> {
    let host = server.host.trim().trim_matches(['[', ']']);
    if host.is_empty() {
        return Err(MailError::server("There's no server name for this account."));
    }
    // Proton Mail Bridge runs on the computer: the phone gets to it through the link
    #[cfg(phone)]
    let port = if server.local() { super::door(server.port) } else { server.port };
    #[cfg(not(phone))]
    let port = server.port;
    let addrs: Vec<_> = (host, port).to_socket_addrs().map_err(|_| MailError::network(format!("No server answers to the name {host}.")))?.collect();
    let mut last = None;
    for a in addrs {
        match TcpStream::connect_timeout(&a, CONNECT) {
            Ok(t) => {
                let _ = t.set_read_timeout(Some(READ));
                let _ = t.set_write_timeout(Some(READ));
                let _ = t.set_nodelay(true);
                return Ok(t);
            }
            Err(e) => last = Some(e),
        }
    }
    let local = server.local();
    Err(match last {
        Some(_) if cfg!(phone) && local => MailError::network("Proton Mail Bridge can't be reached. Is your computer on, with Tubcal and Bridge running?"),
        Some(e) if e.kind() == io::ErrorKind::ConnectionRefused && local => {
            MailError::network(format!("Nothing answers on this computer's port {}. Is the program that serves it (Proton Mail Bridge?) running?", server.port))
        }
        Some(e) if e.kind() == io::ErrorKind::TimedOut || e.kind() == io::ErrorKind::WouldBlock => MailError::network(format!("{host} took too long to answer.")),
        Some(_) => MailError::network(format!("{host} didn't answer on port {}.", server.port)),
        None => MailError::network(format!("No server answers to the name {host}.")),
    })
}

/// Checks a certificate as any client would, except that on this computer a
/// certificate trusted by its fingerprint passes. It notes what it saw.
#[derive(Debug)]
struct Verifier {
    inner: Arc<rustls::client::WebPkiServerVerifier>,
    pin: String,
    local: bool,
    seen: Arc<Mutex<String>>,
}

impl ServerCertVerifier for Verifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let fp = hex(&Sha256::digest(end_entity.as_ref()));
        if let Ok(mut s) = self.seen.lock() {
            *s = fp.clone();
        }
        if self.local && !self.pin.is_empty() && self.pin.eq_ignore_ascii_case(&fp) {
            return Ok(ServerCertVerified::assertion());
        }
        self.inner.verify_server_cert(end_entity, intermediates, server_name, ocsp, now)
    }

    fn verify_tls12_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.inner.verify_tls12_signature(message, cert, dss)
    }

    fn verify_tls13_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.inner.verify_tls13_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.inner.supported_verify_schemes()
    }
}

fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::aws_lc_rs::default_provider())
}

fn roots() -> Arc<RootCertStore> {
    static R: std::sync::OnceLock<Arc<RootCertStore>> = std::sync::OnceLock::new();
    R.get_or_init(|| Arc::new(RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.into() })).clone()
}

/// TLS over a connection that's already open.
pub fn tls(tcp: TcpStream, server: &Server, pin: &str) -> Result<Stream, MailError> {
    let host = server.host.trim().trim_matches(['[', ']']).to_string();
    let name = ServerName::try_from(host.clone()).map_err(|_| MailError::server(format!("{host} isn't a server name TLS can check.")))?;
    let seen = Arc::new(Mutex::new(String::new()));
    let inner = rustls::client::WebPkiServerVerifier::builder_with_provider(roots(), provider())
        .build()
        .map_err(|e| MailError::server(format!("TLS couldn't be set up: {e}")))?;
    let verifier = Arc::new(Verifier { inner, pin: pin.to_string(), local: server.local(), seen: seen.clone() });
    let config = ClientConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .map_err(|e| MailError::server(format!("TLS couldn't be set up: {e}")))?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();
    let mut conn = ClientConnection::new(Arc::new(config), name).map_err(|e| MailError::server(format!("TLS couldn't start: {e}")))?;
    let mut sock = tcp;
    // the handshake now, so a certificate problem is said here and not as a
    // broken read later
    while conn.is_handshaking() {
        if let Err(e) = conn.complete_io(&mut sock) {
            let fingerprint = seen.lock().map(|s| s.clone()).unwrap_or_default();
            let bad_cert = matches!(e.get_ref().and_then(|i| i.downcast_ref::<rustls::Error>()), Some(rustls::Error::InvalidCertificate(_)));
            if bad_cert || (!fingerprint.is_empty() && e.kind() == io::ErrorKind::InvalidData) {
                let local = server.local();
                let words = if local && cfg!(phone) {
                    "Bridge has a certificate of its own. Trust it once, and Tubcal will expect that same certificate from then on.".to_string()
                } else if local {
                    format!("The server on this computer (port {}) has a certificate of its own. Trust it once, and Tubcal will expect that same certificate from then on.", server.port)
                } else {
                    format!("{host}'s certificate couldn't be checked, so Tubcal won't send your password to it.")
                };
                return Err(MailError::new(Trouble::Certificate { fingerprint, local }, words));
            }
            return Err(MailError::network(format!("The secure connection to {host} broke off ({e}).")));
        }
    }
    Ok(Stream::Tls(Box::new(StreamOwned::new(conn, sock))))
}

/// One line from a plain connection (a greeting, a STARTTLS answer).
pub fn read_line(t: &mut TcpStream) -> Result<String, MailError> {
    let mut out = Vec::new();
    let mut b = [0u8; 1];
    while out.len() < 8192 {
        match t.read(&mut b) {
            Ok(0) => break,
            Ok(_) => {
                out.push(b[0]);
                if b[0] == b'\n' {
                    break;
                }
            }
            Err(e) => return Err(MailError::network(format!("The server stopped answering ({e})."))),
        }
    }
    if out.is_empty() {
        return Err(MailError::network("The server closed the connection."));
    }
    Ok(String::from_utf8_lossy(&out).trim_end().to_string())
}

/// The connection an IMAP session starts on: TLS from the start, or plain
/// up to STARTTLS. Returns the stream and whether the greeting was read.
pub fn imap_stream(server: &Server, pin: &str) -> Result<(Stream, bool), MailError> {
    plain_allowed(server)?;
    let mut t = tcp(server)?;
    match server.security {
        Security::Tls => Ok((tls(t, server, pin)?, false)),
        Security::Starttls => {
            let greeting = read_line(&mut t)?;
            // on a phone it's the way to the computer that says so, in whole sentences
            if cfg!(phone) && server.local() && let Some(why) = greeting.strip_prefix("* BYE ") {
                return Err(MailError::network(why));
            }
            if !greeting.starts_with("* OK") {
                return Err(MailError::server(format!("The server greeted with \"{}\".", super::imap::short(&greeting))));
            }
            t.write_all(b"T0 STARTTLS\r\n").map_err(|e| MailError::network(e.to_string()))?;
            loop {
                let l = read_line(&mut t)?;
                if l.starts_with("T0 OK") {
                    break;
                }
                if l.starts_with("T0 ") {
                    return Err(MailError::server("The server won't switch to a secure connection (STARTTLS). Try TLS on port 993."));
                }
            }
            Ok((tls(t, server, pin)?, true))
        }
        Security::None => Ok((Stream::Plain(t), false)),
    }
}

/// No encryption is only for a server on this computer.
pub fn plain_allowed(server: &Server) -> Result<(), MailError> {
    // on a phone every app shares its own address, so not even there
    if server.security == Security::None && (cfg!(phone) || !server.local()) {
        return Err(MailError::server("Only a server on this computer can be reached without encryption."));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingerprints_read_in_pairs() {
        assert_eq!(shown_fingerprint("ab12cd"), "AB:12:CD");
    }

    #[test]
    fn no_plain_connection_to_elsewhere() {
        assert!(plain_allowed(&Server::new("203.0.113.1", 143, Security::None)).is_err());
        assert!(plain_allowed(&Server::new("127.0.0.1", 143, Security::None)).is_ok());
        assert!(plain_allowed(&Server::new("203.0.113.1", 993, Security::Tls)).is_ok());
    }
}

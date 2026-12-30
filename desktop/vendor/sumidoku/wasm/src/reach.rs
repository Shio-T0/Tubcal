//! Where a request may go. A source is a stranger's program and reads strangers' sites, and both can name any
//! address: this device's own services, the router, whatever else is on the network. So a request goes only to the
//! open internet, checked at the address that's connected to and again at every redirect. The one way to a host of
//! your own is that you typed it (`Reach::typed`): a server of yours in a source's settings, or a list at home.

use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::redirect;
use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, ToSocketAddrs};
use std::sync::Arc;
use url::{Host, Url};

const REDIRECTS_MAX: usize = 10;

/// Whether an address is on the open internet
pub fn public(ip: IpAddr) -> bool {
	match ip.to_canonical() {
		IpAddr::V4(v) => {
			let [a, b, c, _] = v.octets();
			// 198.18.0.0/15 isn't here: some proxies answer every name with an address from it, and no
			// network at home uses it
			!(v.is_private()
				|| v.is_loopback()
				|| v.is_link_local()
				|| v.is_documentation()
				|| a == 0
				|| a >= 224
				|| (a == 100 && (64..128).contains(&b))
				|| (a == 192 && ((b == 0 && c == 0) || (b == 88 && c == 99))))
		}
		IpAddr::V6(v) => {
			let s = v.segments();
			// a network with IPv6 only writes the old addresses into these
			if s[..6] == [0x64, 0xff9b, 0, 0, 0, 0] {
				let [.., a, b, c, d] = v.octets();
				return public(IpAddr::V4(Ipv4Addr::new(a, b, c, d)));
			}
			(0x2000..=0x3fff).contains(&s[0])
				&& s[0] != 0x2002
				&& !(s[0] == 0x2001 && (s[1] <= 0x01ff || s[1] == 0xdb8))
				&& s[0] != 0x3fff
		}
	}
}

/// A request that wasn't made, and the host it was for
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0} isn't on the open internet")]
pub struct Refused(pub String);

impl From<&Url> for Refused {
	fn from(url: &Url) -> Self {
		Self(url.host_str().unwrap_or_default().to_string())
	}
}

/// The hosts of your own that may be asked, each with its port
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reach {
	own: HashSet<(String, u16)>,
}

fn plain(name: &str) -> String {
	name.trim_end_matches('.').to_ascii_lowercase()
}

fn host_of(url: &Url) -> Option<String> {
	Some(match url.host()? {
		Host::Domain(name) => plain(name),
		Host::Ipv4(ip) => ip.to_string(),
		Host::Ipv6(ip) => ip.to_string(),
	})
}

impl Reach {
	/// With the hosts in what somebody typed: "http://nas:25600/komga", or without the scheme
	pub fn typed<'a>(words: impl IntoIterator<Item = &'a str>) -> Self {
		let mut own = HashSet::new();
		for word in words.into_iter().map(str::trim).filter(|word| !word.is_empty()) {
			// a name or a password in a source's settings is no address
			if !word.contains([':', '/', '.']) && word != "localhost" {
				continue;
			}
			let whole = if word.contains("://") { word.to_string() } else { format!("http://{word}") };
			let Ok(url) = Url::parse(&whole) else { continue };
			if !matches!(url.scheme(), "http" | "https") {
				continue;
			}
			let (Some(host), Some(port)) = (host_of(&url), url.port_or_known_default()) else { continue };
			// a server at the usual port often sends you from the one to the other
			let ports: &[u16] = if matches!(port, 80 | 443) { &[80, 443] } else { &[port] };
			own.extend(ports.iter().map(|port| (host.clone(), *port)));
		}
		Self { own }
	}

	pub fn is_empty(&self) -> bool {
		self.own.is_empty()
	}

	/// The hosts as words that `typed` reads again, to keep them
	pub fn words(&self) -> Vec<String> {
		let mut words: Vec<String> = self
			.own
			.iter()
			.map(|(host, port)| if host.contains(':') { format!("[{host}]:{port}") } else { format!("{host}:{port}") })
			.collect();
		words.sort();
		words
	}

	/// Whether it's one of the hosts you typed. Those have a client of their own (`own_doors`)
	pub fn has(&self, url: &Url) -> bool {
		host_of(url).zip(url.port_or_known_default()).is_some_and(|host| self.own.contains(&host))
	}

	/// What can be said before a name is looked up: an address in numbers never comes past the resolver. A host you
	/// typed (`has`) is for the client of `own_doors`, any other for the one of `doors`
	pub fn check(&self, url: &Url) -> Result<(), Refused> {
		if self.has(url) {
			return Ok(());
		}
		let fine = match url.host() {
			Some(Host::Ipv4(ip)) => public(ip.into()),
			Some(Host::Ipv6(ip)) => public(ip.into()),
			Some(Host::Domain(name)) => {
				let name = plain(name);
				// the resolver would let the proxy's own name through
				name != "localhost" && !name.ends_with(".localhost") && !proxies().contains(&name)
			}
			None => false,
		};
		if fine { Ok(()) } else { Err(Refused::from(url)) }
	}

	/// How the client for everybody else's hosts finds and follows them
	pub fn doors() -> (Arc<Resolver>, redirect::Policy) {
		Self::default().own_doors()
	}

	/// The same for the client that may also go to the hosts you typed
	pub fn own_doors(&self) -> (Arc<Resolver>, redirect::Policy) {
		let reach = self.clone();
		let policy = redirect::Policy::custom(move |attempt| {
			if attempt.previous().len() > REDIRECTS_MAX {
				return attempt.error("too many redirects");
			}
			let url = attempt.url();
			// another port of a host you typed: this client's resolver would let it through
			let beside = !reach.has(url) && host_of(url).is_some_and(|host| reach.own.iter().any(|(own, _)| *own == host));
			match reach.check(url) {
				Ok(()) if beside => {
					let refused = Refused::from(url);
					attempt.error(refused)
				}
				Ok(()) => attempt.follow(),
				Err(refused) => attempt.error(refused),
			}
		});
		(Arc::new(Resolver { own: self.own.iter().map(|(host, _)| host.clone()).collect() }), policy)
	}
}

/// The host a request was refused for, when that's why it failed
pub fn refused(error: &(dyn std::error::Error + 'static)) -> Option<Refused> {
	let mut next = Some(error);
	while let Some(e) = next {
		if let Some(refused) = e.downcast_ref::<Refused>() {
			return Some(refused.clone());
		}
		next = e.source();
	}
	None
}

/// Looks a name up and gives only the addresses that may be connected to, so a name can't be one thing for the check
/// and another for the connection
pub struct Resolver {
	own: HashSet<String>,
}

impl Resolve for Resolver {
	fn resolve(&self, name: Name) -> Resolving {
		let host = plain(name.as_str());
		let any = self.own.contains(&host) || proxies().contains(&host);
		Box::pin(async move {
			// getaddrinfo waits, as it does in reqwest's own
			let found = tokio::task::spawn_blocking(move || -> std::io::Result<Vec<SocketAddr>> {
				Ok((name.as_str(), 0).to_socket_addrs()?.collect())
			})
			.await??;
			let fine: Vec<SocketAddr> = found.into_iter().filter(|a| any || public(a.ip())).collect();
			if fine.is_empty() {
				return Err(Refused(host).into());
			}
			Ok(Box::new(fine.into_iter()) as Addrs)
		})
	}
}

/// The names of the proxies this device goes through: they may well be on it, and what's asked through one is looked up there
fn proxies() -> &'static HashSet<String> {
	static PROXIES: std::sync::OnceLock<HashSet<String>> = std::sync::OnceLock::new();
	PROXIES.get_or_init(|| {
		["http_proxy", "https_proxy", "all_proxy", "HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"]
			.iter()
			.filter_map(|name| std::env::var(name).ok())
			.filter_map(|proxy| Url::parse(if proxy.contains("://") { proxy } else { format!("http://{proxy}") }.as_str()).ok())
			.filter_map(|url| host_of(&url))
			.collect()
	})
}

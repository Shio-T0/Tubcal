//! What the server itself asks the web for: pages, covers, source lists and the sources in them. A
//! source's own requests go through the runtime (`aidoku_wasm`, `imports/net.rs`), which dresses them
//! the same way. Neither goes to your own network, but for the hosts you typed (`reach`).

use aidoku_wasm::reach::{Reach, Refused};
use reqwest::{Client, StatusCode, Url};
use std::time::Duration;

const MAX_ATTEMPTS: u32 = 3;
/// A site may ask for a longer pause than anybody waits for a page
const MAX_PAUSE: Duration = Duration::from_secs(20);

#[derive(Debug)]
pub enum FetchError {
	Network(reqwest::Error),
	Status(StatusCode),
	/// It's on your own network, and you didn't type it
	Refused(Refused),
}

impl From<reqwest::Error> for FetchError {
	fn from(e: reqwest::Error) -> Self {
		// a redirect, or a name that turned out to be there
		match aidoku_wasm::reach::refused(&e) {
			Some(refused) => FetchError::Refused(refused),
			None => FetchError::Network(e),
		}
	}
}

impl std::fmt::Display for FetchError {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		match self {
			// the address can have a token in it
			FetchError::Network(e) => write!(f, "{}", aidoku_wasm::log_safe_text(&e.to_string())),
			FetchError::Status(status) => write!(f, "upstream returned status {status}"),
			FetchError::Refused(refused) => write!(f, "{refused}"),
		}
	}
}

/// How many clients for hosts of your own are kept: one for each source with one, and few have any
const OWN_MAX: usize = 8;

pub struct Web {
	client: Client,
	/// The ones that may go to hosts you typed. They're kept for their open connections
	own: std::sync::Mutex<Vec<(Reach, Client)>>,
	user_agent: String,
}

fn client(reach: &Reach) -> Result<Client, reqwest::Error> {
	let (names, redirects) = reach.own_doors();
	Client::builder().use_rustls_tls().dns_resolver(names).redirect(redirects).build()
}

impl Web {
	pub fn new(user_agent: String) -> Result<Self, reqwest::Error> {
		Ok(Self {
			client: client(&Reach::default())?,
			own: Default::default(),
			user_agent,
		})
	}

	fn client_for(&self, url: &Url, reach: &Reach) -> Result<Client, FetchError> {
		reach.check(url).map_err(FetchError::Refused)?;
		if !reach.has(url) {
			return Ok(self.client.clone());
		}
		let mut own = self.own.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
		if let Some((_, client)) = own.iter().find(|(of, _)| of == reach) {
			return Ok(client.clone());
		}
		let new = client(reach).map_err(FetchError::Network)?;
		if own.len() == OWN_MAX {
			own.remove(0);
		}
		own.push((reach.clone(), new.clone()));
		Ok(new)
	}

	/// A request with a source's own headers. They win, and only the missing ones get a browser's: reqwest's
	/// `header()` appends, and a site that meets two of the same name goes by the first.
	pub fn request(
		&self,
		method: reqwest::Method,
		url: &Url,
		headers: &[(String, String)],
		accept_language: Option<&str>,
		reach: &Reach,
	) -> Result<reqwest::RequestBuilder, FetchError> {
		let missing = |name: &str| !headers.iter().any(|(key, _)| key.eq_ignore_ascii_case(name));
		let mut builder = self.client_for(url, reach)?.request(method, url.clone());
		if missing("user-agent") {
			builder = builder.header(reqwest::header::USER_AGENT, &self.user_agent);
		}
		for &(name, value) in aidoku_wasm::BROWSER_HEADERS {
			if missing(name) {
				builder = builder.header(name, value);
			}
		}
		// what the device's language would say in Aidoku; some sites answer 403 without it
		if let Some(value) = accept_language.filter(|value| !value.is_empty())
			&& missing("accept-language")
		{
			builder = builder.header(reqwest::header::ACCEPT_LANGUAGE, value);
		}
		for (name, value) in headers {
			builder = builder.header(name, value);
		}
		Ok(builder)
	}

	/// GET that asks again when a site is busy (429 and 5xx), after the pause it names
	pub async fn get(&self, url: &Url, accept_language: Option<&str>, reach: &Reach) -> Result<reqwest::Response, FetchError> {
		let mut attempt = 0;
		loop {
			attempt += 1;
			let response = self
				.request(reqwest::Method::GET, url, &[], accept_language, reach)?
				.send()
				.await?;
			let status = response.status();
			if status.is_success() {
				return Ok(response);
			}
			if !(status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error()) || attempt == MAX_ATTEMPTS {
				return Err(FetchError::Status(status));
			}
			let pause = response
				.headers()
				.get(reqwest::header::RETRY_AFTER)
				.and_then(|v| v.to_str().ok())
				.and_then(|s| s.parse().ok())
				.map(Duration::from_secs)
				.unwrap_or(Duration::from_secs(1 << (attempt - 1)));
			tokio::time::sleep(pause.min(MAX_PAUSE)).await;
		}
	}
}

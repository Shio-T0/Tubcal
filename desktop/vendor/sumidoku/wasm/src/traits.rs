use crate::runtime::store::DefaultValue;
use reqwest::header::HeaderMap;
use reqwest::StatusCode;

/// What a request says it is when the source doesn't say; BROWSER_HEADERS go with it
pub const DEFAULT_USER_AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36";

/// DRF browsable-API fingerprint: 2xx + text/html + the Django REST framework marker.
/// DRF negotiates on Accept, so the injected browser suite's navigate-style Accept turns
/// an API call into the HTML shell and the source's JSON parse blows up. The marker is
/// matched on raw bytes because nothing else a manga endpoint serves carries it — a plain
/// "is HTML" check would double-fetch every legitimate page fetch
pub fn is_drf_browsable_page(status: StatusCode, headers: &HeaderMap, body: &[u8]) -> bool {
	if !status.is_success() {
		return false;
	}
	let is_html = headers
		.get(reqwest::header::CONTENT_TYPE)
		.and_then(|v| v.to_str().ok())
		.and_then(|s| s.split(';').next())
		.is_some_and(|main| main.trim().eq_ignore_ascii_case("text/html"));
	if !is_html {
		return false;
	}
	const MARKER: &[u8] = b"Django REST framework";
	body.windows(MARKER.len()).any(|w| w == MARKER)
}

/// Persistence callback for defaults.set. Invoked synchronously on the actor thread; implementations must not block.
pub trait DefaultsSink: Send + Sync {
	fn set(&self, source_key: &str, key: &str, value: &DefaultValue);
}

pub struct NoopDefaultsSink;

impl DefaultsSink for NoopDefaultsSink {
	fn set(&self, _source_key: &str, _key: &str, _value: &DefaultValue) {}
}

/// Persistence callback for cookie-jar changes. Invoked synchronously on the actor thread;
/// implementations must not block. A None value means the cookie was deleted (expired or max-age<=0).
pub trait CookieSink: Send + Sync {
	fn set(&self, domain: &str, name: &str, value: Option<&str>);
}

pub struct NoopCookieSink;

impl CookieSink for NoopCookieSink {
	fn set(&self, _domain: &str, _name: &str, _value: Option<&str>) {}
}

/// Browser header suite added to direct requests: passive Cloudflare validates the
/// consistency of "protocol (h2) + header suite" with the UA, not the TLS fingerprint —
/// a Chrome UA alone without these headers still gets 403 from some sites. The values
/// pair with the default User-Agent (Chrome 126 / macOS); when the UA changes, these must
/// change with it. A same-named header set by the source on the request always wins
/// (check first, add after — see the net host and the server's default-header path).
pub const BROWSER_HEADERS: &[(&str, &str)] = &[
	("sec-ch-ua", "\"Not/A)Brand\";v=\"8\", \"Chromium\";v=\"126\", \"Google Chrome\";v=\"126\""),
	("sec-ch-ua-mobile", "?0"),
	("sec-ch-ua-platform", "\"macOS\""),
	("accept", "text/html,application/xhtml+xml,application/xml;q=0.9,image/avif,image/webp,image/apng,*/*;q=0.8,application/signed-exchange;v=b3;q=0.7"),
	("sec-fetch-dest", "document"),
	("sec-fetch-mode", "navigate"),
	("sec-fetch-site", "none"),
	("sec-fetch-user", "?1"),
	("upgrade-insecure-requests", "1"),
];

/// Source language (ISO 639 primary tag) → the default Accept-Language the host adds on
/// behalf of URLSession. Aidoku has URLSession implicitly attach this header per device
/// locale; without it, some source sites' WAFs return 403 outright (e.g. zh.bilimanga's
/// image host). The server's direct cover/page fetches and the wasm net host share this
/// one mapping.
pub const DEFAULT_ACCEPT_LANGUAGE: &str = "en-US,en;q=0.9";

pub fn default_accept_language(languages: &[String]) -> String {
	let base = languages
		.first()
		.map(|l| l.split(['-', '_']).next().unwrap_or(l).to_ascii_lowercase())
		.unwrap_or_default();
	match base.as_str() {
		"zh" => "zh-CN,zh;q=0.9",
		"en" => "en-US,en;q=0.9",
		"ja" => "ja-JP,ja;q=0.9",
		"ko" => "ko-KR,ko;q=0.9",
		"es" => "es-ES,es;q=0.9",
		"fr" => "fr-FR,fr;q=0.9",
		"de" => "de-DE,de;q=0.9",
		"it" => "it-IT,it;q=0.9",
		"pt" => "pt-BR,pt;q=0.9",
		"ru" => "ru-RU,ru;q=0.9",
		"ar" => "ar-SA,ar;q=0.9",
		"id" => "id-ID,id;q=0.9",
		"th" => "th-TH,th;q=0.9",
		"vi" => "vi-VN,vi;q=0.9",
		"tr" => "tr-TR,tr;q=0.9",
		"pl" => "pl-PL,pl;q=0.9",
		"nl" => "nl-NL,nl;q=0.9",
		_ => DEFAULT_ACCEPT_LANGUAGE,
	}
	.to_string()
}

use crate::runtime::{
	env::Ctx,
	held::{Held, room},
	stop::{sleep, stopped},
	store::{FFIResult, ImageData, Ptr, Rid, StoreItem},
};
use reqwest::{
	StatusCode,
	header::{ACCEPT_LANGUAGE, CONTENT_TYPE, COOKIE, HeaderMap, HeaderName, HeaderValue, SET_COOKIE, USER_AGENT},
};
use crate::traits::CookieSink;
use std::{collections::HashMap, io::Read, str::FromStr, sync::Arc, time::Duration};
use url::Url;

const MAX_ATTEMPTS: u32 = 3;

enum Result {
	Success,
	InvalidDescriptor,
	InvalidString,
	InvalidMethod,
	InvalidUrl,
	MissingData,
	MissingResponse,
	RequestError,
	FailedMemoryWrite,
	NotAnImage,
}

impl From<Result> for i32 {
	fn from(result: Result) -> Self {
		match result {
			Result::Success => 0,
			Result::InvalidDescriptor => -1,
			Result::InvalidString => -2,
			Result::InvalidMethod => -3,
			Result::InvalidUrl => -4,
			Result::MissingData => -7,
			Result::MissingResponse => -8,
			Result::RequestError => -10,
			Result::FailedMemoryWrite => -11,
			Result::NotAnImage => -12,
		}
	}
}

#[derive(PartialEq, Eq, Debug, Clone, Copy)]
pub enum HttpMethod {
	Get,
	Post,
	Put,
	Head,
	Delete,
	Patch,
	Options,
	Connect,
	Trace,
}

impl From<HttpMethod> for reqwest::Method {
	fn from(method: HttpMethod) -> Self {
		match method {
			HttpMethod::Get => reqwest::Method::GET,
			HttpMethod::Post => reqwest::Method::POST,
			HttpMethod::Put => reqwest::Method::PUT,
			HttpMethod::Delete => reqwest::Method::DELETE,
			HttpMethod::Head => reqwest::Method::HEAD,
			HttpMethod::Patch => reqwest::Method::PATCH,
			HttpMethod::Options => reqwest::Method::OPTIONS,
			HttpMethod::Connect => reqwest::Method::CONNECT,
			HttpMethod::Trace => reqwest::Method::TRACE,
		}
	}
}

#[derive(Debug)]
pub struct NetResponse {
	pub url: Url,
	pub status: StatusCode,
	pub headers: HeaderMap,
	pub data: Vec<u8>,
	/// Counts `data` for as long as it's here
	#[allow(dead_code)]
	pub held: Held,
}

#[derive(Debug)]
pub struct NetRequest {
	pub method: HttpMethod,
	pub url: Option<Url>,
	pub headers: HeaderMap,
	pub body: Option<Vec<u8>>,
	/// For the body
	pub held: Option<Held>,
	pub timeout: Option<f64>,
	pub response: Option<NetResponse>,
}

impl NetRequest {
	pub fn new(method: HttpMethod) -> Self {
		Self {
			method,
			url: None,
			headers: HeaderMap::new(),
			body: None,
			held: None,
			timeout: None,
			response: None,
		}
	}
}

#[derive(Default)]
pub struct CookieJar {
	domains: HashMap<String, HashMap<String, String>>,
	sink: Option<Arc<dyn CookieSink>>,
}

/// Whether a host is a domain or in it. An address in numbers has no part that's a domain
fn is_of(host: &str, domain: &str) -> bool {
	host == domain
		|| host.strip_suffix(domain).is_some_and(|rest| rest.ends_with('.'))
			&& !domain.is_empty()
			&& host.parse::<std::net::IpAddr>().is_err()
}

/// What a site may keep here. Browsers have about the same limits
const COOKIE_MAX: usize = 8 * 1024;
const COOKIES_MAX: usize = 300;

impl CookieJar {
	pub fn new(domains: HashMap<String, HashMap<String, String>>, sink: Arc<dyn CookieSink>) -> Self {
		Self {
			domains,
			sink: Some(sink),
		}
	}

	pub fn header_for(&self, url: &Url) -> Option<String> {
		let host = url.host_str()?;
		let mut pairs = Vec::new();
		for (domain, cookies) in &self.domains {
			if is_of(host, domain) {
				for (name, value) in cookies {
					pairs.push(format!("{name}={value}"));
				}
			}
		}
		if pairs.is_empty() { None } else { Some(pairs.join("; ")) }
	}

	pub fn store(&mut self, url: &Url, set_cookie: &str) {
		let mut parts = set_cookie.split(';');
		let Some(pair) = parts.next() else { return };
		let Some((name, value)) = pair.split_once('=') else { return };
		let (name, value) = (name.trim(), value.trim());
		if name.is_empty() || name.len() + value.len() > COOKIE_MAX {
			return;
		}
		let mut domain = url.host_str().unwrap_or_default().to_string();
		let mut expired = false;
		for attr in parts {
			let attr = attr.trim();
			let Some((k, v)) = attr.split_once('=') else { continue };
			match k.trim().to_ascii_lowercase().as_str() {
				"domain" => {
					let wanted = v.trim().trim_start_matches('.').to_ascii_lowercase();
					// A site speaks for itself and what it's a part of, not for others: what it says for "com" would be sent
					// to everybody, and in the name of another site it could sign you in as somebody else
					if !is_of(&domain, &wanted) {
						return;
					}
					if wanted.contains('.') {
						domain = wanted;
					}
				}
				"max-age" if v.trim().parse::<i64>().map(|s| s <= 0).unwrap_or(false) => {
					expired = true;
				}
				_ => {}
			}
		}
		let entry = self.domains.entry(domain.clone()).or_default();
		if expired {
			if entry.remove(name).is_some()
				&& let Some(sink) = &self.sink
			{
				sink.set(&domain, name, None);
			}
		} else if entry.len() < COOKIES_MAX || entry.contains_key(name) {
			entry.insert(name.to_string(), value.to_string());
			if let Some(sink) = &self.sink {
				sink.set(&domain, name, Some(value));
			}
		}
	}
}

// wasmi host params have no u8, so the 0..=8 check on method lives in the function body
pub fn init(ctx: &mut impl Ctx, method: i32) -> FFIResult {
	let method = match method {
		0 => HttpMethod::Get,
		1 => HttpMethod::Post,
		2 => HttpMethod::Put,
		3 => HttpMethod::Head,
		4 => HttpMethod::Delete,
		5 => HttpMethod::Patch,
		6 => HttpMethod::Options,
		7 => HttpMethod::Connect,
		8 => HttpMethod::Trace,
		_ => return Result::InvalidMethod.into(),
	};
	ctx.host()
		.store
		.store(StoreItem::Request(Box::new(NetRequest::new(method))))
}

/// The failure surface of perform, mapped to send's FFI error codes
#[derive(Debug)]
pub(crate) enum SendFailure {
	InvalidUrl,
	Request,
	BodyTooLarge,
}

/// Send a request: back off and retry on 429/5xx, resend once without the injected browser
/// header suite when DRF answers its browsable-API page, and put response Set-Cookie into the jar.
/// Any HTTP response (including non-2xx) is written back to request.response; only
/// network-layer failures are errors.
pub(crate) fn perform(
	net: &mut crate::runtime::env::NetState,
	request: &mut NetRequest,
	timeout: Duration,
	body_max: u64,
) -> std::result::Result<(), SendFailure> {
	let Some(url) = request.url.clone() else {
		return Err(SendFailure::InvalidUrl);
	};
	let Ok(client) = net.client(&url) else {
		return Err(SendFailure::Request);
	};

	net.rate.acquire();

	if !request.headers.contains_key(USER_AGENT)
		&& let Ok(value) = HeaderValue::from_str(&net.user_agent)
	{
		request.headers.insert(USER_AGENT, value);
	}
	if !request.headers.contains_key(ACCEPT_LANGUAGE)
		&& !net.accept_language.is_empty()
		&& let Ok(value) = HeaderValue::from_str(&net.accept_language)
	{
		request.headers.insert(ACCEPT_LANGUAGE, value);
	}
	// The injected subset is remembered by name so a DRF browsable-API answer can be retried
	// without exactly these — a same-named header the source declared was never inserted
	// here and must survive the strip
	let mut injected_suite: Vec<HeaderName> = Vec::new();
	for &(name, value) in crate::traits::BROWSER_HEADERS {
		if !request.headers.contains_key(name) {
			let name = HeaderName::from_static(name);
			request.headers.insert(name.clone(), HeaderValue::from_static(value));
			injected_suite.push(name);
		}
	}
	// Aligned with Aidoku: jar cookies are spliced ahead of the source's own Cookie header, not dropped when the source sets one
	if let Some(jar_header) = net.jar.header_for(&url) {
		let merged = match request.headers.get(COOKIE).and_then(|v| v.to_str().ok()) {
			Some(existing) if !existing.is_empty() => format!("{jar_header}; {existing}"),
			_ => jar_header,
		};
		if let Ok(value) = HeaderValue::from_str(&merged) {
			request.headers.insert(COOKIE, value);
		}
	}

	let mut attempt = 0;
	let mut suite_stripped = false;
	loop {
		if stopped() {
			return Err(SendFailure::Request);
		}
		attempt += 1;
		let mut builder = client
			.request(request.method.into(), url.as_str())
			.headers(request.headers.clone())
			.timeout(timeout);
		// Retries must carry the body too: take would make the second attempt lose the POST payload
		if let Some(body) = request.body.clone() {
			builder = builder.body(body);
		}
		let response = match builder.send() {
			Ok(response) => response,
			Err(error) => {
				if let Some(refused) = crate::reach::refused(&error) {
					net.refused = Some(refused);
				}
				return Err(SendFailure::Request);
			}
		};
		let status = response.status();
		let retry_after = response
			.headers()
			.get(reqwest::header::RETRY_AFTER)
			.and_then(|v| v.to_str().ok())
			.and_then(|s| s.parse::<u64>().ok());
		if (status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error()) && attempt < MAX_ATTEMPTS {
			let wait = retry_after
				.map(Duration::from_secs)
				.unwrap_or_else(|| Duration::from_secs(1 << (attempt - 1)));
			sleep(wait);
			continue;
		}

		let url = response.url().clone();
		let headers = response.headers().clone();
		let (bytes, held) = match read_body_capped(response, body_max) {
			Ok(read) => read,
			Err(BodyRead::TooLarge) => return Err(SendFailure::BodyTooLarge),
			Err(BodyRead::Request) => return Err(SendFailure::Request),
		};

		for value in headers.get_all(SET_COOKIE).iter().filter_map(|v| v.to_str().ok()) {
			net.jar.store(&url, value);
		}
		// DRF negotiates on Accept and answers the suite's document-class Accept with its
		// browsable-API HTML shell; AidokuRunner injects nothing and gets JSON. Resend once
		// without the injected headers — a second DRF page is returned as is
		if !suite_stripped
			&& !injected_suite.is_empty()
			&& crate::traits::is_drf_browsable_page(status, &headers, &bytes)
		{
			for name in &injected_suite {
				request.headers.remove(name);
			}
			suite_stripped = true;
			attempt = 0;
			continue;
		}
		request.response = Some(NetResponse {
			url,
			status,
			headers,
			data: bytes,
			held,
		});
		return Ok(());
	}
}

enum BodyRead {
	TooLarge,
	Request,
}

/// Bounded response-body read: when the header-declared length exceeds the cap, fail fast;
/// for compressed responses the header length is the compressed size (or even absent) and
/// what lands in memory is decoded bytes, so cutting off by streaming accumulation is the
/// real defense. max = 0 means unlimited
fn read_body_capped(mut response: reqwest::blocking::Response, max: u64) -> std::result::Result<(Vec<u8>, Held), BodyRead> {
	if max > 0
		&& let Some(len) = response.content_length()
		&& len > max
	{
		return Err(BodyRead::TooLarge);
	}
	let mut out = Vec::new();
	let mut buf = [0u8; 64 * 1024];
	loop {
		match response.read(&mut buf) {
			Ok(0) => break,
			Ok(n) => {
				if (max > 0 && out.len() as u64 + n as u64 > max) || !room(out.len() + n) {
					return Err(BodyRead::TooLarge);
				}
				if stopped() {
					return Err(BodyRead::Request);
				}
				out.extend_from_slice(&buf[..n]);
			}
			Err(_) => return Err(BodyRead::Request),
		}
	}
	let held = Held::take(out.len()).ok_or(BodyRead::TooLarge)?;
	Ok((out, held))
}

fn common_send(ctx: &mut impl Ctx, rid: Rid) -> FFIResult {
	let data = ctx.host();
	let Some(request) = data.store.get_mut(rid).and_then(|item| item.as_request()) else {
		return Result::InvalidDescriptor.into();
	};
	let timeout = request
		.timeout
		// it can be anything a number can be, "not a number" too
		.map(|t| Duration::from_secs_f64(t.max(0.0).min(data.limits.net_timeout_max.as_secs_f64())))
		.unwrap_or(data.limits.net_timeout_default);
	let result = perform(&mut data.net, request, timeout, data.limits.net_body_max);
	if let Err(SendFailure::BodyTooLarge) = &result {
		data.log(&format!(
			"response body exceeds the {} byte net_body_max limit",
			data.limits.net_body_max
		));
	}
	match result {
		Ok(()) => Result::Success.into(),
		Err(SendFailure::InvalidUrl) => Result::InvalidUrl.into(),
		// The ABI has no dedicated "body over cap" code, so the source only gets RequestError; the cap and the reason go into the source log above
		Err(SendFailure::Request | SendFailure::BodyTooLarge) => Result::RequestError.into(),
	}
}

pub fn send(ctx: &mut impl Ctx, rid: Rid) -> FFIResult {
	common_send(ctx, rid)
}

pub fn send_all(ctx: &mut impl Ctx, rid_ptr: Ptr, len: u32) -> FFIResult {
	let Ok(rids) = ctx.read_i32s(rid_ptr, len) else {
		return Result::InvalidDescriptor.into();
	};
	let mut errors = Vec::new();
	let mut was_error = false;
	for rid in rids {
		let result = common_send(ctx, rid);
		if result != Into::<i32>::into(Result::Success) {
			was_error = true;
		}
		errors.push(result);
	}
	if ctx.write_i32s(rid_ptr, &errors).is_err() {
		Result::FailedMemoryWrite.into()
	} else if was_error {
		Result::RequestError.into()
	} else {
		Result::Success.into()
	}
}

pub fn set_url(ctx: &mut impl Ctx, rid: Rid, ptr: Ptr, len: u32) -> FFIResult {
	let Ok(string) = ctx.read_string(ptr, len) else {
		return Result::InvalidString.into();
	};
	let Ok(url) = Url::parse(&string) else {
		return Result::InvalidUrl.into();
	};
	let Some(request) = ctx.host().store.get_mut(rid).and_then(|item| item.as_request()) else {
		return Result::InvalidDescriptor.into();
	};
	request.url = Some(url);
	Result::Success.into()
}

pub fn set_header(
	ctx: &mut impl Ctx,
	rid: Rid,
	key_ptr: Ptr,
	key_len: u32,
	val_ptr: Ptr,
	val_len: u32,
) -> FFIResult {
	let Ok(key) = ctx.read_string(key_ptr, key_len) else {
		return Result::InvalidString.into();
	};
	let Ok(val) = ctx.read_string(val_ptr, val_len) else {
		return Result::InvalidString.into();
	};
	let Ok(name) = HeaderName::from_str(&key) else {
		return Result::InvalidString.into();
	};
	let Ok(value) = HeaderValue::from_str(&val) else {
		return Result::InvalidString.into();
	};
	let Some(request) = ctx.host().store.get_mut(rid).and_then(|item| item.as_request()) else {
		return Result::InvalidDescriptor.into();
	};
	request.headers.insert(name, value);
	Result::Success.into()
}

pub fn set_body(ctx: &mut impl Ctx, rid: Rid, ptr: Ptr, len: u32) -> FFIResult {
	let Ok(body) = ctx.read_bytes(ptr, len) else {
		return Result::InvalidString.into();
	};
	let Some(request) = ctx.host().store.get_mut(rid).and_then(|item| item.as_request()) else {
		return Result::InvalidDescriptor.into();
	};
	// what it had before is given back first
	request.body = None;
	request.held = None;
	let Some(held) = Held::take(body.len()) else {
		return Result::RequestError.into();
	};
	request.body = Some(body);
	request.held = Some(held);
	Result::Success.into()
}

pub fn set_timeout(ctx: &mut impl Ctx, rid: Rid, value: f64) -> FFIResult {
	let Some(request) = ctx.host().store.get_mut(rid).and_then(|item| item.as_request()) else {
		return Result::InvalidDescriptor.into();
	};
	request.timeout = Some(value);
	Result::Success.into()
}

fn with_response<T>(
	ctx: &mut impl Ctx,
	rid: Rid,
	missing: Result,
	f: impl FnOnce(&NetResponse) -> T,
) -> std::result::Result<T, i32> {
	let Some(request) = ctx.host().store.get_mut(rid).and_then(|item| item.as_request()) else {
		return Err(Result::InvalidDescriptor.into());
	};
	let Some(response) = request.response.as_ref() else {
		return Err(missing.into());
	};
	Ok(f(response))
}

pub fn data_len(ctx: &mut impl Ctx, rid: Rid) -> FFIResult {
	match with_response(ctx, rid, Result::MissingResponse, |r| r.data.len() as i32) {
		Ok(v) => v,
		Err(e) => e,
	}
}

pub fn read_data(ctx: &mut impl Ctx, rid: Rid, buffer: Ptr, size: u32) -> FFIResult {
	let data = match with_response(ctx, rid, Result::MissingResponse, |r| r.data.clone()) {
		Ok(d) => d,
		Err(e) => return e,
	};
	if size as usize > data.len() {
		return Result::FailedMemoryWrite.into();
	}
	if ctx.write_buffer(buffer, &data[..size as usize]).is_err() {
		Result::FailedMemoryWrite.into()
	} else {
		Result::Success.into()
	}
}

pub fn get_image(ctx: &mut impl Ctx, rid: Rid) -> FFIResult {
	let data = match with_response(ctx, rid, Result::MissingResponse, |r| r.data.clone()) {
		Ok(d) => d,
		Err(e) => return e,
	};
	let Some(rgba) = crate::pictures::decode(&data).map(|image| image.into_rgba8()) else {
		return Result::NotAnImage.into();
	};
	let (width, height) = rgba.dimensions();
	let image = ImageData::from_rgba8(rgba.into_raw(), width, height);
	ctx.host().store.store(StoreItem::ImageData(image))
}

pub fn get_status_code(ctx: &mut impl Ctx, rid: Rid) -> FFIResult {
	match with_response(ctx, rid, Result::MissingResponse, |r| r.status.as_u16() as i32) {
		Ok(v) => v,
		Err(e) => e,
	}
}

pub fn get_url(ctx: &mut impl Ctx, rid: Rid) -> FFIResult {
	let url = match with_response(ctx, rid, Result::MissingResponse, |r| r.url.as_str().to_string()) {
		Ok(u) => u,
		Err(e) => return e,
	};
	ctx.host().store.store(StoreItem::String(url))
}

pub fn get_header(ctx: &mut impl Ctx, rid: Rid, key_ptr: Ptr, key_len: u32) -> FFIResult {
	let Ok(key) = ctx.read_string(key_ptr, key_len) else {
		return Result::InvalidString.into();
	};
	let Ok(name) = HeaderName::from_str(&key) else {
		return Result::InvalidString.into();
	};
	let value = match with_response(ctx, rid, Result::MissingResponse, |r| {
		r.headers
			.get_all(&name)
			.iter()
			.filter_map(|v| String::from_utf8(v.as_bytes().to_vec()).ok())
			.collect::<Vec<_>>()
			.join(", ")
	}) {
		Ok(v) => v,
		Err(e) => return e,
	};
	if value.is_empty() {
		return Result::MissingData.into();
	}
	ctx.host().store.store(StoreItem::String(value))
}

pub fn html(ctx: &mut impl Ctx, rid: Rid) -> FFIResult {
	let (text, url) = match with_response(ctx, rid, Result::MissingResponse, |r| {
		(decode_body(&r.headers, &r.data), r.url.as_str().to_string())
	}) {
		Ok(p) => p,
		Err(e) => return e,
	};
	let Some(document) = crate::html_dom::HtmlDocument::parse(&text, Some(&url)) else {
		return Result::MissingData.into();
	};
	ctx.host().store.store(StoreItem::HtmlDocument(document))
}

/// Decode by the response body's charset: BOM → declared UTF-16 → strict UTF-8
/// validation → Content-Type charset → `<meta charset>` sniff → UTF-8 lossy. If decoding
/// produced replacement characters and the document declares another charset, re-decode
/// the original bytes once.
///
/// The strict UTF-8 check outranks a declared single-byte charset on purpose: servers
/// frequently serve UTF-8 pages with a lying label such as `iso-8859-1`, and decoding
/// UTF-8 bytes as windows-1252 produces classic mojibake (e.g. "第1話" -> "ç¬¬1è©±").
/// A full-document UTF-8 validation is a much stronger signal than the header, and the
/// Aidoku host decodes bodies as UTF-8 outright (WasmNet.swift). Genuinely non-UTF-8
/// pages (GBK/Big5) fail the validation and follow the declared/sniffed charset as
/// before.
fn decode_body(headers: &HeaderMap, data: &[u8]) -> String {
	let encoding = detect_encoding(headers, data);
	let (text, _, _) = encoding.decode(data);
	let text = text.into_owned();
	if !text.contains('\u{FFFD}') {
		return text;
	}
	// Decoding replaced bytes: the document may declare its real charset past the sniff
	// window. ASCII-compatible encodings keep the <meta> tag itself readable, so the
	// declaration can be recovered from the decoded text; re-decode the raw bytes once.
	let head = &text[..text.floor_char_boundary(8192)];
	if let Some(enc) = charset_label_in(head).filter(|enc| *enc != encoding) {
		let (retry, _, _) = enc.decode(data);
		return retry.into_owned();
	}
	text
}

fn detect_encoding(headers: &HeaderMap, data: &[u8]) -> &'static encoding_rs::Encoding {
	if data.starts_with(&[0xEF, 0xBB, 0xBF]) {
		return encoding_rs::UTF_8;
	}
	if data.starts_with(&[0xFF, 0xFE]) {
		return encoding_rs::UTF_16LE;
	}
	if data.starts_with(&[0xFE, 0xFF]) {
		return encoding_rs::UTF_16BE;
	}

	let declared = headers
		.get(CONTENT_TYPE)
		.and_then(|v| v.to_str().ok())
		.and_then(charset_from_content_type)
		.and_then(|label| encoding_rs::Encoding::for_label(label.as_bytes()));

	// A declared UTF-16 encoding is authoritative even without a BOM: its bytes can
	// otherwise pass the UTF-8 validation below (pure-ASCII UTF-16LE is full of NULs,
	// which are legal UTF-8).
	if let Some(enc) = declared
		&& (enc == encoding_rs::UTF_16LE || enc == encoding_rs::UTF_16BE)
	{
		return enc;
	}

	if std::str::from_utf8(data).is_ok() {
		return encoding_rs::UTF_8;
	}

	if let Some(enc) = declared {
		return enc;
	}
	meta_charset(data).unwrap_or(encoding_rs::UTF_8)
}

fn charset_from_content_type(value: &str) -> Option<&str> {
	for part in value.split(';') {
		let part = part.trim();
		if let Some((key, val)) = part.split_once('=')
			&& key.trim().eq_ignore_ascii_case("charset")
		{
			let val = val.trim().trim_matches(['"', '\'']);
			if !val.is_empty() {
				return Some(val);
			}
		}
	}
	None
}

/// Sniff `<meta charset>` / `<meta http-equiv=content-type>` from the document's first 1024 bytes
fn meta_charset(data: &[u8]) -> Option<&'static encoding_rs::Encoding> {
	let head: String = data[..data.len().min(1024)].iter().map(|&b| char::from(b)).collect();
	charset_label_in(&head)
}

/// Find a `charset` label in an ASCII-compatible text head
fn charset_label_in(head: &str) -> Option<&'static encoding_rs::Encoding> {
	let idx = head.to_ascii_lowercase().find("charset")?;
	let after = head[idx + "charset".len()..].trim_start();
	let after = after.strip_prefix('=')?.trim_start();
	let label = if let Some(rest) = after.strip_prefix('"') {
		rest.split('"').next()?
	} else if let Some(rest) = after.strip_prefix('\'') {
		rest.split('\'').next()?
	} else {
		let end = after
			.find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.'))
			.unwrap_or(after.len());
		&after[..end]
	};
	if label.is_empty() {
		return None;
	}
	encoding_rs::Encoding::for_label(label.as_bytes())
}

pub fn set_rate_limit(ctx: &mut impl Ctx, permits: i32, period: i32, unit: i32) {
	ctx.host().net.rate.set_rate(permits, period, unit);
}

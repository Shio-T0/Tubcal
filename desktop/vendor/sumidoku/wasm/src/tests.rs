//! What a page, a picture or a site may try on the device that reads it. What a whole source may try is tested by hand with
//! small programs (`vendor/README.md`).

use crate::html_dom::{HtmlDocument, HtmlElementList, QueryRoot, clean_html_text, read_html, select_str};
use crate::imports::CookieJar;
use crate::nesting::selector_too_deep;
use crate::reach::{Reach, Refused, public, refused};
use crate::runtime::held::{self, Held};
use crate::{CookieSink, pictures};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use url::Url;

fn url(text: &str) -> Url {
	Url::parse(text).unwrap()
}

/// On a thread like a source's
fn on_a_stack<T: Send + 'static>(what: impl FnOnce() -> T + Send + 'static) -> T {
	std::thread::Builder::new().stack_size(64 << 20).spawn(what).unwrap().join().unwrap()
}

#[test]
fn only_the_open_internet_is_public() {
	for ip in [
		"127.0.0.1", "10.0.0.1", "172.16.0.1", "172.31.255.255", "192.168.1.1", "169.254.169.254", "100.64.0.1", "0.0.0.0",
		"224.0.0.1", "255.255.255.255", "192.0.0.1", "::", "::1", "fe80::1", "fc00::1", "fd12::1", "ff02::1", "::ffff:127.0.0.1",
		"::ffff:192.168.0.1", "64:ff9b::127.0.0.1", "64:ff9b::a00:1", "2002:7f00:1::", "2001::1", "2001:db8::1", "::7f00:1",
	] {
		assert!(!public(ip.parse().unwrap()), "{ip}");
	}
	for ip in ["1.1.1.1", "172.32.0.1", "172.15.0.1", "100.63.0.1", "100.128.0.1", "192.1.2.254", "2606:4700::1111", "2a00:1450::1", "64:ff9b::101:101"] {
		assert!(public(ip.parse().unwrap()), "{ip}");
	}
}

#[test]
fn a_typed_host_is_that_host_and_port() {
	let reach = Reach::typed(["http://NAS:25600/komga", "192.168.1.5:8080", "https://home.example/manga/", "[fd00::1]:81", "a name", "pass", ""]);
	for own in ["http://nas:25600/x", "http://nas.:25600/", "http://192.168.1.5:8080/", "https://home.example/", "http://home.example/", "http://[fd00::1]:81/"] {
		assert!(reach.has(&url(own)), "{own}");
		assert_eq!(reach.check(&url(own)), Ok(()));
	}
	for other in ["http://nas/", "http://nas:25601/", "http://192.168.1.5/", "http://192.168.1.6:8080/", "https://home.example:8443/", "http://pass/", "http://xnas:25600/"] {
		assert!(!reach.has(&url(other)), "{other}");
	}
	assert_eq!(reach.check(&url("http://192.168.1.6:8080/")), Err(Refused("192.168.1.6".into())));
	// kept as words, and the same when they're read again
	let words = reach.words();
	assert_eq!(Reach::typed(words.iter().map(String::as_str)), reach);
	assert!(Reach::typed(["hunter2", "my name", "file:///etc", "ftp://nas/"]).is_empty());
}

#[test]
fn a_name_for_your_own_network_is_refused_when_its_looked_up() {
	let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
	let find = |reach: &Reach, name: &str| {
		use reqwest::dns::Resolve;
		let (names, _) = reach.own_doors();
		runtime.block_on(names.resolve(name.parse().unwrap())).map(|found| found.count())
	};
	// "localhost" stands for any name that turns out to be here; the check before knows this one by its name
	let no = find(&Reach::default(), "localhost").err().unwrap();
	assert!(no.downcast_ref::<Refused>().is_some());
	assert_eq!(refused(&*no), Some(Refused("localhost".into())));
	assert!(find(&Reach::typed(["localhost:80"]), "localhost").unwrap() > 0);
}

#[derive(Default)]
struct Written(Mutex<Vec<(String, String, Option<String>)>>);

impl CookieSink for Written {
	fn set(&self, domain: &str, name: &str, value: Option<&str>) {
		self.0.lock().unwrap().push((domain.into(), name.into(), value.map(Into::into)));
	}
}

#[test]
fn a_site_speaks_only_for_itself_in_its_cookies() {
	let sink = Arc::new(Written::default());
	let mut jar = CookieJar::new(HashMap::new(), sink.clone());
	let site = url("https://www.reader.example/x");
	jar.store(&site, "a=1; Path=/");
	jar.store(&site, "b=2; Domain=.reader.example");
	// nobody has all of "example": it stays the site's own
	jar.store(&site, "c=3; Domain=example");
	jar.store(&site, "evil=1; Domain=bank.example");
	jar.store(&site, "evil=1; Domain=ader.example");
	jar.store(&site, "evil=1; Domain=");
	jar.store(&url("http://1.2.3.4/"), "evil=1; Domain=3.4");
	let of = |jar: &CookieJar, to: &str| {
		let mut all: Vec<String> = jar.header_for(&url(to)).unwrap_or_default().split("; ").map(Into::into).collect();
		all.sort();
		all.join("; ")
	};
	assert_eq!(of(&jar, "https://www.reader.example/"), "a=1; b=2; c=3");
	assert_eq!(of(&jar, "https://img.reader.example/"), "b=2");
	for to in ["https://bank.example/", "https://other.example/", "https://xreader.example/", "http://9.9.3.4/"] {
		assert_eq!(of(&jar, to), "", "{to}");
	}
	jar.store(&site, "a=gone; Max-Age=0");
	assert_eq!(of(&jar, "https://www.reader.example/"), "b=2; c=3");
	// neither one that's too long nor any number of them
	jar.store(&site, &format!("long={}", "x".repeat(9000)));
	for i in 0..1000 {
		jar.store(&site, &format!("n{i}=1"));
	}
	assert!(of(&jar, "https://www.reader.example/").len() < 4000);
	assert!(sink.0.lock().unwrap().iter().all(|(_, name, _)| name != "evil"));
}

fn count(page: &str, selector: &str) -> Result<usize, ()> {
	let page = HtmlDocument::parse(page, None).ok_or(())?;
	select_str(QueryRoot::Document(&page), selector).map(|HtmlElementList(found)| found.len())
}

/// Reading it tag by tag gives what scraper reads in one go
#[test]
fn pages_are_read_the_same() {
	for page in [
		"", "words", "<p>one<p>two", "<!doctype html><html lang=en><head><title>a > b</title></head><body class='x y'>é日本<br>ü</body></html>",
		"<script>if (a > b) { x('<p>') }</script><style>a>b{}</style><textarea><p></textarea>", "<!-- > <p> --><p title='a>b'>c</p>",
		"<table><tr><td>1<td>2<p>x</table>out", "<b><i>mis</b>nested</i>", "<svg><path d='M0 0'/></svg><math><mi>x</mi></math>", "a &gt; b &amp; &notit; &#x1F600;",
		"<p", "<p title=\"never closed", "\u{0}<a\u{0}b>", "<template><p>in</p></template>\r\n<pre>\n\nx</pre>", "<select><option>1<option>2</select>",
	] {
		assert_eq!(read_html(page, false).unwrap().0.html(), scraper::Html::parse_document(page).html(), "{page}");
		assert_eq!(read_html(page, true).unwrap().0.html(), scraper::Html::parse_fragment(page).html(), "{page}");
	}
}

/// A few hundred kilobytes that would take gigabytes, or minutes
#[test]
fn a_hostile_page_has_an_end() {
	let pages = [
		("deep", format!("{}x", "<div>".repeat(10_000))),
		("copies", format!("{}{}", (0..3000).map(|i| format!("<b x={i}>")).collect::<String>(), "<p>x".repeat(3000))),
		("mended", format!("{}{}", "<a><b><i><nobr>".repeat(3000), "<div></a></b>".repeat(3000))),
		("attributes", format!("<p {}>", (0..40_000).map(|i| format!("a{i} ")).collect::<String>())),
	];
	let all: Vec<_> = pages
		.into_iter()
		.map(|(name, page)| {
			std::thread::Builder::new()
				.stack_size(64 << 20)
				.spawn(move || {
					let from = Instant::now();
					let found = count(&page, "div p, b").is_ok();
					let words = clean_html_text(&page).len();
					println!("{name}: {} KB, read: {found}, {words} letters, {:?}", page.len() / 1024, from.elapsed());
					assert!(held::room(held::MAX - 4096), "{name}: all given back");
				})
				.unwrap()
		})
		.collect();
	all.into_iter().for_each(|one| one.join().unwrap());
}

#[test]
fn selectors_have_a_depth() {
	on_a_stack(|| {
		let page = "<div><p class=a>1</p><p>2 <b>x</b></p><ul><li>1<li>2<li>3</ul></div>";
		for (selector, found) in [
			("p", 2), ("p:has(b)", 1), ("p:contains(1)", 1), ("div > p.a, li", 4), ("li:nth-child(2)", 1), ("p:not(:has(b)):not(.b)", 1),
			("div:has(p:not(.a))", 1), ("li:gt(0)", 2), ("p[class=a] + p", 1),
		] {
			assert_eq!(count(page, selector), Ok(found), "{selector}");
		}
		for deep in [
			format!("{}b{}", "p:not(".repeat(2000), ")".repeat(2000)),
			format!("{}b{}", ":has(".repeat(2000), ")".repeat(2000)),
			format!("{}b{}", ":is(".repeat(1300), ")".repeat(1300)),
			format!("p{}", "[".repeat(3000)),
			format!("p{}", " > p".repeat(100_000)),
		] {
			assert!(count(page, &deep).is_err());
		}
		// the most that's let through
		let most = format!("{}b{}", ":not(".repeat(24), ")".repeat(24));
		assert!(!selector_too_deep(&most));
		let _ = count(page, &most);
		let _ = count(page, &format!("p:contains(1){}", " > p:contains(1)".repeat(500)));
		let _ = count(page, &"p ".repeat(4000));
	});
}

#[test]
fn a_picture_says_its_size_before_its_read() {
	let mut png = Vec::new();
	image::DynamicImage::new_rgba8(3, 2).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
	assert_eq!(pictures::decode(&png).map(|p| (p.width(), p.height())), Some((3, 2)));
	// the same with another size written into it: 60000 × 60000 would be 14 GB
	let mut large = png.clone();
	large[16..20].copy_from_slice(&60_000u32.to_be_bytes());
	large[20..24].copy_from_slice(&60_000u32.to_be_bytes());
	let from = Instant::now();
	assert!(pictures::decode(&large).is_none());
	// a GIF and a BMP that say the same
	assert!(pictures::decode(b"GIF89a\xff\xff\xff\xff\x00\x00\x00,\x00\x00\x00\x00\xff\xff\xff\xff\x00\x02\x02\x44\x01\x00;").is_none());
	let mut bmp = Vec::new();
	image::DynamicImage::new_rgb8(3, 2).write_to(&mut std::io::Cursor::new(&mut bmp), image::ImageFormat::Bmp).unwrap();
	assert!(pictures::decode(&bmp).is_some());
	bmp[18..22].copy_from_slice(&50_000u32.to_le_bytes());
	bmp[22..26].copy_from_slice(&50_000u32.to_le_bytes());
	assert!(pictures::decode(&bmp).is_none());
	assert!(from.elapsed().as_secs() < 2);
	// others than the web's aren't read at all
	let mut tiff = Vec::new();
	image::DynamicImage::new_rgb8(3, 2).write_to(&mut std::io::Cursor::new(&mut tiff), image::ImageFormat::Tiff).unwrap_or_default();
	assert!(pictures::decode(&tiff).is_none());
	for odd in [&b""[..], b"GIF8", b"\x89PNG\r\n\x1a\n", b"<svg/>", b"RIFF\0\0\0\0WEBP"] {
		assert!(pictures::decode(odd).is_none());
	}
}

#[test]
fn whats_held_is_given_back() {
	let one = Held::take(held::MAX - 1000).unwrap();
	assert!(Held::take(1001).is_none());
	assert!(!held::room(1001));
	drop(one);
	let mut some = Held::take(10).unwrap();
	assert!(some.grow(1 << 20));
	assert!(!some.grow(held::MAX));
	assert!(!some.grow(usize::MAX));
	drop(some);
	assert!(held::room(held::MAX));
}

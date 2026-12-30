//! What a comic file, a name or a list may try. The rest of the server is tested through the room (`modules/read`).

use crate::download::sanitize;
use crate::internal::local::ZipCache;
use crate::internal::local::{comic_info, epub};
use crate::source::read_capped;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Instant;
use zip::write::SimpleFileOptions;

/// A file that's gone with this
struct Kept(PathBuf);

impl Drop for Kept {
	fn drop(&mut self) {
		let _ = std::fs::remove_file(&self.0);
	}
}

fn zip<'a>(name: &str, files: impl IntoIterator<Item = (&'a str, &'a [u8])>) -> Kept {
	let path = std::env::temp_dir().join(format!("tubcal-sumidoku-{}-{name}", std::process::id()));
	let mut out = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
	for (name, bytes) in files {
		out.start_file(name, SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated)).unwrap();
		out.write_all(bytes).unwrap();
	}
	out.finish().unwrap();
	Kept(path)
}

#[test]
fn what_comes_out_of_a_zip_has_a_limit() {
	let zeros = vec![0; 3 << 20];
	let file = zip("bomb.cbz", [("a.png", &zeros[..]), ("b.png", b"small")]);
	assert!(std::fs::metadata(&file.0).unwrap().len() < 10_000);
	let cache = ZipCache::new();
	assert_eq!(cache.read_entry(&file.0, "a.png", 3 << 20).unwrap().len(), 3 << 20);
	assert!(cache.read_entry(&file.0, "a.png", (3 << 20) - 1).is_err());
	assert_eq!(cache.read_entry(&file.0, "b.png", 100).unwrap(), b"small");
	// one that says it's small, and isn't
	assert!(read_capped(std::io::repeat(1), 10, 1 << 20).is_err());
	// one that says it's huge takes nothing before it's read
	assert_eq!(read_capped(&b"abc"[..], u64::MAX / 2, u64::MAX - 1).unwrap(), b"abc");
}

#[test]
fn names_are_names_of_files_everywhere() {
	assert_eq!(sanitize("Chapter 12: The  Heart?"), "Chapter 12 The Heart");
	assert_eq!(sanitize("../../etc/passwd"), "etcpasswd");
	assert_eq!(sanitize("..\\..\\x"), "x");
	for (name, kept) in [("", "_"), ("...", "_"), ("/", "_"), ("con", "_con"), ("NUL.txt", "_NUL.txt"), ("com1", "_com1"), ("LPT9 .a", "_LPT9 .a"), ("console", "console"), ("com10", "com10"), ("a\0b\n", "ab")] {
		assert_eq!(sanitize(name), kept, "{name:?}");
	}
	let long = sanitize(&"日本語".repeat(100));
	assert!(long.len() <= 200 && long.starts_with("日本語"));
}

const CONTAINER: &[u8] = br#"<container><rootfiles><rootfile full-path="OPS/package.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#;

fn book(name: &str, pages: usize, spine: usize, page: impl Fn(usize) -> String) -> Kept {
	let items: String = (0..pages).map(|i| format!(r#"<item id="p{i}" href="t/{i}.xhtml" media-type="application/xhtml+xml"/><item id="i{i}" href="i/{i}.jpg" media-type="image/jpeg"/>"#)).collect();
	let refs: String = (0..spine).map(|i| format!(r#"<itemref idref="p{}"/>"#, i % pages)).collect();
	let opf = format!("<package><metadata/><manifest>{items}</manifest><spine>{refs}</spine></package>");
	let words: Vec<(String, String)> = (0..pages).map(|i| (format!("OPS/t/{i}.xhtml"), page(i))).collect();
	let pictures: Vec<String> = (0..pages).map(|i| format!("OPS/i/{i}.jpg")).collect();
	let mut files: Vec<(&str, &[u8])> = vec![("mimetype", b"application/epub+zip"), ("META-INF/container.xml", CONTAINER), ("OPS/package.opf", opf.as_bytes())];
	files.extend(words.iter().map(|(name, words)| (name.as_str(), words.as_bytes())));
	files.extend(pictures.iter().map(|name| (name.as_str(), &b"x"[..])));
	zip(name, files)
}

fn pages(path: &Path) -> Vec<String> {
	epub::divina_pages(&ZipCache::new(), path)
}

#[test]
fn an_epub_of_pictures_is_read_in_order() {
	let one = |i: usize| format!(r#"<html><body><img src="../i/{i}.jpg" alt=""/></body></html>"#);
	let mut order: Vec<String> = (0..12).map(|i| format!("OPS/i/{i}.jpg")).collect();
	assert_eq!(pages(&book("fine.epub", 12, 12, one).0), order);
	// the same through an SVG, with the address written another way, and shown twice on its page
	let svg = |i: usize| format!(r#"<html><body><svg><image xlink:href="..%2Fi/{i}.jpg"/></svg><img src="../i/{i}.jpg"/></body></html>"#);
	assert_eq!(pages(&book("svg.epub", 12, 12, svg).0), order);
	order.truncate(3);
	assert_eq!(pages(&book("part.epub", 12, 3, one).0), order);
	// a book of words has no pages, and neither has one with a picture that isn't there
	assert!(pages(&book("words.epub", 3, 3, |i| format!("<html><body><p>Once upon a time, long ago</p><img src=\"../i/{i}.jpg\"/></body></html>")).0).is_empty());
	assert!(pages(&book("away.epub", 3, 3, |i| format!("<html><body><img src=\"../i/{}.jpg\"/></body></html>", i + 1)).0).is_empty());
	assert!(pages(&book("up.epub", 1, 1, |_| r#"<html><body><img src="../../../../etc/passwd"/></body></html>"#.into()).0).is_empty());
}

#[test]
fn an_epub_made_to_take_for_ever_doesnt() {
	let from = Instant::now();
	let one = |i: usize| format!(r#"<html><body><img src="../i/{i}.jpg"/></body></html>"#);
	assert_eq!(pages(&book("many.epub", 10_000, 10_000, one).0).len(), 10_000);
	println!("10,000 pages: {:?}", from.elapsed());
	// the same page over and over, a page with any number of pictures, a tag with any number of attributes
	assert!(pages(&book("again.epub", 2, 200_000, one).0).is_empty());
	let many: String = (0..200_000).map(|i| format!("<img src=\"{i}\"/>")).collect();
	assert!(pages(&book("pictures.epub", 1, 1, |_| format!("<html><body>{many}</body></html>")).0).is_empty());
	let many: String = (0..200_000).map(|i| format!("a{i}=\"\" ")).collect();
	assert_eq!(pages(&book("attributes.epub", 1, 1, |_| format!("<html><body><img {many} src=\"../i/0.jpg\"/></body></html>")).0), ["OPS/i/0.jpg"]);
	let tags: String = (0..300_000).map(|i| format!("t{i},")).collect();
	assert_eq!(comic_info::parse(format!("<ComicInfo><Series>S</Series><Tags>{tags}</Tags></ComicInfo>").as_bytes()).unwrap().tags().unwrap().len(), 1000);
	println!("all: {:?}", from.elapsed());
	assert!(from.elapsed().as_secs() < 40);
}

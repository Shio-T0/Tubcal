//! Divina-profile EPUB reading through the same ZipCache as CBZ. Direct image spine items and
//! XHTML/SVG single-image pages resolve in OPF order; every spine page must produce exactly one
//! image, and reflowable text or incomplete packages yield no pages.

use aidoku::Viewer;
use quick_xml::de::from_reader;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::path::Path;

use super::comic_info::{ComicInfo, CreatorNames, normalized_names};
use super::zip_cache::{WORDS_MAX, ZipCache};

/// The words of all the pages together: each only names its picture
const PAGES_MAX: usize = 256 * 1024 * 1024;
const DIVINA_LETTER_COUNT_THRESHOLD: usize = 15;

/// The OPF package document, located through META-INF/container.xml. The metadata fields are not
/// read by the page pipeline; they are parsed so OPF-based metadata mapping reuses this same read.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Package {
	pub metadata: PackageMetadata,
	manifest: Manifest,
	spine: Spine,
	/// Directory of the OPF inside the archive: manifest hrefs are relative to it
	#[serde(skip)]
	opf_dir: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct PackageMetadata {
	// quick-xml's serde matches elements by local name (the prefix is stripped), so dc:title is "title" here
	#[serde(rename = "title")]
	pub title: Vec<String>,
	#[serde(rename = "creator")]
	pub creators: Vec<Creator>,
	#[serde(rename = "description")]
	pub description: Vec<String>,
	#[serde(rename = "subject")]
	pub subjects: Vec<String>,
	#[serde(rename = "meta")]
	metas: Vec<Meta>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Creator {
	#[serde(rename = "@id")]
	id: Option<String>,
	#[serde(rename = "@role")]
	role: Option<String>,
	#[serde(rename = "$text")]
	name: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Meta {
	#[serde(rename = "@property")]
	property: Option<String>,
	#[serde(rename = "@name")]
	name: Option<String>,
	#[serde(rename = "@content")]
	content: Option<String>,
	#[serde(rename = "@refines")]
	refines: Option<String>,
	#[serde(rename = "@scheme")]
	scheme: Option<String>,
	#[serde(rename = "$text")]
	text: String,
}

fn normalize_text(raw: &str) -> String {
	raw.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn non_empty(raw: &str) -> Option<String> {
	let text = normalize_text(raw);
	(!text.is_empty()).then_some(text)
}

fn clean_html(html: &str) -> String {
	aidoku_wasm::clean_html_text(html)
}

fn refined_role(metas: &[Meta], creator: &Creator) -> Option<String> {
	let id = creator.id.as_deref().filter(|id| !id.is_empty())?;
	metas
		.iter()
		.find(|meta| {
			meta.property.as_deref() == Some("role")
				&& meta.scheme.as_deref() == Some("marc:relators")
				&& meta.refines.as_deref().is_some_and(|refines| refines.trim_start_matches('#') == id)
		})
		.and_then(|meta| non_empty(&meta.text))
}

impl PackageMetadata {
	pub fn into_comic_info(self) -> ComicInfo {
		let series = self
			.metas
			.iter()
			.find(|meta| meta.property.as_deref() == Some("belongs-to-collection"))
			.and_then(|meta| non_empty(&meta.text))
			.or_else(|| {
				["calibre:series", "series"].iter().find_map(|name| {
					self.metas
						.iter()
						.find(|meta| meta.name.as_deref() == Some(*name))
						.and_then(|meta| meta.content.as_deref())
						.and_then(non_empty)
				})
			})
			.or_else(|| self.title.first().and_then(|title| non_empty(title)));
		let summary = self
			.description
			.first()
			.map(|description| clean_html(description))
			.filter(|description| !description.is_empty());
		let tag_names = normalized_names(self.subjects.iter().map(|subject| normalize_text(subject)).collect());
		let mut creators = CreatorNames::default();
		for creator in &self.creators {
			let Some(name) = non_empty(&creator.name) else {
				continue;
			};
			let role = creator
				.role
				.as_deref()
				.map(str::trim)
				.filter(|role| !role.is_empty())
				.map(str::to_string)
				.or_else(|| refined_role(&self.metas, creator));
			match role.as_deref() {
				Some("edt" | "trl") => {}
				Some("art" | "ill") => creators.penciller.push(name),
				Some("clr") => creators.colorist.push(name),
				Some("cov") => creators.cover_artist.push(name),
				_ => creators.writer.push(name),
			}
		}
		let (author_names, artist_names) = creators.into_lists();
		ComicInfo {
			series,
			summary,
			tag_names,
			author_names,
			artist_names,
			..ComicInfo::default()
		}
	}
}

impl Package {
	pub fn into_comic_info(self) -> ComicInfo {
		let viewer = match self.spine.page_progression_direction.as_deref() {
			Some("ltr") => Viewer::LeftToRight,
			Some("rtl") => Viewer::RightToLeft,
			_ => Viewer::Unknown,
		};
		ComicInfo {
			viewer,
			..self.metadata.into_comic_info()
		}
	}
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Manifest {
	#[serde(rename = "item")]
	items: Vec<ManifestItem>,
}

#[derive(Debug, Deserialize)]
struct ManifestItem {
	#[serde(rename = "@id")]
	id: String,
	#[serde(rename = "@href")]
	href: String,
	#[serde(rename = "@media-type")]
	media_type: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Spine {
	#[serde(rename = "@page-progression-direction")]
	page_progression_direction: Option<String>,
	#[serde(rename = "itemref")]
	itemrefs: Vec<ItemRef>,
}

#[derive(Debug, Deserialize)]
struct ItemRef {
	#[serde(rename = "@idref")]
	idref: String,
}

#[derive(Debug, Deserialize)]
struct Container {
	rootfiles: Rootfiles,
}

#[derive(Debug, Deserialize)]
struct Rootfiles {
	#[serde(rename = "rootfile")]
	files: Vec<Rootfile>,
}

#[derive(Debug, Deserialize)]
struct Rootfile {
	#[serde(rename = "@full-path")]
	full_path: String,
	#[serde(rename = "@media-type")]
	media_type: Option<String>,
}

impl Package {
	pub fn pages(&self, zip: &ZipCache, path: &Path) -> Vec<String> {
		let entry_names = match zip.entry_names(path) {
			Ok(names) => names,
			Err(e) => {
				tracing::warn!(path = %path.display(), "list EPUB entries failed: {e}");
				return vec![];
			}
		};
		// The first of each name counts, as when they're gone through in order
		let mut by_id: HashMap<&str, &ManifestItem> = HashMap::new();
		let mut by_name: HashMap<String, &ManifestItem> = HashMap::new();
		for item in &self.manifest.items {
			by_id.entry(&item.id).or_insert(item);
			let name = normalize_href(&self.opf_dir, &item.href);
			by_name.entry(name.trim_start_matches('/').to_string()).or_insert(item);
			by_name.entry(name).or_insert(item);
		}
		let spine_paths: HashSet<String> = self
			.spine
			.itemrefs
			.iter()
			.filter_map(|itemref| by_id.get(itemref.idref.as_str()))
			.map(|item| normalize_href(&self.opf_dir, &item.href))
			.flat_map(|name| [name.trim_start_matches('/').to_string(), name])
			.collect();
		let page_count = entry_names.iter().filter(|name| spine_paths.contains(*name)).count();
		let entry_names: HashSet<String> = entry_names.into_iter().collect();

		// Every page of the spine has to be an entry of its own, so one that names the same ones over and over ends here
		if self.spine.itemrefs.len() != page_count {
			return vec![];
		}

		let mut read = 0;
		let mut pages_with_images: Vec<Vec<String>> = vec![];
		for itemref in &self.spine.itemrefs {
			let Some(item) = by_id.get(itemref.idref.as_str()) else {
				return vec![];
			};
			let page_path = normalize_href(&self.opf_dir, &item.href);
			if item.media_type.to_ascii_lowercase().starts_with("image") {
				pages_with_images.push(vec![normalize_zip_path(&page_path)]);
				continue;
			}
			let Ok(bytes) = zip.read_entry(path, &page_path, WORDS_MAX) else {
				pages_with_images.push(vec![]);
				continue;
			};
			read += bytes.len();
			if read > PAGES_MAX {
				return vec![];
			}
			let Ok(content) = String::from_utf8(bytes) else {
				pages_with_images.push(vec![]);
				continue;
			};
			match scan_divina_page(&content, &page_path, DIVINA_LETTER_COUNT_THRESHOLD) {
				Ok(Some(images)) => pages_with_images.push(images),
				Ok(None) => return vec![],
				Err(e) => {
					tracing::warn!(path = %path.display(), page = %page_path, "parse EPUB divina page failed: {e}");
					return vec![];
				}
			}
		}
		if pages_with_images.len() != page_count {
			return vec![];
		}

		let mut images_path = vec![];
		for images in &pages_with_images {
			let mut seen: HashSet<&String> = HashSet::new();
			images_path.extend(images.iter().filter(|image| seen.insert(image)).cloned());
		}
		if images_path.len() != page_count {
			return vec![];
		}

		let mut pages = vec![];
		for image_path in images_path {
			let is_image = by_name
				.get(&image_path)
				.is_some_and(|item| item.media_type.to_ascii_lowercase().starts_with("image/"));
			if !is_image || !(entry_names.contains(&image_path) || entry_names.contains(image_path.trim_start_matches('/'))) {
				return vec![];
			}
			pages.push(image_path);
		}
		if pages.len() != page_count {
			return vec![];
		}
		pages
	}

	pub fn declared_media_type(&self, entry: &str) -> Option<String> {
		self.manifest
			.items
			.iter()
			.find(|item| entry_matches(&normalize_href(&self.opf_dir, &item.href), entry))
			.map(|item| item.media_type.clone())
	}
}

/// Reads the OPF package document of a valid EPUB archive. Any missing or unparseable step yields None.
pub fn read_package(zip: &ZipCache, path: &Path) -> Option<Package> {
	let Ok(mimetype) = zip.read_entry(path, "mimetype", WORDS_MAX) else {
		tracing::warn!(path = %path.display(), "EPUB mimetype entry is missing");
		return None;
	};
	if mimetype.trim_ascii() != b"application/epub+zip" {
		tracing::warn!(path = %path.display(), "invalid EPUB mimetype");
		return None;
	}
	let container = zip.read_entry(path, "META-INF/container.xml", WORDS_MAX).ok()?;
	let container: Container = match from_reader(&container[..]) {
		Ok(container) => container,
		Err(e) => {
			tracing::warn!(path = %path.display(), "unparsable EPUB container.xml: {e}");
			return None;
		}
	};
	let rootfile = container
		.rootfiles
		.files
		.iter()
		.find(|f| f.media_type.as_deref() == Some("application/oebps-package+xml"))
		.or_else(|| container.rootfiles.files.first())?;
	let opf = zip.read_entry(path, &rootfile.full_path, WORDS_MAX).ok()?;
	let mut package: Package = match from_reader(&opf[..]) {
		Ok(package) => package,
		Err(e) => {
			tracing::warn!(path = %path.display(), "unparsable EPUB package document: {e}");
			return None;
		}
	};
	package.opf_dir = rootfile
		.full_path
		.rsplit_once('/')
		.map(|(dir, _)| dir.to_string())
		.unwrap_or_default();
	Some(package)
}

/// The zip entries the pages are in
pub fn divina_pages(zip: &ZipCache, path: &Path) -> Vec<String> {
	read_package(zip, path).map(|package| package.pages(zip, path)).unwrap_or_default()
}

/// OPF hrefs are URIs: percent-encoded octets decode back to the raw zip entry name
fn percent_decode(href: &str) -> String {
	fn hex(b: u8) -> Option<u8> {
		match b {
			b'0'..=b'9' => Some(b - b'0'),
			b'a'..=b'f' => Some(b - b'a' + 10),
			b'A'..=b'F' => Some(b - b'A' + 10),
			_ => None,
		}
	}
	let bytes = href.as_bytes();
	let mut out = Vec::with_capacity(bytes.len());
	let mut i = 0;
	while i < bytes.len() {
		if bytes[i] == b'%'
			&& i + 2 < bytes.len()
			&& let (Some(hi), Some(lo)) = (hex(bytes[i + 1]), hex(bytes[i + 2]))
		{
			out.push(hi << 4 | lo);
			i += 3;
			continue;
		}
		out.push(bytes[i]);
		i += 1;
	}
	String::from_utf8(out).unwrap_or_else(|_| href.to_string())
}

fn join_zip_path(base: &str, href: &str) -> String {
	let base = base.replace('\\', "/");
	let href = href.replace('\\', "/");
	let mut segments: Vec<&str> = if href.starts_with('/') {
		vec![]
	} else {
		base.split('/').filter(|s| !s.is_empty()).collect()
	};
	for segment in href.split('/') {
		match segment {
			"" | "." => {}
			".." => {
				if matches!(segments.last(), Some(s) if *s != "..") {
					segments.pop();
				} else {
					segments.push(segment);
				}
			}
			_ => segments.push(segment),
		}
	}
	segments.join("/")
}

fn normalize_zip_path(path: &str) -> String {
	join_zip_path("", path)
}

fn normalize_href(opf_dir: &str, href: &str) -> String {
	// Split the fragment before decoding so %23 remains a path character.
	let (base, anchor) = match href.find('#') {
		Some(i) => (&href[..i], &href[i + 1..]),
		None => (href, ""),
	};
	let resolved = join_zip_path(opf_dir, &percent_decode(base));
	if anchor.is_empty() {
		resolved
	} else {
		format!("{resolved}#{}", percent_decode(anchor))
	}
}

fn entry_matches(href: &str, entry_name: &str) -> bool {
	href == entry_name || href.trim_start_matches('/') == entry_name
}

fn resolve_relative(page_path: &str, src: &str) -> String {
	let base = match page_path.rfind('/') {
		Some(i) => &page_path[..=i],
		None => "",
	};
	join_zip_path(base, src)
}

fn scan_divina_page(content: &str, page_path: &str, letter_count_threshold: usize) -> Result<Option<Vec<String>>, quick_xml::Error> {
	let mut reader = quick_xml::Reader::from_reader(content.as_bytes());
	reader.config_mut().trim_text(false);
	reader.config_mut().allow_dangling_amp = true;
	let mut buffer = Vec::new();
	let mut stack: Vec<String> = Vec::new();
	let mut inside_body = false;
	let mut in_word = false;
	let mut word_count = 0usize;
	let mut non_ws_units = 0usize;
	let mut images: Vec<String> = vec![];
	let mut svg_images: Vec<String> = vec![];

	loop {
		match reader.read_event_into(&mut buffer) {
			Ok(quick_xml::events::Event::Start(e)) => {
				let qname = e.name();
				let name = xml_local_name(qname.as_ref());
				if name == "body" {
					inside_body = true;
				} else if name == "img" {
					push_image_attr(plain(&e), "src", page_path, &mut images);
				} else if name == "image" && stack.last().map(|parent| parent == "svg").unwrap_or(false) {
					push_image_href(plain(&e), page_path, &mut svg_images);
				}
				stack.push(name.to_string());
			}
			Ok(quick_xml::events::Event::Empty(e)) => {
				let qname = e.name();
				let name = xml_local_name(qname.as_ref());
				if name == "img" {
					push_image_attr(plain(&e), "src", page_path, &mut images);
				} else if name == "image" && stack.last().map(|parent| parent == "svg").unwrap_or(false) {
					push_image_href(plain(&e), page_path, &mut svg_images);
				}
			}
			Ok(quick_xml::events::Event::End(e)) => {
				let qname = e.name();
				let name = xml_local_name(qname.as_ref());
				if name == "body" {
					inside_body = false;
				}
				if stack.last().map(|parent| parent == name).unwrap_or(false) {
					stack.pop();
				}
			}
			Ok(quick_xml::events::Event::Text(text)) if inside_body => {
				add_body_text(&text, &mut in_word, &mut word_count, &mut non_ws_units);
			}
			Ok(quick_xml::events::Event::GeneralRef(reference)) if inside_body => {
				let resolved = match reference.as_ref() {
					"lt" => Some('<'),
					"gt" => Some('>'),
					"amp" => Some('&'),
					"apos" => Some('\''),
					"quot" => Some('"'),
					_ => reference.resolve_char_ref().ok().flatten(),
				};
				match resolved {
					Some(c) => add_body_text(c.encode_utf8(&mut [0; 4]), &mut in_word, &mut word_count, &mut non_ws_units),
					None => add_body_text(&format!("&{};", reference.as_ref()), &mut in_word, &mut word_count, &mut non_ws_units),
				}
			}
			Ok(quick_xml::events::Event::CData(text)) if inside_body => {
				add_body_text(&text, &mut in_word, &mut word_count, &mut non_ws_units);
			}
			Ok(quick_xml::events::Event::Eof) => break,
			Err(e) => return Err(e),
			_ => {}
		}
		buffer.clear();
	}

	if in_word {
		word_count += 1;
	}
	let text_len = non_ws_units + word_count.saturating_sub(1);
	if text_len > letter_count_threshold {
		return Ok(None);
	}
	images.extend(svg_images);
	Ok(Some(images))
}

/// Its attributes, without the look for doubled ones: that compares each with every other, and a page can have a million
fn plain<'a>(e: &'a quick_xml::events::BytesStart<'_>) -> impl Iterator<Item = quick_xml::events::attributes::Attribute<'a>> {
	let mut all = e.attributes();
	all.with_checks(false);
	all.flatten()
}

fn xml_local_name(name: &str) -> &str {
	name.rsplit(':').next().unwrap_or(name)
}

fn add_body_text(chunk: &str, in_word: &mut bool, word_count: &mut usize, non_ws_units: &mut usize) {
	for c in chunk.chars() {
		if c.is_whitespace() {
			if *in_word {
				*word_count += 1;
				*in_word = false;
			}
		} else {
			*in_word = true;
			*non_ws_units += c.len_utf16();
		}
	}
}

fn attr_value(attr: &quick_xml::events::attributes::Attribute<'_>) -> String {
	quick_xml::escape::unescape(&attr.value)
		.map(|value| value.into_owned())
		.unwrap_or_else(|_| attr.value.clone().into_owned())
}

fn push_image_attr<'a>(
	attrs: impl Iterator<Item = quick_xml::events::attributes::Attribute<'a>>,
	key: &'static str,
	page_path: &str,
	images: &mut Vec<String>,
) {
	for attr in attrs {
		if attr.key.as_ref() == key {
			images.push(resolve_relative(page_path, &percent_decode(&attr_value(&attr))));
		}
	}
}

fn push_image_href<'a>(attrs: impl Iterator<Item = quick_xml::events::attributes::Attribute<'a>>, page_path: &str, images: &mut Vec<String>) {
	for attr in attrs {
		let key = attr.key.as_ref();
		if key == "href" || key.ends_with(":href") {
			images.push(resolve_relative(page_path, &percent_decode(&attr_value(&attr))));
		}
	}
}

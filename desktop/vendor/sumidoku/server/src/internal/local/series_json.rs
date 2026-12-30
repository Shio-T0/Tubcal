//! series.json sidecar parsing (the flat schema and Mylar's nested metadata object), mapped into
//! the shared ComicInfo shape so the metadata chain treats it as one more source. Unknown fields
//! are ignored; an unparseable file warns and yields None, so a broken sidecar never fails the
//! scan — the chain falls through to the next source.

use aidoku::{ContentRating, Viewer};
use serde::Deserialize;

use super::comic_info::{ComicInfo, CreatorNames, normalized_names};

pub const SERIES_JSON_FILE: &str = "series.json";

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct SeriesJson {
	title: Option<String>,
	author: Option<Names>,
	authors: Option<Names>,
	artist: Option<Names>,
	artists: Option<Names>,
	description: Option<String>,
	genres: Option<Names>,
	tags: Option<Names>,
	status: Option<String>,
	metadata: Option<MylarMetadata>,
}

#[derive(Debug, Deserialize)]
struct MylarMetadata {
	name: String,
	year: i32,
	volume: Option<i32>,
	description_text: Option<String>,
	description_formatted: Option<String>,
	status: Option<String>,
	#[serde(rename = "readingDirection")]
	reading_direction: Option<String>,
	genres: Option<Names>,
	tags: Option<Names>,
	age_rating: Option<String>,
	#[serde(default)]
	authors: Vec<MylarAuthor>,
}

#[derive(Debug, Deserialize)]
struct MylarAuthor {
	name: String,
	role: Option<String>,
}

/// Hand-written sidecars mix the singular/plural spellings with the scalar/list shapes, so every
/// combination parses; the plural spelling wins when both are present
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Names {
	One(String),
	Many(Vec<String>),
}

impl Names {
	fn into_vec(self) -> Vec<String> {
		match self {
			Names::One(one) => vec![one],
			Names::Many(many) => many,
		}
	}

	fn into_flat_vec(self) -> Vec<String> {
		match self {
			Names::One(one) => one.split(',').map(str::to_string).collect(),
			Names::Many(many) => many,
		}
	}
}

fn cleaned_flat(names: Option<Names>) -> Option<Vec<String>> {
	normalized_names(names?.into_flat_vec())
}

/// Parse failure returns None (the caller falls through to the next metadata source)
pub fn parse(bytes: &[u8]) -> Option<ComicInfo> {
	let json: SeriesJson = match serde_json::from_slice(bytes) {
		Ok(json) => json,
		Err(e) => {
			tracing::warn!("unparsable {SERIES_JSON_FILE}: {e}");
			return None;
		}
	};
	Some(json.into_comic_info())
}

impl SeriesJson {
	fn into_comic_info(self) -> ComicInfo {
		if let Some(metadata) = self.metadata {
			return metadata.into_comic_info();
		}
		ComicInfo {
			series: self.title,
			author_names: cleaned_flat(self.authors.or(self.author)),
			artist_names: cleaned_flat(self.artists.or(self.artist)),
			summary: self.description,
			tag_names: {
				let mut combined = Vec::new();
				if let Some(g) = self.genres {
					combined.extend(g.into_flat_vec());
				}
				if let Some(t) = self.tags {
					combined.extend(t.into_flat_vec());
				}
				cleaned_flat(Some(Names::Many(combined)))
			},
			// mapped through the Tachiyomi spellings so ComicInfo::status() yields the aidoku number
			status: self
				.status
				.as_deref()
				.and_then(|status| match status.trim().to_ascii_uppercase().as_str() {
					"ONGOING" => Some("Ongoing"),
					"COMPLETED" => Some("Completed"),
					"CANCELLED" => Some("Cancelled"),
					"HIATUS" => Some("On hiatus"),
					_ => None,
				})
				.map(str::to_string),
			..ComicInfo::default()
		}
	}
}

impl MylarMetadata {
	fn into_comic_info(self) -> ComicInfo {
		let series = if self.volume.is_none_or(|volume| volume == 1) {
			self.name
		} else {
			format!("{} ({})", self.name, self.year)
		};
		let status = self.status.as_deref().and_then(|status| match status {
			"Ended" => Some("Completed"),
			"Continuing" => Some("Ongoing"),
			_ => None,
		});
		let content_rating = match self.age_rating.as_deref() {
			Some("All" | "9+" | "12+") => ContentRating::Safe,
			Some("15+" | "17+") => ContentRating::Suggestive,
			Some("Adult") => ContentRating::NSFW,
			_ => ContentRating::Unknown,
		};
		let viewer = match self.reading_direction.as_deref() {
			Some("LEFT_TO_RIGHT") => Viewer::LeftToRight,
			Some("RIGHT_TO_LEFT") => Viewer::RightToLeft,
			Some("VERTICAL") => Viewer::Vertical,
			Some("WEBTOON") => Viewer::Webtoon,
			_ => Viewer::Unknown,
		};
		let mut creators = CreatorNames::default();
		for author in self.authors {
			let name = author.name.trim();
			if name.is_empty() {
				continue;
			}
			match author.role.as_deref().map(str::trim).unwrap_or("writer") {
				"writer" => creators.writer.push(name.to_string()),
				"penciller" => creators.penciller.push(name.to_string()),
				"inker" => creators.inker.push(name.to_string()),
				"colorist" => creators.colorist.push(name.to_string()),
				"letterer" => creators.letterer.push(name.to_string()),
				"cover" | "cover_artist" => creators.cover_artist.push(name.to_string()),
				_ => {}
			}
		}
		let (author_names, artist_names) = creators.into_lists();
		ComicInfo {
			series: Some(series),
			summary: self.description_formatted.or(self.description_text),
			tag_names: normalized_names(self.genres.into_iter().chain(self.tags).flat_map(Names::into_vec).collect()),
			status: status.map(str::to_string),
			author_names,
			artist_names,
			content_rating,
			viewer,
			..ComicInfo::default()
		}
	}
}

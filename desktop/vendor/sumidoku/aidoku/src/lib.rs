//! The data that goes between Aidoku and its sources, from aidoku-rs' `aidoku` crate. What a source's
//! author has there besides (the functions of the app, the macros, the builders) isn't here: Tubcal
//! only runs sources.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub mod canvas;
mod setting;

pub use setting::*;

/// Context associated with a page.
pub type PageContext = HashMap<String, String>;

/// The publishing status of a manga.
#[derive(Default, PartialEq, Eq, Clone, Copy, Debug, Serialize, Deserialize)]
pub enum MangaStatus {
	#[default]
	Unknown = 0,
	Ongoing,
	Completed,
	Cancelled,
	Hiatus,
}

/// The content rating of a manga.
#[derive(Default, PartialEq, Eq, Clone, Copy, Debug, Serialize, Deserialize)]
pub enum ContentRating {
	#[default]
	Unknown = 0,
	Safe,
	Suggestive,
	NSFW,
}

/// The proper reading viewer for a manga.
///
/// This is used for automatic selection of the reader view in Aidoku.
/// `RightToLeft` is used for manga, `LeftToRight` is for western comics,
/// and `Webtoon` is used for manhwa and manhua.
#[derive(Default, PartialEq, Eq, Clone, Copy, Debug, Serialize, Deserialize)]
pub enum Viewer {
	#[default]
	Unknown = 0,
	LeftToRight,
	RightToLeft,
	Vertical,
	Webtoon,
}

/// The preferred update strategy for a manga.
///
/// Titles marked as `Always` will be included in library refreshes by default,
/// while `Never` will be excluded. Useful for titles that are known to be fully
/// completed or have a static chapter list that won't change after the initial fetch.
#[derive(Default, PartialEq, Eq, Clone, Copy, Debug, Serialize, Deserialize)]
pub enum UpdateStrategy {
	#[default]
	Always,
	Never,
}

/// A manga, comic, webtoon, or other type of content for Aidoku to read.
#[derive(Default, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Manga {
	/// Unique identifier for the manga.
	pub key: String,
	/// Title of the manga.
	pub title: String,
	/// Link to the manga cover image.
	pub cover: Option<String>,
	/// Optional list of artists.
	pub artists: Option<Vec<String>>,
	/// Optional list of authors.
	pub authors: Option<Vec<String>>,
	/// Description of the manga.
	pub description: Option<String>,
	/// Link to the manga on the source website.
	pub url: Option<String>,
	/// Optional list of genres or tags (max: 255).
	pub tags: Option<Vec<String>>,
	/// Publishing status of the manga.
	pub status: MangaStatus,
	/// Content rating of the manga.
	pub content_rating: ContentRating,
	/// Preferred viewer type of the manga.
	pub viewer: Viewer,
	/// Ideal update strategy for the manga.
	pub update_strategy: UpdateStrategy,
	/// Optional date for when the manga should next be updated.
	pub next_update_time: Option<i64>,
	/// List of chapters.
	pub chapters: Option<Vec<Chapter>>,
}

/// A page of manga entries.
#[derive(Default, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MangaPageResult {
	/// List of manga entries.
	pub entries: Vec<Manga>,
	/// Whether the next page is available or not.
	pub has_next_page: bool,
}

/// A chapter of a manga.
#[derive(Default, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Chapter {
	/// Unique identifier for the chapter.
	pub key: String,
	/// Title of the chapter (excluding volume and chapter number).
	pub title: Option<String>,
	/// Chapter number.
	pub chapter_number: Option<f32>,
	/// Volume number.
	pub volume_number: Option<f32>,
	/// Date the chapter was uploaded.
	pub date_uploaded: Option<i64>,
	/// Optional list of groups that scanlated or published the chapter.
	pub scanlators: Option<Vec<String>>,
	/// Link to the chapter on the source website.
	pub url: Option<String>,
	/// Language of the chapter.
	pub language: Option<String>,
	/// Optional thumbnail image url for the chapter.
	pub thumbnail: Option<String>,
	/// Boolean indicating if the chapter is locked.
	pub locked: bool,
}

/// The content of a page.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub enum PageContent {
	/// A url to an image, with associated context.
	///
	/// The context is sent to the page processor and/or image request modifier
	/// if the source implements either.
	Url(String, Option<PageContext>),
	/// A markdown text string.
	Text(String),
	/// A raw image.
	Image(ImageRef),
	/// A url to zip archive and a file path to an image inside the archive.
	Zip(String, String),
}

/// A page for a chapter.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Page {
	/// The page content.
	pub content: PageContent,
	/// Optional thumbnail image url for the page.
	pub thumbnail: Option<String>,
	/// If the page has a description.
	pub has_description: bool,
	/// Optional description for the page.
	///
	/// If `has_description` is `false`, this field will be ignored.
	pub description: Option<String>,
}

/// A reference to an image that lies with the source's other things in the runtime. On the way it's
/// only its number.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ImageRef(pub i32);

/// The details of a HTTP request.
#[derive(Debug, Serialize)]
pub struct ImageRequest {
	pub url: Option<String>,
	pub headers: HashMap<String, String>,
}

/// A response from a network image request.
#[derive(Debug, Serialize)]
pub struct ImageResponse {
	/// The HTTP status code.
	pub code: u16,
	/// The HTTP response headers.
	pub headers: HashMap<String, String>,
	/// The HTTP request details.
	pub request: ImageRequest,
	/// A reference to image data.
	pub image: ImageRef,
}

//! Pictures from a site or a file, into pixels. A few bytes can say they're a picture of any size, so the size is looked at
//! first, and only what the web has is read at all.

use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use std::io::Cursor;

/// The longest strips are some 800 × 40000
const PIXELS_MAX: u64 = 100_000_000;
const EDGE_MAX: u32 = 65_535;
const MEMORY_MAX: u64 = 512 << 20;

fn reader(bytes: &[u8]) -> Option<ImageReader<Cursor<&[u8]>>> {
	use ImageFormat::{Bmp, Gif, Ico, Jpeg, Png, WebP};
	let reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok()?;
	matches!(reader.format()?, Jpeg | Png | WebP | Gif | Bmp | Ico).then_some(reader)
}

/// None when it isn't a picture, or one that's too large to be a page
pub fn decode(bytes: &[u8]) -> Option<DynamicImage> {
	let mut limits = Limits::default();
	limits.max_image_width = Some(EDGE_MAX);
	limits.max_image_height = Some(EDGE_MAX);
	limits.max_alloc = Some(MEMORY_MAX);
	let mut reader = reader(bytes)?;
	reader.limits(limits);
	let decoder = reader.into_decoder().ok()?;
	let (width, height) = decoder.dimensions();
	if u64::from(width) * u64::from(height) > PIXELS_MAX {
		return None;
	}
	DynamicImage::from_decoder(decoder).ok()
}

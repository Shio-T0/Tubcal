//! Cover downscaling: local covers and thumbnails resize to a bounded JPEG so the library grid
//! never ships the original bytes; page images are served as-is and scaled by the client
use std::io::Cursor;

/// JPEG bytes resized so the longest edge fits the target: covers are photographic, so JPEG's size beats
/// PNG's losslessness here; alpha flattens onto RGB (JPEG has no alpha channel). Longest-edge semantics
/// mirror kmrs's thumbnail resize (a landscape cover is not penalized for its width)
pub fn downsample_jpeg(bytes: &[u8], target_edge: u32) -> Option<Vec<u8>> {
	let image = aidoku_wasm::pictures::decode(bytes)?;
	let (w, h) = (image.width(), image.height());
	let longest = w.max(h);
	if longest <= target_edge {
		return None;
	}
	let scale = f64::from(target_edge) / f64::from(longest);
	let target_w = (f64::from(w) * scale).max(1.0) as u32;
	let target_h = (f64::from(h) * scale).max(1.0) as u32;
	// Lanczos3: blurs manga line art and halftones the least when shrinking, and the cost is paid only once per cover's first request
	let resized = image.resize_exact(target_w, target_h, image::imageops::FilterType::Lanczos3);
	let mut out = Vec::new();
	resized
		.to_rgb8()
		.write_to(&mut Cursor::new(&mut out), image::ImageFormat::Jpeg)
		.ok()?;
	Some(out)
}

//! Parses chapter numbers from chapter names (a subset of Tachiyomi's ChapterRecognition, the regex forms
//! named in the issue): `第?N话` (also 話/回/卷), `ch.?\s*N` (also chapter), `vol.?\s*N`
//! (also volume). The three forms are tried in this order and the first hit wins; if none match, returns None and the caller falls back to natural order.

/// Chapter-number parse entry point: CJK counting form first, then the chapter family, then the volume family
pub fn parse_chapter_number(name: &str) -> Option<f32> {
	parse_cjk(name)
		.or_else(|| parse_keyword(name, &["chapter", "ch"]))
		.or_else(|| parse_keyword(name, &["volume", "vol"]))
}

/// `第?N话`: the decimal number immediately before the counting character (话/話/回/卷); 第 may be absent
fn parse_cjk(name: &str) -> Option<f32> {
	let chars: Vec<char> = name.chars().collect();
	for (i, c) in chars.iter().enumerate() {
		if !matches!(c, '话' | '話' | '回' | '卷') {
			continue;
		}
		let mut j = i;
		while j > 0 && chars[j - 1].is_whitespace() {
			j -= 1;
		}
		let end = j;
		while j > 0 && (chars[j - 1].is_ascii_digit() || chars[j - 1] == '.') {
			j -= 1;
		}
		if j == end {
			continue;
		}
		let num: String = chars[j..end].iter().collect();
		if let Ok(n) = num.parse::<f32>() {
			return Some(n);
		}
	}
	None
}

/// Number after a keyword: the keyword must not be immediately preceded by an alphanumeric (the ch in school
/// does not count); a `.` and whitespace may sit between keyword and number; keywords are longest-first so chapter is not cut off by ch
fn parse_keyword(name: &str, keywords: &[&str]) -> Option<f32> {
	let lower = name.to_lowercase();
	let bytes = lower.as_bytes();
	for i in 0..bytes.len() {
		if i > 0 && bytes[i - 1].is_ascii_alphanumeric() {
			continue;
		}
		for kw in keywords {
			let Some(after) = lower.get(i..).and_then(|s| s.strip_prefix(kw)) else {
				continue;
			};
			if after.as_bytes().first().is_some_and(u8::is_ascii_alphabetic) {
				continue;
			}
			let after = after.trim_start_matches('.').trim_start();
			if let Some(n) = parse_leading_number(after) {
				return Some(n);
			}
		}
	}
	None
}

fn parse_leading_number(s: &str) -> Option<f32> {
	let mut end = 0;
	for (i, c) in s.char_indices() {
		if c.is_ascii_digit() || c == '.' {
			end = i + c.len_utf8();
		} else {
			break;
		}
	}
	s[..end].parse::<f32>().ok()
}

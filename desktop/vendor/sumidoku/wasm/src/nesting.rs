//! What reads a selector or a script calls itself for every bracket inside a bracket, and a stack that's full ends the
//! whole program. So how deep they go is looked at first.

/// Selectors have two or three
const SELECTOR_MAX: usize = 24;

/// Whether a selector's brackets go deeper than any that's meant to be read
pub fn selector_too_deep(query: &str) -> bool {
	let (mut depth, mut most) = (0usize, 0usize);
	for c in query.bytes() {
		match c {
			b'(' | b'[' => depth += 1,
			b')' | b']' => depth = depth.saturating_sub(1),
			_ => {}
		}
		most = most.max(depth);
	}
	most > SELECTOR_MAX
}

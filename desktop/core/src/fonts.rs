//! Emoji in colour. A sign such as ✨ or ✅ is in many a plain font too, and
//! whichever comes first would draw it: the system's colour font goes ahead of
//! those. An emoji font also has digits and a wide space, for keycaps, so the
//! interface's own font stays ahead of it: it draws the words when the font they
//! ask for isn't on this computer.
//!
//! Code, too. Slint writes `code` inside a text in the system's monospace font at
//! 85% of the text's size, however small that font's letters are already: beside
//! Noto Sans, Inconsolata comes out a quarter too low. So it gets a copy of that
//! font, in memory, at the scale that makes the two fit.

use slint::fontique_012::{fontique, shared_collection};
use std::cell::{Cell, RefCell};

thread_local! {
    static NAME: RefCell<String> = const { RefCell::new(String::new()) };
    static CODE_MADE: Cell<bool> = const { Cell::new(false) };
}

/// The monospace font's copy, by name.
const CODE: &str = "Tubcal Code";
/// The share of a text's size Slint gives the code in it.
const CODE_SIZE: f32 = 0.85;
/// How tall code's small letters are beside the words': equal ones look larger,
/// being wide.
const CODE_BESIDE: f32 = 0.96;

/// The font for code, for text at 85% of the size of the words around it. None:
/// this computer's monospace font as it is.
pub fn code() -> Option<&'static str> {
    CODE_MADE.with(|c| c.get()).then_some(CODE)
}

/// The colour emoji font's name, for text that is only an emoji. Empty: the
/// system has none.
pub fn emoji() -> String {
    NAME.with(|n| n.borrow().clone())
}

pub(crate) fn init(sans: &str) {
    let mut all = shared_collection();
    put_emoji_first(&mut all, sans);
    let made = fit_code(&mut all, sans).is_some();
    CODE_MADE.with(|c| c.set(made));
}

/// Makes the monospace font's copy, and has Slint write code with it.
fn fit_code(all: &mut fontique::Collection, sans: &str) -> Option<()> {
    use fontique::GenericFamily::{Monospace, SansSerif, SystemUi};
    let words = all.family_id(sans).or_else(|| all.generic_families(SystemUi).next()).or_else(|| all.generic_families(SansSerif).next())?;
    let mono: Vec<_> = all.generic_families(Monospace).collect();
    let mut plain = |id| {
        let f = all.family(id)?;
        let f = f.match_font(Default::default(), Default::default(), Default::default(), false)?.clone();
        Some((f.load(None)?, f.index() as usize))
    };
    let (words, at) = plain(words)?;
    let tall = file::x_height(words.data(), at)?;
    let (code, at) = plain(*mono.first()?)?;
    // a font for every script there is stays as it is: a copy of it is too much
    if code.data().len() > 8 << 20 {
        return None;
    }
    let by = tall * CODE_BESIDE / (file::x_height(code.data(), at)? * CODE_SIZE);
    let copy = file::scaled(code.data(), by.clamp(0.7, 1.7))?;
    let named = fontique::FontInfoOverride { family_name: Some(CODE), ..Default::default() };
    let id = all.register_fonts(fontique::Blob::from(copy), Some(named)).first()?.0;
    all.set_generic_families(Monospace, [id].into_iter().chain(mono));
    Some(())
}

/// The little of a font file that's needed here.
mod file {
    fn u16_at(b: &[u8], at: usize) -> Option<u16> {
        Some(u16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?))
    }

    fn u32_at(b: &[u8], at: usize) -> Option<usize> {
        Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?) as usize)
    }

    /// Where each face starts: a collection has several.
    fn faces(b: &[u8]) -> Vec<usize> {
        if b.starts_with(b"ttcf") {
            let n = u32_at(b, 8).unwrap_or(0).min(256);
            (0..n).filter_map(|i| u32_at(b, 12 + 4 * i)).collect()
        } else {
            vec![0]
        }
    }

    fn table(b: &[u8], face: usize, tag: &[u8; 4]) -> Option<usize> {
        let n = u16_at(b, face + 4)? as usize;
        let e = (0..n).map(|i| face + 12 + 16 * i).find(|e| b.get(*e..*e + 4) == Some(tag))?;
        u32_at(b, e + 8)
    }

    /// Units per em, and where they're written.
    fn em(b: &[u8], face: usize) -> Option<(u16, usize)> {
        let at = table(b, face, b"head")? + 18;
        Some((u16_at(b, at)?, at)).filter(|(u, _)| *u > 0)
    }

    /// How tall an x is, as a share of the font's size.
    pub fn x_height(b: &[u8], face: usize) -> Option<f32> {
        let face = *faces(b).get(face)?;
        let os2 = table(b, face, b"OS/2")?;
        let x = if u16_at(b, os2)? >= 2 { u16_at(b, os2 + 86)? as i16 } else { 0 };
        (x > 0).then_some(f32::from(x) / f32::from(em(b, face)?.0))
    }

    /// The same font, drawn `by` times as large: its shapes are as they were, and
    /// an em has fewer of their units.
    pub fn scaled(b: &[u8], by: f32) -> Option<Vec<u8>> {
        let mut out = b.to_vec();
        for face in faces(b) {
            let (units, at) = em(b, face)?;
            let new = (f32::from(units) / by).round().clamp(16.0, 16384.0) as u16;
            out[at..at + 2].copy_from_slice(&new.to_be_bytes());
        }
        Some(out)
    }
}

fn put_emoji_first(all: &mut fontique::Collection, sans: &str) {
    use fontique::GenericFamily::{Emoji, SansSerif, SystemUi};
    let mut colour: Vec<_> = all.generic_families(Emoji).collect();
    for name in ["Apple Color Emoji", "Segoe UI Emoji", "Noto Color Emoji", "Twemoji", "Twitter Color Emoji"] {
        if let Some(id) = all.family_id(name)
            && !colour.contains(&id)
        {
            colour.push(id);
        }
    }
    let Some(first) = colour.first().copied() else { return };
    if let Some(name) = all.family_name(first) {
        NAME.with(|n| *n.borrow_mut() = name.to_string());
    }
    let mut rest: Vec<_> = all.generic_families(SystemUi).collect();
    rest.extend(all.generic_families(SansSerif));
    rest.retain(|f| *f != first);
    // the interface's own font, or what this computer would take instead
    let words = all.family_id(sans).or(rest.first().copied());
    all.set_generic_families(SystemUi, words.into_iter().chain([first]).chain(rest.into_iter().filter(|f| Some(*f) != words)));
}

#[cfg(test)]
mod tests {
    use super::file::*;

    /// A face with nothing but the two tables that are read.
    fn font(units: u16, x: i16) -> Vec<u8> {
        let mut b = vec![0, 1, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0];
        for (tag, at, len) in [(b"OS/2", 44u32, 96u32), (b"head", 140, 54)] {
            b.extend(tag);
            b.extend([0; 4]);
            b.extend(at.to_be_bytes());
            b.extend(len.to_be_bytes());
        }
        b.resize(194, 0);
        b[45] = 4;
        b[44 + 86..44 + 88].copy_from_slice(&x.to_be_bytes());
        b[140 + 18..140 + 20].copy_from_slice(&units.to_be_bytes());
        b
    }

    #[test]
    fn a_font_is_drawn_at_another_scale() {
        let f = font(1000, 457);
        assert!((x_height(&f, 0).unwrap() - 0.457).abs() < 0.001);
        let g = scaled(&f, 1.342).unwrap();
        assert!((x_height(&g, 0).unwrap() - 0.613).abs() < 0.001);
        assert_eq!(f.len(), g.len());
    }

    #[test]
    fn a_broken_font_is_left_alone() {
        let f = font(1000, 457);
        assert_eq!(x_height(&f, 1), None);
        assert_eq!(x_height(&font(0, 457), 0), None);
        for n in [0, 3, 11, 30, 100, 150] {
            assert_eq!(x_height(&f[..n], 0), None);
        }
        assert_eq!(scaled(&f[..100], 2.0), None);
        assert_eq!(scaled(b"ttcf\0\0\0\0\xff\xff\xff\xff", 2.0), Some(b"ttcf\0\0\0\0\xff\xff\xff\xff".to_vec()));
    }
}

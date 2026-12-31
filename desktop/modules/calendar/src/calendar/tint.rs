//! The colours of the calendars: twelve of Japan's traditional ones, each in a
//! shade for the dark theme and one for the light (`ui/tints.slint` has the same).
//! A calendar from elsewhere takes the one nearest to the colour it has there.

pub const COUNT: u8 = 12;

pub struct Tint {
    /// The colour itself, as it's written for others.
    pub hex: u32,
    /// CSS's name for something near, as RFC 7986 wants it.
    pub css: &'static str,
    /// Google's number for an event's colour.
    pub google: u8,
}

const fn t(hex: u32, css: &'static str, google: u8) -> Tint {
    Tint { hex, css, google }
}

pub const ALL: [Tint; COUNT as usize] = [
    t(0x5b83b4, "steelblue", 9), // Indigo
    t(0x7f9a5a, "olivedrab", 10), // Moss
    t(0xd9694a, "tomato", 11), // Vermilion
    t(0xd9a441, "goldenrod", 5), // Yamabuki
    t(0x9d8bc4, "mediumpurple", 1), // Wisteria
    t(0x5fa593, "cadetblue", 2), // Celadon
    t(0xb8608a, "palevioletred", 4), // Plum
    t(0xdb8546, "peru", 6), // Persimmon
    t(0x6fb0cf, "skyblue", 7), // Sky
    t(0xa2775c, "sienna", 0), // Chestnut
    t(0x6a6fc0, "slateblue", 3), // Kikyō
    t(0x93908a, "gray", 8), // Ash
];

pub fn of(n: u8) -> &'static Tint {
    &ALL[usize::from(n.clamp(1, COUNT) - 1)]
}

pub fn css(n: u8) -> &'static str {
    of(n).css
}

pub fn hex(n: u8) -> String {
    format!("#{:06X}", of(n).hex)
}

/// The nearest one to "#rrggbb" (or "#rrggbbaa", as Apple writes it), by how it looks.
pub fn near(hex: &str) -> u8 {
    let h = hex.trim().trim_start_matches('#');
    let Some(v) = h.get(..6).and_then(|h| u32::from_str_radix(h, 16).ok()) else { return 0 };
    let mut want = lab(v);
    // these are quiet colours: one that shouts is taken as the same, quieter
    let loud = (want.1.hypot(want.2) / 0.11).max(1.0);
    want = (want.0, want.1 / loud, want.2 / loud);
    let far = |t: &Tint| {
        let l = lab(t.hex);
        // the hue is what one knows a calendar by; how light and how strong count for less
        let (a, b) = (l.1.hypot(l.2), want.1.hypot(want.2));
        let hue = (2.0 * (a * b - l.1 * want.1 - l.2 * want.2)).max(0.0);
        (l.0 - want.0).powi(2) * 0.15 + (a - b).powi(2) * 0.8 + hue
    };
    let (i, _) = ALL.iter().enumerate().min_by(|a, b| far(a.1).total_cmp(&far(b.1))).unwrap();
    i as u8 + 1
}

pub fn of_google(id: &str) -> u8 {
    let n: u8 = id.parse().unwrap_or(0);
    ALL.iter().position(|t| n > 0 && t.google == n).map_or(0, |i| i as u8 + 1)
}

/// The first colour nobody has yet.
pub fn unused(taken: &[u8]) -> u8 {
    (1..=COUNT).find(|n| !taken.contains(n)).unwrap_or((taken.len() as u8 % COUNT) + 1)
}

fn lab(v: u32) -> (f32, f32, f32) {
    let c = |s: u32| {
        let x = (v >> s & 255) as f32 / 255.0;
        if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
    };
    let (r, g, b) = (c(16), c(8), c(0));
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    (0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s, 1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s, 0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colour_finds_its_like() {
        for (i, t) in ALL.iter().enumerate() {
            assert_eq!(near(&format!("#{:06x}", t.hex)), i as u8 + 1, "{}", t.css);
        }
        let name = |h: &str| of(near(h)).css;
        assert_eq!(name("#D50000"), "tomato");
        assert_eq!(name("#33B679"), "cadetblue");
        assert_eq!(name("#F6BF26"), "goldenrod");
        assert_eq!(name("#616161"), "gray");
        assert_eq!(name("#0E61B9FF"), "steelblue");
        assert_eq!(near("blue"), 0);
    }

    #[test]
    fn the_next_free_one() {
        assert_eq!(unused(&[1, 2, 4]), 3);
        assert_eq!(unused(&(1..=12).collect::<Vec<_>>()), 1);
    }
}

//! Countries, for the rooms that ask where you are: release dates in Films, the
//! charts in Podcasts.

use std::cell::RefCell;

thread_local! {
    static CHOSEN: RefCell<String> = const { RefCell::new(String::new()) };
}

/// You picked a country in Settings ("" = as this computer says).
pub fn choose(code: &str) {
    CHOSEN.with(|c| *c.borrow_mut() = code.to_string());
}

/// Where you are: the country you picked, else the locale's.
pub fn here() -> String {
    let chosen = CHOSEN.with(|c| c.borrow().clone());
    if chosen.is_empty() { of_locale() } else { chosen }
}

/// en_US.UTF-8 → US
pub fn of_locale() -> String {
    let lang = std::env::var("LC_ALL").ok().filter(|s| !s.is_empty()).or_else(|| std::env::var("LANG").ok()).unwrap_or_default();
    lang.split('.').next().and_then(|l| l.split('_').nth(1)).filter(|c| c.len() == 2).map(str::to_uppercase).unwrap_or_else(|| "US".into())
}

/// The countries offered: their ISO codes, their names, and their Wikidata items.
pub const REGIONS: &[(&str, &str, i64)] = &[
    ("AR", "Argentina", 414),
    ("AU", "Australia", 408),
    ("AT", "Austria", 40),
    ("BE", "Belgium", 31),
    ("BR", "Brazil", 155),
    ("CA", "Canada", 16),
    ("CL", "Chile", 298),
    ("CN", "China", 148),
    ("CO", "Colombia", 739),
    ("CZ", "Czechia", 213),
    ("DK", "Denmark", 35),
    ("FI", "Finland", 33),
    ("FR", "France", 142),
    ("DE", "Germany", 183),
    ("GR", "Greece", 41),
    ("HK", "Hong Kong", 8646),
    ("HU", "Hungary", 28),
    ("IS", "Iceland", 189),
    ("IN", "India", 668),
    ("ID", "Indonesia", 252),
    ("IE", "Ireland", 27),
    ("IL", "Israel", 801),
    ("IT", "Italy", 38),
    ("JP", "Japan", 17),
    ("KR", "South Korea", 884),
    ("MX", "Mexico", 96),
    ("NL", "the Netherlands", 55),
    ("NZ", "New Zealand", 664),
    ("NO", "Norway", 20),
    ("PH", "the Philippines", 928),
    ("PL", "Poland", 36),
    ("PT", "Portugal", 45),
    ("RO", "Romania", 218),
    ("SG", "Singapore", 334),
    ("ZA", "South Africa", 258),
    ("ES", "Spain", 29),
    ("SE", "Sweden", 34),
    ("CH", "Switzerland", 39),
    ("TW", "Taiwan", 865),
    ("TH", "Thailand", 869),
    ("TR", "Turkey", 43),
    ("UA", "Ukraine", 212),
    ("GB", "the United Kingdom", 145),
    ("US", "the United States", 30),
];

/// "GB" → "the United Kingdom". A code not listed is said as it is.
pub fn region_name(code: &str) -> String {
    REGIONS.iter().find(|(c, ..)| c.eq_ignore_ascii_case(code)).map(|(_, n, _)| n.to_string()).unwrap_or_else(|| code.to_uppercase())
}

/// "GB" → its Wikidata item (145). None for a country not listed.
pub fn region_item(code: &str) -> Option<i64> {
    REGIONS.iter().find(|(c, ..)| c.eq_ignore_ascii_case(code)).map(|(.., q)| *q)
}

/// The countries listed, by code, as a list names them.
pub fn regions() -> Vec<(String, String)> {
    let mut all: Vec<(String, String)> = REGIONS.iter().map(|(c, n, _)| (c.to_string(), capital(n))).collect();
    all.sort_by(|a, b| a.1.trim_start_matches("The ").cmp(b.1.trim_start_matches("The ")));
    all
}

/// "the United Kingdom" → "The United Kingdom", for a list.
pub fn capital(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

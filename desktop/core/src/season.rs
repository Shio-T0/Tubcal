//! The old Japanese calendar's year: 24 seasons of about fifteen days, each
//! cut into three of about five (the 72 "kō"), named for what happens in
//! nature just then. News' date line and the Calendar carry the one we're in, in
//! English. The start days are the usual ones; the true dates move by a day
//! from year to year.

/// (month, day it starts, the season, what happens)
const KO: [(u32, u32, &str, &str); 72] = [
    (1, 1, "Winter solstice", "Wheat sprouts under the snow"),
    (1, 5, "Lesser cold", "Parsley flourishes"),
    (1, 10, "Lesser cold", "Springs thaw"),
    (1, 15, "Lesser cold", "Pheasants start to call"),
    (1, 20, "Greater cold", "Butterburs bud"),
    (1, 25, "Greater cold", "Ice thickens on the streams"),
    (1, 30, "Greater cold", "Hens start laying eggs"),
    (2, 4, "Beginning of spring", "East wind melts the ice"),
    (2, 9, "Beginning of spring", "Bush warblers start singing in the mountains"),
    (2, 14, "Beginning of spring", "Fish rise up from the ice"),
    (2, 19, "Rainwater", "Rain moistens the soil"),
    (2, 24, "Rainwater", "Mist starts to linger"),
    (3, 1, "Rainwater", "Grass sprouts, trees bud"),
    (3, 6, "Insects awaken", "Hibernating insects surface"),
    (3, 11, "Insects awaken", "First peach blossoms"),
    (3, 16, "Insects awaken", "Caterpillars become butterflies"),
    (3, 21, "Spring equinox", "Sparrows start to nest"),
    (3, 26, "Spring equinox", "First cherry blossoms"),
    (3, 31, "Spring equinox", "Distant thunder"),
    (4, 5, "Pure and clear", "Swallows return"),
    (4, 10, "Pure and clear", "Wild geese fly north"),
    (4, 15, "Pure and clear", "First rainbows"),
    (4, 20, "Grain rain", "First reeds sprout"),
    (4, 25, "Grain rain", "Last frost, rice seedlings grow"),
    (4, 30, "Grain rain", "Peonies bloom"),
    (5, 5, "Beginning of summer", "Frogs start singing"),
    (5, 10, "Beginning of summer", "Worms surface"),
    (5, 15, "Beginning of summer", "Bamboo shoots sprout"),
    (5, 21, "Lesser ripening", "Silkworms start feasting on mulberry leaves"),
    (5, 26, "Lesser ripening", "Safflowers bloom"),
    (5, 31, "Lesser ripening", "Wheat ripens and is harvested"),
    (6, 6, "Grain beards and seeds", "Praying mantises hatch"),
    (6, 11, "Grain beards and seeds", "Rotten grass becomes fireflies"),
    (6, 16, "Grain beards and seeds", "Plums turn yellow"),
    (6, 21, "Summer solstice", "Self-heal withers"),
    (6, 27, "Summer solstice", "Irises bloom"),
    (7, 2, "Summer solstice", "Crow-dipper sprouts"),
    (7, 7, "Lesser heat", "Warm winds blow"),
    (7, 12, "Lesser heat", "First lotus blossoms"),
    (7, 17, "Lesser heat", "Hawks learn to fly"),
    (7, 23, "Greater heat", "Paulownia trees produce seeds"),
    (7, 28, "Greater heat", "Earth is damp, air is humid"),
    (8, 2, "Greater heat", "Great rains sometimes fall"),
    (8, 8, "Beginning of autumn", "Cool winds blow"),
    (8, 13, "Beginning of autumn", "Evening cicadas sing"),
    (8, 18, "Beginning of autumn", "Thick fog descends"),
    (8, 23, "Manageable heat", "Cotton flowers bloom"),
    (8, 28, "Manageable heat", "Heat starts to die down"),
    (9, 2, "Manageable heat", "Rice ripens"),
    (9, 7, "White dew", "Dew glistens white on the grass"),
    (9, 12, "White dew", "Wagtails sing"),
    (9, 17, "White dew", "Swallows leave"),
    (9, 23, "Autumn equinox", "Thunder ceases"),
    (9, 28, "Autumn equinox", "Insects hole up underground"),
    (10, 3, "Autumn equinox", "Farmers drain the fields"),
    (10, 8, "Cold dew", "Wild geese return"),
    (10, 13, "Cold dew", "Chrysanthemums bloom"),
    (10, 18, "Cold dew", "Crickets chirp around the door"),
    (10, 23, "Frost falls", "First frost"),
    (10, 28, "Frost falls", "Light rains sometimes fall"),
    (11, 2, "Frost falls", "Maple leaves and ivy turn yellow"),
    (11, 7, "Beginning of winter", "Camellias bloom"),
    (11, 12, "Beginning of winter", "Land starts to freeze"),
    (11, 17, "Beginning of winter", "Daffodils bloom"),
    (11, 22, "Lesser snow", "Rainbows hide"),
    (11, 27, "Lesser snow", "North wind blows the leaves from the trees"),
    (12, 2, "Lesser snow", "Tachibana citrus leaves start to turn yellow"),
    (12, 7, "Greater snow", "Cold sets in, winter begins"),
    (12, 12, "Greater snow", "Bears start hibernating in their dens"),
    (12, 16, "Greater snow", "Salmon gather and swim upstream"),
    (12, 22, "Winter solstice", "Self-heal sprouts"),
    (12, 26, "Winter solstice", "Deer shed their antlers"),
];

/// The season and its five days, for a month and day.
pub fn of(month: u32, day: u32) -> (&'static str, &'static str) {
    let mut at = KO[KO.len() - 1];
    for k in KO {
        if (k.0, k.1) <= (month, day) {
            at = k;
        } else {
            break;
        }
    }
    (at.2, at.3)
}

pub fn today() -> (&'static str, &'static str) {
    use chrono::Datelike;
    let d = chrono::Local::now().date_naive();
    of(d.month(), d.day())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_fall_in_their_season() {
        assert_eq!(of(12, 15), ("Greater snow", "Bears start hibernating in their dens"));
        assert_eq!(of(12, 31), ("Winter solstice", "Deer shed their antlers"));
        assert_eq!(of(1, 1), ("Winter solstice", "Wheat sprouts under the snow"));
        assert_eq!(of(2, 3), ("Greater cold", "Hens start laying eggs"));
        assert_eq!(of(3, 28), ("Spring equinox", "First cherry blossoms"));
        let mut sorted = KO.to_vec();
        sorted.sort_by_key(|k| (k.0, k.1));
        assert_eq!(sorted, KO.to_vec());
    }
}

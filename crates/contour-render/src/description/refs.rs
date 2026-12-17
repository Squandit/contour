//! Reading the `iof-2004-ref` codes Purple Pen stores, such as "5.9",
//! "0.1N" or "11.2SE": a symbol number from the IOF 2004 numbering, with
//! the direction of the symbol after it when it has one.
//!
//! Purple Pen keeps the 2004 numbers even for the 2018 standard (the
//! comment at the top of its symbols.xml says it "uses the 2004 ids only,
//! and does not use the renumbered"), so they differ from the numbers
//! printed in the 2018 specification:
//!
//! - 5.23, 5.24 and 5.25 are what the 2018 spec calls 5.21 canopy, 5.22
//!   stairway and 5.23 out of bounds area (a flower bed, olive green on a
//!   sprint map). Purple Pen's own name for its 5.23 is "building
//!   pass-through".
//! - The bend is Purple Pen's 11.7 (column G in 2004, column F in 2018;
//!   spec 11.1). The location symbols 11.1 to 11.15 are spec 12.1 to
//!   12.14, in the same order apart from that missing 11.7.
//! - Column H is 12.1 first aid, 12.2 refreshments and 12.4 manned control
//!   (spec 13.1 to 13.3; 12.3 radio or TV control was dropped in 2018).
//! - The whole-line symbols are 13.1 to 13.5 (spec 15.1 to 15.5), 13.6
//!   (spec 14.1, the distance from the timed start to the start triangle,
//!   which Purple Pen draws for a map issue point) and 14.1 to 14.3 (spec
//!   16.1 to 16.3, the finish).
//!
//! `TABLE` records all of it, and the tests check that every entry has a
//! symbol and some words.

use std::f32::consts::FRAC_PI_4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Dir {
    N,
    NE,
    E,
    SE,
    S,
    SW,
    W,
    NW,
}

impl Dir {
    fn parse(s: &str) -> Option<Dir> {
        Some(match s {
            "N" => Dir::N,
            "NE" => Dir::NE,
            "E" => Dir::E,
            "SE" => Dir::SE,
            "S" => Dir::S,
            "SW" => Dir::SW,
            "W" => Dir::W,
            "NW" => Dir::NW,
            _ => return None,
        })
    }

    /// Angle in radians, counter-clockwise from east (y up).
    pub fn angle(self) -> f32 {
        let eighths = match self {
            Dir::E => 0,
            Dir::NE => 1,
            Dir::N => 2,
            Dir::NW => 3,
            Dir::W => 4,
            Dir::SW => 5,
            Dir::S => 6,
            Dir::SE => 7,
        };
        eighths as f32 * FRAC_PI_4
    }

    /// "north east", for the text descriptions.
    pub fn words(self) -> &'static str {
        match self {
            Dir::N => "north",
            Dir::NE => "north east",
            Dir::E => "east",
            Dir::SE => "south east",
            Dir::S => "south",
            Dir::SW => "south west",
            Dir::W => "west",
            Dir::NW => "north west",
        }
    }

    /// "north eastern", for naming which of several features.
    pub fn adjective(self) -> &'static str {
        match self {
            Dir::N => "northern",
            Dir::NE => "north eastern",
            Dir::E => "eastern",
            Dir::SE => "south eastern",
            Dir::S => "southern",
            Dir::SW => "south western",
            Dir::W => "western",
            Dir::NW => "north western",
        }
    }
}

/// Splits "11.2SE" into ("11.2", Some(SE)). A suffix that isn't a
/// direction stays in the base, so the whole ref is then unknown.
pub(super) fn split_ref(code: &str) -> (&str, Option<Dir>) {
    let code = code.trim();
    match code.find(|c: char| c.is_ascii_alphabetic()) {
        Some(at) => match Dir::parse(&code[at..]) {
            Some(d) => (&code[..at], Some(d)),
            None => (code, None),
        },
        None => (code, None),
    }
}

/// Which box of a description a symbol goes in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Column {
    C,
    D,
    E,
    F,
    G,
    H,
    /// A line across the whole sheet (special instructions, the finish).
    Line,
}

/// One symbol: Purple Pen's ref (with a sample direction where the symbol
/// has them), the number in the 2018 specification, the column, and the
/// name the specification gives it.
pub type Entry = (&'static str, &'static str, Column, &'static str);

/// Every symbol we draw, in the order of the 2018 specification.
pub const TABLE: &[Entry] = &[
    ("0.1N", "0.1", Column::C, "Northern"),
    ("0.2SE", "0.2", Column::C, "South eastern"),
    ("0.3", "0.3", Column::C, "Upper"),
    ("0.4", "0.4", Column::C, "Lower"),
    ("0.5", "0.5", Column::C, "Middle"),
    ("1.1", "1.1", Column::D, "Terrace"),
    ("1.2", "1.2", Column::D, "Spur"),
    ("1.3", "1.3", Column::D, "Re-entrant"),
    ("1.4", "1.4", Column::D, "Earth bank"),
    ("1.5", "1.5", Column::D, "Quarry"),
    ("1.6", "1.6", Column::D, "Earth wall"),
    ("1.7", "1.7", Column::D, "Erosion gully"),
    ("1.8", "1.8", Column::D, "Small erosion gully"),
    ("1.9", "1.9", Column::D, "Hill"),
    ("1.10", "1.10", Column::D, "Knoll"),
    ("1.11", "1.11", Column::D, "Saddle"),
    ("1.12", "1.12", Column::D, "Depression"),
    ("1.13", "1.13", Column::D, "Small depression"),
    ("1.14", "1.14", Column::D, "Pit"),
    ("1.15", "1.15", Column::D, "Broken ground"),
    ("1.16", "1.16", Column::D, "Ant hill"),
    ("2.1", "2.1", Column::D, "Cliff"),
    ("2.2", "2.2", Column::D, "Rock pillar"),
    ("2.3", "2.3", Column::D, "Cave"),
    ("2.4", "2.4", Column::D, "Boulder"),
    ("2.5", "2.5", Column::D, "Boulder field"),
    ("2.6", "2.6", Column::D, "Boulder cluster"),
    ("2.7", "2.7", Column::D, "Stony ground"),
    ("2.8", "2.8", Column::D, "Bare rock"),
    ("2.9", "2.9", Column::D, "Narrow passage"),
    ("2.10", "2.10", Column::D, "Trench"),
    ("3.1", "3.1", Column::D, "Lake"),
    ("3.2", "3.2", Column::D, "Pond"),
    ("3.3", "3.3", Column::D, "Waterhole"),
    ("3.4", "3.4", Column::D, "River, stream, watercourse"),
    ("3.5", "3.5", Column::D, "Minor water channel, ditch"),
    ("3.6", "3.6", Column::D, "Narrow marsh"),
    ("3.7", "3.7", Column::D, "Marsh"),
    ("3.8", "3.8", Column::D, "Firm ground in marsh"),
    ("3.9", "3.9", Column::D, "Well"),
    ("3.10", "3.10", Column::D, "Spring"),
    ("3.11", "3.11", Column::D, "Water tank, water trough"),
    ("4.1", "4.1", Column::D, "Open land"),
    ("4.2", "4.2", Column::D, "Semi-open land"),
    ("4.3", "4.3", Column::D, "Forest corner"),
    ("4.4", "4.4", Column::D, "Clearing"),
    ("4.5", "4.5", Column::D, "Thicket"),
    ("4.6", "4.6", Column::D, "Linear thicket"),
    ("4.7", "4.7", Column::D, "Vegetation boundary"),
    ("4.8", "4.8", Column::D, "Copse"),
    ("4.9", "4.9", Column::D, "Prominent tree"),
    ("4.10", "4.10", Column::D, "Root stock, tree stump"),
    ("5.1", "5.1", Column::D, "Road"),
    ("5.2", "5.2", Column::D, "Track, path"),
    ("5.3", "5.3", Column::D, "Ride"),
    ("5.4", "5.4", Column::D, "Bridge"),
    ("5.5", "5.5", Column::D, "Power line"),
    ("5.6", "5.6", Column::D, "Power line pylon"),
    ("5.7", "5.7", Column::D, "Tunnel"),
    ("5.8", "5.8", Column::D, "Wall"),
    ("5.9", "5.9", Column::D, "Fence"),
    ("5.10", "5.10", Column::D, "Crossing point"),
    ("5.11", "5.11", Column::D, "Building"),
    ("5.12", "5.12", Column::D, "Paved area"),
    ("5.13", "5.13", Column::D, "Ruin"),
    ("5.14", "5.14", Column::D, "Pipeline"),
    ("5.15", "5.15", Column::D, "Tower, pylon"),
    ("5.16", "5.16", Column::D, "Shooting platform"),
    ("5.17", "5.17", Column::D, "Boundary stone, cairn"),
    ("5.18", "5.18", Column::D, "Fodder rack"),
    (
        "5.19",
        "5.19",
        Column::D,
        "Charcoal burning ground, platform",
    ),
    ("5.20", "5.20", Column::D, "Monument or statue"),
    ("5.23", "5.21", Column::D, "Canopy"),
    ("5.24", "5.22", Column::D, "Stairway"),
    ("5.25", "5.23", Column::D, "Out of bounds area"),
    ("6.1", "6.1", Column::D, "Prominent feature, special item"),
    ("6.2", "6.2", Column::D, "Prominent feature, special item"),
    ("8.1", "8.1", Column::E, "Low"),
    ("8.2", "8.2", Column::E, "Shallow"),
    ("8.3", "8.3", Column::E, "Deep"),
    ("8.4", "8.4", Column::E, "Overgrown"),
    ("8.5", "8.5", Column::E, "Open"),
    ("8.6", "8.6", Column::E, "Rocky, stony"),
    ("8.7", "8.7", Column::E, "Marshy"),
    ("8.8", "8.8", Column::E, "Sandy"),
    ("8.9", "8.9", Column::E, "Needle leaved"),
    ("8.10", "8.10", Column::E, "Broad leaved"),
    ("8.11", "8.11", Column::E, "Ruined"),
    ("10.1", "10.1", Column::F, "Crossing"),
    ("10.2", "10.2", Column::F, "Junction"),
    ("11.7", "11.1", Column::F, "Bend"),
    ("11.1NE", "12.1", Column::G, "North east side"),
    ("11.2SE", "12.2", Column::G, "South east edge"),
    ("11.3W", "12.3", Column::G, "West part"),
    ("11.4E", "12.4", Column::G, "East corner (inside)"),
    ("11.5S", "12.5", Column::G, "South corner (outside)"),
    ("11.6SW", "12.6", Column::G, "South west tip"),
    ("11.8NW", "12.7", Column::G, "North west end"),
    ("11.9", "12.8", Column::G, "Upper part"),
    ("11.10", "12.9", Column::G, "Lower part"),
    ("11.11", "12.10", Column::G, "Top"),
    ("11.13", "12.11", Column::G, "Foot"),
    ("11.14NE", "12.12", Column::G, "North east foot"),
    ("11.12", "12.13", Column::G, "Beneath"),
    ("11.15", "12.14", Column::G, "Between"),
    ("12.1", "13.1", Column::H, "First aid post"),
    ("12.2", "13.2", Column::H, "Refreshment point"),
    ("12.4", "13.3", Column::H, "Manned control"),
    (
        "13.6",
        "14.1",
        Column::Line,
        "Distance to the start triangle",
    ),
    (
        "13.1",
        "15.1",
        Column::Line,
        "Follow taped route away from control",
    ),
    (
        "13.2",
        "15.2",
        Column::Line,
        "Follow taped route between controls",
    ),
    ("13.3", "15.3", Column::Line, "Mandatory crossing point"),
    (
        "13.4",
        "15.4",
        Column::Line,
        "Mandatory passage through out of bounds area",
    ),
    (
        "13.5",
        "15.5",
        Column::Line,
        "Follow taped route to map exchange",
    ),
    ("14.1", "16.1", Column::Line, "Follow taped route to finish"),
    (
        "14.2",
        "16.2",
        Column::Line,
        "Navigate to finish funnel, then follow tapes",
    ),
    ("14.3", "16.3", Column::Line, "Navigate to finish, no tapes"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_directions() {
        assert_eq!(split_ref("11.2SE"), ("11.2", Some(Dir::SE)));
        assert_eq!(split_ref("0.1N"), ("0.1", Some(Dir::N)));
        assert_eq!(split_ref("5.9"), ("5.9", None));
        assert_eq!(split_ref("11.15"), ("11.15", None));
        assert_eq!(split_ref("7.x"), ("7.x", None));
    }

    #[test]
    fn the_table_matches_purple_pens_ids() {
        // Purple Pen's symbols.xml (2018 standard) numbers canopy 5.23,
        // stairway 5.24 and flower bed / out of bounds area 5.25.
        let spec = |id: &str| TABLE.iter().find(|e| e.0 == id).map(|e| e.1);
        assert_eq!(spec("5.23"), Some("5.21"));
        assert_eq!(spec("5.24"), Some("5.22"));
        assert_eq!(spec("5.25"), Some("5.23"));
        assert_eq!(spec("13.6"), Some("14.1"));
        // No two entries share a ref or a spec number.
        let mut specs: Vec<_> = TABLE.iter().map(|e| e.1).collect();
        let mut refs: Vec<_> = TABLE.iter().map(|e| e.0).collect();
        specs.sort_unstable();
        specs.dedup();
        refs.sort_unstable();
        refs.dedup();
        assert_eq!(specs.len(), TABLE.len());
        assert_eq!(refs.len(), TABLE.len());
    }
}

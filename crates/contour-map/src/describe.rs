//! Every control description symbol of the IOF 2018 standard, by the column
//! it goes in, for the course setter's symbol picker.
//!
//! The list, the numbers (IOF 2004 numbering, which is what Purple Pen
//! stores in `iof-2004-ref`) and the English names come from Purple Pen's
//! own symbol table (`src/PurplePenCore/symbols.xml`, 2018 symbols only;
//! its internal variants such as `10.1single` are folded into the plain
//! number). Symbols that take a compass direction are listed once per
//! direction, clockwise from north, the way Purple Pen lists them, so a
//! picker can offer every direction and a search for "north side" finds
//! them. Column C uses `0.1` for N, E, S and W and `0.2` for the
//! diagonals.
//!
//! The whole-row symbols (taped routes, map issue point, finish lines...)
//! are under the column name `all`.

/// One symbol a description box can hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DescriptionSymbol {
    /// The ref as stored in a course file, such as `5.9` or `11.2SE`.
    pub iof_ref: &'static str,
    /// The English name, such as "South-east edge".
    pub name: &'static str,
    /// The words of the text description, as more to search for.
    pub words: &'static str,
}

const fn sym(iof_ref: &'static str, name: &'static str, words: &'static str) -> DescriptionSymbol {
    DescriptionSymbol {
        iof_ref,
        name,
        words,
    }
}

const COLUMN_C: &[DescriptionSymbol] = &[
    sym("0.1N", "Northern", "N"),
    sym("0.2NE", "North-eastern", "NE"),
    sym("0.1E", "Eastern", "E"),
    sym("0.2SE", "South-eastern", "SE"),
    sym("0.1S", "Southern", "S"),
    sym("0.2SW", "South-western", "SW"),
    sym("0.1W", "Western", "W"),
    sym("0.2NW", "North-western", "NW"),
    sym("0.3", "Upper", "upper"),
    sym("0.4", "Lower", "lower"),
    sym("0.5", "Middle", "middle"),
];

const COLUMN_D: &[DescriptionSymbol] = &[
    sym("1.1", "Terrace", "terrace"),
    sym("1.2", "Spur", "spur"),
    sym("1.3", "Reentrant", "reentrant"),
    sym("1.4", "Earth bank", "earth bank"),
    sym("1.5", "Quarry", "quarry"),
    sym("1.6", "Earth wall", "earth wall"),
    sym("1.7", "Erosion gully", "gully"),
    sym("1.8", "Small erosion gully", "small gully"),
    sym("1.9", "Hill", "hill"),
    sym("1.10", "Knoll", "knoll"),
    sym("1.11", "Saddle", "saddle"),
    sym("1.12", "Depression", "depression"),
    sym("1.13", "Small depression", "small depression"),
    sym("1.14", "Pit", "pit"),
    sym("1.15", "Broken ground", "broken ground"),
    sym("1.16", "Ant hill (termite mound)", "ant hill"),
    sym("2.1", "Cliff", "cliff"),
    sym("2.2", "Rock pillar", "rock pillar"),
    sym("2.3", "Cave", "cave"),
    sym("2.4", "Boulder", "boulder"),
    sym("2.5", "Boulder field", "boulder field"),
    sym("2.6", "Boulder cluster", "boulder cluster"),
    sym("2.7", "Stony ground", "stony ground"),
    sym("2.8", "Bare rock", "bare rock"),
    sym("2.9", "Narrow passage", "narrow passage"),
    sym("2.10", "Trench", "trench"),
    sym("3.1", "Lake", "lake"),
    sym("3.2", "Pond", "pond"),
    sym("3.3", "Water hole", "water hole"),
    sym("3.4", "River, stream, water course", "stream"),
    sym("3.5", "Minor water channel, ditch", "ditch"),
    sym("3.6", "Narrow marsh", "narrow marsh"),
    sym("3.7", "Marsh", "marsh"),
    sym("3.8", "Firm ground in marsh", "firm ground in marsh"),
    sym("3.9", "Well", "well"),
    sym("3.10", "Spring", "spring"),
    sym("3.11", "Water tank, trough", "water tank"),
    sym("4.1", "Open land", "open land"),
    sym("4.2", "Semi-open land", "semi-open land"),
    sym("4.3", "Forest corner", "forest corner"),
    sym("4.4", "Clearing", "clearing"),
    sym("4.5", "Thicket", "thicket"),
    sym("4.6", "Hedge, Linear thicket", "hedge"),
    sym("4.7", "Vegetation boundary", "vegetation boundary"),
    sym("4.8", "Copse", "copse"),
    sym("4.9", "Distinctive tree", "lone tree"),
    sym("4.10", "Tree stump, Root stock", "root stock"),
    sym("5.1", "Road", "road"),
    sym("5.2", "Track, Path", "path"),
    sym("5.3", "Ride", "ride"),
    sym("5.4", "Bridge", "bridge"),
    sym("5.5", "Power line", "power line"),
    sym("5.6", "Power line pylon", "power pylon"),
    sym("5.7", "Tunnel", "tunnel"),
    sym("5.8", "Stone wall", "stone wall"),
    sym("5.9", "Fence", "fence"),
    sym("5.10", "Crossing point", "crossing point"),
    sym("5.11", "Building", "building"),
    sym("5.12", "Paved area", "paved area"),
    sym("5.13", "Ruin", "ruin"),
    sym("5.14", "Pipeline", "pipeline"),
    sym("5.15", "Tower", "tower"),
    sym("5.16", "Shooting platform", "shooting platform"),
    sym("5.17", "Boundary stone, Cairn", "cairn"),
    sym("5.18", "Fodder rack", "fodder rack"),
    sym("5.19", "Charcoal burning ground", "charcoal burning ground"),
    sym("5.20", "Monument or statue", "statue"),
    sym("5.23", "Building pass-through", "building pass-through"),
    sym("5.24", "Stairway", "stairway"),
    sym("5.25", "Flower bed / Out of bounds area", "flower bed"),
    sym("5.26", "Railway", "railroad tracks"),
    sym("6.1", "Special item", "special item"),
    sym("6.2", "Special item", "special item"),
];

const COLUMN_E: &[DescriptionSymbol] = &[
    sym("8.1", "Low", "low"),
    sym("8.2", "Shallow", "shallow"),
    sym("8.3", "Deep", "deep"),
    sym("8.4", "Overgrown", "overgrown"),
    sym("8.5", "Open", "open"),
    sym("8.6", "Rocky, stony", "rocky"),
    sym("8.7", "Marshy", "marshy"),
    sym("8.8", "Sandy", "sandy"),
    sym("8.9", "Needle-leaved", "needle-leaved"),
    sym("8.10", "Broad-leaved", "broad-leaved"),
    sym("8.11", "Ruined", "ruined"),
];

const COLUMN_F: &[DescriptionSymbol] = &[
    sym("9.1", "Height of feature", "high"),
    sym("9.2", "Size of feature", "by"),
    sym("9.3", "Height of feature on slope", "to high"),
    sym("9.4", "Size of two features", "and"),
    sym("10.1", "Crossing", "and crossing"),
    sym("10.2", "Junction", "and junction"),
    sym("11.7", "Bend", "bend in"),
];

const COLUMN_G: &[DescriptionSymbol] = &[
    sym("11.1N", "North side", "N side of"),
    sym("11.1NE", "North-east side", "NE side of"),
    sym("11.1E", "East side", "E side of"),
    sym("11.1SE", "South-east side", "SE side of"),
    sym("11.1S", "South side", "S side of"),
    sym("11.1SW", "South-west side", "SW side of"),
    sym("11.1W", "West side", "W side of"),
    sym("11.1NW", "North-west side", "NW side of"),
    sym("11.2N", "North edge", "N edge of"),
    sym("11.2NE", "North-east edge", "NE edge of"),
    sym("11.2E", "East edge", "E edge of"),
    sym("11.2SE", "South-east edge", "SE edge of"),
    sym("11.2S", "South edge", "S edge of"),
    sym("11.2SW", "South-west edge", "SW edge of"),
    sym("11.2W", "West edge", "W edge of"),
    sym("11.2NW", "North-west edge", "NW edge of"),
    sym("11.3N", "North part", "N part of"),
    sym("11.3NE", "North-east part", "NE part of"),
    sym("11.3E", "East part", "E part of"),
    sym("11.3SE", "South-east part", "SE part of"),
    sym("11.3S", "South part", "S part of"),
    sym("11.3SW", "South-west part", "SW part of"),
    sym("11.3W", "West part", "W part of"),
    sym("11.3NW", "North-west part", "NW part of"),
    sym("11.4N", "North corner (inside)", "N inside corner of"),
    sym(
        "11.4NE",
        "North-east corner (inside)",
        "NE inside corner of",
    ),
    sym("11.4E", "East corner (inside)", "E inside corner of"),
    sym(
        "11.4SE",
        "South-east corner (inside)",
        "SE inside corner of",
    ),
    sym("11.4S", "South corner (inside)", "S inside corner of"),
    sym(
        "11.4SW",
        "South-west corner (inside)",
        "SW inside corner of",
    ),
    sym("11.4W", "West corner (inside)", "W inside corner of"),
    sym(
        "11.4NW",
        "North-west corner (inside)",
        "NW inside corner of",
    ),
    sym("11.5N", "North corner (outside)", "N outside corner of"),
    sym(
        "11.5NE",
        "North-east corner (outside)",
        "NE outside corner of",
    ),
    sym("11.5E", "East corner (outside)", "E outside corner of"),
    sym(
        "11.5SE",
        "South-east corner (outside)",
        "SE outside corner of",
    ),
    sym("11.5S", "South corner (outside)", "S outside corner of"),
    sym(
        "11.5SW",
        "South-west corner (outside)",
        "SW outside corner of",
    ),
    sym("11.5W", "West corner (outside)", "W outside corner of"),
    sym(
        "11.5NW",
        "North-west corner (outside)",
        "NW outside corner of",
    ),
    sym("11.6N", "North tip", "N tip of"),
    sym("11.6NE", "North-east tip", "NE tip of"),
    sym("11.6E", "East tip", "E tip of"),
    sym("11.6SE", "South-east tip", "SE tip of"),
    sym("11.6S", "South tip", "S tip of"),
    sym("11.6SW", "South-west tip", "SW tip of"),
    sym("11.6W", "West tip", "W tip of"),
    sym("11.6NW", "North-west tip", "NW tip of"),
    sym("11.8N", "North end", "N end of"),
    sym("11.8NE", "North-east end", "NE end of"),
    sym("11.8E", "East end", "E end of"),
    sym("11.8SE", "South-east end", "SE end of"),
    sym("11.8S", "South end", "S end of"),
    sym("11.8SW", "South-west end", "SW end of"),
    sym("11.8W", "West end", "W end of"),
    sym("11.8NW", "North-west end", "NW end of"),
    sym("11.14N", "North foot", "N foot of"),
    sym("11.14NE", "North-east foot", "NE foot of"),
    sym("11.14E", "East foot", "E foot of"),
    sym("11.14SE", "South-east foot", "SE foot of"),
    sym("11.14S", "South foot", "S foot of"),
    sym("11.14SW", "South-west foot", "SW foot of"),
    sym("11.14W", "West foot", "W foot of"),
    sym("11.14NW", "North-west foot", "NW foot of"),
    sym("11.9", "Upper part", "upper part of"),
    sym("11.10", "Lower part", "lower part of"),
    sym("11.11", "Top", "top of"),
    sym("11.12", "Beneath", "beneath"),
    sym("11.13", "Foot", "foot of"),
    sym("11.15", "Between", "between and"),
];

const COLUMN_H: &[DescriptionSymbol] = &[
    sym("12.1", "First aid post", "first aid"),
    sym("12.2", "Refreshment point", "water"),
    sym("12.4", "Control check", "manned"),
];

const COLUMN_ALL: &[DescriptionSymbol] = &[
    sym(
        "13.1",
        "Taped route away from control",
        "follow tapes away from control",
    ),
    sym(
        "13.2",
        "Taped route between controls",
        "follow tapes between controls",
    ),
    sym(
        "13.3",
        "Mandatory crossing point or points",
        "mandatory crossing point",
    ),
    sym("13.4", "Mandatory passage", "mandatory passage"),
    sym("13.5", "Map exchange", "follow tapes to map exchange"),
    sym("15.6", "Map flip", "Flip map over"),
    sym("13.6", "Map issue point", "to start"),
    sym("14.1", "Taped route to finish", "follow tapes to finish"),
    sym(
        "14.2",
        "Navigate to finish funnel",
        "navigate to finish funnel",
    ),
    sym(
        "14.3",
        "Navigate to finish (no tapes)",
        "navigate to finish",
    ),
];

/// The boxes of a description, in order, then the whole-row symbols.
pub const COLUMNS: [&str; 7] = ["C", "D", "E", "F", "G", "H", "all"];

/// What a column holds, in the words of the IOF description sheet.
pub fn column_title(column: &str) -> &'static str {
    match normal_column(column).as_deref() {
        Some("C") => "Which one",
        Some("D") => "Feature",
        Some("E") => "Detail",
        Some("F") => "Size or junction",
        Some("G") => "Where on the feature",
        Some("H") => "Other information",
        Some("all") => "Whole line",
        _ => "",
    }
}

fn normal_column(column: &str) -> Option<String> {
    let c = column.trim();
    if c.eq_ignore_ascii_case("all") {
        return Some("all".to_string());
    }
    let mut chars = c.chars();
    let first = chars.next()?.to_ascii_uppercase();
    (chars.next().is_none() && ('C'..='H').contains(&first)).then(|| first.to_string())
}

/// Every symbol that goes in `column` (C to H, or `all`), in the order a
/// picker lists them. Empty for anything else.
pub fn symbols_for(column: &str) -> &'static [DescriptionSymbol] {
    match normal_column(column).as_deref() {
        Some("C") => COLUMN_C,
        Some("D") => COLUMN_D,
        Some("E") => COLUMN_E,
        Some("F") => COLUMN_F,
        Some("G") => COLUMN_G,
        Some("H") => COLUMN_H,
        Some("all") => COLUMN_ALL,
        _ => &[],
    }
}

/// The symbol with this ref in `column`.
pub fn find(column: &str, iof_ref: &str) -> Option<&'static DescriptionSymbol> {
    symbols_for(column).iter().find(|s| s.iof_ref == iof_ref)
}

/// The English name of a ref in `column`, if it is an IOF 2018 symbol
/// there.
pub fn name_of(column: &str, iof_ref: &str) -> Option<&'static str> {
    find(column, iof_ref).map(|s| s.name)
}

/// Lower case, with punctuation turned into spaces, so "North-east" and
/// "north east" match each other.
fn plain(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '.' {
                c.to_ascii_lowercase()
            } else {
                ' '
            }
        })
        .collect()
}

/// How well one word of a search matches a symbol: lower is better, `None`
/// is no match. An exact number beats the start of a number beats the
/// start of the name beats a word anywhere in the name or text.
fn match_rank(symbol: &DescriptionSymbol, word: &str) -> Option<u8> {
    let number = symbol.iof_ref.to_ascii_lowercase();
    if number == word {
        return Some(0);
    }
    if number.starts_with(word) {
        return Some(1);
    }
    let name = plain(symbol.name);
    if name.starts_with(word) || name.split_whitespace().any(|w| w.starts_with(word)) {
        return Some(2);
    }
    let haystack = format!("{name} {}", plain(symbol.words));
    haystack.contains(word).then_some(3)
}

/// The symbols of `column` that match what was typed, best first. Every
/// word typed has to match the number (the start of it), the name or the
/// words of the text description, so `boulder`, `5.9`, `north side` and
/// `gully` all work. An empty search gives the whole list.
pub fn search(column: &str, query: &str) -> Vec<&'static DescriptionSymbol> {
    let words: Vec<String> = plain(query)
        .split_whitespace()
        .map(str::to_string)
        .collect();
    let mut hits: Vec<(u8, usize, &'static DescriptionSymbol)> = symbols_for(column)
        .iter()
        .enumerate()
        .filter_map(|(i, s)| {
            let mut best = 0;
            for (n, w) in words.iter().enumerate() {
                let rank = match_rank(s, w)?;
                if n == 0 {
                    best = rank;
                }
            }
            Some((best, i, s))
        })
        .collect();
    hits.sort_by_key(|(rank, i, _)| (*rank, *i));
    hits.into_iter().map(|(_, _, s)| s).collect()
}

/// A ref as the editor wants it, from what was typed: `5.9`, or `11.2se`
/// as `11.2SE`. `None` when it isn't shaped like a ref.
pub fn typed_ref(text: &str) -> Option<String> {
    let t = text.trim();
    let head = t.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let candidate = format!("{head}{}", t[head.len()..].to_ascii_uppercase());
    crate::edit::is_valid_ref(&candidate).then_some(candidate)
}

/// One line of the picker's list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickerRow<'a> {
    /// Empties the box.
    Clear,
    Symbol(&'static DescriptionSymbol),
    /// A ref typed in that isn't in the IOF 2018 list for this column.
    Typed(&'a str),
}

/// The state of the symbol picker opened from a description box: a search
/// field over a list of every symbol for the column, with one line
/// highlighted. It does no drawing and knows nothing of the editor.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Picker {
    column: String,
    /// What is in the box now.
    current: Option<String>,
    query: String,
    /// The typed ref, kept for [`PickerRow::Typed`] to borrow.
    typed: Option<String>,
    highlight: usize,
}

/// Longest search that can be typed.
const MAX_QUERY: usize = 40;

impl Picker {
    /// A picker for `column`, with the symbol the box holds highlighted.
    pub fn new(column: &str, current: Option<&str>) -> Self {
        let mut picker = Picker {
            column: normal_column(column).unwrap_or_else(|| column.to_string()),
            current: current.map(str::to_string),
            query: String::new(),
            typed: None,
            highlight: 0,
        };
        picker.highlight = current
            .and_then(|c| {
                picker
                    .rows()
                    .iter()
                    .position(|r| matches!(r, PickerRow::Symbol(s) if s.iof_ref == c))
            })
            .unwrap_or(0);
        picker
    }

    pub fn column(&self) -> &str {
        &self.column
    }

    pub fn current(&self) -> Option<&str> {
        self.current.as_deref()
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn highlight(&self) -> usize {
        self.highlight
    }

    /// The lines to show: the matches of the search, best first; with
    /// nothing typed, "clear" first if the box holds something; and last
    /// the ref typed, when it is shaped like one and not in the list.
    pub fn rows(&self) -> Vec<PickerRow<'_>> {
        let mut rows = Vec::new();
        if self.query.trim().is_empty() && self.current.is_some() {
            rows.push(PickerRow::Clear);
        }
        let hits = search(&self.column, &self.query);
        let typed = self.typed.as_deref();
        let listed = typed.is_some_and(|t| hits.iter().any(|s| s.iof_ref == t));
        rows.extend(hits.into_iter().map(PickerRow::Symbol));
        if let (Some(t), false) = (typed, listed) {
            rows.push(PickerRow::Typed(t));
        }
        rows
    }

    fn retype(&mut self) {
        self.typed = typed_ref(&self.query);
        self.highlight = 0;
    }

    /// Adds typed text (control characters are ignored).
    pub fn type_char(&mut self, c: char) {
        if !c.is_control() && self.query.chars().count() < MAX_QUERY {
            self.query.push(c);
            self.retype();
        }
    }

    pub fn backspace(&mut self) {
        if self.query.pop().is_some() {
            self.retype();
        }
    }

    /// Moves the highlight `by` lines, stopping at the first and last.
    pub fn move_highlight(&mut self, by: isize) {
        let last = self.rows().len().saturating_sub(1);
        self.highlight = self.highlight.saturating_add_signed(by).min(last);
    }

    pub fn home(&mut self) {
        self.highlight = 0;
    }

    pub fn end(&mut self) {
        self.highlight = self.rows().len().saturating_sub(1);
    }

    /// What picking line `row` puts in the box: `Some(None)` empties it,
    /// `Some(Some(ref))` fills it. `None` when there is no such line.
    pub fn choice(&self, row: usize) -> Option<Option<String>> {
        Some(match self.rows().get(row)? {
            PickerRow::Clear => None,
            PickerRow::Symbol(s) => Some(s.iof_ref.to_string()),
            PickerRow::Typed(t) => Some((*t).to_string()),
        })
    }

    /// The same for the highlighted line (Enter).
    pub fn chosen(&self) -> Option<Option<String>> {
        self.choice(self.highlight)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::is_valid_ref;

    #[test]
    fn every_column_has_its_symbols() {
        let counts: Vec<usize> = COLUMNS.iter().map(|c| symbols_for(c).len()).collect();
        assert_eq!(counts, [11, 73, 11, 7, 70, 3, 10]);
        assert!(symbols_for("x").is_empty());
        assert_eq!(symbols_for("d").len(), 73, "case does not matter");
        for c in COLUMNS {
            assert!(!column_title(c).is_empty(), "{c}");
        }
    }

    #[test]
    fn every_ref_is_valid_named_and_listed_once() {
        for c in COLUMNS {
            for s in symbols_for(c) {
                assert!(is_valid_ref(s.iof_ref), "{c} {}", s.iof_ref);
                assert!(!s.name.is_empty(), "{c} {}", s.iof_ref);
                assert_eq!(
                    symbols_for(c)
                        .iter()
                        .filter(|x| x.iof_ref == s.iof_ref)
                        .count(),
                    1,
                    "{c} {}",
                    s.iof_ref
                );
            }
        }
    }

    #[test]
    fn the_list_matches_the_iof_2018_columns() {
        // Numbers per column, by the first part: C is 0, D is 1 to 6, E is
        // 8, F is 9 to 11.7, G is 11, H is 12, whole lines 13 to 15.
        let head = |r: &str| r.split('.').next().unwrap().parse::<u32>().unwrap();
        assert!(symbols_for("C").iter().all(|s| head(s.iof_ref) == 0));
        assert!(
            symbols_for("D")
                .iter()
                .all(|s| (1..=6).contains(&head(s.iof_ref)))
        );
        assert!(symbols_for("E").iter().all(|s| head(s.iof_ref) == 8));
        assert!(symbols_for("H").iter().all(|s| head(s.iof_ref) == 12));
        assert!(
            symbols_for("all")
                .iter()
                .all(|s| (13..=15).contains(&head(s.iof_ref)))
        );
        // 2018 moved the bend to column F and added the stairway, railway
        // and trench; the radio control is gone.
        assert!(find("F", "11.7").is_some() && find("G", "11.7").is_none());
        assert_eq!(name_of("D", "5.24"), Some("Stairway"));
        assert_eq!(name_of("D", "5.26"), Some("Railway"));
        assert_eq!(name_of("D", "2.10"), Some("Trench"));
        assert!(find("H", "12.3").is_none());
        assert_eq!(name_of("D", "2.4"), Some("Boulder"));
        assert_eq!(name_of("G", "11.2SE"), Some("South-east edge"));
        assert_eq!(name_of("C", "0.2NE"), Some("North-eastern"));
        assert_eq!(name_of("C", "0.1N"), Some("Northern"));
    }

    #[test]
    fn directions_come_in_a_full_clockwise_set() {
        let g = symbols_for("G");
        let sides: Vec<&str> = g
            .iter()
            .map(|s| s.iof_ref)
            .filter(|r| {
                r.starts_with("11.1") && r.as_bytes()[4..].iter().all(u8::is_ascii_uppercase)
            })
            .collect();
        assert_eq!(
            sides,
            [
                "11.1N", "11.1NE", "11.1E", "11.1SE", "11.1S", "11.1SW", "11.1W", "11.1NW"
            ]
        );
        // Feet and ends have their eight as well, and "top" has none.
        for base in [
            "11.1", "11.2", "11.3", "11.4", "11.5", "11.6", "11.8", "11.14",
        ] {
            for d in ["N", "NE", "E", "SE", "S", "SW", "W", "NW"] {
                assert!(find("G", &format!("{base}{d}")).is_some(), "{base}{d}");
            }
        }
        assert!(find("G", "11.11").is_some());
        assert!(find("G", "11.11N").is_none());
    }

    #[test]
    fn searching_by_number_name_and_words() {
        let refs = |column: &str, q: &str| -> Vec<&'static str> {
            search(column, q).iter().map(|s| s.iof_ref).collect()
        };
        // All of them for nothing typed.
        assert_eq!(search("D", "").len(), 73);
        assert_eq!(search("D", "   ").len(), 73);
        // By name; the best match first.
        let boulders = refs("D", "boulder");
        assert_eq!(boulders[0], "2.4");
        assert!(boulders.contains(&"2.5") && boulders.contains(&"2.6"));
        assert_eq!(boulders.len(), 3, "{boulders:?}");
        // By number: an exact number first, then those that start so.
        assert_eq!(refs("D", "5.9")[0], "5.9");
        let fives = refs("D", "5.");
        assert!(fives.iter().all(|r| r.starts_with("5.")), "{fives:?}");
        assert_eq!(refs("D", "5.1")[0], "5.1");
        assert!(refs("D", "5.1").contains(&"5.10"));
        // By a word of the text description or an everyday name.
        assert_eq!(refs("D", "gully")[0], "1.7");
        assert!(refs("D", "cairn").contains(&"5.17"));
        // Directions, however they are spelt.
        let north = refs("G", "north");
        assert_eq!(
            north.len(),
            24,
            "three of the eight directions, for eight symbols"
        );
        assert!(refs("G", "north side").contains(&"11.1N"));
        assert!(refs("G", "north east side").contains(&"11.1NE"));
        assert!(refs("G", "North-East side").contains(&"11.1NE"));
        assert_eq!(refs("G", "11.2se"), ["11.2SE"]);
        // Every word has to match.
        assert!(refs("D", "boulder fence").is_empty());
        assert!(refs("D", "zzz").is_empty());
        // Other columns.
        assert_eq!(refs("E", "stony")[0], "8.6");
        assert!(refs("all", "finish").contains(&"14.3"));
        assert_eq!(refs("C", "north").len(), 3);
    }

    #[test]
    fn typed_refs_are_tidied() {
        assert_eq!(typed_ref(" 5.9 ").as_deref(), Some("5.9"));
        assert_eq!(typed_ref("11.2se").as_deref(), Some("11.2SE"));
        assert_eq!(typed_ref("boulder"), None);
        assert_eq!(typed_ref("5."), None);
        assert_eq!(typed_ref(""), None);
    }

    #[test]
    fn the_picker_opens_on_what_the_box_holds() {
        let p = Picker::new("D", Some("2.4"));
        let rows = p.rows();
        // "Clear" comes first, then every symbol.
        assert_eq!(rows[0], PickerRow::Clear);
        assert_eq!(rows.len(), 1 + 73);
        assert!(matches!(rows[p.highlight()], PickerRow::Symbol(s) if s.iof_ref == "2.4"));
        let empty = Picker::new("D", None);
        assert_eq!(empty.rows().len(), 73);
        assert_eq!(empty.highlight(), 0);
        assert_eq!(empty.chosen(), Some(Some("1.1".to_string())));
    }

    #[test]
    fn typing_narrows_the_list_and_enter_takes_the_best_match() {
        let mut p = Picker::new("D", Some("5.9"));
        for c in "boulder".chars() {
            p.type_char(c);
        }
        assert_eq!(p.query(), "boulder");
        assert_eq!(p.rows().len(), 3, "no Clear while searching");
        assert_eq!(p.highlight(), 0);
        assert_eq!(p.chosen(), Some(Some("2.4".to_string())));
        p.move_highlight(1);
        assert_eq!(p.chosen(), Some(Some("2.5".to_string())));
        p.move_highlight(10);
        assert_eq!(
            p.chosen(),
            Some(Some("2.6".to_string())),
            "stops at the end"
        );
        p.move_highlight(-10);
        assert_eq!(p.highlight(), 0, "and at the start");
        for _ in 0..7 {
            p.backspace();
        }
        assert_eq!(p.query(), "");
        assert_eq!(p.rows().len(), 74, "Clear is back");
        p.backspace();
        p.type_char('\n');
        assert_eq!(p.query(), "", "control characters are ignored");
    }

    #[test]
    fn a_ref_that_is_not_in_the_list_can_still_be_typed() {
        let mut p = Picker::new("D", None);
        for c in "7.77".chars() {
            p.type_char(c);
        }
        assert_eq!(p.rows(), vec![PickerRow::Typed("7.77")]);
        assert_eq!(p.chosen(), Some(Some("7.77".to_string())));
        // A listed ref isn't offered twice.
        let mut q = Picker::new("D", None);
        for c in "5.9".chars() {
            q.type_char(c);
        }
        let typed = q
            .rows()
            .iter()
            .filter(|r| matches!(r, PickerRow::Typed(_)))
            .count();
        assert_eq!(typed, 0);
        assert_eq!(q.chosen(), Some(Some("5.9".to_string())));
        // Nothing matching, nothing chosen.
        let mut r = Picker::new("D", None);
        for c in "zzz".chars() {
            r.type_char(c);
        }
        assert!(r.rows().is_empty());
        assert_eq!(r.chosen(), None);
    }

    #[test]
    fn clearing_gives_an_empty_box() {
        let p = Picker::new("G", Some("11.2SE"));
        assert_eq!(p.choice(0), Some(None));
        assert_eq!(p.choice(10_000), None);
        assert_eq!(p.column(), "G");
        assert_eq!(p.current(), Some("11.2SE"));
    }
}

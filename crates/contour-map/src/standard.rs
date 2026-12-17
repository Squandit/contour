//! The symbol numbers of the two mapping standards, with their official
//! names. ISOM 2017-2 and ISSprOM 2019-2 reuse numbers, and several
//! numbers mean something else (or nothing) in the other one, so code that
//! branches on a symbol number checks itself against these lists.
//!
//! Only major numbers are listed (101, not 101.1). Sources:
//!
//! - ISOM 2017-2: the IOF specification (the January 2019 adjusted version,
//!   FEDO's Spanish edition `ISOM-2017-II-v2019.pdf`, symbol headings
//!   `NNN name (P|L|A)`), and OpenOrienteering Mapper's symbol set
//!   `symbol sets/src/ISOM 2017-2_15000.xmap`. The two agree except that
//!   Mapper has no 509 Railway, which the IOF specification has. Impassable
//!   vegetation (411) was in ISOM 2017 but is gone from 2017-2; Mapper keeps
//!   it as a hidden symbol "from ISOM 2017, first edition".
//! - ISSprOM 2019-2: the IOF specification, revision 6 (January 2024; the
//!   Czech and Polish editions `issprom2019-2rev6cz.pdf` and the PZOS 2022
//!   edition), cross-checked with Mapper's `ISSprOM 2019_4000.xmap`. Mapper's
//!   set is still the first edition of ISSprOM 2019 and differs from 2019-2
//!   in the vegetation numbers: there 410 is impassable vegetation and there
//!   is no fight vegetation, while 2019-2 has 410 fight and 411 impassable
//!   (as ISOM did in 2017), and 2019-2 adds 509 railway, 533 area with
//!   obstacles and a new 105 small earth wall.
//!
//! Course-setting overprint (701 to 715) is included because the same
//! numbers are used in map files. Clubs add their own numbers (541 play
//! equipment, 544 poles, 4xx and 9xx for text); those are not listed.

use crate::map::MapStandard;

/// ISOM 2017-2, forest and bush maps: (major number, name).
pub const ISOM_2017_2: &[(u32, &str)] = &[
    (101, "Contour"),
    (102, "Index contour"),
    (103, "Form line"),
    (104, "Earth bank"),
    (105, "Earth wall"),
    (106, "Ruined earth wall"),
    (107, "Erosion gully"),
    (108, "Small erosion gully"),
    (109, "Small knoll"),
    (110, "Small elongated knoll"),
    (111, "Small depression"),
    (112, "Pit"),
    (113, "Broken ground"),
    (114, "Very broken ground"),
    (115, "Prominent landform feature"),
    (201, "Impassable cliff"),
    (202, "Cliff"),
    (203, "Rocky pit or cave"),
    (204, "Boulder"),
    (205, "Large boulder"),
    (206, "Gigantic boulder"),
    (207, "Boulder cluster"),
    (208, "Boulder field"),
    (209, "Dense boulder field"),
    (210, "Stony ground, slow running"),
    (211, "Stony ground, walk"),
    (212, "Stony ground, fight"),
    (213, "Sandy ground"),
    (214, "Bare rock"),
    (215, "Trench"),
    (301, "Uncrossable body of water"),
    (302, "Shallow body of water"),
    (303, "Waterhole"),
    (304, "Crossable watercourse"),
    (305, "Small crossable watercourse"),
    (306, "Minor/seasonal water channel"),
    (307, "Uncrossable marsh"),
    (308, "Marsh"),
    (309, "Narrow marsh"),
    (310, "Indistinct marsh"),
    (311, "Well, fountain or water tank"),
    (312, "Spring"),
    (313, "Prominent water feature"),
    (401, "Open land"),
    (402, "Open land with scattered trees"),
    (403, "Rough open land"),
    (404, "Rough open land with scattered trees"),
    (405, "Forest"),
    (406, "Vegetation: slow running"),
    (407, "Vegetation: slow running, good visibility"),
    (408, "Vegetation: walk"),
    (409, "Vegetation: walk, good visibility"),
    (410, "Vegetation: fight"),
    (412, "Cultivated land"),
    (413, "Orchard"),
    (414, "Vineyard or similar"),
    (415, "Distinct cultivation boundary"),
    (416, "Distinct vegetation boundary"),
    (417, "Prominent large tree"),
    (418, "Prominent bush or tree"),
    (419, "Prominent vegetation feature"),
    (501, "Paved area"),
    (502, "Wide road"),
    (503, "Road"),
    (504, "Vehicle track"),
    (505, "Footpath"),
    (506, "Small footpath"),
    (507, "Less distinct small footpath"),
    (508, "Narrow ride"),
    (509, "Railway"),
    (510, "Power line, cableway or skilift"),
    (511, "Major power line"),
    (512, "Bridge / tunnel"),
    (513, "Wall"),
    (514, "Ruined wall"),
    (515, "Impassable wall"),
    (516, "Fence"),
    (517, "Ruined fence"),
    (518, "Impassable fence"),
    (519, "Crossing point"),
    (520, "Area that shall not be entered"),
    (521, "Building"),
    (522, "Canopy"),
    (523, "Ruin"),
    (524, "High tower"),
    (525, "Small tower"),
    (526, "Cairn"),
    (527, "Fodder rack"),
    (528, "Prominent line feature"),
    (529, "Prominent impassable line feature"),
    (530, "Prominent man-made feature - ring"),
    (531, "Prominent man-made feature - x"),
    (532, "Stairway"),
    (601, "Magnetic north line"),
    (602, "Registration mark"),
    (603, "Spot height"),
    (701, "Start"),
    (702, "Map issue point"),
    (703, "Control point"),
    (704, "Control number"),
    (705, "Course line"),
    (706, "Finish"),
    (707, "Marked route"),
    (708, "Out-of-bounds boundary"),
    (709, "Out-of-bounds area"),
    (710, "Crossing point"),
    (711, "Out-of-bounds route"),
    (712, "First aid post"),
    (713, "Refreshment point"),
];

/// ISSprOM 2019-2, sprint maps: (major number, name).
pub const ISSPROM_2019_2: &[(u32, &str)] = &[
    (101, "Contour"),
    (102, "Index contour"),
    (103, "Form line"),
    (104, "Earth bank"),
    (105, "Small earth wall"),
    (107, "Erosion gully or trench"),
    (108, "Small erosion gully"),
    (109, "Small knoll"),
    (110, "Small elongated knoll"),
    (111, "Small depression"),
    (112, "Pit or hole"),
    (113, "Broken ground"),
    (115, "Prominent landform feature"),
    (201, "Impassable cliff"),
    (202, "Passable rock face"),
    (203, "Rocky pit or cave"),
    (204, "Boulder"),
    (205, "Large boulder"),
    (206, "Gigantic boulder or rock pillar"),
    (207, "Boulder cluster"),
    (208, "Boulder field"),
    (210, "Stony ground"),
    (213, "Open sandy ground"),
    (214, "Bare rock"),
    (301, "Uncrossable body of water"),
    (302, "Crossable body of water"),
    (303, "Waterhole"),
    (305, "Small crossable watercourse"),
    (306, "Minor / seasonal watercourse"),
    (307, "Uncrossable marsh"),
    (308, "Marsh"),
    (309, "Narrow marsh"),
    (310, "Indistinct marsh"),
    (311, "Small fountain or well"),
    (312, "Spring"),
    (313, "Prominent water feature"),
    (401, "Open land"),
    (402, "Open land with scattered trees"),
    (403, "Rough open land"),
    (404, "Rough open land with scattered trees"),
    (405, "Forest"),
    (406, "Vegetation: slow running"),
    (407, "Vegetation: slow running, good visibility"),
    (408, "Vegetation: walk"),
    (409, "Vegetation: walk, good visibility"),
    (410, "Vegetation: fight"),
    (411, "Impassable vegetation"),
    (412, "Cultivated land"),
    (413, "Orchard"),
    (414, "Vineyard or similar"),
    (415, "Distinct cultivation boundary"),
    (416, "Distinct vegetation boundary"),
    (417, "Prominent large tree"),
    (418, "Prominent bush or small tree"),
    (419, "Prominent vegetation feature"),
    (501, "Paved area"),
    (505, "Unpaved footpath or track"),
    (506, "Small unpaved footpath or track"),
    (507, "Less distinct small path"),
    (508, "Narrow ride"),
    (509, "Railway"),
    (510, "Power line, cableway or skilift"),
    (511, "Major power line"),
    (512, "Bridge, underpass or tunnel"),
    (513, "Passable wall"),
    (515, "Impassable wall"),
    (516, "Passable fence or railing"),
    (518, "Impassable fence or railing"),
    (519, "Crossing point (optional)"),
    (520, "Area that shall not be entered"),
    (521, "Building"),
    (522, "Canopy"),
    (524, "High tower"),
    (525, "Small tower"),
    (526, "Cairn, memorial, small monument or boundary stone"),
    (527, "Fodder rack"),
    (528, "Prominent line feature"),
    (529, "Prominent impassable line feature"),
    (530, "Prominent man-made feature - ring"),
    (531, "Prominent man-made feature - x"),
    (532, "Stairway"),
    (533, "Area with obstacles"),
    (601, "Magnetic north line"),
    (701, "Start"),
    (702, "Map issue point"),
    (703, "Control point"),
    (704, "Control number"),
    (705, "Course line"),
    (706, "Finish"),
    (707, "Marked route"),
    (708, "Out-of-bounds boundary"),
    (709, "Out-of-bounds area"),
    (710, "Crossing point"),
    (714, "Temporary construction or closed area"),
];

/// The official symbols of a standard.
pub fn symbols(standard: MapStandard) -> &'static [(u32, &'static str)] {
    match standard {
        MapStandard::Isom2017 => ISOM_2017_2,
        MapStandard::Issprom2019 => ISSPROM_2019_2,
    }
}

/// The official name of a major symbol number, or `None` if the standard
/// has no such symbol.
pub fn official_name(standard: MapStandard, major: u32) -> Option<&'static str> {
    symbols(standard)
        .iter()
        .find(|(m, _)| *m == major)
        .map(|(_, name)| *name)
}

/// Whether the standard defines a symbol with this major number.
pub fn is_official(standard: MapStandard, major: u32) -> bool {
    official_name(standard, major).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_are_sorted_and_unique() {
        for list in [ISOM_2017_2, ISSPROM_2019_2] {
            for w in list.windows(2) {
                assert!(w[0].0 < w[1].0, "{} then {}", w[0].0, w[1].0);
            }
        }
    }

    #[test]
    fn numbers_that_moved_between_editions() {
        let isom = MapStandard::Isom2017;
        let sprint = MapStandard::Issprom2019;
        // ISOM 2000 numbers that the 2017 editions no longer use that way.
        assert_eq!(official_name(isom, 104), Some("Earth bank"));
        assert_eq!(official_name(isom, 109), Some("Small knoll"));
        assert_eq!(official_name(isom, 113), Some("Broken ground"));
        assert_eq!(official_name(isom, 115), Some("Prominent landform feature"));
        assert_eq!(official_name(isom, 116), None);
        assert_eq!(official_name(isom, 117), None);
        // Impassable vegetation: gone from ISOM 2017-2, back in the sprint
        // standard, which numbers its vegetation like ISOM 2017.
        assert_eq!(official_name(isom, 411), None);
        assert_eq!(official_name(sprint, 411), Some("Impassable vegetation"));
        assert_eq!(official_name(sprint, 410), Some("Vegetation: fight"));
        // The sprint standard has no very broken ground, trench or ruin.
        for m in [114, 209, 211, 212, 215, 304, 502, 503, 504, 514, 517, 523] {
            assert!(!is_official(sprint, m), "{m}");
        }
        assert!(is_official(isom, 304));
        // The out-of-bounds boundary is 708 in both.
        assert_eq!(official_name(isom, 708), official_name(sprint, 708));
    }
}

//! English wording of descriptions, following the IOF 2018 names ("Boulder,
//! north east side"), for the text version of the sheet.

use super::refs::{Dir, split_ref};

/// The feature names of columns D and E (sections 1 to 6), by the IOF 2004
/// number Purple Pen stores.
fn feature(base: &str) -> Option<&'static str> {
    Some(match base {
        "1.1" => "Terrace",
        "1.2" => "Spur",
        "1.3" => "Re-entrant",
        "1.4" => "Earth bank",
        "1.5" => "Quarry",
        "1.6" => "Earth wall",
        "1.7" => "Erosion gully",
        "1.8" => "Small erosion gully",
        "1.9" => "Hill",
        "1.10" => "Knoll",
        "1.11" => "Saddle",
        "1.12" => "Depression",
        "1.13" => "Small depression",
        "1.14" => "Pit",
        "1.15" => "Broken ground",
        "1.16" => "Ant hill",
        "2.1" => "Cliff",
        "2.2" => "Rock pillar",
        "2.3" => "Cave",
        "2.4" => "Boulder",
        "2.5" => "Boulder field",
        "2.6" => "Boulder cluster",
        "2.7" => "Stony ground",
        "2.8" => "Bare rock",
        "2.9" => "Narrow passage",
        "2.10" => "Trench",
        "3.1" => "Lake",
        "3.2" => "Pond",
        "3.3" => "Waterhole",
        "3.4" => "Stream",
        "3.5" => "Ditch",
        "3.6" => "Narrow marsh",
        "3.7" => "Marsh",
        "3.8" => "Firm ground in marsh",
        "3.9" => "Well",
        "3.10" => "Spring",
        "3.11" => "Water tank",
        "4.1" => "Open land",
        "4.2" => "Semi-open land",
        "4.3" => "Forest corner",
        "4.4" => "Clearing",
        "4.5" => "Thicket",
        "4.6" => "Linear thicket",
        "4.7" => "Vegetation boundary",
        "4.8" => "Copse",
        "4.9" => "Prominent tree",
        "4.10" => "Root stock",
        "5.1" => "Road",
        "5.2" => "Path",
        "5.3" => "Ride",
        "5.4" => "Bridge",
        "5.5" => "Power line",
        "5.6" => "Power line pylon",
        "5.7" => "Tunnel",
        "5.8" => "Stone wall",
        "5.9" => "Fence",
        "5.10" => "Crossing point",
        "5.11" => "Building",
        "5.12" => "Paved area",
        "5.13" => "Ruin",
        "5.14" => "Pipeline",
        "5.15" => "Tower",
        "5.16" => "Shooting platform",
        "5.17" => "Boundary stone",
        "5.18" => "Fodder rack",
        "5.19" => "Charcoal burning ground",
        "5.20" => "Monument or statue",
        "5.23" => "Canopy",
        "5.24" => "Stairway",
        "5.25" => "Out of bounds area",
        "6.1" | "6.2" => "Special item",
        _ => return None,
    })
}

/// Column E appearance words.
fn appearance(base: &str) -> Option<&'static str> {
    Some(match base {
        "8.1" => "low",
        "8.2" => "shallow",
        "8.3" => "deep",
        "8.4" => "overgrown",
        "8.5" => "open",
        "8.6" => "rocky",
        "8.7" => "marshy",
        "8.8" => "sandy",
        "8.9" => "needle leaved",
        "8.10" => "broad leaved",
        "8.11" => "ruined",
        _ => return None,
    })
}

/// "north east side" and the like, for column G. `Between` and `Bend`
/// are handled by the caller.
fn location(base: &str, dir: Option<Dir>) -> Option<String> {
    let d = dir.map_or("", Dir::words);
    let with = |what: &str| {
        if d.is_empty() {
            what.to_string()
        } else {
            format!("{d} {what}")
        }
    };
    Some(match base {
        "11.1" => with("side"),
        "11.2" => with("edge"),
        "11.3" => with("part"),
        "11.4" => with("corner (inside)"),
        "11.5" => with("corner (outside)"),
        "11.6" => with("tip"),
        "11.8" => with("end"),
        "11.9" => "upper part".into(),
        "11.10" => "lower part".into(),
        "11.11" => "top".into(),
        "11.12" => "beneath".into(),
        "11.13" => "foot".into(),
        "11.14" => with("foot"),
        _ => return None,
    })
}

/// Column H, other information, in the specification's words.
fn other_information(base: &str) -> Option<&'static str> {
    Some(match base {
        "12.1" => "first aid post",
        "12.2" => "refreshment point",
        "12.4" => "manned control",
        _ => return None,
    })
}

/// "northern", "upper" and so on, for column C.
fn which(base: &str, dir: Option<Dir>) -> Option<String> {
    Some(match base {
        "0.1" => dir.unwrap_or(Dir::N).adjective().into(),
        "0.2" => dir.unwrap_or(Dir::SE).adjective().into(),
        "0.3" => "upper".into(),
        "0.4" => "lower".into(),
        "0.5" => "middle".into(),
        _ => return None,
    })
}

fn lower_first(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_lowercase().chain(c).collect(),
        None => String::new(),
    }
}

fn upper_first(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

/// "thicket" to "thickets", "boundary stone" to "boundary stones".
fn plural(noun: &str) -> String {
    if noun.ends_with(['s', 'x']) || noun.ends_with("ch") || noun.ends_with("sh") {
        format!("{noun}es")
    } else if let Some(stem) = noun.strip_suffix('y')
        && !stem.ends_with(['a', 'e', 'i', 'o', 'u'])
    {
        format!("{stem}ies")
    } else {
        format!("{noun}s")
    }
}

/// How a ref we have no wording for appears in text, so nothing is lost.
fn unknown(code: &str) -> String {
    format!("[{code}]")
}

/// One control's description in words, from the refs in columns C to H
/// (any of which may be missing).
pub(super) fn control_text(boxes: &[Option<String>; 6]) -> String {
    let [c, d, e, f, g, h] = boxes.each_ref().map(|b| b.as_deref());
    let mut head = match d {
        Some(code) => {
            let (base, _) = split_ref(code);
            feature(base).map_or_else(|| unknown(code), lower_first)
        }
        None => String::new(),
    };
    let e_split = e.map(split_ref);
    let e_feature = e_split.and_then(|(base, _)| feature(base).map(lower_first));
    let e_look = e_split.and_then(|(base, _)| appearance(base));
    let f_base = f.map(|f| split_ref(f).0);
    let g_split = g.map(split_ref);
    let between = g_split.is_some_and(|(base, _)| base == "11.15");

    let mut tail = Vec::new();
    if let (Some(second), Some(kind)) =
        (&e_feature, f_base.filter(|b| *b == "10.1" || *b == "10.2"))
    {
        let kind = if kind == "10.1" {
            "crossing"
        } else {
            "junction"
        };
        head = if *second == head {
            format!("{head} {kind}")
        } else {
            format!("{} / {} {kind}", upper_first(&head), upper_first(second))
        };
    } else if between {
        head = match &e_feature {
            Some(second) if *second != head => format!("between {head} and {second}"),
            _ => format!("between {}", plural(&head)),
        };
    } else {
        if let Some(second) = &e_feature {
            tail.push(second.clone());
        }
        if let Some(look) = e_look {
            tail.push(look.to_string());
        } else if let Some(code) = e
            && e_feature.is_none()
        {
            tail.push(unknown(code));
        }
    }
    if f_base == Some("11.7") {
        head.push_str(" bend");
    } else if let Some(code) = f
        && !matches!(f_base, Some("10.1" | "10.2"))
    {
        // Dimensions (section 9) carry numbers we don't read yet.
        tail.push(unknown(code));
    }
    if !between && let Some((base, dir)) = g_split {
        let code = g.unwrap_or_default();
        tail.push(location(base, dir).unwrap_or_else(|| unknown(code)));
    }
    if let Some(code) = h {
        let (base, _) = split_ref(code);
        tail.push(other_information(base).map_or_else(|| unknown(code), str::to_string));
    }

    if !between && let Some(code) = c {
        let (base, dir) = split_ref(code);
        let adjective = which(base, dir).unwrap_or_else(|| unknown(code));
        head = format!("{adjective} {head}");
    }
    let mut text = upper_first(head.trim());
    for part in tail {
        if !text.is_empty() {
            text.push_str(", ");
        }
        text.push_str(&part);
    }
    text
}

/// Words for the whole-line symbols (sections 13 and 14). `metres` is the
/// distance for the finish lines.
pub(super) fn special_text(code: &str, metres: Option<f64>) -> String {
    let (base, _) = split_ref(code);
    let distance = metres.map_or_else(String::new, |m| {
        format!("{m:.0} m from last control to finish. ")
    });
    match base {
        "13.1" => "Follow taped route away from control".into(),
        "13.2" => "Follow taped route between controls".into(),
        "13.3" => "Mandatory crossing point".into(),
        "13.4" => "Mandatory passage through out of bounds area".into(),
        "13.5" => "Follow taped route to map exchange".into(),
        "13.6" => match metres {
            Some(m) => format!("Distance to start triangle {m:.0} m"),
            None => "Map issue point".into(),
        },
        "14.1" => format!("{distance}Follow taped route"),
        "14.2" => format!("{distance}Navigate to finish funnel, then follow tapes"),
        "14.3" => format!("{distance}Navigate to finish. No tapes"),
        _ => unknown(code),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(c: &str, d: &str, e: &str, f: &str, g: &str) -> String {
        let opt = |s: &str| (!s.is_empty()).then(|| s.to_string());
        control_text(&[opt(c), opt(d), opt(e), opt(f), opt(g), None])
    }

    #[test]
    fn reads_like_the_spec() {
        assert_eq!(text("", "5.9", "", "", "11.8N"), "Fence, north end");
        assert_eq!(
            text("0.1N", "2.4", "", "", "11.1NE"),
            "Northern boulder, north east side"
        );
        assert_eq!(text("", "4.5", "4.5", "", "11.15"), "Between thickets");
        assert_eq!(
            text("", "2.4", "1.10", "", "11.15"),
            "Between boulder and knoll"
        );
        assert_eq!(text("", "5.2", "5.2", "10.1", ""), "Path crossing");
        assert_eq!(text("", "5.3", "3.4", "10.1", ""), "Ride / Stream crossing");
        assert_eq!(text("", "3.4", "", "11.7", ""), "Stream bend");
        assert_eq!(text("", "1.12", "", "", ""), "Depression");
        assert_eq!(
            text("0.5", "5.25", "", "", "11.2SW"),
            "Middle out of bounds area, south west edge"
        );
        assert_eq!(
            text("", "5.8", "8.11", "", "11.4SE"),
            "Stone wall, ruined, south east corner (inside)"
        );
    }

    #[test]
    fn other_information_is_in_words() {
        let all = |d: &str, h: &str| {
            control_text(&[
                None,
                Some(d.to_string()),
                None,
                None,
                None,
                Some(h.to_string()),
            ])
        };
        assert_eq!(all("2.4", "12.1"), "Boulder, first aid post");
        assert_eq!(all("2.4", "12.2"), "Boulder, refreshment point");
        assert_eq!(all("2.4", "12.4"), "Boulder, manned control");
    }

    #[test]
    fn unknown_refs_stay_visible() {
        assert_eq!(text("", "9.99", "", "", ""), "[9.99]");
        assert_eq!(text("", "2.4", "", "", "11.99"), "Boulder, [11.99]");
    }

    #[test]
    fn plurals() {
        assert_eq!(plural("thicket"), "thickets");
        assert_eq!(plural("boundary stone"), "boundary stones");
        assert_eq!(plural("copse"), "copses");
        assert_eq!(plural("rock face"), "rock faces");
        assert_eq!(plural("bush"), "bushes");
        assert_eq!(plural("quarry"), "quarries");
    }

    #[test]
    fn finish_lines() {
        assert_eq!(
            special_text("14.3", Some(380.0)),
            "380 m from last control to finish. Navigate to finish. No tapes"
        );
        assert_eq!(special_text("13.6", None), "Map issue point");
        assert_eq!(
            special_text("13.6", Some(150.0)),
            "Distance to start triangle 150 m"
        );
    }
}

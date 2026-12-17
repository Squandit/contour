//! Per-map corrections, stored beside the map as `<map>.contour.toml`.
//!
//! Everything the importer guesses can be overridden here, so a wrong guess
//! is fixed once and survives re-importing an updated map.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use toml_edit::{
    Array, ArrayOfTables, DocumentMut, InlineTable, Item, Table, TableLike, TomlError, Value,
};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MapSettings {
    pub contours: ContourSettings,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ContourSettings {
    /// Contour interval in metres.
    pub interval: f64,
    /// Contour groups to turn upside down (hills become hollows). Group
    /// numbers are printed by `contour terrain`.
    pub flip: Vec<usize>,
    /// Height in metres added to a group, to line it up with its neighbours.
    pub offset: BTreeMap<String, f64>,
    /// Points the player marked as high or low ground. These beat every
    /// clue the solver finds on the map.
    pub marks: Vec<HeightMark>,
}

/// A point marked as the top or bottom of a slope, in map paper mm (the
/// same coordinates as the OCAD file).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HeightMark {
    pub x: f64,
    pub y: f64,
    pub kind: MarkKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MarkKind {
    Top,
    Bottom,
}

impl Default for ContourSettings {
    fn default() -> Self {
        ContourSettings {
            interval: 5.0,
            flip: Vec::new(),
            offset: BTreeMap::new(),
            marks: Vec::new(),
        }
    }
}

impl ContourSettings {
    pub fn group_offset(&self, group: usize) -> f64 {
        self.offset.get(&group.to_string()).copied().unwrap_or(0.0)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SettingsError {
    #[error("can't read or write {0}: {1}")]
    Io(PathBuf, std::io::Error),
    #[error("{0}: {1}")]
    Parse(PathBuf, toml::de::Error),
    #[error("can't update {0}: {1}")]
    Edit(PathBuf, String),
}

impl MapSettings {
    /// Where the settings for a map live: `map.ocd` -> `map.contour.toml`.
    pub fn path_for(map: &Path) -> PathBuf {
        map.with_extension("contour.toml")
    }

    /// Loads the settings beside a map, or defaults if there are none.
    pub fn load_for(map: &Path) -> Result<Self, SettingsError> {
        let path = Self::path_for(map);
        match std::fs::read_to_string(&path) {
            Ok(text) => toml::from_str(&text).map_err(|e| SettingsError::Parse(path, e)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(SettingsError::Io(path, e)),
        }
    }

    /// Writes the settings beside a map and returns the file's path.
    ///
    /// An existing file is edited, not replaced: its comments, its order and
    /// every setting that didn't change stay as the owner wrote them (see
    /// [`MapSettings::merged_into`]).
    pub fn save_for(&self, map: &Path) -> Result<PathBuf, SettingsError> {
        let path = Self::path_for(map);
        let existing = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(SettingsError::Io(path, e)),
        };
        let text = self
            .merged_into(&existing)
            .map_err(|e| SettingsError::Edit(path.clone(), e))?;
        // Write a sibling first and rename it over the file, so a crash
        // never leaves half a file where the owner's corrections were.
        let temp = path.with_extension("toml.tmp");
        std::fs::write(&temp, text).map_err(|e| SettingsError::Io(temp.clone(), e))?;
        std::fs::rename(&temp, &path).map_err(|e| SettingsError::Io(path.clone(), e))?;
        Ok(path)
    }

    /// The text of a settings file holding these settings, made by editing
    /// `existing` (the file as it is now, or empty for a new one). Only what
    /// differs from `existing` is touched, so comments and formatting
    /// survive. Fails if `existing` isn't valid TOML, so a file that can't
    /// be understood is never overwritten.
    pub fn merged_into(&self, existing: &str) -> Result<String, String> {
        let fresh = existing.trim().is_empty();
        let old: MapSettings = if fresh {
            MapSettings::default()
        } else {
            toml::from_str(existing).map_err(|e| e.to_string())?
        };
        let mut doc: DocumentMut = existing.parse().map_err(|e: TomlError| e.to_string())?;
        if !doc.contains_key("contours") {
            let mut table = Table::new();
            if fresh {
                table.decor_mut().set_prefix(
                    "# Corrections for this map, written by the import screen.\n\
                     # See docs/design.md.\n\n",
                );
            }
            doc.insert("contours", Item::Table(table));
        }
        let contours = doc["contours"]
            .as_table_like_mut()
            .ok_or("contours is not a table")?;
        let (new, old) = (&self.contours, &old.contours);
        if fresh || new.interval != old.interval {
            set_value(contours, "interval", Value::from(new.interval));
        }
        if new.flip != old.flip {
            if new.flip.is_empty() {
                contours.remove("flip");
            } else {
                let groups = new.flip.iter().map(|&g| g as i64).collect::<Array>();
                set_value(contours, "flip", Value::Array(groups));
            }
        }
        if new.offset != old.offset {
            if new.offset.is_empty() {
                contours.remove("offset");
            } else {
                let mut groups = InlineTable::new();
                for (group, metres) in &new.offset {
                    groups.insert(group, Value::from(*metres));
                }
                set_value(contours, "offset", Value::InlineTable(groups));
            }
        }
        if new.marks != old.marks {
            edit_marks(contours, &new.marks);
        }
        Ok(doc.to_string())
    }
}

/// Sets a key's value in place, keeping the comment on its line and the
/// comments above it.
fn set_value(table: &mut dyn TableLike, key: &str, mut value: Value) {
    match table.get_mut(key) {
        Some(item) => {
            if let Some(old) = item.as_value() {
                *value.decor_mut() = old.decor().clone();
            }
            *item = Item::Value(value);
        }
        None => {
            table.insert(key, Item::Value(value));
        }
    }
}

/// Makes the `[[contours.marks]]` list match `marks`: marks already in the
/// file stay as they are (with their comments), gone ones are dropped and
/// new ones are added at the end.
fn edit_marks(contours: &mut dyn TableLike, marks: &[HeightMark]) {
    if marks.is_empty() {
        contours.remove("marks");
        return;
    }
    let mut wanted = marks.to_vec();
    if let Some(list) = contours
        .get_mut("marks")
        .and_then(Item::as_array_of_tables_mut)
    {
        list.retain(|table| {
            let Some(mark) = mark_in(table) else {
                return false;
            };
            match wanted.iter().position(|w| *w == mark) {
                Some(i) => {
                    wanted.remove(i);
                    true
                }
                None => false,
            }
        });
        for mark in &wanted {
            list.push(mark_table(mark));
        }
        return;
    }
    // Not there yet, or written as an inline array.
    let mut list = ArrayOfTables::new();
    for mark in &wanted {
        list.push(mark_table(mark));
    }
    contours.insert("marks", Item::ArrayOfTables(list));
}

fn mark_in(table: &Table) -> Option<HeightMark> {
    let number = |key: &str| {
        let item = table.get(key)?;
        item.as_float()
            .or_else(|| item.as_integer().map(|i| i as f64))
    };
    let kind = match table.get("kind")?.as_str()? {
        "top" => MarkKind::Top,
        "bottom" => MarkKind::Bottom,
        _ => return None,
    };
    Some(HeightMark {
        x: number("x")?,
        y: number("y")?,
        kind,
    })
}

fn mark_table(mark: &HeightMark) -> Table {
    let mut table = Table::new();
    table["x"] = toml_edit::value(mark.x);
    table["y"] = toml_edit::value(mark.y);
    table["kind"] = toml_edit::value(match mark.kind {
        MarkKind::Top => "top",
        MarkKind::Bottom => "bottom",
    });
    table
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_to_five_metres() {
        let s: MapSettings = toml::from_str("").unwrap();
        assert_eq!(s.contours.interval, 5.0);
    }

    #[test]
    fn reads_overrides() {
        let s: MapSettings =
            toml::from_str("[contours]\ninterval = 1.0\nflip = [1]\noffset = { 0 = 2.5 }\n")
                .unwrap();
        assert_eq!(s.contours.interval, 1.0);
        assert_eq!(s.contours.flip, [1]);
        assert_eq!(s.contours.group_offset(0), 2.5);
        assert_eq!(s.contours.group_offset(3), 0.0);
    }

    #[test]
    fn reads_marks() {
        let s: MapSettings =
            toml::from_str("[[contours.marks]]\nx = 10.0\ny = 20.5\nkind = \"top\"\n").unwrap();
        assert_eq!(s.contours.marks[0].kind, MarkKind::Top);
        assert_eq!(s.contours.marks[0].y, 20.5);
    }

    /// A real-shaped file, with its comments.
    const SPRINT: &str = r#"# Corrections for the sprint test map. See docs/design.md.

[contours]
# The file name says it: this map uses 1 m contours.
interval = 1.0

# The park sits on top of a hill and the top field is the highest point.
[[contours.marks]]
x = 87.1
y = 76.5
kind = "top"
"#;

    fn mark(x: f64, y: f64, kind: MarkKind) -> HeightMark {
        HeightMark { x, y, kind }
    }

    #[test]
    fn existing_files_stay_readable() {
        let s: MapSettings = toml::from_str(SPRINT).unwrap();
        assert_eq!(s.contours.interval, 1.0);
        assert_eq!(s.contours.marks, [mark(87.1, 76.5, MarkKind::Top)]);
    }

    #[test]
    fn saving_unchanged_settings_leaves_the_file_alone() {
        let s: MapSettings = toml::from_str(SPRINT).unwrap();
        assert_eq!(s.merged_into(SPRINT).unwrap(), SPRINT);
    }

    #[test]
    fn edits_keep_comments_and_round_trip() {
        let mut s: MapSettings = toml::from_str(SPRINT).unwrap();
        s.contours.interval = 2.5;
        s.contours.marks.push(mark(10.0, 20.25, MarkKind::Bottom));
        s.contours.flip = vec![3, 4];
        s.contours.offset.insert("2".into(), -1.5);
        let text = s.merged_into(SPRINT).unwrap();
        assert_eq!(toml::from_str::<MapSettings>(&text).unwrap(), s);
        assert!(text.contains("# Corrections for the sprint test map."));
        assert!(text.contains("# The file name says it: this map uses 1 m contours."));
        assert!(text.contains("# The park sits on top of a hill"));

        // Taking the original mark away drops it (and only it).
        s.contours.marks.remove(0);
        let text = s.merged_into(&text).unwrap();
        assert_eq!(toml::from_str::<MapSettings>(&text).unwrap(), s);
        assert!(!text.contains("87.1"));

        // And back to nothing.
        let empty = MapSettings::default();
        let text = empty.merged_into(&text).unwrap();
        let back = toml::from_str::<MapSettings>(&text).unwrap();
        assert_eq!(back.contours.marks, []);
        assert_eq!(back.contours.flip, [] as [usize; 0]);
        assert!(back.contours.offset.is_empty());
    }

    #[test]
    fn a_new_file_round_trips() {
        let mut s = MapSettings::default();
        s.contours.interval = 2.5;
        s.contours.flip = vec![1];
        s.contours.offset.insert("0".into(), 0.5);
        s.contours.marks = vec![
            mark(1.0, 2.0, MarkKind::Top),
            mark(3.5, 4.5, MarkKind::Bottom),
        ];
        let text = s.merged_into("").unwrap();
        assert_eq!(toml::from_str::<MapSettings>(&text).unwrap(), s);
        assert!(text.contains("[[contours.marks]]"));
        // An untouched default still writes its interval, so the file says it.
        let text = MapSettings::default().merged_into("").unwrap();
        assert!(text.contains("interval = 5.0"));
    }

    #[test]
    fn a_file_that_cannot_be_read_is_not_overwritten() {
        let s = MapSettings::default();
        assert!(s.merged_into("[contours\ninterval = ").is_err());
    }

    #[test]
    fn saves_beside_the_map() {
        let dir = std::env::temp_dir().join(format!("contour-settings-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let map = dir.join("map.ocd");
        let mut s = MapSettings::default();
        s.contours.interval = 2.0;
        s.contours.marks.push(mark(5.0, 6.0, MarkKind::Top));
        let path = s.save_for(&map).unwrap();
        assert_eq!(path, dir.join("map.contour.toml"));
        assert_eq!(MapSettings::load_for(&map).unwrap(), s);
        s.contours.marks.clear();
        s.save_for(&map).unwrap();
        assert_eq!(MapSettings::load_for(&map).unwrap(), s);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn settings_path() {
        assert_eq!(
            MapSettings::path_for(Path::new("maps/x/map.ocd")),
            PathBuf::from("maps/x/map.contour.toml")
        );
    }
}

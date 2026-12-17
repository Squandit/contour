//! Where the course setter reads and writes course files, and the rules
//! that keep it from overwriting the owner's own.

use std::io;
use std::path::{Path, PathBuf};

/// What a saved Purple Pen file is called until the setter names it. It is
/// never `courses.ppen`, which is the file Purple Pen itself writes.
pub const DEFAULT_SAVE_NAME: &str = "courses-edited.ppen";

/// The course files beside a map that can be opened for editing: every
/// `.ppen` (`courses.ppen` first), then every `courses*.xml`.
pub fn course_sources(map: &Path) -> Vec<PathBuf> {
    let Some(dir) = map.parent() else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .filter(|p| {
            let name = file_name(p).to_ascii_lowercase();
            name.ends_with(".ppen") || (name.starts_with("courses") && name.ends_with(".xml"))
        })
        .collect();
    let rank = |p: &PathBuf| {
        let name = file_name(p).to_ascii_lowercase();
        (
            !name.ends_with(".ppen"),
            name != "courses.ppen",
            name.clone(),
        )
    };
    files.sort_by_key(rank);
    files
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The name to save under when `opened` was the file being edited: its own
/// name if it is one the setter made before (`...-edited.ppen`), else
/// [`DEFAULT_SAVE_NAME`].
pub fn default_save_name(opened: Option<&Path>) -> String {
    match opened.map(file_name) {
        Some(name) if name.to_ascii_lowercase().ends_with("-edited.ppen") => name,
        _ => DEFAULT_SAVE_NAME.to_string(),
    }
}

/// Turns what was typed into a file name with extension `ext` (no dot):
/// any folder part is dropped, a missing extension is added, and names
/// that are empty or hidden are refused.
pub fn clean_file_name(typed: &str, ext: &str) -> Option<String> {
    let name = typed.trim().rsplit(['/', '\\']).next()?.trim();
    let dotted = format!(".{ext}");
    let stem = if name.to_ascii_lowercase().ends_with(&dotted) {
        &name[..name.len() - dotted.len()]
    } else {
        name
    };
    let stem = stem.trim();
    if stem.is_empty()
        || stem.starts_with('.')
        || stem
            .chars()
            .any(|c| c.is_control() || ":*?\"<>|".contains(c))
    {
        return None;
    }
    Some(format!("{stem}{dotted}"))
}

/// The IOF XML name that goes with a saved Purple Pen name:
/// `courses-edited.ppen` gives `courses-edited.xml`.
pub fn iof_name_for(save_name: &str) -> String {
    let stem = save_name
        .strip_suffix(".ppen")
        .or_else(|| save_name.strip_suffix(".PPEN"))
        .unwrap_or(save_name);
    format!("{stem}.xml")
}

/// A file called `name` beside the map.
pub fn beside(map: &Path, name: &str) -> PathBuf {
    map.with_file_name(name)
}

/// Where the course being run is written for the loader to read: a file in
/// the system's temporary folder, so running never touches the map's
/// folder.
pub fn run_file(map_name: &str) -> PathBuf {
    let safe: String = map_name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    std::env::temp_dir().join(format!("contour-setter-{safe}.ppen"))
}

/// Writes a file whole or not at all: to a side file first, then renamed
/// into place, so a failed save can't leave half a course file.
pub fn write_text(path: &Path, text: &str) -> io::Result<()> {
    let side = path.with_extension("tmp-contour");
    std::fs::write(&side, text)?;
    std::fs::rename(&side, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&side);
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("contour-files-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn sources_list_the_owners_file_first() {
        let dir = temp("sources");
        for name in [
            "map.ocd",
            "b.ppen",
            "courses-edited.ppen",
            "courses.ppen",
            "courses.xml",
            "notes.xml",
        ] {
            std::fs::write(dir.join(name), b"").unwrap();
        }
        let names: Vec<String> = course_sources(&dir.join("map.ocd"))
            .iter()
            .map(|p| file_name(p))
            .collect();
        assert_eq!(
            names,
            [
                "courses.ppen",
                "b.ppen",
                "courses-edited.ppen",
                "courses.xml"
            ]
        );
        assert!(course_sources(Path::new("/no/such/folder/map.ocd")).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_default_name_never_replaces_purple_pens_file() {
        assert_eq!(default_save_name(None), "courses-edited.ppen");
        assert_eq!(
            default_save_name(Some(Path::new("m/courses.ppen"))),
            "courses-edited.ppen"
        );
        assert_eq!(
            default_save_name(Some(Path::new("m/sprint-edited.ppen"))),
            "sprint-edited.ppen"
        );
        assert_eq!(
            default_save_name(Some(Path::new("m/courses.xml"))),
            "courses-edited.ppen"
        );
    }

    #[test]
    fn typed_names_are_made_safe() {
        assert_eq!(
            clean_file_name("  my courses ", "ppen").as_deref(),
            Some("my courses.ppen")
        );
        assert_eq!(
            clean_file_name("Final.PPEN", "ppen").as_deref(),
            Some("Final.ppen")
        );
        // A folder part can't send the file elsewhere.
        assert_eq!(
            clean_file_name("../../etc/passwd", "ppen").as_deref(),
            Some("passwd.ppen")
        );
        assert_eq!(
            clean_file_name("C:\\maps\\x.ppen", "ppen").as_deref(),
            Some("x.ppen")
        );
        assert_eq!(clean_file_name("", "ppen"), None);
        assert_eq!(clean_file_name("  ", "ppen"), None);
        assert_eq!(clean_file_name(".ppen", "ppen"), None);
        assert_eq!(clean_file_name(".hidden", "ppen"), None);
        assert_eq!(clean_file_name("a*b", "ppen"), None);
        assert_eq!(clean_file_name("dir/", "ppen"), None);
    }

    #[test]
    fn iof_names_follow_the_saved_name() {
        assert_eq!(iof_name_for("courses-edited.ppen"), "courses-edited.xml");
        assert_eq!(iof_name_for("odd"), "odd.xml");
        assert_eq!(
            beside(Path::new("maps/a/map.ocd"), "x.ppen"),
            Path::new("maps/a/x.ppen")
        );
        assert!(run_file("town park").ends_with("contour-setter-town-park.ppen"));
    }

    #[test]
    fn writing_replaces_whole_files_and_leaves_no_side_file() {
        let dir = temp("write");
        let file = dir.join("c.ppen");
        write_text(&file, "one").unwrap();
        write_text(&file, "two").unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "two");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        // A missing folder is an error, not a panic.
        assert!(write_text(&dir.join("missing/c.ppen"), "x").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

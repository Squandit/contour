//! Finding maps on disk for the menus: every `<folder>/map.ocd` in a maps
//! folder, plus any map named on the command line, each with the course
//! file beside it. [`catalog`] lists a map once for every Purple Pen file
//! beside it, so courses saved from the in-game course setter
//! (`courses-edited.ppen` and the like) can be run from the menu too.

use std::path::{Path, PathBuf};

/// A map file and its courses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapFiles {
    /// What to call the map: its folder (such as `puit-de-laven`) when the
    /// file is `map.ocd`, else the file's own name.
    pub name: String,
    pub map: PathBuf,
    /// `courses.ppen` beside the map, else `courses.xml`.
    pub courses: Option<PathBuf>,
}

impl MapFiles {
    /// The files for one map, with its courses found beside it.
    pub fn for_map(map: &Path) -> Self {
        let is_map_ocd = map
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("map.ocd"));
        let folder = map
            .parent()
            .and_then(Path::file_name)
            .filter(|_| is_map_ocd);
        let name = folder.or_else(|| map.file_stem()).map_or_else(
            || map.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        MapFiles {
            name,
            map: map.to_path_buf(),
            courses: courses_beside(map),
        }
    }
}

/// The course file next to a map: `courses.ppen`, else `courses.xml`.
pub fn courses_beside(map: &Path) -> Option<PathBuf> {
    ["courses.ppen", "courses.xml"]
        .iter()
        .map(|name| map.with_file_name(name))
        .find(|p| p.is_file())
}

/// The same map with another course file, named after that file so the
/// menu can tell them apart: "puit-de-laven: courses-edited".
fn with_courses(files: &MapFiles, courses: &Path) -> MapFiles {
    let stem = courses
        .file_stem()
        .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
    MapFiles {
        name: format!("{}: {stem}", files.name),
        map: files.map.clone(),
        courses: Some(courses.to_path_buf()),
    }
}

/// `files`, then one more entry for every other Purple Pen file beside its
/// map (see [`crate::files::course_sources`]). IOF XML files only count
/// when there is no Purple Pen file at all, as in [`courses_beside`], so an
/// XML export next to its .ppen doesn't show up twice.
fn each_course_file(files: MapFiles) -> Vec<MapFiles> {
    let others: Vec<PathBuf> = crate::files::course_sources(&files.map)
        .into_iter()
        .filter(|p| {
            p.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("ppen"))
        })
        .filter(|p| Some(p) != files.courses.as_ref())
        .collect();
    let extra: Vec<MapFiles> = others.iter().map(|p| with_courses(&files, p)).collect();
    std::iter::once(files).chain(extra).collect()
}

/// Every `*/map.ocd` in `dir`, sorted by name. A folder that doesn't
/// exist or can't be read gives an empty list.
pub fn find_maps(dir: &Path) -> Vec<MapFiles> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut maps: Vec<MapFiles> = entries
        .filter_map(Result::ok)
        .map(|e| e.path().join("map.ocd"))
        .filter(|p| p.is_file())
        .map(|p| MapFiles::for_map(&p))
        .collect();
    maps.sort_by(|a, b| a.name.cmp(&b.name));
    maps
}

/// The maps in `dir`, with `extra` maps (such as one given on the command
/// line) first. A map found both ways is listed once, but a map with more
/// than one Purple Pen file beside it is listed once per file.
pub fn catalog(dir: &Path, extra: &[PathBuf]) -> Vec<MapFiles> {
    let same = |a: &Path, b: &Path| match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    };
    let mut maps: Vec<MapFiles> = Vec::new();
    for m in extra
        .iter()
        .map(|p| MapFiles::for_map(p))
        .chain(find_maps(dir))
    {
        if !maps.iter().any(|seen| same(&seen.map, &m.map)) {
            maps.push(m);
        }
    }
    maps.into_iter().flat_map(each_course_file).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo_maps() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../maps")
    }

    #[test]
    fn finds_the_test_maps() {
        let maps = find_maps(&repo_maps());
        let puit = maps.iter().find(|m| m.name == "puit-de-laven").unwrap();
        assert!(puit.map.ends_with("puit-de-laven/map.ocd"));
        assert!(puit.courses.as_ref().unwrap().ends_with("courses.ppen"));
        // Folders with only an .omap are left out.
        assert!(maps.iter().all(|m| m.map.is_file()));
        assert!(!maps.iter().any(|m| m.name == "croatia-park"));
        assert!(find_maps(Path::new("/no/such/folder")).is_empty());
    }

    #[test]
    fn extra_maps_come_first_once() {
        let dir = repo_maps();
        let puit = dir.join("puit-de-laven/../puit-de-laven/map.ocd");
        let maps = catalog(&dir, std::slice::from_ref(&puit));
        assert_eq!(maps[0].map, puit);
        assert_eq!(maps.iter().filter(|m| m.name == "puit-de-laven").count(), 1);
    }

    #[test]
    fn every_ppen_beside_a_map_is_listed() {
        let tmp = std::env::temp_dir().join(format!("contour-catalog-ppen-{}", std::process::id()));
        let wood = tmp.join("wood");
        std::fs::create_dir_all(&wood).unwrap();
        for name in [
            "map.ocd",
            "courses.ppen",
            "courses.xml",
            "courses-edited.ppen",
        ] {
            std::fs::write(wood.join(name), b"").unwrap();
        }
        let maps = catalog(&tmp, &[]);
        let names: Vec<&str> = maps.iter().map(|m| m.name.as_str()).collect();
        // The XML export of the .ppen is not listed again.
        assert_eq!(names, ["wood", "wood: courses-edited"]);
        assert!(maps[0].courses.as_ref().unwrap().ends_with("courses.ppen"));
        assert!(
            maps[1]
                .courses
                .as_ref()
                .unwrap()
                .ends_with("courses-edited.ppen")
        );
        assert_eq!(maps[0].map, maps[1].map);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn names() {
        let tmp = std::env::temp_dir().join(format!("contour-catalog-{}", std::process::id()));
        let club = tmp.join("club");
        std::fs::create_dir_all(&club).unwrap();
        std::fs::write(club.join("forest.ocd"), b"").unwrap();
        std::fs::write(club.join("courses.xml"), b"").unwrap();
        let m = MapFiles::for_map(&club.join("forest.ocd"));
        assert_eq!(m.name, "forest");
        assert!(m.courses.unwrap().ends_with("courses.xml"));
        // A map.ocd is named after its folder, and a .ppen wins over XML.
        std::fs::write(club.join("map.ocd"), b"").unwrap();
        std::fs::write(club.join("courses.ppen"), b"").unwrap();
        let m = MapFiles::for_map(&club.join("map.ocd"));
        assert_eq!(m.name, "club");
        assert!(m.courses.unwrap().ends_with("courses.ppen"));
        assert_eq!(find_maps(&tmp).len(), 1);
        let _ = std::fs::remove_dir_all(&tmp);
    }
}

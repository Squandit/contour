//! File readers. Each one turns a file into `contour-map` types.
//!
//! - [`ocad`]: OCAD maps, version 9 and newer.
//! - [`ppen`]: Purple Pen event files (courses and controls).
//! - [`iof`]: IOF XML 3.0 course data.
//! - [`catalog`]: finding maps and their course files on disk.
//! - [`files`]: where the course setter saves, and what it may overwrite.

pub mod catalog;
pub mod files;
pub mod iof;
pub mod ocad;
pub mod ppen;

use std::path::Path;

use contour_map::{Event, Map};

#[derive(Debug, thiserror::Error)]
pub enum FormatError {
    #[error("can't read file: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid file: {0}")]
    Invalid(String),
    #[error("unsupported: {0}")]
    Unsupported(String),
    #[error("XML error: {0}")]
    Xml(#[from] roxmltree::Error),
}

/// Reads an OCAD map from disk.
pub fn read_map(path: impl AsRef<Path>) -> Result<Map, FormatError> {
    ocad::read(&std::fs::read(path)?)
}

/// Reads courses from disk: Purple Pen (.ppen) or IOF XML 3.0 (.xml).
pub fn read_event(path: impl AsRef<Path>) -> Result<Event, FormatError> {
    let path = path.as_ref();
    let text = std::fs::read_to_string(path)?;
    let is_iof = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("xml"))
        || text.contains("<CourseData");
    if is_iof {
        iof::read(&text)
    } else {
        ppen::read(&text)
    }
}

//! The map model every other crate works with.
//!
//! Holds symbols (with their ISOM codes), map objects, colours and the course
//! model. Geometry is in paper millimetres with y pointing north; use
//! [`Map::to_ground`] for metres. No file parsing and no Bevy here; readers
//! live in `contour-formats`.

pub mod check;
pub mod color;
pub mod course;
pub mod describe;
pub mod edit;
pub mod extras;
pub mod geometry;
pub mod map;
pub mod shapes;
pub mod standard;
pub mod symbol;

pub use color::{Cmyk, Color, ColorId};
pub use course::{Control, ControlKind, Course, CourseControl, Event};
pub use edit::{EditError, Editor};
pub use extras::{CourseRef, CourseSet, Extras, RawXml, Special};
pub use geometry::{Path, Point, Rect, Segment, SubPath};
pub use map::{Geometry, Map, MapObject, MapStandard};
pub use shapes::{Pick, Shape};
pub use symbol::{Symbol, SymbolCode, SymbolId, SymbolKind};

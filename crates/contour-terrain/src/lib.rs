//! Builds the world from a map.
//!
//! Heightfield from contours, rasters baked from map areas (runnability,
//! visibility, ground type, forbidden areas) and placement of point and line
//! features. No Bevy here.

pub mod air;
pub mod clip;
pub mod collision;
pub mod course;
pub mod edge;
pub mod extrema;
pub mod grid;
pub mod heights;
pub mod rasters;
pub mod settings;
pub mod shade;

pub use air::Air;
pub use collision::{LowWall, Obstacles, obstacles, obstacles_with};
pub use course::{Cause, PlaceConfig, Placement, Placer, place_controls, with_event_limits};
pub use edge::Edge;
pub use extrema::{ExtremaOptions, Extremum, find_extrema};
pub use grid::Grid;
pub use heights::{ContourLine, Terrain, build};
pub use rasters::{Rasters, SymbolEffect, bake};
pub use settings::{ContourSettings, HeightMark, MapSettings, MarkKind};
pub use shade::{ShadeOptions, Shaded, shade};

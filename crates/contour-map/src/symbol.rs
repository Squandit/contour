//! Map symbols. Lengths are in paper mm, angles in radians counter-clockwise.
//!
//! Line and area symbols keep OCAD's own pattern parameters rather than a
//! simplified version, so the renderer can reproduce how OCAD draws them.

use std::fmt;

use crate::color::ColorId;
use crate::geometry::{Path, Point};

/// Index into [`crate::Map::symbols`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SymbolId(pub u32);

/// A symbol number such as 501.201: the ISOM/ISSprOM code and the club's
/// own sub-number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SymbolCode {
    pub major: u32,
    pub minor: u32,
}

impl SymbolCode {
    pub const fn new(major: u32, minor: u32) -> Self {
        SymbolCode { major, minor }
    }
}

impl fmt::Display for SymbolCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineCap {
    Flat,
    Round,
    /// Tapers to a point. Drawn as round for now, as Mapper does.
    Pointed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineJoin {
    Bevel,
    Round,
    Miter,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stroke {
    pub color: ColorId,
    pub width: f64,
    pub cap: LineCap,
    pub join: LineJoin,
}

/// One drawing element of a point symbol, or of a pattern inside a line or
/// area symbol. Coordinates are relative to the symbol's origin.
#[derive(Clone, Debug, PartialEq)]
pub struct Element {
    pub color: ColorId,
    pub shape: ElementShape,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ElementShape {
    Line {
        path: Path,
        width: f64,
        cap: LineCap,
        join: LineJoin,
    },
    Area {
        path: Path,
    },
    /// A ring. `radius` is to the centre of the stroke.
    Circle {
        center: Point,
        radius: f64,
        width: f64,
    },
    Dot {
        center: Point,
        radius: f64,
    },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PointSymbol {
    pub elements: Vec<Element>,
    pub rotatable: bool,
}

impl PointSymbol {
    pub fn is_empty(&self) -> bool {
        self.elements.is_empty()
    }
}

/// OCAD's dash and symbol spacing parameters for a line, in mm.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LinePattern {
    pub main_length: f64,
    pub end_length: f64,
    pub main_gap: f64,
    pub sec_gap: f64,
    pub end_gap: f64,
    /// Minimum number of primary symbols (OCAD stores this minus one).
    pub min_symbols: i32,
    /// Primary symbols placed together at each spot.
    pub symbols_per_spot: i32,
    /// Distance between symbols at the same spot.
    pub symbol_distance: f64,
}

impl LinePattern {
    pub fn is_dashed(&self) -> bool {
        self.main_length > 0.0 && (self.main_gap > 0.0 || self.sec_gap > 0.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DoubleMode {
    Continuous,
    LeftDashed,
    BothDashed,
    AllDashed,
}

/// Roads, tracks, and anything else drawn as two parallel borders with an
/// optional fill between them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DoubleLine {
    pub mode: DoubleMode,
    pub width: f64,
    pub fill: Option<ColorId>,
    pub left: Option<(ColorId, f64)>,
    pub right: Option<(ColorId, f64)>,
    pub dash_length: f64,
    pub gap: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LineSymbol {
    pub main: Option<Stroke>,
    pub pattern: LinePattern,
    /// Gap kept clear at the start and end of the line.
    pub start_offset: f64,
    pub end_offset: f64,
    pub double: Option<DoubleLine>,
    pub framing: Option<Stroke>,
    pub primary: Option<PointSymbol>,
    pub secondary: Option<PointSymbol>,
    pub corner: Option<PointSymbol>,
    pub start: Option<PointSymbol>,
    pub end: Option<PointSymbol>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hatch {
    pub color: ColorId,
    pub width: f64,
    /// Distance between line centres.
    pub spacing: f64,
    pub angle: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Structure {
    pub width: f64,
    pub height: f64,
    pub angle: f64,
    /// Every other row shifted by half a cell.
    pub shifted_rows: bool,
    pub pattern: PointSymbol,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AreaSymbol {
    pub fill: Option<ColorId>,
    pub hatches: Vec<Hatch>,
    pub structure: Option<Structure>,
    /// A line symbol drawn along the area's outline.
    pub border: Option<SymbolId>,
    pub rotatable: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextSymbol {
    pub color: ColorId,
    pub font_name: String,
    /// Font size in mm.
    pub size: f64,
    pub bold: bool,
    pub italic: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SymbolKind {
    Point(PointSymbol),
    Line(Box<LineSymbol>),
    Area(AreaSymbol),
    Text(TextSymbol),
    /// Rectangles and other symbol types we keep but don't draw yet.
    Unsupported,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Symbol {
    pub code: SymbolCode,
    pub name: String,
    pub hidden: bool,
    pub kind: SymbolKind,
}

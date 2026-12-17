use std::collections::{HashMap, HashSet};

use crate::color::{Color, ColorId};
use crate::geometry::{Path, Point, Rect};
use crate::symbol::{PointSymbol, Symbol, SymbolCode, SymbolId, SymbolKind};

/// Which mapping specification a map follows. ISOM and ISSprOM reuse
/// symbol numbers with different meanings, so this matters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapStandard {
    /// ISOM 2017-2, forest and bush.
    Isom2017,
    /// ISSprOM 2019-2, sprint.
    Issprom2019,
}

impl MapStandard {
    /// A guess from the scale when nothing better is known. Sprint maps are
    /// 1:4000 or larger in practice.
    pub fn guess_from_scale(scale: f64) -> Self {
        if scale <= 5000.0 {
            MapStandard::Issprom2019
        } else {
            MapStandard::Isom2017
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Geometry {
    Point(Point),
    Path(Path),
    Text { anchor: Point, text: String },
}

#[derive(Clone, Debug, PartialEq)]
pub struct MapObject {
    pub symbol: SymbolId,
    pub geometry: Geometry,
    /// Rotation for point symbols and area patterns, radians counter-clockwise.
    pub angle: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Map {
    /// Scale denominator, e.g. 10000 for 1:10000.
    pub scale: f64,
    /// In priority order: index 0 is drawn on top.
    pub colors: Vec<Color>,
    pub symbols: Vec<Symbol>,
    /// In file order, which is the drawing order within one colour.
    pub objects: Vec<MapObject>,
}

impl Map {
    pub fn color(&self, id: ColorId) -> Option<&Color> {
        self.colors.get(usize::from(id.0))
    }

    pub fn symbol(&self, id: SymbolId) -> &Symbol {
        &self.symbols[id.0 as usize]
    }

    pub fn find_symbol(&self, code: SymbolCode) -> Option<SymbolId> {
        self.symbols
            .iter()
            .position(|s| s.code == code)
            .map(|i| SymbolId(i as u32))
    }

    /// Every colour a symbol draws with.
    pub fn symbol_colors(&self, id: SymbolId) -> Vec<ColorId> {
        fn point(ps: &PointSymbol, out: &mut Vec<ColorId>) {
            out.extend(ps.elements.iter().map(|e| e.color));
        }
        let mut out = Vec::new();
        match &self.symbol(id).kind {
            SymbolKind::Point(ps) => point(ps, &mut out),
            SymbolKind::Line(ls) => {
                out.extend(ls.main.map(|s| s.color));
                out.extend(ls.framing.map(|s| s.color));
                if let Some(d) = &ls.double {
                    out.extend(d.fill);
                    out.extend(d.left.map(|(c, _)| c));
                    out.extend(d.right.map(|(c, _)| c));
                }
                for ps in [&ls.primary, &ls.secondary, &ls.corner, &ls.start, &ls.end]
                    .into_iter()
                    .flatten()
                {
                    point(ps, &mut out);
                }
            }
            SymbolKind::Area(a) => {
                out.extend(a.fill);
                out.extend(a.hatches.iter().map(|h| h.color));
                if let Some(st) = &a.structure {
                    point(&st.pattern, &mut out);
                }
            }
            SymbolKind::Text(t) => out.push(t.color),
            SymbolKind::Unsupported => {}
        }
        out.sort();
        out.dedup();
        out
    }

    /// True for course-setting symbols stored in the map file (start,
    /// control, number, course line, finish), which the course file draws
    /// instead. Clubs reuse 70x numbers for other things, so a symbol only
    /// counts if everything in it is overprint purple.
    pub fn is_course_overprint(&self, id: SymbolId) -> bool {
        if !(701..=706).contains(&self.symbol(id).code.major) {
            return false;
        }
        let colors = self.symbol_colors(id);
        !colors.is_empty()
            && colors.iter().all(|&c| {
                self.color(c).is_some_and(|c| {
                    let k = c.cmyk;
                    k.m >= 0.5 && k.y <= 0.3 && k.k <= 0.3
                })
            })
    }

    /// Metres on the ground per millimetre on the paper.
    pub fn metres_per_mm(&self) -> f64 {
        self.scale / 1000.0
    }

    /// Converts paper mm to ground metres, keeping the same origin.
    pub fn to_ground(&self, p: Point) -> Point {
        p * self.metres_per_mm()
    }

    /// Bounding box of every visible object, in paper mm.
    pub fn bounds(&self) -> Rect {
        let mut r = Rect::empty();
        for obj in &self.objects {
            if self.symbol(obj.symbol).hidden {
                continue;
            }
            match &obj.geometry {
                Geometry::Point(p) => r.include(*p),
                Geometry::Path(path) => r.union(&path.bounds()),
                Geometry::Text { anchor, .. } => r.include(*anchor),
            }
        }
        r
    }

    /// Bounding box of the terrain itself: area, line and point symbols in
    /// the ISOM/ISSprOM ranges, leaving out legends, logos and text that
    /// usually sit around the edge of the sheet.
    ///
    ///
    /// Object centres are binned into a coarse grid and only the largest
    /// connected cluster is kept. That drops side panels, insets and legend
    /// swatches that use real map symbols but sit apart from the terrain.
    pub fn terrain_bounds(&self) -> Rect {
        let mut boxes = Vec::new();
        for obj in &self.objects {
            let sym = self.symbol(obj.symbol);
            if sym.hidden || !(101..=699).contains(&sym.code.major) {
                continue;
            }
            let b = match (&obj.geometry, &sym.kind) {
                (Geometry::Path(path), SymbolKind::Area(_) | SymbolKind::Line(_)) => path.bounds(),
                (Geometry::Point(p), SymbolKind::Point(_)) => {
                    let mut b = Rect::empty();
                    b.include(*p);
                    b
                }
                _ => continue,
            };
            if !b.is_empty() {
                boxes.push(b);
            }
        }
        if boxes.is_empty() {
            return self.bounds();
        }

        const CELL: f64 = 6.0;
        let cell_of = |b: &Rect| {
            (
                ((b.min.x + b.max.x) / 2.0 / CELL).floor() as i64,
                ((b.min.y + b.max.y) / 2.0 / CELL).floor() as i64,
            )
        };
        let mut cells: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
        for (i, b) in boxes.iter().enumerate() {
            cells.entry(cell_of(b)).or_default().push(i);
        }
        // Flood fill over occupied cells, 8-connected.
        let mut seen: HashSet<(i64, i64)> = HashSet::new();
        let mut best: Vec<usize> = Vec::new();
        for &start in cells.keys() {
            if !seen.insert(start) {
                continue;
            }
            let mut members = Vec::new();
            let mut stack = vec![start];
            while let Some(c) = stack.pop() {
                members.extend_from_slice(&cells[&c]);
                for dx in -1..=1 {
                    for dy in -1..=1 {
                        let n = (c.0 + dx, c.1 + dy);
                        if cells.contains_key(&n) && seen.insert(n) {
                            stack.push(n);
                        }
                    }
                }
            }
            if members.len() > best.len() {
                best = members;
            }
        }
        let mut r = Rect::empty();
        for i in best {
            r.union(&boxes[i]);
        }
        r
    }
}

//! OCAD map reader, versions 9, 10, 11, 12 and 2018 onwards.
//!
//! Written from the binary layout of the format. The layout was learned by
//! reading OpenOrienteering Mapper's OCD importer and ocad2geojson, but no
//! code was taken from either.
//!
//! All OCAD lengths are in 0.01 mm. Coordinates are 32-bit values whose low
//! 8 bits are flags, so the real value is `raw >> 8`.

use std::collections::HashMap;

use contour_map::color::{Cmyk, Color, ColorId};
use contour_map::geometry::{Path, Point, Segment, SubPath};
use contour_map::map::{Geometry, Map, MapObject};
use contour_map::symbol::{
    AreaSymbol, DoubleLine, DoubleMode, Element, ElementShape, Hatch, LineCap, LineJoin,
    LinePattern, LineSymbol, PointSymbol, Stroke, Structure, Symbol, SymbolCode, SymbolId,
    SymbolKind, TextSymbol,
};

use crate::FormatError;

const VENDOR_MARK: u16 = 0x0cad;
const STRING_COLOR: i32 = 9;
const STRING_SCALE: i32 = 1039;

/// Reads a whole OCAD file.
pub fn read(data: &[u8]) -> Result<Map, FormatError> {
    let r = Reader { data };
    if r.u16(0)? != VENDOR_MARK {
        return Err(FormatError::Invalid("not an OCAD file".into()));
    }
    let version = r.u16(4)?;
    let layout = match version {
        9 | 10 => Layout::V9,
        11 => Layout::V11,
        12 => Layout::V12,
        v if v >= 2018 => Layout::V12,
        v => {
            return Err(FormatError::Unsupported(format!(
                "OCAD version {v}. Save the map as OCAD 9 or newer (OOM: File > Save as)"
            )));
        }
    };

    let first_symbol_block = r.u32(8)?;
    let first_object_block = r.u32(12)?;
    let first_string_block = r.u32(32)?;

    let strings = read_strings(&r, first_string_block, layout)?;
    let mut color_ids = HashMap::new();
    let mut colors = Vec::new();
    let mut scale = None;
    for s in &strings {
        match s.kind {
            STRING_COLOR => {
                if let Some((number, color)) = parse_color(&s.text) {
                    color_ids.insert(number, ColorId(colors.len() as u16));
                    colors.push(color);
                }
            }
            STRING_SCALE if scale.is_none() => {
                scale = param(&s.text, 'm').and_then(|v| v.parse::<f64>().ok());
            }
            _ => {}
        }
    }

    let ctx = Ctx {
        r: &r,
        layout,
        color_ids: &color_ids,
    };

    let mut symbols = Vec::new();
    let mut by_number = HashMap::new();
    let mut borders = Vec::new();
    for pos in block_entries(&r, first_symbol_block, 4)? {
        let pos = r.u32(pos)?;
        if pos == 0 {
            continue;
        }
        let parsed = ctx.symbol(pos as usize)?;
        let id = SymbolId(symbols.len() as u32);
        by_number.insert(parsed.number, id);
        if let Some(border) = parsed.border_number {
            borders.push((id, border));
        }
        symbols.push(parsed.symbol);
    }
    // Area borders refer to other symbols by number. Resolve once all are read.
    for (id, number) in borders {
        let target = by_number.get(&number).copied();
        if let SymbolKind::Area(area) = &mut symbols[id.0 as usize].kind {
            area.border = target.filter(|t| *t != id);
        }
    }

    let mut objects = Vec::new();
    for entry in block_entries(&r, first_object_block, 40)? {
        let pos = r.u32(entry + 16)?;
        let status = r.u8(entry + 30)?;
        // 1 = normal. 0 and 3 are deleted, 2 is hidden in OCAD.
        if pos == 0 || status != 1 {
            continue;
        }
        let number = r.i32(pos as usize)?;
        let Some(&symbol) = u32::try_from(number).ok().and_then(|n| by_number.get(&n)) else {
            continue;
        };
        if let Some(object) = ctx.object(pos as usize, symbol, &symbols[symbol.0 as usize])? {
            objects.push(object);
        }
    }

    Ok(Map {
        scale: scale.filter(|s| *s > 0.0).unwrap_or(10000.0),
        colors,
        symbols,
        objects,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Layout {
    /// Versions 9 and 10: 8-bit strings, 32-byte symbol names.
    V9,
    /// Version 11: UTF-8 strings, UTF-16 symbol names, object layout as V9.
    V11,
    /// Version 12 and 2018+: new object header and area symbol tail.
    V12,
}

impl Layout {
    fn base_symbol_size(self) -> usize {
        match self {
            Layout::V9 => 56 + 32 + 484,
            Layout::V11 | Layout::V12 => 56 + 128 + 484 + 128,
        }
    }
}

struct Reader<'a> {
    data: &'a [u8],
}

impl Reader<'_> {
    fn bytes(&self, pos: usize, len: usize) -> Result<&[u8], FormatError> {
        self.data
            .get(pos..pos.checked_add(len).ok_or_else(truncated)?)
            .ok_or_else(truncated)
    }
    fn u8(&self, pos: usize) -> Result<u8, FormatError> {
        Ok(self.bytes(pos, 1)?[0])
    }
    fn u16(&self, pos: usize) -> Result<u16, FormatError> {
        let b = self.bytes(pos, 2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }
    fn i16(&self, pos: usize) -> Result<i16, FormatError> {
        Ok(self.u16(pos)? as i16)
    }
    fn u32(&self, pos: usize) -> Result<u32, FormatError> {
        let b = self.bytes(pos, 4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn i32(&self, pos: usize) -> Result<i32, FormatError> {
        Ok(self.u32(pos)? as i32)
    }
    /// OCAD length in 0.01 mm, as mm.
    fn len16(&self, pos: usize) -> Result<f64, FormatError> {
        Ok(f64::from(self.i16(pos)?) / 100.0)
    }
}

fn truncated() -> FormatError {
    FormatError::Invalid("file is truncated or has a bad offset".into())
}

/// Walks a chain of index blocks and returns the file position of every
/// entry. Each block is a `next` pointer followed by 256 entries.
fn block_entries(r: &Reader, first: u32, entry_size: usize) -> Result<Vec<usize>, FormatError> {
    let mut out = Vec::new();
    let mut block = first as usize;
    let mut seen = 0;
    while block != 0 {
        seen += 1;
        if seen > 100_000 {
            return Err(FormatError::Invalid("index blocks loop".into()));
        }
        let next = r.u32(block)? as usize;
        // Make sure the whole block exists before handing out entries.
        r.bytes(block + 4, 256 * entry_size)?;
        out.extend((0..256).map(|i| block + 4 + i * entry_size));
        block = next;
    }
    Ok(out)
}

struct ParamString {
    kind: i32,
    text: String,
}

fn read_strings(r: &Reader, first: u32, layout: Layout) -> Result<Vec<ParamString>, FormatError> {
    let mut out = Vec::new();
    for entry in block_entries(r, first, 16)? {
        let pos = r.u32(entry)? as usize;
        let size = r.u32(entry + 4)? as usize;
        let kind = r.i32(entry + 8)?;
        if pos == 0 || size == 0 {
            continue;
        }
        let raw = r.bytes(pos, size)?;
        let raw = raw.split(|&b| b == 0).next().unwrap_or(raw);
        let text = match layout {
            Layout::V9 => decode_8bit(raw),
            Layout::V11 | Layout::V12 => String::from_utf8_lossy(raw).into_owned(),
        };
        out.push(ParamString { kind, text });
    }
    Ok(out)
}

/// OCAD 9 and 10 use the Windows code page. Latin-1 covers the characters
/// that turn up in symbol and colour names.
fn decode_8bit(raw: &[u8]) -> String {
    raw.iter().map(|&b| char::from(b)).collect()
}

/// Looks up one `\t<key><value>` field in a parameter string.
fn param(text: &str, key: char) -> Option<&str> {
    text.split('\t')
        .skip(1)
        .find_map(|field| field.strip_prefix(key))
}

fn parse_color(text: &str) -> Option<(u16, Color)> {
    let name = text.split('\t').next().unwrap_or_default().to_string();
    let number = param(text, 'n')?.trim().parse::<u16>().ok()?;
    let pct = |key| {
        param(text, key)
            .and_then(|v| v.trim().parse::<f32>().ok())
            .map_or(0.0, |v| (v / 100.0).clamp(0.0, 1.0))
    };
    let opacity = param(text, 't')
        .and_then(|v| v.trim().parse::<f32>().ok())
        .map_or(1.0, |v| (v / 100.0).clamp(0.0, 1.0));
    Some((
        number,
        Color {
            name,
            cmyk: Cmyk::new(pct('c'), pct('m'), pct('y'), pct('k')),
            opacity,
        },
    ))
}

struct ParsedSymbol {
    number: u32,
    border_number: Option<u32>,
    symbol: Symbol,
}

struct Ctx<'a> {
    r: &'a Reader<'a>,
    layout: Layout,
    color_ids: &'a HashMap<u16, ColorId>,
}

impl Ctx<'_> {
    fn color(&self, number: u16) -> Option<ColorId> {
        self.color_ids.get(&number).copied()
    }

    fn symbol(&self, pos: usize) -> Result<ParsedSymbol, FormatError> {
        let r = self.r;
        let number = r.u32(pos + 4)?;
        let kind = r.u8(pos + 8)?;
        let flags = r.u8(pos + 9)?;
        let status = r.u8(pos + 11)?;
        let name = match self.layout {
            Layout::V9 => {
                let len = usize::from(r.u8(pos + 56)?).min(31);
                decode_8bit(r.bytes(pos + 57, len)?)
            }
            Layout::V11 | Layout::V12 => {
                let units: Vec<u16> = (0..64)
                    .map(|i| r.u16(pos + 56 + i * 2))
                    .collect::<Result<_, _>>()?;
                let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
                String::from_utf16_lossy(&units[..end])
            }
        };
        let body = pos + self.layout.base_symbol_size();
        let rotatable = flags & 1 != 0;
        let mut border_number = None;
        let kind = match kind {
            1 => SymbolKind::Point(self.point_symbol(body, rotatable)?),
            2 => SymbolKind::Line(Box::new(self.line_symbol(body)?)),
            3 => {
                let (area, border) = self.area_symbol(body, rotatable)?;
                border_number = border;
                SymbolKind::Area(area)
            }
            4 => self.text_symbol(body)?,
            _ => SymbolKind::Unsupported,
        };
        Ok(ParsedSymbol {
            number,
            border_number,
            symbol: Symbol {
                code: SymbolCode::new(number / 1000, number % 1000),
                name: name.trim().to_string(),
                hidden: status & 2 != 0,
                kind,
            },
        })
    }

    fn point_symbol(&self, body: usize, rotatable: bool) -> Result<PointSymbol, FormatError> {
        let data_size = usize::from(self.r.u16(body)?);
        Ok(PointSymbol {
            elements: self.elements(body + 4, data_size)?,
            rotatable,
        })
    }

    /// Reads `data_size` 8-byte units of symbol elements. Each element is a
    /// 16-byte header followed by its coordinates.
    fn elements(&self, start: usize, data_size: usize) -> Result<Vec<Element>, FormatError> {
        let r = self.r;
        let mut out = Vec::new();
        let mut unit = 0;
        while unit + 2 <= data_size {
            let at = start + unit * 8;
            let kind = r.u16(at)?;
            let flags = r.u16(at + 2)?;
            let color = self.color(r.u16(at + 4)?);
            let line_width = r.len16(at + 6)?;
            let diameter = r.len16(at + 8)?;
            let num_coords = usize::from(r.u16(at + 10)?);
            let coords = self.coords(at + 16, num_coords)?;
            unit += 2 + num_coords;
            let Some(color) = color else { continue };
            let first = coords.first().map_or(Point::default(), |c| c.point);
            let shape = match kind {
                1 if line_width > 0.0 => {
                    let (cap, join) = match flags {
                        1 => (LineCap::Round, LineJoin::Round),
                        4 => (LineCap::Flat, LineJoin::Miter),
                        _ => (LineCap::Flat, LineJoin::Bevel),
                    };
                    ElementShape::Line {
                        path: build_path(&coords, false),
                        width: line_width,
                        cap,
                        join,
                    }
                }
                2 => ElementShape::Area {
                    path: build_path(&coords, true),
                },
                3 if line_width > 0.0 && diameter > line_width => ElementShape::Circle {
                    center: first,
                    radius: (diameter - line_width) / 2.0,
                    width: line_width,
                },
                4 if diameter > 0.0 => ElementShape::Dot {
                    center: first,
                    radius: diameter / 2.0,
                },
                _ => continue,
            };
            out.push(Element { color, shape });
        }
        Ok(out)
    }

    fn line_symbol(&self, c: usize) -> Result<LineSymbol, FormatError> {
        let r = self.r;
        let line_color = r.u16(c)?;
        let line_width = r.len16(c + 2)?;
        let line_style = r.u16(c + 4)?;
        let (cap, join) = match line_style {
            1 => (LineCap::Round, LineJoin::Round),
            2 => (LineCap::Pointed, LineJoin::Bevel),
            3 => (LineCap::Pointed, LineJoin::Round),
            4 => (LineCap::Flat, LineJoin::Miter),
            6 => (LineCap::Pointed, LineJoin::Miter),
            _ => (LineCap::Flat, LineJoin::Bevel),
        };
        let main = self
            .color(line_color)
            .filter(|_| line_width > 0.0)
            .map(|color| Stroke {
                color,
                width: line_width,
                cap,
                join,
            });
        let pattern = LinePattern {
            main_length: r.len16(c + 10)?,
            end_length: r.len16(c + 12)?,
            main_gap: r.len16(c + 14)?,
            sec_gap: r.len16(c + 16)?,
            end_gap: r.len16(c + 18)?,
            min_symbols: i32::from(r.i16(c + 20)?),
            symbols_per_spot: i32::from(r.i16(c + 22)?),
            symbol_distance: r.len16(c + 24)?,
        };

        let double_mode = r.u16(c + 26)?;
        let double_flags = r.u16(c + 28)?;
        let double_width = r.len16(c + 36)?;
        let left_width = r.len16(c + 38)?;
        let right_width = r.len16(c + 40)?;
        let double = (double_mode != 0
            && (double_width > 0.0 || left_width > 0.0 || right_width > 0.0))
            .then(|| -> Result<DoubleLine, FormatError> {
                let border = |color_at: usize, width: f64| -> Result<_, FormatError> {
                    Ok(self
                        .color(r.u16(color_at)?)
                        .filter(|_| width > 0.0)
                        .map(|c| (c, width)))
                };
                Ok(DoubleLine {
                    mode: match double_mode {
                        2 => DoubleMode::LeftDashed,
                        3 => DoubleMode::BothDashed,
                        4 => DoubleMode::AllDashed,
                        _ => DoubleMode::Continuous,
                    },
                    width: double_width,
                    fill: if double_flags & 1 != 0 {
                        self.color(r.u16(c + 30)?)
                    } else {
                        None
                    },
                    left: border(c + 32, left_width)?,
                    right: border(c + 34, right_width)?,
                    dash_length: r.len16(c + 42)?,
                    gap: r.len16(c + 44)?,
                })
            })
            .transpose()?;

        let framing_width = r.len16(c + 60)?;
        let framing = self
            .color(r.u16(c + 58)?)
            .filter(|_| framing_width > 0.0)
            .map(|color| {
                let (cap, join) = match r.u16(c + 62).unwrap_or(0) {
                    1 => (LineCap::Round, LineJoin::Round),
                    4 => (LineCap::Flat, LineJoin::Miter),
                    _ => (LineCap::Flat, LineJoin::Bevel),
                };
                Stroke {
                    color,
                    width: framing_width,
                    cap,
                    join,
                }
            });

        // Point symbols along the line follow the common block, in this order.
        let sizes = [
            usize::from(r.u16(c + 64)?),
            usize::from(r.u16(c + 66)?),
            usize::from(r.u16(c + 68)?),
            usize::from(r.u16(c + 70)?),
            usize::from(r.u16(c + 72)?),
        ];
        let mut at = c + 76;
        let mut parts = Vec::with_capacity(5);
        for size in sizes {
            let elements = self.elements(at, size)?;
            parts.push((!elements.is_empty()).then_some(PointSymbol {
                elements,
                rotatable: true,
            }));
            at += size * 8;
        }
        let mut parts = parts.into_iter();
        let mut next = || parts.next().flatten();

        Ok(LineSymbol {
            main,
            pattern,
            start_offset: r.len16(c + 6)?.max(0.0),
            end_offset: r.len16(c + 8)?.max(0.0),
            double,
            framing,
            primary: next(),
            secondary: next(),
            corner: next(),
            start: next(),
            end: next(),
        })
    }

    fn area_symbol(
        &self,
        body: usize,
        rotatable: bool,
    ) -> Result<(AreaSymbol, Option<u32>), FormatError> {
        let r = self.r;
        let border_symbol = r.u32(body)?;
        let c = body + 4;
        let fill_color = r.u16(c)?;
        let hatch_mode = r.u16(c + 2)?;
        let hatch_color = r.u16(c + 4)?;
        let hatch_width = r.len16(c + 6)?;
        let hatch_dist = r.len16(c + 8)?;
        let angle1 = deci_degrees(r.i16(c + 10)?);
        let angle2 = deci_degrees(r.i16(c + 12)?);
        let fill_on = r.u8(c + 14)? != 0;
        let border_on = r.u8(c + 15)? != 0;
        let structure_mode = r.u8(c + 16)?;
        let structure_width = r.len16(c + 18)?;
        let structure_height = r.len16(c + 20)?;
        let structure_angle = deci_degrees(r.i16(c + 22)?);
        // V9 to V11: reserved u16, then data size. V12 adds 4 bytes first.
        let data_size_at = match self.layout {
            Layout::V12 => c + 24 + 6,
            _ => c + 24 + 2,
        };
        let data_size = usize::from(r.u16(data_size_at)?);
        let elements = self.elements(data_size_at + 2, data_size)?;

        let mut hatches = Vec::new();
        if hatch_mode != 0
            && hatch_width > 0.0
            && let Some(color) = self.color(hatch_color)
        {
            let hatch = Hatch {
                color,
                width: hatch_width,
                spacing: hatch_dist,
                angle: angle1,
            };
            hatches.push(hatch);
            if hatch_mode == 2 {
                hatches.push(Hatch {
                    angle: angle2,
                    ..hatch
                });
            }
        }
        let structure = (structure_mode != 0
            && structure_width > 0.0
            && structure_height > 0.0
            && !elements.is_empty())
        .then_some(Structure {
            width: structure_width,
            height: structure_height,
            angle: structure_angle,
            shifted_rows: structure_mode == 2,
            pattern: PointSymbol {
                elements,
                rotatable: true,
            },
        });
        let area = AreaSymbol {
            fill: if fill_on {
                self.color(fill_color)
            } else {
                None
            },
            hatches,
            structure,
            border: None,
            rotatable,
        };
        Ok((area, border_on.then_some(border_symbol)))
    }

    fn text_symbol(&self, body: usize) -> Result<SymbolKind, FormatError> {
        let r = self.r;
        let len = usize::from(r.u8(body)?).min(31);
        let font_name = String::from_utf8_lossy(r.bytes(body + 1, len)?).into_owned();
        let a = body + 32;
        let Some(color) = self.color(r.u16(a)?) else {
            return Ok(SymbolKind::Unsupported);
        };
        // Font size is in tenths of a point.
        let size = f64::from(r.u16(a + 2)?) / 10.0 * 25.4 / 72.0;
        Ok(SymbolKind::Text(TextSymbol {
            color,
            font_name,
            size,
            bold: r.u16(a + 4)? >= 600,
            italic: r.u8(a + 6)? != 0,
        }))
    }

    fn object(
        &self,
        pos: usize,
        symbol_id: SymbolId,
        symbol: &Symbol,
    ) -> Result<Option<MapObject>, FormatError> {
        let r = self.r;
        let kind = r.u8(pos + 4)?;
        let angle = deci_degrees(r.i16(pos + 6)?);
        let (num_items, num_text, coords_at) = match self.layout {
            Layout::V9 | Layout::V11 => (
                r.u32(pos + 8)? as usize,
                usize::from(r.u16(pos + 12)?),
                pos + 40,
            ),
            Layout::V12 => (
                r.u32(pos + 44)? as usize,
                usize::from(r.u16(pos + 48)?),
                pos + 56,
            ),
        };
        if num_items > 1_000_000 {
            return Err(FormatError::Invalid("object with too many points".into()));
        }
        let coords = self.coords(coords_at, num_items)?;
        let Some(first) = coords.first() else {
            return Ok(None);
        };
        let geometry = match (&symbol.kind, kind) {
            (SymbolKind::Point(_), _) => Geometry::Point(first.point),
            (SymbolKind::Text(_), _) | (_, 4..=6) => {
                let text_at = coords_at + num_items * 8;
                let units: Vec<u16> = (0..num_text * 4)
                    .map(|i| r.u16(text_at + i * 2))
                    .collect::<Result<_, _>>()?;
                let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
                Geometry::Text {
                    anchor: first.point,
                    text: String::from_utf16_lossy(&units[..end]),
                }
            }
            (SymbolKind::Area(_), _) => Geometry::Path(build_path(&coords, true)),
            (SymbolKind::Line(_), _) => Geometry::Path(build_path(&coords, false)),
            (SymbolKind::Unsupported, _) => return Ok(None),
        };
        Ok(Some(MapObject {
            symbol: symbol_id,
            geometry,
            angle,
        }))
    }

    fn coords(&self, at: usize, count: usize) -> Result<Vec<Coord>, FormatError> {
        (0..count)
            .map(|i| {
                let x = self.r.i32(at + i * 8)?;
                let y = self.r.i32(at + i * 8 + 4)?;
                Ok(Coord {
                    point: Point::new(f64::from(x >> 8) / 100.0, f64::from(y >> 8) / 100.0),
                    x_flags: (x & 0xff) as u8,
                    y_flags: (y & 0xff) as u8,
                })
            })
            .collect()
    }
}

fn deci_degrees(v: i16) -> f64 {
    (f64::from(v) / 10.0).to_radians()
}

#[derive(Clone, Copy, Debug)]
struct Coord {
    point: Point,
    x_flags: u8,
    y_flags: u8,
}

const CTL1: u8 = 0x01;
const CTL2: u8 = 0x02;
const HOLE: u8 = 0x02;

/// Turns OCAD's flagged point list into sub-paths. A point flagged CTL1 is
/// the first Bézier control point, the next (CTL2) is the second, and the
/// one after is the curve's end. In areas, a HOLE flag starts a new ring.
fn build_path(coords: &[Coord], is_area: bool) -> Path {
    let mut path = Path::default();
    let Some(first) = coords.first() else {
        return path;
    };
    let mut current = SubPath::new(first.point);
    let mut i = 1;
    while i < coords.len() {
        let c = coords[i];
        if is_area && c.y_flags & HOLE != 0 && c.x_flags & (CTL1 | CTL2) == 0 {
            finish(&mut path, current, is_area);
            current = SubPath::new(c.point);
            i += 1;
            continue;
        }
        if c.x_flags & CTL1 != 0 && i + 2 < coords.len() && coords[i + 1].x_flags & CTL2 != 0 {
            current.segments.push(Segment::Cubic(
                c.point,
                coords[i + 1].point,
                coords[i + 2].point,
            ));
            i += 3;
        } else {
            current.segments.push(Segment::Line(c.point));
            i += 1;
        }
    }
    finish(&mut path, current, is_area);
    path
}

fn finish(path: &mut Path, mut sub: SubPath, is_area: bool) {
    let returns = sub.end() == sub.start && !sub.segments.is_empty();
    sub.closed = is_area || returns;
    if is_area && sub.segments.len() < 2 {
        return;
    }
    path.subpaths.push(sub);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(x: f64, y: f64, xf: u8, yf: u8) -> Coord {
        Coord {
            point: Point::new(x, y),
            x_flags: xf,
            y_flags: yf,
        }
    }

    #[test]
    fn params() {
        let s = "Purple\tn12\tc20\tm100\ty0\tk0\to1\tt100";
        assert_eq!(param(s, 'n'), Some("12"));
        let (n, col) = parse_color(s).unwrap();
        assert_eq!(n, 12);
        assert_eq!(col.name, "Purple");
        assert!((col.cmyk.c - 0.2).abs() < 1e-6);
        assert_eq!(col.opacity, 1.0);
    }

    #[test]
    fn curves_and_holes() {
        let coords = [
            c(0.0, 0.0, 0, 0),
            c(1.0, 0.0, CTL1, 0),
            c(2.0, 1.0, CTL2, 0),
            c(2.0, 2.0, 0, 0),
            c(0.0, 2.0, 0, 0),
            c(0.5, 0.5, 0, HOLE),
            c(1.0, 0.5, 0, 0),
            c(1.0, 1.0, 0, 0),
        ];
        let p = build_path(&coords, true);
        assert_eq!(p.subpaths.len(), 2);
        assert!(matches!(p.subpaths[0].segments[0], Segment::Cubic(..)));
        assert_eq!(p.subpaths[0].segments.len(), 2);
        assert!(p.subpaths.iter().all(|s| s.closed));
    }

    #[test]
    fn open_line_stays_open() {
        let coords = [c(0.0, 0.0, 0, 0), c(1.0, 0.0, 0, 0), c(1.0, 1.0, 0, 0)];
        let p = build_path(&coords, false);
        assert_eq!(p.subpaths.len(), 1);
        assert!(!p.subpaths[0].closed);
    }
}

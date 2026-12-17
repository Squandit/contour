//! Builds every 3D feature on a map.
//!
//! Buildings are extruded from their outlines, canopies become roof slabs on
//! corner posts, walls and fences are thin boxes that follow the ground, and
//! point symbols become instances for the game to draw with shared models.
//! Anything random (sizes, rotations) is seeded from the object's position,
//! so the same map always builds the same world.

use std::f64::consts::TAU;

use contour_map::{Geometry, Map, MapStandard, Point};
use contour_terrain::Grid;

use crate::features::{Feature, Sizes};
use crate::mesh::{MeshData, to_world};
use crate::passages::BedPassages;
use crate::stairs::Stairway;
use crate::triangulate::{Polygon, polygons, triangulate_polygon};

/// Curves are flattened to within this many metres on the ground.
const FLATTEN_M: f64 = 0.1;
/// Ground heights along outlines and lines are sampled this often.
const SAMPLE_M: f64 = 1.0;
/// Walls and fences reach this far below the ground, so slopes across
/// their width leave no gaps.
const SINK_M: f64 = 0.3;
/// Building walls reach this far below the lowest point of their outline.
const BUILDING_SINK_M: f64 = 0.5;
/// Canopy posts are only placed at corners turning more than this.
const POST_MIN_TURN: f64 = 0.5;
/// Canopy posts are at least this far apart.
const POST_MIN_SPACING_M: f64 = 1.5;

/// Posts of a grate fence stand about this far apart, in metres.
const GRATE_POST_SPACING_M: f64 = 2.5;
/// Posts of a grate fence are this thick, in metres.
const GRATE_POST_M: f64 = 0.07;
/// The rails of a grate fence are this thick, in metres.
const GRATE_RAIL_M: f64 = 0.04;
/// One repeat of [`grate_texture`] is this big, in metres.
pub const GRATE_CELL_M: f32 = 0.1;

/// The pixels (RGBA8, top row first) of one cell of welded mesh: a metal
/// wire along two edges, clear in the middle. `size` is the side in pixels;
/// the texture repeats every [`GRATE_CELL_M`] metres. Made here so no
/// image file is needed.
pub fn grate_texture(size: usize) -> Vec<u8> {
    let size = size.max(4);
    let wire = (size / 8).max(1);
    let mut pixels = Vec::with_capacity(size * size * 4);
    for y in 0..size {
        for x in 0..size {
            let on = x < wire || y < wire;
            // A touch of shading across the wire's width.
            let shade = 150 + 30 * u8::from(x == 0 || y == 0);
            let alpha = if on { 255 } else { 0 };
            pixels.extend_from_slice(&[shade, shade + 4, shade + 10, alpha]);
        }
    }
    pixels
}

/// A copy of a shared model placed in the world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Instance {
    /// World position of the model's base, on the ground.
    pub position: [f32; 3],
    /// Size in metres of a model built one unit tall (or, for boulders, one
    /// unit across). Scale the model uniformly by this.
    pub scale: f32,
    /// Rotation around the world Y axis in radians, counter-clockwise seen
    /// from above (east turning towards north).
    pub rotation_y: f32,
}

/// Everything built from a map, apart from the terrain itself (see
/// [`crate::terrain_mesh`]). All positions are world coordinates.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct World {
    /// Every building piece in one mesh (walls, windows, feet, roof edges and
    /// roofs, vertex-coloured), for height queries and tests. Draw the
    /// separate meshes below instead, each with its own material.
    pub buildings: MeshData,
    /// Masonry walls (and the piers between windows), one mesh per
    /// [`WallStyle`], vertex-tinted. UVs are in metres: u along the wall, v
    /// the negated height.
    pub building_walls: [MeshData; WALL_STYLES],
    /// The concrete strip at the foot of each wall.
    pub building_feet: MeshData,
    /// The metal fascia under each roof.
    pub building_edges: MeshData,
    /// Window panes: u counts panes (one repeat each), v runs 0 at the top
    /// to 1 at the bottom of the window.
    pub building_glass: MeshData,
    /// Flat roofs. UVs are in metres.
    pub building_roofs: MeshData,
    /// Canopy roof slabs (top, underside and edges) and their posts.
    pub canopies: MeshData,
    /// Raised garden beds (sprint out-of-bounds areas), sides and top in one
    /// mesh, for height queries and tests.
    pub raised_beds: MeshData,
    /// The retaining walls round the beds. UVs are in metres (u along, v the
    /// negated height).
    pub raised_bed_sides: MeshData,
    /// The soil and mulch tops of the beds. UVs are metres on the ground.
    pub raised_bed_tops: MeshData,
    pub walls: MeshData,
    /// Wooden fences: thin boxes. Empty now that every fence is built as a
    /// metal grate (owner's call); kept for a wooden style later.
    pub fences: MeshData,
    /// Metal grate fences (every map), the posts and rails. Draw it in
    /// dark metal.
    pub grate_frames: MeshData,
    /// The mesh panels between the posts of the grate fences. UVs are in
    /// metres; draw them with [`crate::grate_texture`], which repeats every
    /// [`GRATE_CELL_M`] metres, alpha blended.
    pub grate_panels: MeshData,
    /// Stairway steps. Only filled by [`crate::level_and_build`], since the
    /// steps need their climb levelled into the height grid first.
    pub stairs: MeshData,
    /// The flights the steps were built from, for finding where the runner
    /// is on stairs. Only filled by [`crate::level_and_build`].
    pub flights: Vec<Stairway>,
    /// Large trees; `scale` is the tree's height.
    pub trees: Vec<Instance>,
    /// Bushes and small trees; `scale` is the height.
    pub bushes: Vec<Instance>,
    /// Poles and small pylons; `scale` is the height.
    pub poles: Vec<Instance>,
    /// Boulders and boulder clusters; `scale` is the size across.
    pub boulders: Vec<Instance>,
    /// Picnic tables (531); `scale` is 1 and the rotation is the symbol's
    /// own. Draw with [`crate::picnic_table_mesh`].
    pub picnic_tables: Vec<Instance>,
    /// Other point features (towers, cairns, the man-made ring, play
    /// equipment) for a placeholder marker; `scale` is 1 and the rotation is
    /// the symbol's own.
    pub others: Vec<Instance>,
}

impl World {
    /// True if `p` is on a flight of stairs, or within `margin` metres of
    /// one: the runner takes stairs at their own speed.
    pub fn on_stairs(&self, p: Point, margin: f64) -> bool {
        self.flights.iter().any(|f| f.outside(p) <= margin)
    }
}

/// Builds the world with the default feature sizes.
pub fn build_world(map: &Map, heights: &Grid<f32>, standard: MapStandard) -> World {
    build_world_with(map, heights, standard, &Sizes::DEFAULT)
}

/// Builds the world with the given feature sizes. Hidden symbols are
/// skipped, and objects whose shape doesn't suit their feature (a building
/// symbol drawn as a point, say) are ignored.
pub fn build_world_with(
    map: &Map,
    heights: &Grid<f32>,
    standard: MapStandard,
    sizes: &Sizes,
) -> World {
    let k = map.metres_per_mm();
    let features: Vec<Option<Feature>> = map
        .symbols
        .iter()
        .map(|s| {
            if s.hidden {
                None
            } else {
                sizes.classify(standard, s.code, &s.kind)
            }
        })
        .collect();
    let passages = BedPassages::find_with(map, standard, sizes);
    let ground = Ground { heights };
    let tolerance_mm = FLATTEN_M / k.max(1e-9);
    let mut world = World::default();

    for obj in &map.objects {
        let Some(Some(feature)) = features.get(obj.symbol.0 as usize) else {
            continue;
        };
        match (&obj.geometry, *feature) {
            (Geometry::Path(path), Feature::Building { height }) => {
                let rings = flatten_rings(path, tolerance_mm, k);
                for poly in polygons(&rings) {
                    let (style, tint) =
                        WallStyle::pick(poly.outer.first().copied().unwrap_or_default());
                    let mut parts = Parts {
                        wall: &mut world.building_walls[style.index()],
                        foot: &mut world.building_feet,
                        edge: &mut world.building_edges,
                        glass: &mut world.building_glass,
                        roof: &mut world.building_roofs,
                    };
                    building(&mut parts, &ground, &poly, f64::from(height), tint);
                }
            }
            (Geometry::Path(path), Feature::RaisedBed { height }) => {
                let rings = flatten_rings(path, tolerance_mm, k);
                // Paths, paved areas and stairways drawn above the olive are
                // ways through it, so the bed leaves them out.
                let cutters = passages.cutters(obj.symbol);
                let rings = if cutters.is_empty() {
                    rings
                } else {
                    contour_terrain::clip::difference(&rings, cutters)
                };
                for poly in polygons(&rings) {
                    raised_bed(
                        &mut world.raised_bed_sides,
                        &mut world.raised_bed_tops,
                        &ground,
                        &poly,
                        f64::from(height),
                    );
                }
            }
            (Geometry::Path(path), Feature::Canopy { height }) => {
                let rings = flatten_rings(path, tolerance_mm, k);
                for poly in polygons(&rings) {
                    canopy(
                        &mut world.canopies,
                        &ground,
                        &poly,
                        f64::from(height),
                        sizes,
                    );
                }
            }
            (
                Geometry::Path(path),
                Feature::Wall {
                    height, thickness, ..
                },
            ) => {
                for sp in &path.subpaths {
                    let points = to_ground(&sp.flatten(tolerance_mm), k);
                    let line = Line::new(points, f64::from(height), f64::from(thickness));
                    line.extrude(&mut world.walls, &ground);
                }
            }
            (Geometry::Path(path), Feature::Fence { height, .. }) => {
                let thickness = f64::from(sizes.fence_thickness);
                // Every fence is metal grate, in the woods too (owner's call).
                for sp in &path.subpaths {
                    let points = to_ground(&sp.flatten(tolerance_mm), k);
                    let line = Line::new(points, f64::from(height), thickness);
                    line.grate(&mut world.grate_frames, &mut world.grate_panels, &ground);
                }
            }
            (&Geometry::Point(p), feature) => {
                let p = p * k;
                let base =
                    |size: f32, jitter: f32, salt: u64| ground.instance(p, size, jitter, salt);
                match feature {
                    Feature::Tree { height, .. } => world.trees.push(base(height, 0.2, 1)),
                    Feature::Bush => world.bushes.push(base(sizes.bush_height, 0.25, 2)),
                    Feature::Pole => world.poles.push(base(sizes.pole_height, 0.0, 3)),
                    Feature::Boulder { size } => world.boulders.push(base(size, 0.2, 4)),
                    Feature::PicnicTable => world.picnic_tables.push(Instance {
                        position: to_world(p, ground.at(p)),
                        scale: 1.0,
                        rotation_y: obj.angle as f32,
                    }),
                    Feature::Other => world.others.push(Instance {
                        position: to_world(p, ground.at(p)),
                        scale: 1.0,
                        rotation_y: obj.angle as f32,
                    }),
                    _ => {}
                }
            }
            _ => {}
        }
    }
    // The one-mesh versions, for height queries.
    let pieces: Vec<MeshData> = world
        .building_walls
        .iter()
        .chain([
            &world.building_feet,
            &world.building_edges,
            &world.building_glass,
            &world.building_roofs,
        ])
        .cloned()
        .collect();
    for piece in &pieces {
        world.buildings.append(piece);
    }
    let (sides, tops) = (
        world.raised_bed_sides.clone(),
        world.raised_bed_tops.clone(),
    );
    world.raised_beds.append(&sides);
    world.raised_beds.append(&tops);
    world
}

/// Height lookups on the grid, never NaN.
struct Ground<'a> {
    heights: &'a Grid<f32>,
}

impl Ground<'_> {
    fn at(&self, p: Point) -> f64 {
        if self.heights.width == 0 || self.heights.height == 0 {
            return 0.0;
        }
        let h = f64::from(self.heights.sample(p));
        if h.is_finite() { h } else { 0.0 }
    }

    /// Lowest and highest ground along a ring, sampled every metre.
    fn range(&self, ring: &[Point]) -> (f64, f64) {
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        for i in 0..ring.len() {
            let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
            let steps = (a.distance(b) / SAMPLE_M).ceil().max(1.0) as usize;
            for s in 0..steps {
                let h = self.at(a.lerp(b, s as f64 / steps as f64));
                lo = lo.min(h);
                hi = hi.max(h);
            }
        }
        if lo.is_finite() { (lo, hi) } else { (0.0, 0.0) }
    }

    /// An instance on the ground with its size varied by up to `jitter`
    /// either way and a random rotation, both seeded from the position.
    fn instance(&self, p: Point, size: f32, jitter: f32, salt: u64) -> Instance {
        let h = hash(p, salt);
        let (a, b) = (unit(h), unit(splitmix(h)));
        Instance {
            position: to_world(p, self.at(p)),
            scale: size * (1.0 + jitter * (2.0 * a - 1.0)),
            rotation_y: (f64::from(b) * TAU) as f32,
        }
    }
}

fn splitmix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

fn hash(p: Point, salt: u64) -> u64 {
    splitmix(p.x.to_bits() ^ splitmix(p.y.to_bits() ^ splitmix(salt)))
}

/// A number in 0..1 from the top bits of a hash.
fn unit(h: u64) -> f32 {
    (h >> 40) as f32 / (1u64 << 24) as f32
}

fn to_ground(points: &[Point], k: f64) -> Vec<Point> {
    points.iter().map(|&p| p * k).collect()
}

fn flatten_rings(path: &contour_map::Path, tolerance_mm: f64, k: f64) -> Vec<Vec<Point>> {
    path.subpaths
        .iter()
        .map(|sp| to_ground(&sp.flatten(tolerance_mm), k))
        .collect()
}

/// A vertical quad from `a` to `b` facing to the right of that direction
/// (outwards for a counter-clockwise ring). UVs are in metres: u along the
/// wall from `u0`, v the negated height (so it grows downwards, like an
/// image, and a pattern lines up between quads at different heights).
#[allow(clippy::too_many_arguments)]
fn side(
    mesh: &mut MeshData,
    a: Point,
    b: Point,
    bottom_a: f64,
    top_a: f64,
    bottom_b: f64,
    top_b: f64,
    u0: f64,
) {
    let u1 = u0 + a.distance(b);
    mesh.push_quad(
        [
            to_world(a, bottom_a),
            to_world(b, bottom_b),
            to_world(b, top_b),
            to_world(a, top_a),
        ],
        [
            [u0 as f32, -bottom_a as f32],
            [u1 as f32, -bottom_b as f32],
            [u1 as f32, -top_b as f32],
            [u0 as f32, -top_a as f32],
        ],
    );
}

/// Walls around every ring of a polygon, at a constant bottom and top.
fn ring_sides(mesh: &mut MeshData, poly: &Polygon, bottom: f64, top: f64) {
    for ring in std::iter::once(&poly.outer).chain(&poly.holes) {
        let mut u = 0.0;
        for i in 0..ring.len() {
            let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
            side(mesh, a, b, bottom, top, bottom, top, u);
            u += a.distance(b);
        }
    }
}

/// A flat horizontal surface over a polygon, facing up or down. UVs are in
/// metres, v growing south.
fn cap(mesh: &mut MeshData, poly: &Polygon, height: f64, up: bool) {
    let t = triangulate_polygon(poly);
    let first = mesh.vertex_count() as u32;
    let normal = if up {
        [0.0, 1.0, 0.0]
    } else {
        [0.0, -1.0, 0.0]
    };
    for &p in &t.points {
        mesh.push_vertex(to_world(p, height), normal, [p.x as f32, -p.y as f32]);
    }
    for [a, b, c] in t.triangles {
        if up {
            mesh.push_triangle(first + a, first + b, first + c);
        } else {
            mesh.push_triangle(first + a, first + c, first + b);
        }
    }
}

/// The masonry a building's walls are made of. The game gives each style its
/// own texture; the vertex tint then varies the colour from building to
/// building.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WallStyle {
    /// Red face brick.
    RedBrick,
    /// Cream or yellow face brick.
    CreamBrick,
    /// Painted or rendered masonry.
    Render,
}

/// How many [`WallStyle`]s there are.
pub const WALL_STYLES: usize = 3;

impl WallStyle {
    pub const ALL: [WallStyle; WALL_STYLES] = [
        WallStyle::RedBrick,
        WallStyle::CreamBrick,
        WallStyle::Render,
    ];

    /// Index into [`World::building_walls`].
    pub fn index(self) -> usize {
        self as usize
    }

    /// The style and tint (sRGB, multiplies the texture) of the building
    /// whose outline starts at `p`. Chosen from the position, so a map
    /// always builds the same.
    fn pick(p: Point) -> (WallStyle, [f32; 3]) {
        let h = hash(p, 11);
        let jitter = 0.92 + 0.2 * unit(h >> 8);
        let (style, tint) = match unit(h) {
            x if x < 0.38 => (
                WallStyle::Render,
                RENDER_TINTS[(h >> 20) as usize % RENDER_TINTS.len()],
            ),
            x if x < 0.72 => (WallStyle::RedBrick, [1.0, 0.93, 0.88]),
            _ => (WallStyle::CreamBrick, [1.0, 0.96, 0.88]),
        };
        (style, tint.map(|c| (c * jitter).min(1.0)))
    }
}

/// Paint colours for rendered walls (sRGB tints): cream, white, sand,
/// peach, pale lemon.
const RENDER_TINTS: [[f32; 3]; 5] = [
    [1.0, 0.94, 0.80],
    [1.0, 1.0, 0.98],
    [0.98, 0.90, 0.74],
    [1.0, 0.84, 0.70],
    [0.96, 0.97, 0.86],
];

/// The meshes a building is drawn in.
struct Parts<'a> {
    wall: &'a mut MeshData,
    foot: &'a mut MeshData,
    edge: &'a mut MeshData,
    glass: &'a mut MeshData,
    roof: &'a mut MeshData,
}

/// Extrudes a building from the lowest ground under its outline, so it
/// sits into the slope, up to that height plus `height`.
fn building(parts: &mut Parts, ground: &Ground, poly: &Polygon, height: f64, tint: [f32; 3]) {
    let (lowest, _) = ground.range(&poly.outer);
    let top = lowest + height;
    let floors = ((height / FLOOR_M).round() as usize).max(1);
    for ring in std::iter::once(&poly.outer).chain(&poly.holes) {
        let mut u = 0.0;
        for i in 0..ring.len() {
            let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
            building_wall(parts, [a, b], u, lowest, top, floors, srgb(tint));
            u += a.distance(b);
        }
    }
    let first = parts.roof.vertex_count();
    cap(parts.roof, poly, top, true);
    parts.roof.paint(first, srgb(ROOF));
}

/// A wall quad in one colour.
fn painted_side(
    mesh: &mut MeshData,
    [a, b]: [Point; 2],
    (lo, hi): (f64, f64),
    u: f64,
    c: [f32; 4],
) {
    if hi - lo < 1e-3 || a.distance(b) < 1e-3 {
        return;
    }
    let first = mesh.vertex_count();
    side(mesh, a, b, lo, hi, lo, hi, u);
    mesh.paint(first, c);
}

/// A window: a vertical quad whose u counts panes (about [`PANE_M`] wide
/// each) and whose v runs from 0 at the top to 1 at the bottom.
fn window_side(mesh: &mut MeshData, [a, b]: [Point; 2], (lo, hi): (f64, f64)) {
    if hi - lo < 1e-3 || a.distance(b) < 1e-3 {
        return;
    }
    let panes = (a.distance(b) / PANE_M).round().max(1.0) as f32;
    mesh.push_quad(
        [
            to_world(a, lo),
            to_world(b, lo),
            to_world(b, hi),
            to_world(a, hi),
        ],
        [[0.0, 1.0], [panes, 1.0], [panes, 0.0], [0.0, 0.0]],
    );
}

/// One wall of a building from the ground to the roof: a concrete foot, the
/// masonry wall with a band of windows on every floor (with piers between the
/// panes), and a metal fascia under the roof. Walls too short or floors too
/// low for windows are plain.
fn building_wall(
    parts: &mut Parts,
    [a, b]: [Point; 2],
    u: f64,
    lowest: f64,
    top: f64,
    floors: usize,
    tint: [f32; 4],
) {
    let len = a.distance(b);
    let at = |t: f64| a.lerp(b, (t / len.max(1e-9)).clamp(0.0, 1.0));
    let foot_top = lowest + FOOT_M;
    let edge_bottom = top - ROOF_EDGE_M;
    painted_side(
        parts.foot,
        [a, b],
        (lowest - BUILDING_SINK_M, foot_top),
        u,
        srgb(FOOT),
    );
    painted_side(parts.edge, [a, b], (edge_bottom, top), u, srgb(ROOF_EDGE));
    let floor_h = (top - lowest) / floors as f64;
    let windows = len >= MIN_WINDOW_WALL_M && floor_h >= 2.4;
    let mut cursor = foot_top;
    let wall = &mut *parts.wall;
    if windows {
        for f in 0..floors {
            let base = lowest + f as f64 * floor_h;
            let (w0, w1) = (
                (base + 0.3 * floor_h).max(cursor),
                (base + 0.75 * floor_h).min(edge_bottom),
            );
            if w1 - w0 < 0.3 {
                continue;
            }
            painted_side(wall, [a, b], (cursor, w0), u, tint);
            // Panes with piers between: a pier at each end of half the
            // width, and a pier of the full width between panes.
            let bays = ((len / BAY_M).round() as usize).max(1);
            let bay = len / bays as f64;
            let half = PIER_M / 2.0;
            if bay - PIER_M < 0.6 {
                painted_side(wall, [a, b], (w0, w1), u, tint);
            } else {
                let mut x = 0.0;
                for j in 0..bays {
                    let (pier, glass) = (if j == 0 { half } else { PIER_M }, bay - PIER_M);
                    painted_side(wall, [at(x), at(x + pier)], (w0, w1), u + x, tint);
                    x += pier;
                    window_side(parts.glass, [at(x), at(x + glass)], (w0, w1));
                    x += glass;
                }
                painted_side(wall, [at(x), at(len)], (w0, w1), u + x, tint);
            }
            cursor = w1;
        }
    }
    painted_side(wall, [a, b], (cursor, edge_bottom), u, tint);
}

/// Floors of a building are about this tall, in metres.
const FLOOR_M: f64 = 3.0;
/// The concrete foot of a wall, and the fascia under the roof, in metres.
const FOOT_M: f64 = 0.4;
const ROOF_EDGE_M: f64 = 0.35;
/// Walls shorter than this get no windows.
const MIN_WINDOW_WALL_M: f64 = 2.5;
/// Windows are about this far apart, with piers this wide between.
const BAY_M: f64 = 3.0;
const PIER_M: f64 = 0.9;
/// One repeat of the window texture is about this wide, in metres.
const PANE_M: f64 = 1.1;
/// Tints (sRGB, they multiply the texture) of the foot, the fascia and the
/// roof.
const FOOT: [f32; 3] = [0.82, 0.82, 0.80];
const ROOF_EDGE: [f32; 3] = [0.62, 0.64, 0.66];
const ROOF: [f32; 3] = [0.80, 0.80, 0.82];

/// An sRGB colour as the linear RGBA a vertex carries.
fn srgb(c: [f32; 3]) -> [f32; 4] {
    [c[0].powf(2.2), c[1].powf(2.2), c[2].powf(2.2), 1.0]
}

/// A flat-topped bed `height` above the highest ground under its outline,
/// with sides down into the lowest ground, so it reads on a slope too. The
/// retaining walls and the top go to their own meshes.
fn raised_bed(
    sides: &mut MeshData,
    tops: &mut MeshData,
    ground: &Ground,
    poly: &Polygon,
    height: f64,
) {
    let (lowest, highest) = ground.range(&poly.outer);
    let top = highest + height;
    ring_sides(sides, poly, lowest - BUILDING_SINK_M, top);
    cap(tops, poly, top, true);
}

/// A roof slab with `height` clearance over the highest ground under it,
/// on square posts at its sharper outer corners.
fn canopy(mesh: &mut MeshData, ground: &Ground, poly: &Polygon, height: f64, sizes: &Sizes) {
    let (_, highest) = ground.range(&poly.outer);
    let underside = highest + height;
    let top = underside + f64::from(sizes.canopy_thickness);
    ring_sides(mesh, poly, underside, top);
    cap(mesh, poly, top, true);
    cap(mesh, poly, underside, false);

    let half = f64::from(sizes.canopy_post_width) / 2.0;
    if half <= 0.0 {
        return;
    }
    let ring = &poly.outer;
    let n = ring.len();
    let mut placed: Vec<Point> = Vec::new();
    for i in 0..n {
        let (prev, v, next) = (ring[(i + n - 1) % n], ring[i], ring[(i + 1) % n]);
        let (d0, d1) = (unit_dir(v - prev), unit_dir(next - v));
        let turn = (d0.x * d1.y - d0.y * d1.x).atan2(d0.x * d1.x + d0.y * d1.y);
        // Only convex corners; a post at a reflex corner would stand outside.
        if turn < POST_MIN_TURN {
            continue;
        }
        // Step in along the corner's bisector so the post sits under the slab.
        let inward = unit_dir(left(d0) + left(d1));
        let c = v + inward * (half * std::f64::consts::SQRT_2);
        if placed.iter().any(|q| q.distance(c) < POST_MIN_SPACING_M) {
            continue;
        }
        placed.push(c);
        let floor = ground.at(c) - SINK_M;
        if underside - floor < 0.5 {
            continue;
        }
        let corners = [
            c + Point::new(-half, -half),
            c + Point::new(half, -half),
            c + Point::new(half, half),
            c + Point::new(-half, half),
        ];
        for s in 0..4 {
            let (a, b) = (corners[s], corners[(s + 1) % 4]);
            side(mesh, a, b, floor, underside, floor, underside, 0.0);
        }
    }
}

fn unit_dir(d: Point) -> Point {
    let len = d.length();
    if len > 1e-12 { d * (1.0 / len) } else { d }
}

/// The left-hand normal of a direction.
fn left(d: Point) -> Point {
    Point::new(-d.y, d.x)
}

fn dot(a: Point, b: Point) -> f64 {
    a.x * b.x + a.y * b.y
}

/// A wall or fence line, resampled so the ground is followed every metre.
struct Line {
    points: Vec<Point>,
    closed: bool,
    height: f64,
    half: f64,
}

impl Line {
    fn new(raw: Vec<Point>, height: f64, thickness: f64) -> Self {
        let mut points: Vec<Point> = Vec::with_capacity(raw.len());
        for p in raw {
            if !(p.x.is_finite() && p.y.is_finite()) {
                continue;
            }
            if let Some(&last) = points.last() {
                let d = last.distance(p);
                if d < 1e-3 {
                    continue;
                }
                let steps = (d / SAMPLE_M).ceil() as usize;
                for s in 1..steps {
                    points.push(last.lerp(p, s as f64 / steps as f64));
                }
            }
            points.push(p);
        }
        let closed = points.len() > 3 && points[0].distance(points[points.len() - 1]) < 1e-3;
        if closed {
            points.pop();
        }
        Line {
            points,
            closed,
            height,
            half: thickness / 2.0,
        }
    }

    /// Left-hand offset at each point, mitred at the joins (with the mitre
    /// length capped so sharp turns don't spike).
    fn offsets(&self) -> Vec<Point> {
        let n = self.points.len();
        (0..n)
            .map(|i| {
                let incoming = if i > 0 || self.closed {
                    Some(unit_dir(self.points[i] - self.points[(i + n - 1) % n]))
                } else {
                    None
                };
                let outgoing = if i + 1 < n || self.closed {
                    Some(unit_dir(self.points[(i + 1) % n] - self.points[i]))
                } else {
                    None
                };
                let (n0, n1) = match (incoming, outgoing) {
                    (Some(a), Some(b)) => (left(a), left(b)),
                    (Some(a), None) => (left(a), left(a)),
                    (None, Some(b)) => (left(b), left(b)),
                    (None, None) => (Point::default(), Point::default()),
                };
                let sum = n0 + n1;
                if sum.length() < 1e-9 {
                    return n0 * self.half;
                }
                let m = unit_dir(sum);
                m * (self.half / dot(m, n0).max(0.25))
            })
            .collect()
    }

    /// A metal grate fence: a post every couple of metres, a thin rail along
    /// the top and the bottom, and a mesh panel between them. The posts and
    /// rails go in `frames`, the panel in `panels`.
    fn grate(&self, frames: &mut MeshData, panels: &mut MeshData, ground: &Ground) {
        let n = self.points.len();
        if n < 2 || self.height <= 0.0 {
            return;
        }
        let h = self.height;
        // Rails: 4 cm square, flush with the top and just above the ground.
        let rail = Line {
            points: self.points.clone(),
            closed: self.closed,
            height: h,
            half: GRATE_RAIL_M / 2.0,
        };
        rail.extrude_band(frames, ground, h - GRATE_RAIL_M, h);
        rail.extrude_band(frames, ground, 0.03, 0.03 + GRATE_RAIL_M);
        // Panel between the rails, with u along the fence and v up, in metres.
        let (lo, hi) = (0.03 + GRATE_RAIL_M, h - GRATE_RAIL_M);
        if hi > lo {
            let pieces = if self.closed { n } else { n - 1 };
            let mut u = 0.0;
            for i in 0..pieces {
                let j = (i + 1) % n;
                let (a, b) = (self.points[i], self.points[j]);
                let (ga, gb) = (ground.at(a), ground.at(b));
                let u1 = u + a.distance(b);
                panels.push_quad(
                    [
                        to_world(a, ga + lo),
                        to_world(b, gb + lo),
                        to_world(b, gb + hi),
                        to_world(a, ga + hi),
                    ],
                    [
                        [u as f32, lo as f32],
                        [u1 as f32, lo as f32],
                        [u1 as f32, hi as f32],
                        [u as f32, hi as f32],
                    ],
                );
                u = u1;
            }
        }
        // Posts at the ends, the corners of a closed line and every
        // GRATE_POST_SPACING_M or so between.
        let mut since_post = 0.0;
        for i in 0..n {
            if i > 0 {
                since_post += self.points[i].distance(self.points[i - 1]);
            }
            let last = i + 1 == n;
            if i == 0 || last || since_post >= GRATE_POST_SPACING_M {
                since_post = 0.0;
                let along = if last {
                    unit_dir(self.points[i] - self.points[i - 1])
                } else {
                    unit_dir(self.points[(i + 1) % n] - self.points[i])
                };
                let reach = along * (GRATE_POST_M / 2.0);
                let post = Line {
                    points: vec![self.points[i] - reach, self.points[i] + reach],
                    closed: false,
                    height: h,
                    half: GRATE_POST_M / 2.0,
                };
                post.extrude_band(frames, ground, -SINK_M, h + 0.03);
            }
        }
    }

    fn extrude(&self, mesh: &mut MeshData, ground: &Ground) {
        self.extrude_band(mesh, ground, -SINK_M, self.height);
    }

    /// Like [`Line::extrude`], but only the band from `low` to `high`
    /// metres above the ground under each point.
    fn extrude_band(&self, mesh: &mut MeshData, ground: &Ground, low: f64, high: f64) {
        let n = self.points.len();
        if n < 2 || self.half <= 0.0 || high <= low {
            return;
        }
        let offsets = self.offsets();
        let left: Vec<Point> = (0..n).map(|i| self.points[i] + offsets[i]).collect();
        let right: Vec<Point> = (0..n).map(|i| self.points[i] - offsets[i]).collect();
        let ground_h: Vec<f64> = self.points.iter().map(|&p| ground.at(p)).collect();
        let bottom = |i: usize| ground_h[i] + low;
        let top = |i: usize| ground_h[i] + high;

        let pieces = if self.closed { n } else { n - 1 };
        let mut u = 0.0;
        for i in 0..pieces {
            let j = (i + 1) % n;
            side(
                mesh,
                right[i],
                right[j],
                bottom(i),
                top(i),
                bottom(j),
                top(j),
                u,
            );
            side(
                mesh,
                left[j],
                left[i],
                bottom(j),
                top(j),
                bottom(i),
                top(i),
                u,
            );
            let u1 = u + self.points[i].distance(self.points[j]);
            let w = (self.half * 2.0) as f32;
            mesh.push_quad(
                [
                    to_world(right[i], top(i)),
                    to_world(right[j], top(j)),
                    to_world(left[j], top(j)),
                    to_world(left[i], top(i)),
                ],
                [
                    [u as f32, w],
                    [u1 as f32, w],
                    [u1 as f32, 0.0],
                    [u as f32, 0.0],
                ],
            );
            u = u1;
        }
        if !self.closed {
            let e = n - 1;
            side(
                mesh,
                left[0],
                right[0],
                bottom(0),
                top(0),
                bottom(0),
                top(0),
                0.0,
            );
            side(
                mesh,
                right[e],
                left[e],
                bottom(e),
                top(e),
                bottom(e),
                top(e),
                0.0,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use contour_map::geometry::{Segment, SubPath};
    use contour_map::symbol::{AreaSymbol, PointSymbol};
    use contour_map::{MapObject, Path, Symbol, SymbolCode, SymbolId, SymbolKind};

    fn flat(h: f32) -> Grid<f32> {
        Grid::new(Point::new(-50.0, -50.0), 1.0, 101, 101, h)
    }

    fn path(points: &[(f64, f64)], closed: bool) -> Path {
        let mut sp = SubPath::new(Point::new(points[0].0, points[0].1));
        for &(x, y) in &points[1..] {
            sp.segments.push(Segment::Line(Point::new(x, y)));
        }
        sp.closed = closed;
        Path { subpaths: vec![sp] }
    }

    fn map(symbols: Vec<(u32, SymbolKind)>, objects: Vec<(u32, Geometry)>) -> Map {
        Map {
            scale: 1000.0,
            colors: Vec::new(),
            symbols: symbols
                .into_iter()
                .map(|(major, kind)| Symbol {
                    code: SymbolCode::new(major, 0),
                    name: String::new(),
                    hidden: false,
                    kind,
                })
                .collect(),
            objects: objects
                .into_iter()
                .map(|(s, geometry)| MapObject {
                    symbol: SymbolId(s),
                    geometry,
                    angle: 0.0,
                })
                .collect(),
        }
    }

    fn outward_normals_ok(mesh: &MeshData, centre: [f32; 3]) -> bool {
        // Every side face points away from the centre, every flat face up
        // (or down for undersides).
        mesh.indices.as_chunks::<3>().0.iter().all(|t| {
            let p = mesh.positions[t[0] as usize];
            let n = mesh.normals[t[0] as usize];
            if n[1].abs() > 0.99 {
                return true;
            }
            let out = [p[0] - centre[0], 0.0, p[2] - centre[2]];
            n[0] * out[0] + n[2] * out[2] > 0.0
        })
    }

    #[test]
    fn building_sits_in_the_slope() {
        // Ground rising east; a 10 m square building from x 0 to 10.
        let mut g = flat(0.0);
        for y in 0..g.height {
            for x in 0..g.width {
                let e = g.position(x, y).x;
                g.set(x, y, (e * 0.1) as f32);
            }
        }
        let area = SymbolKind::Area(AreaSymbol::default());
        let square = path(&[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)], true);
        let m = map(vec![(521, area)], vec![(0, Geometry::Path(square))]);
        let world = build_world(&m, &g, MapStandard::Issprom2019);
        let b = &world.buildings;
        assert!(b.is_valid());
        // Walls in strips (foot, windows, edge) and a two-triangle roof.
        assert!(b.triangle_count() > 4 * 2 + 2);
        let (lo, hi) = b.bounds().unwrap();
        assert!((hi[1] - 8.0).abs() < 1e-4, "roof at {}", hi[1]);
        assert!((lo[1] + 0.5).abs() < 1e-4);
        assert!(outward_normals_ok(b, [5.0, 0.0, -5.0]));
        // Roof faces up.
        assert!(b.normals.contains(&[0.0, 1.0, 0.0]));
    }

    #[test]
    fn buildings_have_window_bands_and_a_fascia() {
        let area = SymbolKind::Area(AreaSymbol::default());
        let square = path(&[(0.0, 0.0), (12.0, 0.0), (12.0, 9.0), (0.0, 9.0)], true);
        let m = map(vec![(521, area)], vec![(0, Geometry::Path(square))]);
        let world = build_world(&m, &flat(0.0), MapStandard::Issprom2019);
        let b = &world.buildings;
        assert!(b.is_valid() && b.colors.len() == b.vertex_count());
        let glass = &world.building_glass;
        assert!(glass.is_valid());
        // Eight metres is three floors, each with a band of panes between
        // 0.3 and 0.75 of its height.
        assert!(
            glass.vertex_count() >= 3 * 4 * 3,
            "{} pane vertices",
            glass.vertex_count()
        );
        let floor = 8.0 / 3.0;
        for p in &glass.positions {
            let y = p[1];
            let f = (y / floor).floor().min(2.0);
            let within = y - f * floor;
            assert!(
                within >= 0.3 * floor - 1e-3 && within <= 0.75 * floor + 1e-3,
                "pane at {y}"
            );
        }
        // Window UVs: v from 0 at the top to 1 at the bottom, u counts panes.
        assert!(glass.uvs.iter().all(|uv| uv[1] == 0.0 || uv[1] == 1.0));
        assert!(glass.uvs.iter().any(|uv| uv[0] >= 1.0));
        // The fascia sits at the top.
        let edge = &world.building_edges;
        assert!(!edge.is_empty() && edge.is_valid());
        assert!(
            edge.positions
                .iter()
                .all(|p| p[1] >= 8.0 - ROOF_EDGE_M as f32 - 1e-3)
        );
        // The roof faces up, and the foot is at the bottom.
        let roof = &world.building_roofs;
        assert!(!roof.is_empty() && roof.normals.iter().all(|n| n[1] == 1.0));
        let foot = &world.building_feet;
        assert!(foot.positions.iter().all(|p| p[1] <= FOOT_M as f32 + 1e-3));
        // The walls carry a tint, and the one-mesh version has everything.
        let walls: usize = world
            .building_walls
            .iter()
            .map(MeshData::vertex_count)
            .sum();
        assert!(walls > 0);
        assert_eq!(
            b.vertex_count(),
            walls
                + foot.vertex_count()
                + edge.vertex_count()
                + glass.vertex_count()
                + roof.vertex_count()
        );
    }

    #[test]
    fn wall_uvs_are_in_metres() {
        let area = SymbolKind::Area(AreaSymbol::default());
        let square = path(&[(0.0, 0.0), (12.0, 0.0), (12.0, 9.0), (0.0, 9.0)], true);
        let m = map(vec![(521, area)], vec![(0, Geometry::Path(square))]);
        let world = build_world(&m, &flat(0.0), MapStandard::Issprom2019);
        for mesh in world.building_walls.iter().chain([
            &world.building_feet,
            &world.building_edges,
            &world.building_roofs,
        ]) {
            assert_eq!(mesh.uvs.len(), mesh.vertex_count());
            // Vertical faces: v is minus the height, and u advances by the
            // distance along the wall. The roof: (x, z) in metres.
            for (i, (p, uv)) in mesh.positions.iter().zip(&mesh.uvs).enumerate() {
                if mesh.normals[i][1] == 1.0 {
                    assert!((uv[0] - p[0]).abs() < 1e-4 && (uv[1] - p[2]).abs() < 1e-4);
                } else {
                    assert!(
                        (uv[1] + p[1]).abs() < 1e-4,
                        "v {} at height {}",
                        uv[1],
                        p[1]
                    );
                }
            }
        }
        let wall = world.building_walls.iter().find(|m| !m.is_empty()).unwrap();
        let (lo, hi) = wall.uvs.iter().fold((f32::MAX, f32::MIN), |(l, h), uv| {
            (l.min(uv[0]), h.max(uv[0]))
        });
        // The walls are 12 and 9 metres, around a 42 m loop.
        assert!(lo >= 0.0 && hi <= 42.0 + 1e-3 && hi > 11.0);
    }

    #[test]
    fn walls_styles_come_from_the_position() {
        // The same outline always gets the same style; different ones differ.
        let styles: std::collections::HashSet<_> = (0..40)
            .map(|i| WallStyle::pick(Point::new(i as f64 * 13.7, i as f64 * 5.1)).0)
            .collect();
        assert_eq!(styles.len(), WALL_STYLES);
        let p = Point::new(3.0, 4.0);
        assert_eq!(WallStyle::pick(p), WallStyle::pick(p));
    }

    #[test]
    fn tiny_walls_get_no_windows() {
        let area = SymbolKind::Area(AreaSymbol::default());
        let square = path(&[(0.0, 0.0), (2.0, 0.0), (2.0, 2.0), (0.0, 2.0)], true);
        let m = map(vec![(521, area)], vec![(0, Geometry::Path(square))]);
        let world = build_world(&m, &flat(0.0), MapStandard::Issprom2019);
        assert!(world.building_glass.is_empty());
        assert!(world.buildings.is_valid());
    }

    #[test]
    fn building_with_courtyard() {
        let area = SymbolKind::Area(AreaSymbol::default());
        let mut p = path(&[(0.0, 0.0), (20.0, 0.0), (20.0, 20.0), (0.0, 20.0)], true);
        p.subpaths
            .extend(path(&[(5.0, 5.0), (15.0, 5.0), (15.0, 15.0), (5.0, 15.0)], true).subpaths);
        let m = map(vec![(521, area)], vec![(0, Geometry::Path(p))]);
        let world = build_world(&m, &flat(2.0), MapStandard::Issprom2019);
        let b = &world.buildings;
        assert!(b.is_valid());
        // Eight walls (in strips), and the roof ring with a hole takes
        // eight triangles.
        assert!(b.triangle_count() > 8 * 2 + 8);
        // Courtyard walls face into the courtyard (towards the centre).
        let inner = b
            .positions
            .iter()
            .zip(&b.normals)
            .filter(|(p, n)| p[0] == 15.0 && n[1].abs() < 0.5)
            .map(|(_, n)| n[0])
            .collect::<Vec<_>>();
        assert!(inner.iter().any(|&nx| nx < 0.0));
    }

    #[test]
    fn walls_follow_the_ground() {
        let mut g = flat(0.0);
        for y in 0..g.height {
            for x in 0..g.width {
                let e = g.position(x, y).x;
                g.set(x, y, (e * 0.2) as f32);
            }
        }
        let line = SymbolKind::Line(Box::default());
        let wall = path(&[(0.0, 0.0), (10.0, 0.0)], false);
        let fence = path(&[(0.0, 5.0), (10.0, 5.0), (10.0, 15.0)], false);
        let m = map(
            vec![(515, line.clone()), (518, line)],
            vec![(0, Geometry::Path(wall)), (1, Geometry::Path(fence))],
        );
        let world = build_world(&m, &g, MapStandard::Issprom2019);
        assert!(world.walls.is_valid() && world.fences.is_valid());
        // Ten 1 m pieces of three faces each, plus two end caps.
        assert_eq!(world.walls.triangle_count(), (10 * 3 + 2) * 2);
        let (lo, hi) = world.walls.bounds().unwrap();
        assert!((hi[1] - (2.0 + 2.2)).abs() < 1e-3);
        assert!((lo[1] + SINK_M as f32).abs() < 1e-3);
        assert!((hi[2] - 0.15).abs() < 1e-4 && (lo[2] + 0.15).abs() < 1e-4);
        // A sprint map's fence is metal grate, not wood.
        assert!(world.fences.is_empty());
        assert!(!world.grate_frames.is_empty() && !world.grate_panels.is_empty());
    }

    fn fence_world(standard: MapStandard) -> World {
        let line = SymbolKind::Line(Box::default());
        let fence = path(&[(0.0, 5.0), (10.0, 5.0), (10.0, 15.0)], false);
        let m = map(vec![(518, line)], vec![(0, Geometry::Path(fence))]);
        build_world(&m, &flat(0.0), standard)
    }

    #[test]
    fn fences_are_metal_grate_on_every_map() {
        let sprint = fence_world(MapStandard::Issprom2019);
        assert!(sprint.fences.is_empty());
        assert!(sprint.grate_frames.is_valid() && sprint.grate_panels.is_valid());
        // One panel quad per metre of fence: ten and ten.
        assert_eq!(sprint.grate_panels.triangle_count(), 20 * 2);
        // The panel is a thin sheet that reaches from near the ground to
        // just under the top rail, and its u runs along the fence.
        let (lo, hi) = sprint.grate_panels.bounds().unwrap();
        assert!(lo[1] > 0.05 && hi[1] < 2.0 && hi[1] > 1.9);
        let max_u = sprint
            .grate_panels
            .uvs
            .iter()
            .map(|uv| uv[0])
            .fold(0.0, f32::max);
        assert!((max_u - 20.0).abs() < 1e-3);
        // Posts every 2.5 m or so, and they stand a little above the rail.
        let (flo, fhi) = sprint.grate_frames.bounds().unwrap();
        assert!(fhi[1] > 2.0 && flo[1] < -0.2);
        // Keep the grate cheap.
        assert!(sprint.grate_frames.vertex_count() + sprint.grate_panels.vertex_count() < 20 * 60);

        // Bush maps get the same grate, never wooden boxes.
        let bush = fence_world(MapStandard::Isom2017);
        assert!(bush.fences.is_empty());
        assert_eq!(bush.grate_panels, sprint.grate_panels);
    }

    #[test]
    fn the_grate_texture_has_wire_and_holes() {
        let px = grate_texture(16);
        assert_eq!(px.len(), 16 * 16 * 4);
        let alpha: Vec<u8> = px.chunks(4).map(|p| p[3]).collect();
        let solid = alpha.iter().filter(|&&a| a == 255).count();
        let clear = alpha.iter().filter(|&&a| a == 0).count();
        assert_eq!(solid + clear, 256);
        assert!(solid > 20 && clear > 150);
        // It repeats: a wire at the first row and column.
        assert_eq!(alpha[5], 255);
        assert_eq!(alpha[5 * 16], 255);
        assert_eq!(alpha[5 * 16 + 5], 0);
    }

    #[test]
    fn canopy_has_clearance_and_posts() {
        let area = SymbolKind::Area(AreaSymbol::default());
        let square = path(&[(0.0, 0.0), (6.0, 0.0), (6.0, 6.0), (0.0, 6.0)], true);
        let m = map(vec![(522, area)], vec![(0, Geometry::Path(square))]);
        let world = build_world(&m, &flat(1.0), MapStandard::Issprom2019);
        let c = &world.canopies;
        assert!(c.is_valid());
        // Slab: 4 edges, top and underside of 2 triangles; 4 posts of 4 sides.
        assert_eq!(c.triangle_count(), 4 * 2 + 2 + 2 + 4 * 4 * 2);
        assert!(c.normals.contains(&[0.0, -1.0, 0.0]));
        let (_, hi) = c.bounds().unwrap();
        assert!((hi[1] - (1.0 + 3.0 + 0.3)).abs() < 1e-4);
        // Posts stay inside the outline.
        assert!(c.positions.iter().all(|p| p[0] >= -1e-4 && p[0] <= 6.0001));
    }

    #[test]
    fn instances_are_deterministic_and_skip_hidden() {
        let point = SymbolKind::Point(PointSymbol::default());
        let objects = (0..20)
            .map(|i| (0, Geometry::Point(Point::new(i as f64 * 3.0, 1.0))))
            .chain([(1, Geometry::Point(Point::new(0.0, 0.0)))])
            .collect();
        let mut m = map(vec![(417, point.clone()), (418, point)], objects);
        m.symbols[1].hidden = true;
        let a = build_world(&m, &flat(4.0), MapStandard::Isom2017);
        let b = build_world(&m, &flat(4.0), MapStandard::Isom2017);
        assert_eq!(a, b);
        assert_eq!(a.trees.len(), 20);
        assert!(a.bushes.is_empty());
        for t in &a.trees {
            assert_eq!(t.position[1], 4.0);
            assert!((9.6..=14.4).contains(&t.scale));
            assert!((0.0..TAU as f32).contains(&t.rotation_y));
        }
        // Not all the same size.
        assert!(a.trees.iter().any(|t| t.scale != a.trees[0].scale));
    }

    #[test]
    fn man_made_x_becomes_a_picnic_table_with_the_symbols_rotation() {
        for standard in [MapStandard::Isom2017, MapStandard::Issprom2019] {
            let mut m = map(
                vec![
                    (531, SymbolKind::Point(PointSymbol::default())),
                    (526, SymbolKind::Point(PointSymbol::default())),
                ],
                vec![
                    (0, Geometry::Point(Point::new(0.0, 0.0))),
                    (1, Geometry::Point(Point::new(0.0, 0.0))),
                ],
            );
            m.objects[0].angle = 0.5;
            let w = build_world(&m, &flat(2.0), standard);
            // Only the x is a table; the cairn stays a marker.
            assert_eq!(w.picnic_tables.len(), 1, "{standard:?}");
            assert_eq!(w.others.len(), 1, "{standard:?}");
            let t = w.picnic_tables[0];
            assert_eq!(t.rotation_y, 0.5);
            assert_eq!(t.scale, 1.0);
            assert_eq!(t.position[1], 2.0);
        }
    }

    #[test]
    fn empty_map_and_grid() {
        let m = Map::default();
        let g = Grid::new(Point::default(), 1.0, 0, 0, 0.0f32);
        assert_eq!(build_world(&m, &g, MapStandard::Isom2017), World::default());
    }
}

//! `contour surroundings`: build the land beyond a map's edge, print what it
//! cost, and optionally draw it to a PNG for checking: from above, or as seen
//! from a runner's eyes with the game's fog.

use std::path::Path;
use std::time::Instant;

use contour_formats::catalog::MapFiles;
use contour_map::{MapStandard, Point, Rect};
use contour_terrain::{Grid, MapSettings};
use contour_world::{
    MeshData, SurroundingsConfig, TownLayer, bake_forest, build_surroundings_for, seed_for,
    terrain_lattice_step, terrain_mesh,
};
use tiny_skia as sk;

/// The terrain mesh budget the game uses.
const TERRAIN_VERTICES: usize = 1_500_000;
/// The sky and fog colour of the game (sRGB).
const SKY: [f32; 3] = [0.64, 0.79, 0.94];

pub struct Options<'a> {
    pub map: &'a Path,
    pub standard: Option<MapStandard>,
    pub interval: Option<f64>,
    pub cell: Option<f64>,
    pub flat: bool,
    pub png: Option<&'a Path>,
    /// Metres per pixel of the top-down picture.
    pub metres_per_pixel: f64,
    /// Draw from the runner's eyes instead: east, north, heading in degrees
    /// (0 north, 90 east). `None` draws from above.
    pub eye: Option<(f64, f64, f64)>,
}

/// Triangles with a linear colour per vertex.
struct Soup {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    colors: Vec<[f32; 3]>,
    indices: Vec<u32>,
}

pub fn run(o: &Options) -> Result<(), Box<dyn std::error::Error>> {
    let map = contour_formats::read_map(o.map)?;
    let standard = o
        .standard
        .unwrap_or_else(|| MapStandard::guess_from_scale(map.scale));
    let k = map.metres_per_mm();
    let heights = if o.flat {
        let b = map.terrain_bounds();
        let cell = o.cell.unwrap_or(2.0).max(0.5);
        let (w, h) = (b.width() * k, b.height() * k);
        Grid::new(
            Point::new(b.min.x * k, b.min.y * k),
            cell,
            (w / cell).ceil() as usize + 1,
            (h / cell).ceil() as usize + 1,
            0.0f32,
        )
    } else {
        let mut settings = MapSettings::load_for(o.map)?;
        if let Some(i) = o.interval {
            settings.contours.interval = i;
        }
        contour_terrain::build(&map, &settings.contours, o.cell).heights
    };
    let ground = Rect {
        min: heights.origin,
        max: heights.position(heights.width - 1, heights.height - 1),
    };
    let (lo, hi) = heights.min_max();
    println!(
        "{:?} map 1:{}: ground x {:.0} to {:.0}, y {:.0} to {:.0} ({:.0} x {:.0} m, {}x{} cells at {:.1} m), heights {lo:.1} to {hi:.1} m",
        standard,
        map.scale,
        ground.min.x,
        ground.max.x,
        ground.min.y,
        ground.max.y,
        ground.width(),
        ground.height(),
        heights.width,
        heights.height,
        heights.cell,
    );

    let step = terrain_lattice_step(&heights, TERRAIN_VERTICES);
    let seed = seed_for(&MapFiles::for_map(o.map).name, &heights);
    let config = SurroundingsConfig::new(standard, seed);
    let t = Instant::now();
    let out = build_surroundings_for(&map, &heights, step, &config, &|_| None);
    let total = t.elapsed();
    let s = &out.stats;
    println!(
        "map terrain mesh steps {step} line(s): edge vertices every {:.1} m",
        heights.cell * step as f64
    );
    println!(
        "surroundings in {total:?}: ground {:?}, trees {:?}; noise amplitude {:.1} m",
        s.ground_time, s.tree_time, s.amplitude_m
    );
    for (i, r) in s.rings.iter().enumerate() {
        println!(
            "  ring {i}: {:>4.1} m spacing out to {:.0} m",
            r.spacing_m, r.outer_m
        );
    }
    println!(
        "  ground: {} tiles (entities), {} vertices, {} triangles, about {:.1} MB",
        s.tiles,
        s.vertices,
        s.triangles,
        (s.vertices * 48 + s.triangles * 12) as f64 / 1e6
    );
    if let Some(town) = &out.town {
        let t = &town.stats;
        println!(
            "  town in {:?}: streets run {:.1} degrees from east (the map's lines agree {:.0}%), {} road(s) of the map carry on, {:.1} km of streets",
            t.time,
            t.angle_deg,
            t.agreement * 100.0,
            t.exits,
            t.street_m / 1000.0
        );
        println!(
            "    {} blocks: {} houses, {} flats, {} school/shop, {} parks; {} buildings ({} of 3+ storeys), {} trees",
            t.blocks,
            t.house_blocks,
            t.flat_blocks,
            t.civic_blocks,
            t.parks,
            t.buildings,
            t.tall,
            t.trees
        );
        let by = |l: TownLayer| t.layer_triangles[l as usize];
        println!(
            "    {} entities, {} vertices, {} triangles (roads {}, buildings {}, detail {}), about {:.1} MB",
            t.pieces,
            t.vertices,
            t.triangles,
            by(TownLayer::Roads),
            by(TownLayer::Buildings),
            by(TownLayer::Detail),
            (t.vertices * 48 + t.triangles * 12) as f64 / 1e6
        );
    }
    let mut baked = None;
    if let Some(forest) = &out.forest {
        let b = bake_forest(forest, 0);
        println!(
            "  trees: {} in {} chunks -> {} entities, {} vertices, {} triangles, baked in {:?}",
            s.trees,
            forest.chunks.len(),
            b.stats.pieces,
            b.stats.vertices,
            b.stats.triangles,
            b.stats.time
        );
        baked = Some(b);
    } else {
        println!("  trees: none");
    }

    let Some(png) = o.png else {
        return Ok(());
    };
    let mut soup = Soup {
        positions: Vec::new(),
        normals: Vec::new(),
        colors: Vec::new(),
        indices: Vec::new(),
    };
    // The map's own terrain, in a flat colour so the seam shows.
    let whole: MeshData = terrain_mesh(&heights, ground, TERRAIN_VERTICES);
    let offset = soup.positions.len() as u32;
    soup.positions.extend_from_slice(&whole.positions);
    soup.normals.extend_from_slice(&whole.normals);
    soup.colors
        .extend(whole.positions.iter().map(|_| [0.18, 0.2, 0.14]));
    soup.indices
        .extend(whole.indices.iter().map(|i| i + offset));
    for tile in &out.ground {
        let offset = soup.positions.len() as u32;
        soup.positions.extend_from_slice(&tile.mesh.positions);
        soup.normals.extend_from_slice(&tile.mesh.normals);
        soup.colors
            .extend(tile.mesh.colors.iter().map(|c| [c[0], c[1], c[2]]));
        soup.indices
            .extend(tile.mesh.indices.iter().map(|i| i + offset));
    }
    if let Some(town) = &out.town {
        for piece in &town.pieces {
            let offset = soup.positions.len() as u32;
            soup.positions.extend_from_slice(&piece.mesh.positions);
            soup.normals.extend_from_slice(&piece.mesh.normals);
            soup.colors
                .extend(piece.mesh.colors.iter().map(|c| [c[0], c[1], c[2]]));
            soup.indices
                .extend(piece.mesh.indices.iter().map(|i| i + offset));
        }
    }
    if let Some(b) = &baked {
        for piece in &b.pieces {
            let offset = soup.positions.len() as u32;
            soup.positions.extend_from_slice(&piece.mesh.positions);
            soup.normals.extend_from_slice(&piece.mesh.normals);
            soup.colors
                .extend(piece.mesh.colors.iter().map(|c| [c[0], c[1], c[2]]));
            soup.indices
                .extend(piece.mesh.indices.iter().map(|i| i + offset));
        }
    }

    let image = match o.eye {
        Some((east, north, heading)) => {
            let ground_h = f64::from(heights.sample(Point::new(
                east.clamp(ground.min.x, ground.max.x),
                north.clamp(ground.min.y, ground.max.y),
            )));
            eye_view(&soup, [east, ground_h + 1.7, -north], heading, 1280, 560)
        }
        None => {
            let reach = config.reach_m;
            let area = Rect {
                min: Point::new(ground.min.x - reach, ground.min.y - reach),
                max: Point::new(ground.max.x + reach, ground.max.y + reach),
            };
            top_view(&soup, area, o.metres_per_pixel.max(0.25))
        }
    };
    image.save_png(png)?;
    println!(
        "wrote {} ({}x{})",
        png.display(),
        image.width(),
        image.height()
    );
    Ok(())
}

fn to_srgb(v: f32) -> u8 {
    let v = v.clamp(0.0, 1.0);
    let c = if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    };
    (c * 255.0).round() as u8
}

fn from_srgb(v: f32) -> f32 {
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// Sun and ambient like the game's, as a brightness for a normal.
fn light(n: [f32; 3]) -> f32 {
    let sun = [-0.5f32, 1.0, 0.6];
    let len = (sun[0] * sun[0] + sun[1] * sun[1] + sun[2] * sun[2]).sqrt();
    let d = (n[0] * sun[0] + n[1] * sun[1] + n[2] * sun[2]) / len;
    0.38 + 0.8 * d.max(0.0)
}

/// A vertex on the screen: position in pixels, depth (bigger is nearer) and
/// the colour (linear).
#[derive(Clone, Copy)]
struct Screen {
    x: f32,
    y: f32,
    depth: f32,
    rgb: [f32; 3],
}

struct Canvas {
    w: usize,
    h: usize,
    rgb: Vec<[f32; 3]>,
    depth: Vec<f32>,
}

impl Canvas {
    fn new(w: usize, h: usize, background: [f32; 3]) -> Self {
        Canvas {
            w,
            h,
            rgb: vec![background; w * h],
            depth: vec![f32::NEG_INFINITY; w * h],
        }
    }

    fn triangle(&mut self, a: Screen, b: Screen, c: Screen) {
        let area = (b.x - a.x) * (c.y - a.y) - (c.x - a.x) * (b.y - a.y);
        if area.abs() < 1e-9 {
            return;
        }
        let x0 = a.x.min(b.x).min(c.x).floor().max(0.0) as usize;
        let x1 = (a.x.max(b.x).max(c.x).ceil().min(self.w as f32 - 1.0)).max(0.0) as usize;
        let y0 = a.y.min(b.y).min(c.y).floor().max(0.0) as usize;
        let y1 = (a.y.max(b.y).max(c.y).ceil().min(self.h as f32 - 1.0)).max(0.0) as usize;
        for y in y0..=y1 {
            for x in x0..=x1 {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let w0 = ((b.x - px) * (c.y - py) - (c.x - px) * (b.y - py)) / area;
                let w1 = ((c.x - px) * (a.y - py) - (a.x - px) * (c.y - py)) / area;
                let w2 = 1.0 - w0 - w1;
                if w0 < -1e-4 || w1 < -1e-4 || w2 < -1e-4 {
                    continue;
                }
                let depth = w0 * a.depth + w1 * b.depth + w2 * c.depth;
                let i = y * self.w + x;
                if depth > self.depth[i] {
                    self.depth[i] = depth;
                    self.rgb[i] =
                        std::array::from_fn(|ch| w0 * a.rgb[ch] + w1 * b.rgb[ch] + w2 * c.rgb[ch]);
                }
            }
        }
    }

    fn into_pixmap(self) -> sk::Pixmap {
        let mut pixmap = sk::Pixmap::new(self.w as u32, self.h as u32).expect("pixmap");
        for (px, c) in pixmap.pixels_mut().iter_mut().zip(&self.rgb) {
            *px = sk::PremultipliedColorU8::from_rgba(
                to_srgb(c[0]),
                to_srgb(c[1]),
                to_srgb(c[2]),
                255,
            )
            .expect("opaque colour");
        }
        pixmap
    }
}

/// Straight down, north up, the higher ground in front.
fn top_view(soup: &Soup, area: Rect, metres_per_pixel: f64) -> sk::Pixmap {
    let w = (area.width() / metres_per_pixel).ceil() as usize;
    let h = (area.height() / metres_per_pixel).ceil() as usize;
    let mut canvas = Canvas::new(w, h, from_srgb_rgb(SKY));
    let screen = |i: u32| {
        let i = i as usize;
        let p = soup.positions[i];
        let l = light(soup.normals[i]);
        let c = soup.colors[i];
        Screen {
            x: ((f64::from(p[0]) - area.min.x) / metres_per_pixel) as f32,
            y: ((area.max.y - f64::from(-p[2])) / metres_per_pixel) as f32,
            depth: p[1],
            rgb: [c[0] * l, c[1] * l, c[2] * l],
        }
    };
    for tri in soup.indices.as_chunks::<3>().0 {
        canvas.triangle(screen(tri[0]), screen(tri[1]), screen(tri[2]));
    }
    canvas.into_pixmap()
}

fn from_srgb_rgb(c: [f32; 3]) -> [f32; 3] {
    [from_srgb(c[0]), from_srgb(c[1]), from_srgb(c[2])]
}

/// From a runner's eyes: 90 degrees across, with haze that is thick
/// by 900 m, like the game's.
fn eye_view(soup: &Soup, eye: [f64; 3], heading_deg: f64, w: usize, h: usize) -> sk::Pixmap {
    const NEAR: f64 = 0.1;
    let sky = from_srgb_rgb(SKY);
    let mut canvas = Canvas::new(w, h, sky);
    // Slightly pitched down so the ground and the horizon both show.
    let heading = heading_deg.to_radians();
    let pitch = (-4.0f64).to_radians();
    let f = [
        heading.sin() * pitch.cos(),
        pitch.sin(),
        -heading.cos() * pitch.cos(),
    ];
    let r = [heading.cos(), 0.0, heading.sin()];
    let u = [
        r[1] * f[2] - r[2] * f[1],
        r[2] * f[0] - r[0] * f[2],
        r[0] * f[1] - r[1] * f[0],
    ];
    let focal = (w as f64 / 2.0) / (45.0f64.to_radians()).tan();
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    // Camera space: right, up, depth.
    let cam = |i: u32| {
        let i = i as usize;
        let p = soup.positions[i];
        let d = [
            f64::from(p[0]) - eye[0],
            f64::from(p[1]) - eye[1],
            f64::from(p[2]) - eye[2],
        ];
        let l = light(soup.normals[i]);
        let c = soup.colors[i];
        let dist = dot(d, d).sqrt();
        let fog = (1.0 - (-3.0 * dist / 900.0).exp()) as f32;
        let rgb = std::array::from_fn(|ch| c[ch] * l * (1.0 - fog) + sky[ch] * fog);
        ([dot(d, r), dot(d, u), dot(d, f)], rgb)
    };
    let project = |p: [f64; 3], rgb: [f32; 3]| Screen {
        x: (w as f64 / 2.0 + p[0] / p[2] * focal) as f32,
        y: (h as f64 / 2.0 - p[1] / p[2] * focal) as f32,
        depth: (1.0 / p[2]) as f32,
        rgb,
    };
    for tri in soup.indices.as_chunks::<3>().0 {
        let v = [cam(tri[0]), cam(tri[1]), cam(tri[2])];
        // Clip against the near plane.
        let mut poly: Vec<([f64; 3], [f32; 3])> = Vec::with_capacity(4);
        for i in 0..3 {
            let (a, b) = (v[i], v[(i + 1) % 3]);
            let (ina, inb) = (a.0[2] >= NEAR, b.0[2] >= NEAR);
            if ina {
                poly.push(a);
            }
            if ina != inb {
                let t = (NEAR - a.0[2]) / (b.0[2] - a.0[2]);
                let p = [
                    a.0[0] + (b.0[0] - a.0[0]) * t,
                    a.0[1] + (b.0[1] - a.0[1]) * t,
                    NEAR,
                ];
                let rgb = std::array::from_fn(|ch| a.1[ch] + (b.1[ch] - a.1[ch]) * t as f32);
                poly.push((p, rgb));
            }
        }
        for k in 1..poly.len().saturating_sub(1) {
            canvas.triangle(
                project(poly[0].0, poly[0].1),
                project(poly[k].0, poly[k].1),
                project(poly[k + 1].0, poly[k + 1].1),
            );
        }
    }
    canvas.into_pixmap()
}

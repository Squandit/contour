//! The kinds of ground the terrain is drawn with, and how each looks.
//!
//! The ground-type raster (what the ground is under each point: grass, forest
//! floor, paving and so on) is turned into ten [`Layer`]s. Each layer has a
//! tiling photo-scanned texture set (CC0, from Poly Haven and ambientCG, see
//! `assets/textures/README.md` in the game crate: colour, normal map and a
//! map of roughness, ambient occlusion and height) and a look: how big one
//! repeat of the texture is on the ground, what colour the area reads as on
//! the whole, and how much the colour wanders over the ground so a big field
//! is not one tile repeated.
//!
//! No engine here. [`crate::terrain_layers`] cuts the terrain mesh up by
//! layer, and the game gives each layer a material.

use contour_rules::{Ground, ground_of};
use contour_terrain::Grid;

/// Grass slower than this is rough open land (403, 404, cultivated land),
/// not lawn or open land (which run at 0.95 or more).
pub const ROUGH_BELOW: f32 = 0.88;

/// Number of layers.
pub const LAYER_COUNT: usize = 10;

/// A kind of ground with its own texture. The order is the priority: where
/// a triangle could belong to either of two layers equally, the later one in
/// this list wins, so a narrow path or a paved strip is not lost to the
/// grass beside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum Layer {
    /// Lawn and open land.
    Grass,
    /// Rough open land (slower than lawn).
    RoughGrass,
    /// Forest floor, the ground of white forest.
    ForestFloor,
    /// Slow and difficult undergrowth.
    Undergrowth,
    Marsh,
    Sand,
    Rock,
    /// Water, with no texture: a plain colour.
    Water,
    /// Paths, tracks and other earth.
    Path,
    /// Paved areas, roads, and the ground under buildings.
    Paving,
}

/// How a [`Layer`] looks. Colours are in the units named.
#[derive(Clone, Copy, Debug)]
pub struct LayerLook {
    /// File stem under `textures/ground/` (`<stem>_color.png`,
    /// `<stem>_normal.png` and `<stem>_rah.png`), or `None` for a plain
    /// colour.
    pub texture: Option<&'static str>,
    /// How many metres of ground one repeat of the (square) texture covers.
    /// About the real size of the scanned patch.
    pub repeat_m: f32,
    /// The average colour of the colour texture, linear RGB. Measured from
    /// the files (`scripts/prepare_ground_textures.py` prints it); `None`
    /// texture means white.
    pub mean_linear: [f32; 3],
    /// The colour (sRGB, 0 to 255) the layer reads as on average. The
    /// texture is tinted by target over mean, so pick a target near the
    /// photo's own colour: it is a gentle correction towards how the ground
    /// should look, not a repaint. The grass blades and the land beyond the
    /// map's edge are coloured to match it.
    pub target_srgb: [f32; 3],
    /// How much the brightness wanders over the ground, as a fraction, at
    /// scales of about 40 m, 9 m and 2.5 m.
    pub wander: [f32; 3],
    /// The roughness at black and at white of the texture's roughness map
    /// (a plain roughness when `texture` is `None`).
    pub roughness: [f32; 2],
    pub reflectance: f32,
    /// How strongly the normal map bends the light (1 as scanned).
    pub normal_strength: f32,
    /// How much of the texture's ambient occlusion darkens the ground
    /// (0 none, 1 all of it).
    pub ao_strength: f32,
}

const fn look(
    texture: Option<&'static str>,
    repeat_m: f32,
    mean_linear: [f32; 3],
    target_srgb: [f32; 3],
    wander: [f32; 3],
    roughness: [f32; 2],
) -> LayerLook {
    LayerLook {
        texture,
        repeat_m,
        mean_linear,
        target_srgb,
        wander,
        roughness,
        reflectance: 0.05,
        normal_strength: 1.0,
        ao_strength: 1.0,
    }
}

const LOOKS: [LayerLook; LAYER_COUNT] = [
    // Grass: ambientCG Grass004, a lush lawn. A little greener than the
    // photo, the green the grass blades (grass.rs) are.
    look(
        Some("grass"),
        2.0,
        [0.1294, 0.1635, 0.0353],
        [92.0, 130.0, 50.0],
        [0.16, 0.10, 0.06],
        [0.75, 1.0],
    ),
    // RoughGrass: Poly Haven grass_ground, drier meadow, a little greener
    // than the photo so it still reads as grass. The scan is soft, so its
    // bumps are made a little stronger.
    LayerLook {
        normal_strength: 1.4,
        ..look(
            Some("rough_grass"),
            2.5,
            [0.1592, 0.1198, 0.0498],
            [116.0, 120.0, 62.0],
            [0.20, 0.12, 0.07],
            [0.75, 1.0],
        )
    },
    // ForestFloor: Poly Haven dry_decay_leaves, red-brown leaf litter, in
    // its own colour.
    LayerLook {
        normal_strength: 1.4,
        ..look(
            Some("forest_floor"),
            2.0,
            [0.1734, 0.0766, 0.0356],
            [116.0, 80.0, 52.0],
            [0.18, 0.12, 0.08],
            [0.6, 1.0],
        )
    },
    // Undergrowth: Poly Haven forest_leaves_02, moss and leaves, taken
    // towards a darker green so it differs from the open forest floor.
    LayerLook {
        normal_strength: 1.3,
        ..look(
            Some("undergrowth"),
            3.0,
            [0.2958, 0.1808, 0.0588],
            [92.0, 100.0, 52.0],
            [0.18, 0.12, 0.08],
            [0.7, 1.0],
        )
    },
    // Marsh: Poly Haven mud_forest, dark wet mud, lifted a little and
    // given a wet sheen.
    look(
        Some("marsh"),
        2.35,
        [0.0432, 0.0222, 0.0081],
        [66.0, 58.0, 40.0],
        [0.14, 0.10, 0.06],
        [0.3, 0.9],
    ),
    // Sand: Poly Haven coast_sand_03, pale sandy gravel, lifted towards the
    // pale track of the reference.
    look(
        Some("sand"),
        3.0,
        [0.2249, 0.1964, 0.1428],
        [176.0, 162.0, 130.0],
        [0.07, 0.05, 0.03],
        [0.7, 1.0],
    ),
    // Rock: Poly Haven mossy_rock, grey rock with lichen, a little greyer.
    look(
        Some("rock"),
        3.0,
        [0.1673, 0.1599, 0.1046],
        [116.0, 116.0, 106.0],
        [0.12, 0.10, 0.06],
        [0.55, 1.0],
    ),
    // Water: no texture, glossy.
    LayerLook {
        reflectance: 0.5,
        ..look(
            None,
            8.0,
            [1.0, 1.0, 1.0],
            [62.0, 112.0, 164.0],
            [0.04, 0.03, 0.02],
            [0.12, 0.12],
        )
    },
    // Path: Poly Haven rocky_trail_02, brown earth with small stones,
    // taken a little darker and redder, like a worn forest path.
    LayerLook {
        normal_strength: 1.2,
        ..look(
            Some("path"),
            2.0,
            [0.2477, 0.1505, 0.0858],
            [118.0, 88.0, 62.0],
            [0.10, 0.07, 0.05],
            [0.6, 1.0],
        )
    },
    // Paving: ambientCG Asphalt031, as scanned.
    look(
        Some("paving"),
        2.0,
        [0.1991, 0.1991, 0.1990],
        [128.0, 127.0, 124.0],
        [0.06, 0.05, 0.04],
        [0.6, 1.0],
    ),
];

impl Layer {
    pub const ALL: [Layer; LAYER_COUNT] = [
        Layer::Grass,
        Layer::RoughGrass,
        Layer::ForestFloor,
        Layer::Undergrowth,
        Layer::Marsh,
        Layer::Sand,
        Layer::Rock,
        Layer::Water,
        Layer::Path,
        Layer::Paving,
    ];

    pub fn index(self) -> usize {
        self as usize
    }

    /// The layer with this number, or grass for a number out of range.
    pub fn from_index(i: u8) -> Layer {
        Layer::ALL
            .get(usize::from(i))
            .copied()
            .unwrap_or(Layer::Grass)
    }

    /// The layer for a kind of ground. `speed` is the speed raster's value,
    /// which tells lawn from rough open land.
    pub fn of_ground(ground: Ground, speed: f32) -> Layer {
        match ground {
            Ground::Grass if speed < ROUGH_BELOW => Layer::RoughGrass,
            Ground::Grass => Layer::Grass,
            Ground::Forest => Layer::ForestFloor,
            Ground::Undergrowth => Layer::Undergrowth,
            Ground::Marsh => Layer::Marsh,
            Ground::Sand => Layer::Sand,
            Ground::Rock => Layer::Rock,
            Ground::Water => Layer::Water,
            Ground::Path | Ground::Other => Layer::Path,
            Ground::Paved | Ground::Building => Layer::Paving,
        }
    }

    /// The layer for a ground raster value (0 means nothing marked).
    pub fn of_raster(id: u8, speed: f32) -> Layer {
        ground_of(id).map_or(Layer::Path, |g| Layer::of_ground(g, speed))
    }

    pub fn look(self) -> &'static LayerLook {
        &LOOKS[self.index()]
    }

    /// The colour (sRGB, 0 to 255) a grass, forest floor or undergrowth
    /// layer reads as, which the land beyond the map's edge is coloured to
    /// match. `None` for every other layer.
    pub fn open_colour(self) -> Option<[f32; 3]> {
        match self {
            Layer::Grass | Layer::RoughGrass | Layer::ForestFloor | Layer::Undergrowth => {
                Some(self.look().target_srgb)
            }
            _ => None,
        }
    }
}

/// The layer of every cell of the ground and speed rasters, as the layer's
/// number. Both rasters have the same shape.
pub fn layer_grid(ground: &Grid<u8>, speed: &Grid<f32>) -> Grid<u8> {
    let data = ground
        .data
        .iter()
        .zip(&speed.data)
        .map(|(&id, &s)| Layer::of_raster(id, s) as u8)
        .collect();
    Grid {
        origin: ground.origin,
        cell: ground.cell,
        width: ground.width,
        height: ground.height,
        data,
    }
}

/// The multiplier (linear RGB) a vertex of `layer` at ground point `(x, y)`
/// gets in its colour, which Bevy multiplies into the texture. It has two
/// parts. The first turns the texture's own average colour into the colour
/// the layer should read as. The second wanders in brightness (and a little
/// in warmth) over the ground at three scales, so no big area is one tile
/// repeated.
pub fn tint(layer: Layer, x: f64, y: f64) -> [f32; 3] {
    let look = layer.look();
    let gain: [f32; 3] = std::array::from_fn(|k| {
        let target = srgb_to_linear(look.target_srgb[k] / 255.0);
        let gain = target / look.mean_linear[k].max(1e-3);
        // A photo is never pushed far from its own colours; a plain colour
        // is just the colour.
        if look.texture.is_some() {
            gain.clamp(0.2, 3.5)
        } else {
            gain
        }
    });
    let (x, y) = (x as f32, y as f32);
    let seed = layer as u32 * 3;
    let broad = value_noise(x / 40.0, y / 40.0, seed + 11) * 2.0 - 1.0;
    let mid = value_noise(x / 9.0, y / 9.0, seed + 12) * 2.0 - 1.0;
    let fine = value_noise(x / 2.5, y / 2.5, seed + 13) * 2.0 - 1.0;
    let [wb, wm, wf] = look.wander;
    let light = (1.0 + broad * wb + mid * wm + fine * wf).max(0.2);
    // Large patches lean a little warm or cool.
    let warm = 1.0 + broad * 0.07;
    let cool = 1.0 - broad * 0.07;
    [
        gain[0] * light * warm,
        gain[1] * light,
        gain[2] * light * cool,
    ]
}

fn srgb_to_linear(v: f32) -> f32 {
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// A hash of a lattice point to 0..1.
fn hash(x: i32, y: i32, seed: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1)
        ^ (y as u32).wrapping_mul(0x85EB_CA77)
        ^ seed.wrapping_mul(0xC2B2_AE3D);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    (h >> 8) as f32 / 16_777_215.0
}

/// Smooth noise, 0..1, with one lattice point per unit.
fn value_noise(x: f32, y: f32, seed: u32) -> f32 {
    let (fx, fy) = (x.floor(), y.floor());
    let smooth = |t: f32| t * t * (3.0 - 2.0 * t);
    let (tx, ty) = (smooth(x - fx), smooth(y - fy));
    let (ix, iy) = (fx as i32, fy as i32);
    let p = |dx: i32, dy: i32| hash(ix + dx, iy + dy, seed);
    let top = p(0, 0) + (p(1, 0) - p(0, 0)) * tx;
    let bottom = p(0, 1) + (p(1, 1) - p(0, 1)) * tx;
    top + (bottom - top) * ty
}

#[cfg(test)]
mod tests {
    use super::*;
    use contour_map::Point;

    #[test]
    fn grounds_pick_their_layers() {
        assert_eq!(Layer::of_ground(Ground::Grass, 0.95), Layer::Grass);
        assert_eq!(Layer::of_ground(Ground::Grass, 0.77), Layer::RoughGrass);
        assert_eq!(Layer::of_ground(Ground::Forest, 0.6), Layer::ForestFloor);
        assert_eq!(Layer::of_ground(Ground::Building, 0.0), Layer::Paving);
        assert_eq!(Layer::of_ground(Ground::Other, 1.0), Layer::Path);
        // Nothing marked still gets a layer.
        assert_eq!(Layer::of_raster(0, 1.0), Layer::Path);
        // Every ground has one.
        let id = |g: Ground| g as u8 + 1;
        for g in [
            Ground::Path,
            Ground::Paved,
            Ground::Grass,
            Ground::Forest,
            Ground::Undergrowth,
            Ground::Rock,
            Ground::Sand,
            Ground::Marsh,
            Ground::Water,
            Ground::Building,
            Ground::Other,
        ] {
            assert_eq!(Layer::of_raster(id(g), 1.0), Layer::of_ground(g, 1.0));
        }
    }

    #[test]
    fn layer_numbers_round_trip() {
        for (i, l) in Layer::ALL.iter().enumerate() {
            assert_eq!(l.index(), i);
            assert_eq!(Layer::from_index(i as u8), *l);
        }
        assert_eq!(Layer::from_index(200), Layer::Grass);
        // The look table is in layer order.
        assert_eq!(Layer::Water.look().texture, None);
        assert_eq!(Layer::Paving.look().texture, Some("paving"));
    }

    #[test]
    fn every_layer_reads_as_its_target_on_average() {
        // Over a patch of ground the tint times the texture mean comes out
        // at the target colour, give or take the brightness wandering.
        for layer in Layer::ALL {
            let look = layer.look();
            let target = look.target_srgb;
            let mut sum = [0.0f32; 3];
            let n = 4000;
            for k in 0..n {
                let (x, y) = (k as f64 * 3.7, (k * 7 % 997) as f64 * 5.3);
                let t = tint(layer, x, y);
                for c in 0..3 {
                    sum[c] += t[c] * look.mean_linear[c];
                }
            }
            for c in 0..3 {
                let got = sum[c] / n as f32;
                let want = srgb_to_linear(target[c] / 255.0);
                assert!(
                    (got / want - 1.0).abs() < 0.12,
                    "{layer:?} channel {c}: {got} against {want}"
                );
            }
        }
    }

    #[test]
    fn tint_wanders_but_never_goes_dark_or_wild() {
        let mut lo = f32::MAX;
        let mut hi = f32::MIN;
        for k in 0..2000 {
            let t = tint(Layer::RoughGrass, k as f64 * 1.3, k as f64 * 0.7);
            for v in t {
                assert!(v.is_finite() && v > 0.0);
                lo = lo.min(v);
                hi = hi.max(v);
            }
        }
        assert!(hi > lo * 1.1, "no variation: {lo} to {hi}");
        // The photos are only nudged: no channel of a textured layer is
        // pushed more than about three times either way.
        for layer in Layer::ALL {
            if layer.look().texture.is_none() {
                continue;
            }
            let t = tint(layer, 3.0, 4.0);
            assert!(
                t.iter().all(|&v| (0.3..3.2).contains(&v)),
                "{layer:?}: {t:?}"
            );
        }
    }

    #[test]
    fn the_layer_grid_follows_the_rasters() {
        let mut ground = Grid::new(Point::new(0.0, 0.0), 1.0, 2, 1, Ground::Grass as u8 + 1);
        ground.set(1, 0, Ground::Water as u8 + 1);
        let speed = Grid::new(Point::new(0.0, 0.0), 1.0, 2, 1, 0.95f32);
        let layers = layer_grid(&ground, &speed);
        assert_eq!(layers.data, vec![Layer::Grass as u8, Layer::Water as u8]);
        assert_eq!((layers.width, layers.height), (2, 1));
    }

    #[test]
    fn rough_land_is_yellower_than_lawn_and_water_is_blue() {
        let lawn = Layer::Grass.open_colour().unwrap();
        let rough = Layer::RoughGrass.open_colour().unwrap();
        assert!(rough[0] > lawn[0] && rough[2] > lawn[2]);
        assert!(Layer::Paving.open_colour().is_none());
        let water = Layer::Water.look().target_srgb;
        assert!(water[2] > water[0] && water[2] > water[1]);
    }
}

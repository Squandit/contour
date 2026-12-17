//! Where things are in the tree textures.
//!
//! The textures themselves live in the game crate (`assets/textures/`) and
//! are made by `scripts/prepare_tree_textures.py`, which prints the numbers
//! in this file. Mesh building needs them to put UV coordinates on the
//! trunks and leaf cards, and the mean colours to tell the vertex colours
//! what the texture already contributes (a tree's colour is its average, so
//! the vertex colour is the average divided by the texture's mean).
//!
//! Engine-free: this file knows pixel rectangles, not images.

/// A rectangle of an atlas in pixels, with the origin at the top left.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
}

impl Cell {
    /// Width over height.
    pub fn aspect(self) -> f32 {
        f32::from(self.w) / f32::from(self.h)
    }

    /// Atlas UV of a point in the cell: `fx` from the left edge (0) to the
    /// right (1), `fy` from the top (0) to the bottom (1).
    pub fn uv(self, atlas: (u32, u32), fx: f32, fy: f32) -> [f32; 2] {
        [
            (f32::from(self.x) + fx * f32::from(self.w)) / atlas.0 as f32,
            (f32::from(self.y) + fy * f32::from(self.h)) / atlas.1 as f32,
        ]
    }
}

const fn cell(x: u16, y: u16, w: u16, h: u16) -> Cell {
    Cell { x, y, w, h }
}

/// Size of `foliage_conifer.png`.
pub const CONIFER_ATLAS: (u32, u32) = (1600, 1728);
/// Size of `foliage_broadleaf.png`.
pub const BROADLEAF_ATLAS: (u32, u32) = (2048, 1024);

/// Sprays of spruce or fir needles, tip up and the stem in the middle of the
/// bottom edge. The two small ones are twig tips.
pub const FIR_SPRAYS: [Cell; 6] = [
    cell(5, 5, 357, 530),
    cell(372, 5, 349, 389),
    cell(731, 5, 320, 339),
    cell(1061, 5, 252, 274),
    cell(1323, 5, 64, 135),
    cell(1397, 5, 108, 98),
];

/// Sprays of pine needles, tip up.
pub const PINE_SPRAYS: [Cell; 2] = [cell(5, 545, 208, 410), cell(223, 545, 257, 308)];

/// Fuller fir branches: several sprays on one card, for trees far away and
/// the lowest, biggest branches.
pub const FIR_BRANCHES: [Cell; 2] = [cell(490, 545, 740, 605), cell(5, 1160, 571, 562)];

/// A fuller pine branch.
pub const PINE_BRANCH: Cell = cell(586, 1160, 311, 514);

/// Which leaf the broadleaf atlas shows in a cluster.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeafFamily {
    Oak,
    Birch,
    Beech,
    Hazel,
}

impl LeafFamily {
    /// One of the family's two clusters: `variant` 0 is the open one for
    /// trees close up, 1 the dense one for trees far away.
    pub fn cell(self, variant: usize) -> Cell {
        let n = match self {
            LeafFamily::Oak => 0,
            LeafFamily::Birch => 2,
            LeafFamily::Beech => 4,
            LeafFamily::Hazel => 6,
        } + (variant & 1);
        cell((n as u16 % 4) * 512, (n as u16 / 4) * 512, 512, 512)
    }
}

/// Mean colour (linear) of the opaque pixels of `foliage_conifer.png`.
pub const CONIFER_MEAN: [f32; 3] = [0.0891, 0.1110, 0.0324];
/// Mean colour (linear) of the opaque pixels of `foliage_broadleaf.png`.
pub const BROADLEAF_MEAN: [f32; 3] = [0.1730, 0.2611, 0.0399];

/// Mean colour (linear) of each bark tile.
pub const BARK_SPRUCE_MEAN: [f32; 3] = [0.1994, 0.1389, 0.0858];
pub const BARK_PINE_MEAN: [f32; 3] = [0.1382, 0.0887, 0.0538];
pub const BARK_OAK_MEAN: [f32; 3] = [0.1855, 0.1232, 0.0449];
pub const BARK_BIRCH_MEAN: [f32; 3] = [0.5570, 0.5200, 0.4618];

/// How much bark one repeat of a bark tile covers, in metres.
pub const BARK_TILE_M: f32 = 1.2;

//! Which map symbols become 3D features, and how big they are.
//!
//! Symbols are classified by their major code only, so club sub-numbers
//! like 513.101 behave like 513. ISOM 2017-2 and ISSprOM 2019-2 share most
//! of the numbers used here; where they differ the standard decides (see
//! `contour_map::standard` for the official lists, which a test checks every
//! number below against). Codes with no 3D meaning (or that nobody knows)
//! give `None`.
//!
//! Every default size lives in [`Sizes::DEFAULT`], so tuning is one edit,
//! and the map settings file can override them later.

use contour_map::{MapStandard, SymbolCode, SymbolKind};

/// A 3D feature made from a map symbol. Sizes are in metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Feature {
    /// Extruded area (521).
    Building { height: f32 },
    /// Roof slab you can run under (522). `height` is the clearance.
    Canopy { height: f32 },
    /// Raised garden bed: olive green out-of-bounds areas on sprint maps
    /// (520), so the runner can see them. `height` is above the highest
    /// ground under the bed.
    RaisedBed { height: f32 },
    /// Extruded line (513 to 515).
    Wall {
        height: f32,
        thickness: f32,
        passable: bool,
    },
    /// Extruded thin line (516 to 518).
    Fence { height: f32, passable: bool },
    /// Stairway (532, sprint only). The contours don't carry its climb, so
    /// `crate::stairs` writes it into the height grid and builds the steps.
    Stairs,
    /// Prominent large tree (417).
    Tree { height: f32, crown_radius: f32 },
    /// Prominent bush or small tree (418).
    Bush,
    /// Boulders and boulder clusters (204 to 207, and the single triangles of
    /// a boulder field, 208.1 and 208.2, which are point symbols).
    Boulder { size: f32 },
    /// Pole or small pylon (544, a common club symbol).
    Pole,
    /// Prominent man-made feature, x (531). Usually a picnic table on real
    /// maps (owner), so it is built as one (see [`crate::picnic_table`]).
    PicnicTable,
    /// Some other man-made point feature worth a marker: towers, cairns,
    /// fodder racks, man-made feature ring (524 to 530), and play equipment
    /// (541, a club symbol).
    Other,
}

/// Default feature sizes in metres. These are the numbers to tune.
#[derive(Clone, Debug, PartialEq)]
pub struct Sizes {
    /// Wall height of buildings, from the lowest ground under the outline.
    pub building_height: f32,
    /// Clearance under a canopy, from the highest ground under it.
    pub canopy_height: f32,
    /// Thickness of a canopy's roof slab.
    pub canopy_thickness: f32,
    /// Width of the square posts under canopy corners.
    pub canopy_post_width: f32,
    /// Raised garden beds (sprint 520), above the highest ground under them.
    pub raised_bed_height: f32,
    /// Passable wall (513). Low enough to clear with a jump (the jump peaks
    /// at about 0.62 m), so it stops a runner on foot but not a jumping one.
    pub wall_passable_height: f32,
    /// Impassable wall (515).
    pub wall_impassable_height: f32,
    /// Ruined wall (514, forest maps only).
    pub wall_ruined_height: f32,
    pub wall_thickness: f32,
    /// Passable fence or railing (516). Kept jumpable, like the wall.
    pub fence_passable_height: f32,
    /// Impassable fence or railing (518).
    pub fence_impassable_height: f32,
    /// Ruined fence (517, forest maps only).
    pub fence_ruined_height: f32,
    pub fence_thickness: f32,
    /// Prominent large tree (417).
    pub large_tree_height: f32,
    pub large_tree_crown_radius: f32,
    /// Prominent bush or small tree (418). Built as a small tree: on the
    /// owner's sprint map these are small trees, not bushes.
    pub bush_height: f32,
    /// Boulder (204), large boulder (205), gigantic boulder (206).
    pub boulder_size: f32,
    pub large_boulder_size: f32,
    pub gigantic_boulder_size: f32,
    /// Boulder cluster (207) and large boulder cluster (207.1). The single
    /// triangles of a boulder field (208.1, 208.2) are built as large
    /// clusters too.
    pub boulder_cluster_size: f32,
    pub large_boulder_cluster_size: f32,
    /// Pole or small pylon (544).
    pub pole_height: f32,
    /// Height of one step of a stairway (532).
    pub stair_riser: f32,
    /// Depth of one tread. With the riser it sets how far a flight climbs
    /// for its length when the ground doesn't say.
    pub stair_going: f32,
    /// Most a stairway climbs unless the ground rises more along it. One
    /// contour interval on a 1 m sprint map.
    pub stair_max_rise: f32,
}

impl Sizes {
    pub const DEFAULT: Sizes = Sizes {
        raised_bed_height: 0.45,
        building_height: 8.0,
        canopy_height: 3.0,
        canopy_thickness: 0.3,
        canopy_post_width: 0.2,
        wall_passable_height: 0.5,
        wall_impassable_height: 2.2,
        wall_ruined_height: 0.4,
        wall_thickness: 0.3,
        fence_passable_height: 0.5,
        fence_impassable_height: 2.0,
        fence_ruined_height: 0.5,
        fence_thickness: 0.05,
        large_tree_height: 12.0,
        large_tree_crown_radius: 4.0,
        bush_height: 3.5,
        boulder_size: 1.0,
        large_boulder_size: 2.0,
        gigantic_boulder_size: 4.0,
        boulder_cluster_size: 1.0,
        large_boulder_cluster_size: 1.8,
        pole_height: 4.0,
        stair_riser: 0.17,
        stair_going: 0.30,
        stair_max_rise: 1.0,
    };

    /// How high a runner's feet must be to clear this symbol, if it is a
    /// passable wall or fence (513, 516, and the forest maps' ruined 514 and
    /// 517). `None` for everything else, which is solid at any height.
    pub fn jump_height(
        &self,
        standard: MapStandard,
        code: SymbolCode,
        kind: &SymbolKind,
    ) -> Option<f32> {
        match self.classify(standard, code, kind)? {
            Feature::Wall {
                height,
                passable: true,
                ..
            }
            | Feature::Fence {
                height,
                passable: true,
            } => Some(height),
            _ => None,
        }
    }

    /// The 3D feature for a symbol, with these sizes. `kind` matters because
    /// clubs draw some features both ways (a building as an area and as an
    /// outline line); only the shape that makes sense is used.
    pub fn classify(
        &self,
        standard: MapStandard,
        code: SymbolCode,
        kind: &SymbolKind,
    ) -> Option<Feature> {
        let point = matches!(kind, SymbolKind::Point(_));
        let line = matches!(kind, SymbolKind::Line(_));
        let area = matches!(kind, SymbolKind::Area(_));
        let forest = standard == MapStandard::Isom2017;
        let sprint = standard == MapStandard::Issprom2019;
        let wall = |height, passable| Feature::Wall {
            height,
            thickness: self.wall_thickness,
            passable,
        };
        let boulder = |size| Some(Feature::Boulder { size });
        match code.major {
            204 if point => boulder(self.boulder_size),
            205 if point => boulder(self.large_boulder_size),
            206 if point => boulder(self.gigantic_boulder_size),
            207 if point && code.minor == 1 => boulder(self.large_boulder_cluster_size),
            207 if point => boulder(self.boulder_cluster_size),
            208 if point => boulder(self.large_boulder_cluster_size),
            417 if point => Some(Feature::Tree {
                height: self.large_tree_height,
                crown_radius: self.large_tree_crown_radius,
            }),
            418 if point => Some(Feature::Bush),
            513 if line => Some(wall(self.wall_passable_height, true)),
            514 if line && forest => Some(wall(self.wall_ruined_height, true)),
            515 if line => Some(wall(self.wall_impassable_height, false)),
            516 if line => Some(Feature::Fence {
                height: self.fence_passable_height,
                passable: true,
            }),
            517 if line && forest => Some(Feature::Fence {
                height: self.fence_ruined_height,
                passable: true,
            }),
            518 if line => Some(Feature::Fence {
                height: self.fence_impassable_height,
                passable: false,
            }),
            521 if area => Some(Feature::Building {
                height: self.building_height,
            }),
            522 if area => Some(Feature::Canopy {
                height: self.canopy_height,
            }),
            520 if area && sprint => Some(Feature::RaisedBed {
                height: self.raised_bed_height,
            }),
            532 if sprint && (line || area) => Some(Feature::Stairs),
            544 if point => Some(Feature::Pole),
            531 if point => Some(Feature::PicnicTable),
            524..=527 | 530 | 541 if point => Some(Feature::Other),
            _ => None,
        }
    }
}

impl Default for Sizes {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// The 3D feature for a symbol, with the default sizes.
pub fn classify(standard: MapStandard, code: SymbolCode, kind: &SymbolKind) -> Option<Feature> {
    Sizes::DEFAULT.classify(standard, code, kind)
}

#[cfg(test)]
mod tests {
    use super::*;
    use contour_map::symbol::{AreaSymbol, PointSymbol};

    const SPRINT: MapStandard = MapStandard::Issprom2019;
    const FOREST: MapStandard = MapStandard::Isom2017;

    fn point() -> SymbolKind {
        SymbolKind::Point(PointSymbol::default())
    }
    fn line() -> SymbolKind {
        SymbolKind::Line(Box::default())
    }
    fn area() -> SymbolKind {
        SymbolKind::Area(AreaSymbol::default())
    }

    #[test]
    fn sub_numbers_classify_by_major() {
        let a = classify(SPRINT, SymbolCode::new(513, 0), &line());
        let b = classify(SPRINT, SymbolCode::new(513, 201), &line());
        assert_eq!(a, b);
        assert!(matches!(a, Some(Feature::Wall { passable: true, .. })));
        assert!(matches!(
            classify(SPRINT, SymbolCode::new(515, 0), &line()),
            Some(Feature::Wall {
                passable: false,
                ..
            })
        ));
    }

    #[test]
    fn only_passable_walls_and_fences_can_be_jumped() {
        let s = Sizes::DEFAULT;
        let jump =
            |major, kind: &SymbolKind| s.jump_height(SPRINT, SymbolCode::new(major, 3), kind);
        assert_eq!(jump(513, &line()), Some(s.wall_passable_height));
        assert_eq!(jump(516, &line()), Some(s.fence_passable_height));
        for solid in [515, 518, 521] {
            assert_eq!(jump(solid, &line()), None, "{solid}");
            assert_eq!(jump(solid, &area()), None, "{solid}");
        }
        assert_eq!(jump(532, &line()), None);
        // A jump peaks at 3.5²/2g = 0.62 m, so the feet can clear heights
        // up to a little over half a metre with room to spare.
        let peak = 3.5f32 * 3.5 / (2.0 * 9.81);
        for h in [s.wall_passable_height, s.fence_passable_height] {
            assert!(h > 0.3 && h <= peak - 0.1, "{h} against a {peak} m jump");
        }
        // Ruined walls and fences are forest only.
        assert!(
            s.jump_height(FOREST, SymbolCode::new(514, 0), &line())
                .is_some()
        );
        assert!(
            s.jump_height(FOREST, SymbolCode::new(517, 0), &line())
                .is_some()
        );
        assert!(
            s.jump_height(SPRINT, SymbolCode::new(514, 0), &line())
                .is_none()
        );
    }

    #[test]
    fn shape_must_match() {
        let code = SymbolCode::new(521, 2);
        assert!(matches!(
            classify(SPRINT, code, &area()),
            Some(Feature::Building { height: 8.0 })
        ));
        assert_eq!(classify(SPRINT, code, &line()), None);
        assert_eq!(classify(SPRINT, SymbolCode::new(417, 0), &line()), None);
        assert!(matches!(
            classify(FOREST, SymbolCode::new(417, 0), &point()),
            Some(Feature::Tree { height: 12.0, .. })
        ));
    }

    #[test]
    fn standard_decides_where_they_differ() {
        let stairs = SymbolCode::new(532, 0);
        assert_eq!(classify(SPRINT, stairs, &line()), Some(Feature::Stairs));
        assert_eq!(classify(FOREST, stairs, &line()), None);
        let ruined = SymbolCode::new(514, 0);
        assert!(classify(FOREST, ruined, &line()).is_some());
        assert_eq!(classify(SPRINT, ruined, &line()), None);
    }

    #[test]
    fn olive_green_is_a_raised_bed_on_sprint_maps_only() {
        let oob = SymbolCode::new(520, 1);
        assert_eq!(
            classify(SPRINT, oob, &area()),
            Some(Feature::RaisedBed { height: 0.45 })
        );
        assert_eq!(classify(FOREST, oob, &area()), None);
        assert_eq!(classify(SPRINT, oob, &line()), None);
    }

    #[test]
    fn large_boulder_clusters_are_207_dot_1() {
        let s = Sizes::DEFAULT;
        let size = |major, minor| match s.classify(FOREST, SymbolCode::new(major, minor), &point())
        {
            Some(Feature::Boulder { size }) => size,
            other => panic!("{major}.{minor}: {other:?}"),
        };
        assert_eq!(size(207, 0), s.boulder_cluster_size);
        assert_eq!(size(207, 1), s.large_boulder_cluster_size);
        // A single triangle of a boulder field.
        assert_eq!(size(208, 1), s.large_boulder_cluster_size);
        assert!(s.large_boulder_cluster_size > s.boulder_cluster_size);
    }

    /// Every number that becomes a feature is a symbol of that standard (or
    /// one of the club codes 541 and 544), and means what the feature says.
    #[test]
    fn classified_numbers_exist_in_the_standard() {
        use contour_map::standard::is_official;
        for standard in [FOREST, SPRINT] {
            for major in 0..1000 {
                for minor in [0, 1, 2, 3] {
                    for kind in [point(), line(), area()] {
                        if classify(standard, SymbolCode::new(major, minor), &kind).is_some() {
                            assert!(
                                is_official(standard, major) || [541, 544].contains(&major),
                                "{standard:?} {major} becomes a feature but isn't one of its symbols"
                            );
                        }
                    }
                }
            }
        }
    }

    /// (standard, number, official name, shape, expected feature).
    #[test]
    fn features_are_on_the_symbols_they_were_meant_for() {
        use contour_map::standard::official_name;
        let (p, l, a) = (point(), line(), area());
        type Row<'a> = (
            MapStandard,
            u32,
            &'a str,
            &'a SymbolKind,
            fn(Feature) -> bool,
        );
        let table: Vec<Row> = vec![
            (FOREST, 204, "Boulder", &p, |f| {
                matches!(f, Feature::Boulder { .. })
            }),
            (FOREST, 205, "Large boulder", &p, |f| {
                matches!(f, Feature::Boulder { .. })
            }),
            (FOREST, 207, "Boulder cluster", &p, |f| {
                matches!(f, Feature::Boulder { .. })
            }),
            (FOREST, 417, "Prominent large tree", &p, |f| {
                matches!(f, Feature::Tree { .. })
            }),
            (FOREST, 418, "Prominent bush or tree", &p, |f| {
                f == Feature::Bush
            }),
            (FOREST, 513, "Wall", &l, |f| {
                matches!(f, Feature::Wall { passable: true, .. })
            }),
            (FOREST, 514, "Ruined wall", &l, |f| {
                matches!(f, Feature::Wall { passable: true, .. })
            }),
            (FOREST, 515, "Impassable wall", &l, |f| {
                matches!(
                    f,
                    Feature::Wall {
                        passable: false,
                        ..
                    }
                )
            }),
            (FOREST, 516, "Fence", &l, |f| {
                matches!(f, Feature::Fence { passable: true, .. })
            }),
            (FOREST, 517, "Ruined fence", &l, |f| {
                matches!(f, Feature::Fence { passable: true, .. })
            }),
            (FOREST, 518, "Impassable fence", &l, |f| {
                matches!(
                    f,
                    Feature::Fence {
                        passable: false,
                        ..
                    }
                )
            }),
            (FOREST, 521, "Building", &a, |f| {
                matches!(f, Feature::Building { .. })
            }),
            (FOREST, 522, "Canopy", &a, |f| {
                matches!(f, Feature::Canopy { .. })
            }),
            (FOREST, 524, "High tower", &p, |f| f == Feature::Other),
            (FOREST, 526, "Cairn", &p, |f| f == Feature::Other),
            (FOREST, 531, "Prominent man-made feature - x", &p, |f| {
                f == Feature::PicnicTable
            }),
            (SPRINT, 417, "Prominent large tree", &p, |f| {
                matches!(f, Feature::Tree { .. })
            }),
            (SPRINT, 418, "Prominent bush or small tree", &p, |f| {
                f == Feature::Bush
            }),
            (SPRINT, 513, "Passable wall", &l, |f| {
                matches!(f, Feature::Wall { passable: true, .. })
            }),
            (SPRINT, 515, "Impassable wall", &l, |f| {
                matches!(
                    f,
                    Feature::Wall {
                        passable: false,
                        ..
                    }
                )
            }),
            (SPRINT, 516, "Passable fence or railing", &l, |f| {
                matches!(f, Feature::Fence { passable: true, .. })
            }),
            (SPRINT, 518, "Impassable fence or railing", &l, |f| {
                matches!(
                    f,
                    Feature::Fence {
                        passable: false,
                        ..
                    }
                )
            }),
            (SPRINT, 520, "Area that shall not be entered", &a, |f| {
                matches!(f, Feature::RaisedBed { .. })
            }),
            (SPRINT, 521, "Building", &a, |f| {
                matches!(f, Feature::Building { .. })
            }),
            (SPRINT, 522, "Canopy", &a, |f| {
                matches!(f, Feature::Canopy { .. })
            }),
            (SPRINT, 525, "Small tower", &p, |f| f == Feature::Other),
            (SPRINT, 530, "Prominent man-made feature - ring", &p, |f| {
                f == Feature::Other
            }),
            (SPRINT, 531, "Prominent man-made feature - x", &p, |f| {
                f == Feature::PicnicTable
            }),
            (SPRINT, 532, "Stairway", &l, |f| f == Feature::Stairs),
        ];
        for (standard, major, name, kind, is_right) in table {
            assert_eq!(
                official_name(standard, major),
                Some(name),
                "{standard:?} {major} isn't called {name}"
            );
            let feature = classify(standard, SymbolCode::new(major, 0), kind);
            assert!(
                feature.is_some_and(is_right),
                "{standard:?} {major} {name}: {feature:?}"
            );
        }
        // Ruined walls and fences are not sprint symbols, so they build nothing.
        assert_eq!(classify(SPRINT, SymbolCode::new(517, 0), &l), None);
    }

    #[test]
    fn unknown_codes_are_none() {
        for major in [0, 1, 50, 101, 401, 501, 705, 999, u32::MAX] {
            for kind in [point(), line(), area(), SymbolKind::Unsupported] {
                assert_eq!(classify(SPRINT, SymbolCode::new(major, 7), &kind), None);
            }
        }
    }

    #[test]
    fn sizes_can_be_tuned() {
        let sizes = Sizes {
            building_height: 12.0,
            ..Sizes::default()
        };
        assert_eq!(
            sizes.classify(SPRINT, SymbolCode::new(521, 0), &area()),
            Some(Feature::Building { height: 12.0 })
        );
    }
}

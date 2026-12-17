//! What the rules say a symbol does, in the terms the terrain crate
//! understands. Shared by the game and by the tests that run the real maps.

use contour_map::MapStandard;
use contour_terrain::SymbolEffect;

use crate::behaviour::{Behaviour, FOREST, Ground, Passability};

/// Speed factor of open ground on sprint maps, a little under a path.
pub const OPEN_LAND: f32 = 0.95;

/// What the rules crate says about a symbol, in the terms the terrain crate
/// understands. Ground type ids are `Ground as u8 + 1`, since 0 means none.
pub fn effect_of(b: &Behaviour) -> SymbolEffect {
    let (speed, blocking) = match b.passable {
        Passability::Free => (b.speed, false),
        Passability::ClimbOver { speed } => (speed, false),
        Passability::Blocked => (b.speed, true),
    };
    SymbolEffect {
        speed,
        ground: b.ground as u8 + 1,
        visibility: b.visibility,
        dsq: b.dsq,
        blocking,
        width_m: b.width_m,
        clear_height_m: 0.0,
    }
}

/// Every ground type, in the order of [`Ground`]'s variants.
const GROUNDS: [Ground; 11] = [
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
];

/// The ground type of a raster id from [`effect_of`], or `None` for 0
/// (none) and ids that mean nothing.
pub fn ground_of(id: u8) -> Option<Ground> {
    GROUNDS.get(usize::from(id.checked_sub(1)?)).copied()
}

/// The ground where nothing is drawn: white forest on a bush map, open land
/// on a sprint map.
pub fn unmapped_effect(standard: MapStandard) -> SymbolEffect {
    let (speed, ground) = match standard {
        MapStandard::Isom2017 => (FOREST, Ground::Forest),
        MapStandard::Issprom2019 => (OPEN_LAND, Ground::Grass),
    };
    SymbolEffect {
        speed,
        ground: ground as u8 + 1,
        visibility: 1.0,
        dsq: false,
        blocking: false,
        width_m: 0.0,
        clear_height_m: 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ground_ids_round_trip() {
        for (i, g) in GROUNDS.iter().enumerate() {
            assert_eq!(*g as usize, i);
            assert_eq!(ground_of(*g as u8 + 1), Some(*g));
        }
        assert_eq!(ground_of(0), None);
        assert_eq!(ground_of(GROUNDS.len() as u8 + 1), None);
    }

    #[test]
    fn effects() {
        let b = Behaviour {
            passable: Passability::ClimbOver { speed: 0.3 },
            ground: Ground::Path,
            ..Behaviour::NEUTRAL
        };
        let e = effect_of(&b);
        assert_eq!(e.speed, 0.3);
        assert!(!e.blocking);
        assert_eq!(e.ground, Ground::Path as u8 + 1);
        let blocked = Behaviour {
            passable: Passability::Blocked,
            ..Behaviour::NEUTRAL
        };
        assert!(effect_of(&blocked).blocking);
    }
}

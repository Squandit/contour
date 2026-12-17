//! A rotation and a shift, for placing the runner's body parts, with no
//! engine in it. The game turns each one into a Bevy `Transform`; the
//! preview example draws with them directly.

use crate::sweep::{V3, add, cross, dot, normalize, scale, sub};

/// Rotation then shift: `p -> rot * p + t`. `rot` holds the three columns,
/// that is where the X, Y and Z axes of the part end up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Xf {
    pub cols: [V3; 3],
    pub t: V3,
}

impl Xf {
    pub const IDENTITY: Xf = Xf {
        cols: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        t: [0.0; 3],
    };

    pub fn at(t: V3) -> Xf {
        Xf { t, ..Xf::IDENTITY }
    }

    /// Turn about the X axis by `a` radians (right-handed: +Y towards +Z).
    pub fn rot_x(a: f32) -> Xf {
        let (s, c) = a.sin_cos();
        Xf {
            cols: [[1.0, 0.0, 0.0], [0.0, c, s], [0.0, -s, c]],
            t: [0.0; 3],
        }
    }

    /// Turn about the Z axis by `a` radians (+X towards +Y).
    pub fn rot_z(a: f32) -> Xf {
        let (s, c) = a.sin_cos();
        Xf {
            cols: [[c, s, 0.0], [-s, c, 0.0], [0.0, 0.0, 1.0]],
            t: [0.0; 3],
        }
    }

    /// A frame with its Y axis along `along` and its Z axis as near to
    /// `up` as it can get, standing at `origin`.
    pub fn along(origin: V3, along: V3, up: V3) -> Xf {
        let y = normalize(along);
        let mut z = sub(up, scale(y, dot(up, y)));
        if dot(z, z) < 1e-8 {
            // `up` is along the bone: any sideways direction will do.
            let helper = if y[0].abs() < 0.9 {
                [1.0, 0.0, 0.0]
            } else {
                [0.0, 0.0, 1.0]
            };
            z = sub(helper, scale(y, dot(helper, y)));
        }
        let z = normalize(z);
        let x = cross(y, z);
        Xf {
            cols: [x, y, z],
            t: origin,
        }
    }

    pub fn apply(&self, p: V3) -> V3 {
        add(self.dir(p), self.t)
    }

    /// Turns a direction (no shift).
    pub fn dir(&self, p: V3) -> V3 {
        add(
            add(scale(self.cols[0], p[0]), scale(self.cols[1], p[1])),
            scale(self.cols[2], p[2]),
        )
    }

    /// `self` applied after `inner`: `p -> self(inner(p))`.
    pub fn then_after(&self, inner: &Xf) -> Xf {
        Xf {
            cols: [
                self.dir(inner.cols[0]),
                self.dir(inner.cols[1]),
                self.dir(inner.cols[2]),
            ],
            t: self.apply(inner.t),
        }
    }

    /// The same turn, undone.
    pub fn inverse(&self) -> Xf {
        let c = self.cols;
        // The rotation is orthonormal: its inverse is its transpose.
        let cols = [
            [c[0][0], c[1][0], c[2][0]],
            [c[0][1], c[1][1], c[2][1]],
            [c[0][2], c[1][2], c[2][2]],
        ];
        let inv = Xf { cols, t: [0.0; 3] };
        Xf {
            t: scale(inv.dir(self.t), -1.0),
            ..inv
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: V3, b: V3) -> bool {
        (0..3).all(|i| (a[i] - b[i]).abs() < 1e-5)
    }

    #[test]
    fn turns_are_right_handed() {
        // Turning (0, -1, 0) about X by a quarter turn points it to -Z
        // (forward), which is how a thigh swings forward.
        let p = Xf::rot_x(std::f32::consts::FRAC_PI_2).apply([0.0, -1.0, 0.0]);
        assert!(close(p, [0.0, 0.0, -1.0]), "{p:?}");
        let p = Xf::rot_z(std::f32::consts::FRAC_PI_2).apply([0.0, -1.0, 0.0]);
        assert!(close(p, [1.0, 0.0, 0.0]), "{p:?}");
    }

    #[test]
    fn composing_and_inverting() {
        let a = Xf::at([1.0, 2.0, 3.0]).then_after(&Xf::rot_x(0.7));
        let b = Xf::rot_z(-0.4).then_after(&Xf::at([0.0, -0.5, 0.2]));
        let ab = a.then_after(&b);
        let p = [0.3, -0.2, 0.9];
        assert!(close(ab.apply(p), a.apply(b.apply(p))));
        assert!(close(ab.inverse().apply(ab.apply(p)), p));
    }

    #[test]
    fn along_puts_y_on_the_bone_and_z_towards_up() {
        let f = Xf::along([0.0; 3], [0.0, 0.0, -2.0], [0.0, 1.0, 0.0]);
        assert!(close(f.cols[1], [0.0, 0.0, -1.0]));
        assert!(close(f.cols[2], [0.0, 1.0, 0.0]));
        // Right-handed.
        assert!(close(cross(f.cols[0], f.cols[1]), f.cols[2]));
        // Degenerate `up` still gives a frame.
        let g = Xf::along([0.0; 3], [0.0, 1.0, 0.0], [0.0, 1.0, 0.0]);
        assert!((dot(g.cols[0], g.cols[1])).abs() < 1e-5);
    }
}

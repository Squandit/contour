//! Sound logic with no engine in it, so it can be tested without Bevy.
//!
//! - [`beeps`]: the SIAC punch beep and the start and finish beeps, made
//!   as samples (they are only tones).
//! - [`breath`]: how hard the runner is working, and from it when a breath
//!   is heard, how loud, and which recording.
//! - [`steps`]: which surface the runner is on, when a footstep lands, and
//!   which recorded files belong to each surface.
//! - [`Rng`]: a tiny random number source for picking variants and timing.
//!
//! The game (`contour-game` `sound.rs`) plays them.

pub mod beeps;
pub mod breath;
pub mod steps;

/// A small, fast random number generator (xorshift64*). Good enough to pick
/// a footstep variant or a bird's timing; not for anything that matters.
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        // Zero would stay zero for ever.
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// A number from 0 up to (not including) 1.
    pub fn unit(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }

    /// A number from `lo` up to `hi`.
    pub fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.unit()
    }

    /// A whole number from 0 up to (not including) `n`. 0 if `n` is 0.
    pub fn index(&mut self, n: usize) -> usize {
        if n == 0 {
            return 0;
        }
        ((self.unit() * n as f32) as usize).min(n - 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rng_stays_in_range_and_varies() {
        let mut rng = Rng::new(0);
        let mut seen = [false; 5];
        for _ in 0..200 {
            let u = rng.unit();
            assert!((0.0..1.0).contains(&u));
            let r = rng.range(2.0, 3.0);
            assert!((2.0..3.0).contains(&r));
            seen[rng.index(5)] = true;
        }
        assert!(seen.iter().all(|s| *s), "every index comes up");
        assert_eq!(rng.index(0), 0);
        // Same seed, same numbers.
        assert_eq!(Rng::new(7).unit(), Rng::new(7).unit());
    }
}

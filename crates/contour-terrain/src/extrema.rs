//! Hill tops and hollow bottoms in a solved height grid.
//!
//! The import screen shows these as suggestions: where the solver thinks
//! the ground is highest or lowest. If one is backwards, the player marks
//! the right answer there (see [`crate::settings::HeightMark`]).
//!
//! A top is a cell that is the highest within a window round it, with
//! ground at least `min_relief_m` lower somewhere in that window. Cells
//! that touch are one top: the flat inside a hill's innermost contour is a
//! plateau of equal cells, and it is reported once, at its middle.

use std::collections::VecDeque;

use contour_map::Point;

use crate::grid::Grid;
use crate::settings::MarkKind;

/// A solved top or bottom.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Extremum {
    /// Ground metres.
    pub position: Point,
    /// Height of the highest (top) or lowest (bottom) cell, in metres.
    pub height: f32,
    /// How far the ground drops (top) or rises (bottom) within the window.
    pub relief: f32,
    pub kind: MarkKind,
}

#[derive(Clone, Copy, Debug)]
pub struct ExtremaOptions {
    /// Half the width of the window a top must be the highest of, metres.
    pub radius_m: f64,
    /// Smallest drop (or rise) within the window that counts, metres.
    pub min_relief_m: f64,
    /// Most to return, strongest first.
    pub max: usize,
}

impl ExtremaOptions {
    /// Sensible limits for a map with this contour interval: a hill has to
    /// stand at least half an interval above ground within 30 m.
    pub fn for_interval(interval: f64) -> Self {
        ExtremaOptions {
            radius_m: 30.0,
            min_relief_m: interval * 0.5,
            max: 200,
        }
    }
}

/// Finds the tops and bottoms of `grid`, strongest (most relief) first.
/// The grid's own edge cells never count: from there the ground beyond is
/// unknown.
pub fn find_extrema(grid: &Grid<f32>, options: &ExtremaOptions) -> Vec<Extremum> {
    let (w, h) = (grid.width, grid.height);
    if w < 3 || h < 3 {
        return Vec::new();
    }
    let r = ((options.radius_m / grid.cell).ceil() as usize).max(2);
    let high = window(&grid.data, w, h, r, true);
    let low = window(&grid.data, w, h, r, false);
    let relief = options.min_relief_m as f32;
    // Equal within this counts as the same height (the solve is not exact).
    let tolerance = (relief * 0.1).min(0.05);

    let mut found = Vec::new();
    for kind in [MarkKind::Top, MarkKind::Bottom] {
        let candidate = |i: usize| {
            let (x, y) = (i % w, i / w);
            if x == 0 || y == 0 || x == w - 1 || y == h - 1 {
                return false;
            }
            let v = grid.data[i];
            match kind {
                MarkKind::Top => v >= high[i] - tolerance && high[i] - low[i] >= relief,
                MarkKind::Bottom => v <= low[i] + tolerance && high[i] - low[i] >= relief,
            }
        };
        let mut seen = vec![false; w * h];
        for start in 0..w * h {
            if seen[start] || !candidate(start) {
                continue;
            }
            // Flood out over touching candidates.
            let mut cells = vec![start];
            seen[start] = true;
            let mut next = 0;
            while next < cells.len() {
                let (x, y) = (cells[next] % w, cells[next] / w);
                next += 1;
                for dy in -1..=1isize {
                    for dx in -1..=1isize {
                        let (nx, ny) = (x as isize + dx, y as isize + dy);
                        if nx < 0 || ny < 0 || nx >= w as isize || ny >= h as isize {
                            continue;
                        }
                        let n = ny as usize * w + nx as usize;
                        if !seen[n] && candidate(n) {
                            seen[n] = true;
                            cells.push(n);
                        }
                    }
                }
            }
            let count = cells.len() as f64;
            let (sx, sy) = cells.iter().fold((0.0, 0.0), |(sx, sy), &i| {
                (sx + (i % w) as f64, sy + (i / w) as f64)
            });
            let mut height = grid.data[cells[0]];
            let mut strongest = 0.0f32;
            for &i in &cells {
                height = match kind {
                    MarkKind::Top => height.max(grid.data[i]),
                    MarkKind::Bottom => height.min(grid.data[i]),
                };
                strongest = strongest.max(high[i] - low[i]);
            }
            // The foot of a hill is lowest in its window but the ground
            // runs on down: a real top or bottom has nothing beyond its
            // rim that goes further.
            let runs_on = cells.iter().any(|&i| {
                let (x, y) = ((i % w) as isize, (i / w) as isize);
                (-1..=1isize).any(|dy| {
                    (-1..=1isize).any(|dx| {
                        let (nx, ny) = (x + dx, y + dy);
                        if nx < 0 || ny < 0 || nx >= w as isize || ny >= h as isize {
                            return false;
                        }
                        let n = ny as usize * w + nx as usize;
                        let v = grid.data[n];
                        !candidate(n)
                            && match kind {
                                MarkKind::Top => v > height,
                                MarkKind::Bottom => v < height,
                            }
                    })
                })
            });
            if runs_on {
                continue;
            }
            found.push(Extremum {
                position: Point::new(
                    grid.origin.x + sx / count * grid.cell,
                    grid.origin.y + sy / count * grid.cell,
                ),
                height,
                relief: strongest,
                kind,
            });
        }
    }
    found.sort_by(|a, b| b.relief.total_cmp(&a.relief));
    found.truncate(options.max);
    found
}

/// The highest (or lowest) value within `r` cells of each cell, square
/// window, clamped at the edges.
fn window(data: &[f32], w: usize, h: usize, r: usize, highest: bool) -> Vec<f32> {
    let mut rows = vec![0.0; data.len()];
    for y in 0..h {
        let line = sliding(&data[y * w..(y + 1) * w], r, highest);
        rows[y * w..(y + 1) * w].copy_from_slice(&line);
    }
    let mut out = vec![0.0; data.len()];
    let mut column = vec![0.0; h];
    for x in 0..w {
        for y in 0..h {
            column[y] = rows[y * w + x];
        }
        for (y, v) in sliding(&column, r, highest).into_iter().enumerate() {
            out[y * w + x] = v;
        }
    }
    out
}

/// Sliding-window maximum (or minimum) over `[i - r, i + r]`, in linear time.
fn sliding(line: &[f32], r: usize, highest: bool) -> Vec<f32> {
    let n = line.len();
    let beats = |a: f32, b: f32| if highest { a >= b } else { a <= b };
    let mut out = vec![0.0; n];
    // Indices of a run of values, each better than the ones after it.
    let mut run: VecDeque<usize> = VecDeque::new();
    for j in 0..n + r {
        if j < n {
            while run.back().is_some_and(|&b| beats(line[j], line[b])) {
                run.pop_back();
            }
            run.push_back(j);
        }
        if j >= r {
            let i = j - r;
            while run.front().is_some_and(|&f| f + r < i) {
                run.pop_front();
            }
            if let Some(&f) = run.front() {
                out[i] = line[f];
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A grid of 1 m cells from a height function of (x, y) in metres.
    fn grid(w: usize, h: usize, f: impl Fn(f64, f64) -> f64) -> Grid<f32> {
        let mut g = Grid::new(Point::new(0.0, 0.0), 1.0, w, h, 0.0f32);
        for y in 0..h {
            for x in 0..w {
                g.set(x, y, f(x as f64, y as f64) as f32);
            }
        }
        g
    }

    fn options() -> ExtremaOptions {
        ExtremaOptions {
            radius_m: 10.0,
            min_relief_m: 1.0,
            max: 10,
        }
    }

    #[test]
    fn sliding_window_matches_brute_force() {
        let line = [3.0, 1.0, 4.0, 1.0, 5.0, 9.0, 2.0, 6.0, 5.0, 3.0];
        for r in 0..4 {
            for highest in [true, false] {
                let got = sliding(&line, r, highest);
                for i in 0..line.len() {
                    let span = &line[i.saturating_sub(r)..(i + r + 1).min(line.len())];
                    let want = if highest {
                        span.iter().copied().fold(f32::MIN, f32::max)
                    } else {
                        span.iter().copied().fold(f32::MAX, f32::min)
                    };
                    assert_eq!(got[i], want, "r {r} i {i}");
                }
            }
        }
    }

    #[test]
    fn finds_a_hill_and_a_hollow() {
        let g = grid(80, 40, |x, y| {
            let hill = 6.0 * (-((x - 20.0).powi(2) + (y - 20.0).powi(2)) / 60.0).exp();
            let pit = 4.0 * (-((x - 60.0).powi(2) + (y - 20.0).powi(2)) / 40.0).exp();
            hill - pit
        });
        let found = find_extrema(&g, &options());
        let tops: Vec<_> = found.iter().filter(|e| e.kind == MarkKind::Top).collect();
        let bottoms: Vec<_> = found
            .iter()
            .filter(|e| e.kind == MarkKind::Bottom)
            .collect();
        assert_eq!(tops.len(), 1, "{found:?}");
        assert_eq!(bottoms.len(), 1);
        assert!(tops[0].position.distance(Point::new(20.0, 20.0)) < 1.5);
        assert!(bottoms[0].position.distance(Point::new(60.0, 20.0)) < 1.5);
        assert!(tops[0].height > 5.9 && bottoms[0].height < -3.9);
        // Strongest first.
        assert_eq!(found[0].kind, MarkKind::Top);
    }

    #[test]
    fn a_flat_top_is_reported_once_at_its_middle() {
        // A plateau 10 m across on a cone.
        let g = grid(60, 60, |x, y| {
            let d = ((x - 30.0).powi(2) + (y - 30.0).powi(2)).sqrt();
            8.0 - (d - 5.0).max(0.0) * 0.5
        });
        let found = find_extrema(&g, &options());
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].position.distance(Point::new(30.0, 30.0)) < 1.0);
    }

    #[test]
    fn slopes_flat_ground_and_edges_have_none() {
        assert!(find_extrema(&grid(50, 50, |x, y| x * 0.5 + y * 0.2), &options()).is_empty());
        assert!(find_extrema(&grid(50, 50, |_, _| 3.0), &options()).is_empty());
        // Highest at the very edge: unknown beyond it, so not a top.
        assert!(find_extrema(&grid(50, 50, |x, _| 10.0 - x * 0.5), &options()).is_empty());
        // Bumps below the relief limit don't count.
        let bump = grid(50, 50, |x, y| {
            0.3 * (-((x - 25.0).powi(2) + (y - 25.0).powi(2)) / 20.0).exp()
        });
        assert!(find_extrema(&bump, &options()).is_empty());
    }
}

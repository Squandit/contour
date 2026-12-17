//! Ground heights from orienteering contours.
//!
//! Orienteering contours carry no height values, so they're worked out:
//!
//! 1. Collect contour lines in ground metres and join pieces that were cut
//!    by buildings or the map edge.
//! 2. Probe sideways from each line to find which contours are neighbours,
//!    and on which side of each line the neighbour lies.
//! 3. Every contour has an uphill side. Assuming neighbours are one interval
//!    apart, fixing one contour's uphill side fixes its whole group. Clues on
//!    the map (closed hilltops, depressions, knolls, slope lines) vote on
//!    which way each group goes; with no clues it's a guess the player can
//!    flip in the settings file.
//! 4. Burn the levelled lines into a grid and fill the gaps with a smooth
//!    surface (Laplace solve, coarse to fine).

use std::collections::{BTreeMap, HashMap};

use contour_map::{Geometry, Map, Point, Rect, SymbolKind};

use crate::grid::Grid;
use crate::settings::{ContourSettings, MarkKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContourKind {
    Normal,
    Index,
    /// Half-interval form line.
    Form,
}

#[derive(Clone, Debug)]
pub struct ContourLine {
    /// Ground metres.
    pub points: Vec<Point>,
    pub kind: ContourKind,
    pub closed: bool,
}

/// What the solver worked out, for showing to the player.
#[derive(Clone, Debug, Default)]
pub struct ContourReport {
    pub lines: usize,
    pub groups: Vec<GroupReport>,
    /// Neighbour pairs whose evidence disagreed with the solution.
    pub conflicts: usize,
}

#[derive(Clone, Debug)]
pub struct GroupReport {
    pub number: usize,
    pub lines: usize,
    /// True if map clues decided which way is up; false if it's a guess.
    pub direction_from_clues: bool,
    pub flipped: bool,
    pub lowest: f64,
    pub highest: f64,
    /// Rough location (ground metres) to help the player find the group.
    pub centre: Point,
}

pub struct Terrain {
    pub heights: Grid<f32>,
    pub lines: Vec<ContourLine>,
    /// Height of each line in metres (None for lines that couldn't be placed).
    pub line_heights: Vec<Option<f64>>,
    pub report: ContourReport,
}

/// Builds the height grid for a map.
pub fn build(map: &Map, settings: &ContourSettings, cell: Option<f64>) -> Terrain {
    let k = map.metres_per_mm();
    let mut bounds = map.terrain_bounds();
    if bounds.is_empty() {
        bounds = Rect {
            min: Point::default(),
            max: Point::new(1.0, 1.0),
        };
    }
    let ground = Rect {
        min: bounds.min * k,
        max: bounds.max * k,
    };

    let lines = join_fragments(extract(map), 2.0_f64.max(k * 1.5));
    let (levels, report) = solve_levels(map, &lines, settings);
    let line_heights: Vec<Option<f64>> = levels.iter().map(|l| l.map(|v| v)).collect();

    let area = ground.width() * ground.height();
    let cell = cell.unwrap_or_else(|| (area / 2.0e6).sqrt().max(1.0));
    let heights = surface(&ground.grown(10.0), cell, &lines, &line_heights);
    Terrain {
        heights,
        lines,
        line_heights,
        report,
    }
}

/// Contour, index contour and form line objects, flattened to ground metres.
pub fn extract(map: &Map) -> Vec<ContourLine> {
    let k = map.metres_per_mm();
    let mut out = Vec::new();
    for obj in &map.objects {
        let sym = map.symbol(obj.symbol);
        let kind = match sym.code.major {
            101 => ContourKind::Normal,
            102 => ContourKind::Index,
            103 => ContourKind::Form,
            _ => continue,
        };
        if sym.hidden || !matches!(sym.kind, SymbolKind::Line(_)) {
            continue;
        }
        let Geometry::Path(path) = &obj.geometry else {
            continue;
        };
        for sp in &path.subpaths {
            let points: Vec<Point> = sp.flatten(0.05).into_iter().map(|p| p * k).collect();
            if points.len() >= 2 {
                out.push(ContourLine {
                    closed: sp.closed || points.first() == points.last(),
                    points,
                    kind,
                });
            }
        }
    }
    out
}

/// Joins open lines whose ends are within `tolerance` metres of each other.
pub fn join_fragments(mut lines: Vec<ContourLine>, tolerance: f64) -> Vec<ContourLine> {
    loop {
        let mut best: Option<(usize, bool, usize, bool, f64)> = None;
        for i in 0..lines.len() {
            if lines[i].closed {
                continue;
            }
            for j in (i + 1)..lines.len() {
                if lines[j].closed || lines[j].kind != lines[i].kind {
                    continue;
                }
                for (i_end, pi) in [
                    (false, lines[i].points[0]),
                    (true, *lines[i].points.last().unwrap()),
                ] {
                    for (j_end, pj) in [
                        (false, lines[j].points[0]),
                        (true, *lines[j].points.last().unwrap()),
                    ] {
                        let d = pi.distance(pj);
                        if d <= tolerance && best.is_none_or(|b| d < b.4) {
                            best = Some((i, i_end, j, j_end, d));
                        }
                    }
                }
            }
        }
        let Some((i, i_end, j, j_end, _)) = best else {
            break;
        };
        let mut b = lines.remove(j);
        let a = &mut lines[i];
        // Make `a` end where `b` starts.
        if !i_end {
            a.points.reverse();
        }
        if j_end {
            b.points.reverse();
        }
        a.points.extend(b.points);
    }
    for line in &mut lines {
        if !line.closed && line.points.len() > 3 {
            let (first, last) = (line.points[0], *line.points.last().unwrap());
            if first.distance(last) <= tolerance && line_length(&line.points) > tolerance * 6.0 {
                line.closed = true;
                line.points.push(first);
            }
        }
    }
    lines
}

fn line_length(points: &[Point]) -> f64 {
    points.windows(2).map(|w| w[0].distance(w[1])).sum()
}

/// Segment lookup by area, so probes don't test every segment.
struct SegmentIndex {
    cell: f64,
    buckets: HashMap<(i64, i64), Vec<(usize, usize)>>,
}

impl SegmentIndex {
    fn new(lines: &[ContourLine], cell: f64) -> Self {
        let mut buckets: HashMap<(i64, i64), Vec<(usize, usize)>> = HashMap::new();
        for (li, line) in lines.iter().enumerate() {
            for si in 0..line.points.len().saturating_sub(1) {
                let (a, b) = (line.points[si], line.points[si + 1]);
                let (x0, x1) = (
                    (a.x.min(b.x) / cell).floor() as i64,
                    (a.x.max(b.x) / cell).floor() as i64,
                );
                let (y0, y1) = (
                    (a.y.min(b.y) / cell).floor() as i64,
                    (a.y.max(b.y) / cell).floor() as i64,
                );
                for x in x0..=x1 {
                    for y in y0..=y1 {
                        buckets.entry((x, y)).or_default().push((li, si));
                    }
                }
            }
        }
        SegmentIndex { cell, buckets }
    }

    /// First hit along the ray from `from` in direction `dir` (unit), up to
    /// `max` metres: (line, segment, distance).
    fn cast(
        &self,
        lines: &[ContourLine],
        from: Point,
        dir: Point,
        max: f64,
        skip: (usize, usize),
    ) -> Option<(usize, usize, f64)> {
        let mut best: Option<(usize, usize, f64)> = None;
        let steps = (max / self.cell).ceil() as usize + 1;
        let mut seen = std::collections::HashSet::new();
        for s in 0..=steps {
            let p = from + dir * (s as f64 * self.cell);
            let key = (
                (p.x / self.cell).floor() as i64,
                (p.y / self.cell).floor() as i64,
            );
            for dx in -1..=1 {
                for dy in -1..=1 {
                    let Some(segs) = self.buckets.get(&(key.0 + dx, key.1 + dy)) else {
                        continue;
                    };
                    for &(li, si) in segs {
                        if !seen.insert((li, si)) {
                            continue;
                        }
                        // Ignore the segment we start on and its neighbours.
                        if li == skip.0 && si.abs_diff(skip.1) <= 1 {
                            continue;
                        }
                        let (a, b) = (lines[li].points[si], lines[li].points[si + 1]);
                        if let Some(t) = ray_segment(from, dir, a, b)
                            && t > 1e-6
                            && t <= max
                            && best.is_none_or(|bb| t < bb.2)
                        {
                            best = Some((li, si, t));
                        }
                    }
                }
            }
            if let Some(b) = best
                && b.2 < s as f64 * self.cell - self.cell
            {
                break;
            }
        }
        best
    }
}

/// Distance along the ray where it crosses segment a-b.
fn ray_segment(o: Point, d: Point, a: Point, b: Point) -> Option<f64> {
    let e = b - a;
    let denom = d.x * e.y - d.y * e.x;
    if denom.abs() < 1e-12 {
        return None;
    }
    let w = a - o;
    let t = (w.x * e.y - w.y * e.x) / denom;
    let u = (w.x * d.y - w.y * d.x) / denom;
    (0.0..=1.0).contains(&u).then_some(t)
}

fn cross(a: Point, b: Point) -> f64 {
    a.x * b.y - a.y * b.x
}

/// For every pair of neighbouring lines, counts of (side of i, side of j)
/// observations. Side is +1 for left of the line's direction, -1 for right.
fn neighbours(lines: &[ContourLine], max: f64, step: f64) -> BTreeMap<(usize, usize), [u32; 4]> {
    let index = SegmentIndex::new(lines, (max / 8.0).max(2.0));
    let mut votes: BTreeMap<(usize, usize), [u32; 4]> = BTreeMap::new();
    for (i, line) in lines.iter().enumerate() {
        if line.kind == ContourKind::Form {
            continue;
        }
        for si in 0..line.points.len().saturating_sub(1) {
            let (a, b) = (line.points[si], line.points[si + 1]);
            let seg = b - a;
            let len = seg.length();
            if len < 1e-9 {
                continue;
            }
            let dir = seg * (1.0 / len);
            let left = Point::new(-dir.y, dir.x);
            let samples = (len / step).ceil().max(1.0) as usize;
            for k in 0..samples {
                let p = a + dir * ((k as f64 + 0.5) * len / samples as f64);
                for side_i in [1i32, -1] {
                    let ray = left * f64::from(side_i);
                    let Some((j, sj, _)) = index.cast(lines, p, ray, max, (i, si)) else {
                        continue;
                    };
                    if j == i || lines[j].kind == ContourKind::Form {
                        continue;
                    }
                    let (ja, jb) = (lines[j].points[sj], lines[j].points[sj + 1]);
                    let side_j: i32 = if cross(jb - ja, p - ja) > 0.0 { 1 } else { -1 };
                    let (lo, hi, s_lo, s_hi) = if i < j {
                        (i, j, side_i, side_j)
                    } else {
                        (j, i, side_j, side_i)
                    };
                    let slot = usize::from(s_lo < 0) * 2 + usize::from(s_hi < 0);
                    votes.entry((lo, hi)).or_insert([0; 4])[slot] += 1;
                }
            }
        }
    }
    votes
}

/// Levels (in intervals) per line, with per-group direction and offsets.
fn solve_levels(
    map: &Map,
    lines: &[ContourLine],
    settings: &ContourSettings,
) -> (Vec<Option<f64>>, ContourReport) {
    let n = lines.len();
    let interval = settings.interval.max(0.1);
    // Look further in gentle terrain, where contours are far apart.
    let votes = neighbours(lines, (interval * 30.0).clamp(40.0, 250.0), 2.0);

    // Edges: (i, j, side_i, side_j) by majority.
    let mut adj: Vec<Vec<(usize, i32, i32, u32)>> = vec![Vec::new(); n];
    for (&(i, j), counts) in &votes {
        let (slot, &count) = counts.iter().enumerate().max_by_key(|(_, c)| **c).unwrap();
        let s_i = if slot / 2 == 0 { 1 } else { -1 };
        let s_j = if slot % 2 == 0 { 1 } else { -1 };
        adj[i].push((j, s_i, s_j, count));
        adj[j].push((i, s_j, s_i, count));
    }

    // Orientation o: +1 means the left of the line is uphill. Once every
    // line's orientation is known, the height step between two neighbours
    // follows: walking from i towards j you go up or down off i, then up or
    // down onto j. Up then down means j is one interval higher; up then up
    // (a ridge or hilltop between them) means they're level.
    let fixed = mark_constraints(map, lines, settings);
    let mut orient = vec![0i32; n];
    let mut group = vec![usize::MAX; n];
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut order: Vec<usize> = (0..n)
        .filter(|&i| lines[i].kind != ContourKind::Form)
        .collect();
    // Stable numbering: groups are found west to east, then south to north.
    order.sort_by(|&a, &b| {
        let (pa, pb) = (min_point(&lines[a].points), min_point(&lines[b].points));
        pa.x.total_cmp(&pb.x).then(pa.y.total_cmp(&pb.y))
    });
    for &start in &order {
        if group[start] != usize::MAX {
            continue;
        }
        let g = groups.len();
        let mut members = vec![start];
        group[start] = g;
        let mut stack = vec![start];
        while let Some(i) = stack.pop() {
            for &(j, ..) in &adj[i] {
                if group[j] == usize::MAX {
                    group[j] = g;
                    members.push(j);
                    stack.push(j);
                }
            }
        }
        groups.push(members);
    }

    let mut has_marks = vec![false; groups.len()];
    for members in &groups {
        // Seed from marked lines if there are any, otherwise from the first
        // line, and spread along the strongest evidence first.
        let seeds: Vec<usize> = members
            .iter()
            .copied()
            .filter(|&i| fixed[i].is_some())
            .collect();
        if let Some(&first) = seeds.first() {
            has_marks[group[first]] = true;
        }
        let mut heap = std::collections::BinaryHeap::new();
        let seeds = if seeds.is_empty() {
            orient[members[0]] = 1;
            vec![members[0]]
        } else {
            for &i in &seeds {
                orient[i] = fixed[i].unwrap_or(1);
            }
            seeds
        };
        for &i in &seeds {
            for &(j, s_i, s_j, w) in &adj[i] {
                heap.push((w, i, j, s_i, s_j));
            }
        }
        while let Some((_, i, j, s_i, s_j)) = heap.pop() {
            if orient[j] != 0 {
                continue;
            }
            orient[j] = fixed[j].unwrap_or(-orient[i] * s_i * s_j);
            for &(k, s_j2, s_k, w) in &adj[j] {
                if orient[k] == 0 {
                    heap.push((w, j, k, s_j2, s_k));
                }
            }
        }
        // Tidy up: flip any free line that agrees better with its
        // neighbours the other way round.
        for _ in 0..10 {
            let mut changed = false;
            for &i in members {
                if fixed[i].is_some() {
                    continue;
                }
                let score = |o: i32| -> i64 {
                    adj[i]
                        .iter()
                        .map(|&(j, s_i, s_j, w)| {
                            let steps = o * s_i == -(orient[j] * s_j);
                            if steps { i64::from(w) } else { -i64::from(w) }
                        })
                        .sum()
                };
                if score(-orient[i]) > score(orient[i]) {
                    orient[i] = -orient[i];
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
    }

    // Heights from orientations, spreading along the strongest pairs.
    let step = |i: usize, j: usize, s_i: i32, s_j: i32| -> i64 {
        let (up_i, up_j) = (orient[i] * s_i, orient[j] * s_j);
        if up_i == -up_j { i64::from(up_i) } else { 0 }
    };
    let mut level = vec![0i64; n];
    let mut placed = vec![false; n];
    let mut conflicts = 0;
    for members in &groups {
        let root = members[0];
        placed[root] = true;
        let mut heap = std::collections::BinaryHeap::new();
        for &(j, s_i, s_j, w) in &adj[root] {
            heap.push((w, root, j, s_i, s_j));
        }
        while let Some((_, i, j, s_i, s_j)) = heap.pop() {
            if placed[j] {
                continue;
            }
            placed[j] = true;
            level[j] = level[i] + step(i, j, s_i, s_j);
            for &(k, s_j2, s_k, w) in &adj[j] {
                if !placed[k] {
                    heap.push((w, j, k, s_j2, s_k));
                }
            }
        }
    }
    for i in 0..n {
        for &(j, s_i, s_j, _) in &adj[i] {
            if i < j && level[j] - level[i] != step(i, j, s_i, s_j) {
                conflicts += 1;
            }
        }
    }

    // Map clues vote on the direction of groups the player hasn't marked.
    let clue_votes = direction_clues(map, lines, &orient, &level, &group, groups.len());

    let mut levels: Vec<Option<f64>> = vec![None; n];
    let mut report = ContourReport {
        lines: n,
        conflicts,
        ..ContourReport::default()
    };
    for (g, members) in groups.iter().enumerate() {
        let vote = if has_marks[g] { 0 } else { clue_votes[g] };
        let mut sign = if vote < 0 { -1.0 } else { 1.0 };
        let flipped = settings.flip.contains(&g);
        if flipped {
            sign = -sign;
        }
        let raw: Vec<f64> = members.iter().map(|&i| sign * level[i] as f64).collect();
        let lowest = raw.iter().copied().fold(f64::INFINITY, f64::min);
        let offset = settings.group_offset(g);
        let mut centre = Rect::empty();
        for (&i, r) in members.iter().zip(&raw) {
            levels[i] = Some((r - lowest) * interval + offset);
            for p in &lines[i].points {
                centre.include(*p);
            }
        }
        let highest = raw.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        report.groups.push(GroupReport {
            number: g,
            lines: members.len(),
            direction_from_clues: has_marks[g] || vote != 0,
            flipped,
            lowest: offset,
            highest: (highest - lowest) * interval + offset,
            centre: Point::new(
                (centre.min.x + centre.max.x) / 2.0,
                (centre.min.y + centre.max.y) / 2.0,
            ),
        });
    }

    // Form lines sit halfway between the contours either side.
    for (i, line) in lines.iter().enumerate() {
        if line.kind != ContourKind::Form {
            continue;
        }
        levels[i] = form_line_level(lines, &levels, i, (interval * 30.0).clamp(40.0, 250.0));
    }
    (levels, report)
}

/// Orientations forced by the player's marks. Looking out from a top mark
/// in every direction, each contour seen first must have its uphill side
/// facing the mark (downhill for a bottom mark).
fn mark_constraints(
    map: &Map,
    lines: &[ContourLine],
    settings: &ContourSettings,
) -> Vec<Option<i32>> {
    let mut fixed = vec![None; lines.len()];
    if settings.marks.is_empty() {
        return fixed;
    }
    let reach = (settings.interval * 40.0).clamp(60.0, 400.0);
    let index = SegmentIndex::new(lines, (reach / 16.0).max(2.0));
    for mark in &settings.marks {
        let p = Point::new(mark.x, mark.y) * map.metres_per_mm();
        for d in 0..48 {
            let angle = d as f64 / 48.0 * std::f64::consts::TAU;
            let ray = Point::new(angle.cos(), angle.sin());
            let Some((j, sj, _)) = index.cast(lines, p, ray, reach, (usize::MAX, 0)) else {
                continue;
            };
            if lines[j].kind == ContourKind::Form || fixed[j].is_some() {
                continue;
            }
            let (a, b) = (lines[j].points[sj], lines[j].points[sj + 1]);
            let side = if cross(b - a, p - a) > 0.0 { 1 } else { -1 };
            fixed[j] = Some(match mark.kind {
                MarkKind::Top => side,
                MarkKind::Bottom => -side,
            });
        }
    }
    fixed
}

fn min_point(points: &[Point]) -> Point {
    points
        .iter()
        .copied()
        .fold(Point::new(f64::INFINITY, f64::INFINITY), |a, p| {
            Point::new(a.x.min(p.x), a.y.min(p.y))
        })
}

/// Sums evidence per group about which way is up. Positive agrees with the
/// group's current orientation.
fn direction_clues(
    map: &Map,
    lines: &[ContourLine],
    orient: &[i32],
    level: &[i64],
    group: &[usize],
    group_count: usize,
) -> Vec<i32> {
    let mut votes = vec![0i32; group_count];
    let k = map.metres_per_mm();

    // Points that mark high or low ground: knolls are high, depressions and
    // pits are low. Find the innermost closed contour around each. The
    // numbers are the same in ISOM 2017-2 and ISSprOM 2019-2: 109 small
    // knoll, 110 small elongated knoll, 111 small depression, 112 pit (or
    // hole), and 203 rocky pit or cave. (ISOM 2000 had them at 111 to 114.)
    let mut marks: Vec<(Point, i32)> = Vec::new();
    for obj in &map.objects {
        let sym = map.symbol(obj.symbol);
        let sign = match sym.code.major {
            109 | 110 => 1,
            111 | 112 | 203 => -1,
            _ => continue,
        };
        match &obj.geometry {
            Geometry::Point(p) => marks.push((*p * k, sign)),
            Geometry::Path(path) => {
                let b = path.bounds();
                marks.push((
                    Point::new(b.min.x + b.width() / 2.0, b.min.y + b.height() / 2.0) * k,
                    sign,
                ));
            }
            Geometry::Text { .. } => {}
        }
    }

    for (i, line) in lines.iter().enumerate() {
        if !line.closed || group[i] == usize::MAX {
            continue;
        }
        let inside_is_left = signed_area(&line.points) > 0.0;
        // Uphill direction implied by the current orientation, for the inside.
        let inside_up = if inside_is_left {
            orient[i]
        } else {
            -orient[i]
        };
        let marks_inside: i32 = marks
            .iter()
            .filter(|(p, _)| point_in_polygon(*p, &line.points))
            .map(|(_, s)| *s)
            .sum();
        let innermost = !lines.iter().enumerate().any(|(j, other)| {
            j != i && other.closed && point_in_polygon(other.points[0], &line.points)
        });
        let evidence = if marks_inside != 0 {
            marks_inside.signum() * 2
        } else if innermost && level_is_extreme(level, group, i) {
            // A closed innermost loop with nothing inside is usually a hilltop.
            1
        } else {
            0
        };
        votes[group[i]] += evidence * inside_up;
    }
    votes
}

fn level_is_extreme(level: &[i64], group: &[usize], i: usize) -> bool {
    let g = group[i];
    let same: Vec<i64> = (0..level.len())
        .filter(|&j| group[j] == g)
        .map(|j| level[j])
        .collect();
    let (lo, hi) = (same.iter().min().copied(), same.iter().max().copied());
    Some(level[i]) == lo || Some(level[i]) == hi || same.len() > 1
}

fn signed_area(points: &[Point]) -> f64 {
    points.windows(2).map(|w| cross(w[0], w[1])).sum::<f64>() / 2.0
}

fn point_in_polygon(p: Point, poly: &[Point]) -> bool {
    let mut inside = false;
    for w in poly.windows(2) {
        let (a, b) = (w[0], w[1]);
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            inside = !inside;
        }
    }
    inside
}

fn form_line_level(
    lines: &[ContourLine],
    levels: &[Option<f64>],
    i: usize,
    max: f64,
) -> Option<f64> {
    let index = SegmentIndex::new(lines, (max / 8.0).max(2.0));
    let line = &lines[i];
    let mut found: Vec<f64> = Vec::new();
    for si in 0..line.points.len().saturating_sub(1) {
        let (a, b) = (line.points[si], line.points[si + 1]);
        let seg = b - a;
        let len = seg.length();
        if len < 1e-9 {
            continue;
        }
        let dir = seg * (1.0 / len);
        let left = Point::new(-dir.y, dir.x);
        let mid = a + seg * 0.5;
        let hit = |ray: Point| {
            index
                .cast(lines, mid, ray, max, (i, si))
                .and_then(|(j, _, _)| {
                    (lines[j].kind != ContourKind::Form)
                        .then_some(levels[j])
                        .flatten()
                })
        };
        if let (Some(l), Some(r)) = (hit(left), hit(left * -1.0))
            && (l - r).abs() > 1e-6
        {
            found.push((l + r) / 2.0);
        }
    }
    if found.is_empty() {
        return None;
    }
    found.sort_by(f64::total_cmp);
    Some(found[found.len() / 2])
}

/// Burns levelled lines into a grid and fills between them smoothly.
fn surface(area: &Rect, cell: f64, lines: &[ContourLine], heights: &[Option<f64>]) -> Grid<f32> {
    let w = (area.width() / cell).ceil() as usize + 1;
    let h = (area.height() / cell).ceil() as usize + 1;
    let mut grid = Grid::new(area.min, cell, w, h, 0.0f32);
    let mut sum = vec![0.0f64; w * h];
    let mut count = vec![0u32; w * h];
    for (line, height) in lines.iter().zip(heights) {
        let Some(height) = *height else { continue };
        for seg in line.points.windows(2) {
            let len = seg[0].distance(seg[1]);
            let steps = (len / (cell * 0.5)).ceil().max(1.0) as usize;
            for s in 0..=steps {
                let p = seg[0].lerp(seg[1], s as f64 / steps as f64);
                if let Some((x, y)) = grid.cell_at(p) {
                    sum[y * w + x] += height;
                    count[y * w + x] += 1;
                }
            }
        }
    }
    let fixed: Vec<Option<f32>> = sum
        .iter()
        .zip(&count)
        .map(|(s, &c)| (c > 0).then(|| (s / f64::from(c)) as f32))
        .collect();
    let known: Vec<f32> = fixed.iter().flatten().copied().collect();
    if known.is_empty() {
        return grid;
    }
    let mean = known.iter().sum::<f32>() / known.len() as f32;
    let solved = solve_laplace(w, h, &fixed, mean);
    // The Laplace surface has creases along every contour and little cones
    // where lines end. A light blur rounds them off without moving the
    // ground noticeably (a few centimetres at most).
    let sigma = (2.0 / cell).clamp(0.75, 3.0) as f32;
    grid.data = blur(&solved, w, h, sigma);
    grid
}

/// Separable Gaussian blur, clamping at the edges.
fn blur(data: &[f32], w: usize, h: usize, sigma: f32) -> Vec<f32> {
    let radius = (sigma * 3.0).ceil() as isize;
    let kernel: Vec<f32> = (-radius..=radius)
        .map(|i| (-(i as f32).powi(2) / (2.0 * sigma * sigma)).exp())
        .collect();
    let total: f32 = kernel.iter().sum();
    let kernel: Vec<f32> = kernel.iter().map(|k| k / total).collect();
    let pass = |src: &[f32], horizontal: bool| -> Vec<f32> {
        let mut out = vec![0.0; src.len()];
        for y in 0..h {
            for x in 0..w {
                let mut acc = 0.0;
                for (k, weight) in kernel.iter().enumerate() {
                    let o = k as isize - radius;
                    let (sx, sy) = if horizontal {
                        ((x as isize + o).clamp(0, w as isize - 1) as usize, y)
                    } else {
                        (x, (y as isize + o).clamp(0, h as isize - 1) as usize)
                    };
                    acc += src[sy * w + sx] * weight;
                }
                out[y * w + x] = acc;
            }
        }
        out
    };
    pass(&pass(data, true), false)
}

/// Smoothest surface through the fixed cells. Solves a coarse version first
/// and uses it as the starting guess for the finer one, so it converges fast
/// even on large grids.
fn solve_laplace(w: usize, h: usize, fixed: &[Option<f32>], fill: f32) -> Vec<f32> {
    let mut start = vec![fill; w * h];
    if w > 32 && h > 32 {
        let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
        let mut coarse_fixed = vec![None; cw * ch];
        for y in 0..ch {
            for x in 0..cw {
                let mut s = 0.0;
                let mut c = 0;
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let (fx, fy) = (x * 2 + dx, y * 2 + dy);
                    if fx < w
                        && fy < h
                        && let Some(v) = fixed[fy * w + fx]
                    {
                        s += v;
                        c += 1;
                    }
                }
                if c > 0 {
                    coarse_fixed[y * cw + x] = Some(s / c as f32);
                }
            }
        }
        let coarse = solve_laplace(cw, ch, &coarse_fixed, fill);
        for y in 0..h {
            for x in 0..w {
                start[y * w + x] = coarse[(y / 2).min(ch - 1) * cw + (x / 2).min(cw - 1)];
            }
        }
    }
    let mut v = start;
    for (i, f) in fixed.iter().enumerate() {
        if let Some(f) = f {
            v[i] = *f;
        }
    }
    let omega = 1.85f32;
    let iterations = 400;
    for _ in 0..iterations {
        let mut change = 0.0f32;
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                if fixed[i].is_some() {
                    continue;
                }
                // Missing neighbours at the edge mirror the cell itself, so
                // the surface meets the edge flat.
                let l = if x > 0 { v[i - 1] } else { v[i] };
                let r = if x + 1 < w { v[i + 1] } else { v[i] };
                let d = if y > 0 { v[i - w] } else { v[i] };
                let u = if y + 1 < h { v[i + w] } else { v[i] };
                let target = (l + r + d + u) / 4.0;
                let delta = omega * (target - v[i]);
                v[i] += delta;
                change = change.max(delta.abs());
            }
        }
        if change < 1e-4 {
            break;
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn circle(c: Point, r: f64) -> ContourLine {
        let mut points: Vec<Point> = (0..=64)
            .map(|i| {
                let a = i as f64 / 64.0 * std::f64::consts::TAU;
                c + Point::new(r * a.cos(), r * a.sin())
            })
            .collect();
        points[64] = points[0];
        ContourLine {
            points,
            kind: ContourKind::Normal,
            closed: true,
        }
    }

    #[test]
    fn joins_broken_lines() {
        let a = ContourLine {
            points: vec![Point::new(0.0, 0.0), Point::new(10.0, 0.0)],
            kind: ContourKind::Normal,
            closed: false,
        };
        let b = ContourLine {
            points: vec![Point::new(20.0, 0.0), Point::new(11.0, 0.0)],
            kind: ContourKind::Normal,
            closed: false,
        };
        let joined = join_fragments(vec![a, b], 2.0);
        assert_eq!(joined.len(), 1);
        assert_eq!(joined[0].points.len(), 4);
    }

    #[test]
    fn concentric_rings_make_a_hill() {
        let lines = vec![
            circle(Point::new(100.0, 100.0), 60.0),
            circle(Point::new(100.0, 100.0), 40.0),
            circle(Point::new(100.0, 100.0), 20.0),
        ];
        let map = Map {
            scale: 10000.0,
            ..Map::default()
        };
        let settings = ContourSettings::default();
        let (levels, report) = solve_levels(&map, &lines, &settings);
        assert_eq!(report.groups.len(), 1);
        assert!(report.groups[0].direction_from_clues);
        let l: Vec<f64> = levels.iter().map(|l| l.unwrap()).collect();
        assert!(l[0] < l[1] && l[1] < l[2], "levels {l:?}");
        assert_eq!(l[2] - l[0], 10.0);

        let grid = surface(
            &Rect {
                min: Point::new(0.0, 0.0),
                max: Point::new(200.0, 200.0),
            },
            2.0,
            &lines,
            &levels,
        );
        let top = grid.sample(Point::new(100.0, 100.0));
        let side = grid.sample(Point::new(100.0, 50.0));
        assert!(top >= 9.9 && side < top, "top {top} side {side}");
    }

    /// A map with one point symbol of the given number in the middle of the
    /// rings from `concentric_rings_make_a_hill` (100 m, 100 m at 1:10000
    /// is 10 mm, 10 mm on paper).
    fn rings_with_point(major: u32) -> (Map, Vec<ContourLine>) {
        use contour_map::symbol::PointSymbol;
        use contour_map::{MapObject, Symbol, SymbolCode, SymbolId};
        let map = Map {
            scale: 10000.0,
            symbols: vec![Symbol {
                code: SymbolCode::new(major, 0),
                name: String::new(),
                hidden: false,
                kind: SymbolKind::Point(PointSymbol::default()),
            }],
            objects: vec![MapObject {
                symbol: SymbolId(0),
                geometry: Geometry::Point(Point::new(10.0, 10.0)),
                angle: 0.0,
            }],
            ..Map::default()
        };
        let lines = vec![
            circle(Point::new(100.0, 100.0), 60.0),
            circle(Point::new(100.0, 100.0), 40.0),
            circle(Point::new(100.0, 100.0), 20.0),
        ];
        (map, lines)
    }

    /// Knoll and depression symbols tell the solver which way is up. The
    /// numbers are those of ISOM 2017-2 and ISSprOM 2019-2: 109 small knoll,
    /// 110 small elongated knoll, 111 small depression, 112 pit. (In ISOM
    /// 2000 they were 111 to 114, and 113 and 114 are broken ground now.)
    #[test]
    fn knolls_are_high_and_depressions_and_pits_are_low() {
        let inner_is_higher = |major: u32| {
            let (map, lines) = rings_with_point(major);
            let (levels, _) = solve_levels(&map, &lines, &ContourSettings::default());
            let l: Vec<f64> = levels.iter().map(|l| l.unwrap()).collect();
            l[2] > l[0]
        };
        assert!(inner_is_higher(109), "small knoll");
        assert!(inner_is_higher(110), "small elongated knoll");
        assert!(!inner_is_higher(111), "small depression");
        assert!(!inner_is_higher(112), "pit");
        assert!(!inner_is_higher(203), "rocky pit");
        // Broken ground says nothing about height: the plain "innermost
        // ring is a hilltop" guess stands.
        assert!(inner_is_higher(113), "broken ground");
        assert!(inner_is_higher(114), "very broken ground");
    }

    #[test]
    fn top_mark_between_two_lines_makes_a_plateau() {
        // Two parallel lines with a flat top between them, like an oval cut
        // into a hilltop, plus one more line further down on each side.
        let line = |y: f64| ContourLine {
            points: vec![Point::new(0.0, y), Point::new(100.0, y)],
            kind: ContourKind::Normal,
            closed: false,
        };
        let lines = vec![line(0.0), line(10.0), line(40.0), line(50.0)];
        let map = Map {
            scale: 10000.0,
            ..Map::default()
        };
        let settings = ContourSettings {
            marks: vec![crate::settings::HeightMark {
                x: 5.0,
                y: 2.5,
                kind: MarkKind::Top,
            }],
            ..ContourSettings::default()
        };
        let (levels, report) = solve_levels(&map, &lines, &settings);
        let l: Vec<f64> = levels.iter().map(|l| l.unwrap()).collect();
        assert_eq!(report.conflicts, 0);
        assert_eq!(l[1], l[2], "both edges of the top are level: {l:?}");
        assert!(l[0] < l[1] && l[3] < l[2], "{l:?}");
    }

    #[test]
    fn parallel_lines_make_a_slope() {
        let lines: Vec<ContourLine> = (0..4)
            .map(|i| ContourLine {
                points: vec![
                    Point::new(0.0, i as f64 * 10.0),
                    Point::new(100.0, i as f64 * 10.0),
                ],
                kind: ContourKind::Normal,
                closed: false,
            })
            .collect();
        let map = Map {
            scale: 10000.0,
            ..Map::default()
        };
        let (levels, report) = solve_levels(&map, &lines, &ContourSettings::default());
        assert_eq!(report.groups.len(), 1);
        assert!(!report.groups[0].direction_from_clues);
        let l: Vec<f64> = levels.iter().map(|l| l.unwrap()).collect();
        // Monotonic one way or the other, 5 m apart.
        let d: Vec<f64> = l.windows(2).map(|w| w[1] - w[0]).collect();
        assert!(
            d.iter().all(|&x| x == 5.0) || d.iter().all(|&x| x == -5.0),
            "{l:?}"
        );

        let flipped = ContourSettings {
            flip: vec![0],
            ..ContourSettings::default()
        };
        let (levels2, _) = solve_levels(&map, &lines, &flipped);
        assert_ne!(levels[0], levels2[0]);

        // Marking the north edge (y = 35 m, past the last line) as the top
        // must make the northernmost line the highest. Marks are in paper mm.
        for (kind, north_high) in [(MarkKind::Top, true), (MarkKind::Bottom, false)] {
            let marked = ContourSettings {
                marks: vec![crate::settings::HeightMark {
                    x: 5.0,
                    y: 3.5,
                    kind,
                }],
                ..ContourSettings::default()
            };
            let (l, report) = solve_levels(&map, &lines, &marked);
            assert!(report.groups[0].direction_from_clues);
            let (south, north) = (l[0].unwrap(), l[3].unwrap());
            assert_eq!(north > south, north_high, "{kind:?}: {l:?}");
        }
    }
}

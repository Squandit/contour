//! `contour forest`: scatter trees over a map's vegetation and print what
//! came out, to check densities and timing on a real map.

use std::path::Path;
use std::time::Instant;

use contour_map::{MapStandard, Point};
use contour_terrain::{Grid, MapSettings};
use contour_world::{
    ClumpKind, ForestConfig, ForestKind, GRASS_VIEW_M, Grass, GrassConfig, GrassView, VegClass,
    bake_chunk_near, bake_forest, bake_grass_chunk, build_forest_with, build_grass,
};

pub struct Options<'a> {
    pub map: &'a Path,
    pub standard: Option<MapStandard>,
    pub interval: Option<f64>,
    pub cell: Option<f64>,
    /// Skip solving contours and use flat ground.
    pub flat: bool,
    pub seed: Option<u64>,
    pub density: Option<f32>,
    pub threads: usize,
}

pub fn run(o: &Options) -> Result<(), Box<dyn std::error::Error>> {
    let map = contour_formats::read_map(o.map)?;
    let standard = o
        .standard
        .unwrap_or_else(|| MapStandard::guess_from_scale(map.scale));
    let k = map.metres_per_mm();

    let t = Instant::now();
    let heights = if o.flat {
        let b = map.terrain_bounds();
        let cell = o.cell.unwrap_or(2.0).max(0.5);
        let (w, h) = (b.width() * k, b.height() * k);
        Grid::new(
            Point::new(b.min.x * k - 10.0, b.min.y * k - 10.0),
            cell,
            ((w + 20.0) / cell).ceil() as usize + 1,
            ((h + 20.0) / cell).ceil() as usize + 1,
            0.0f32,
        )
    } else {
        let mut settings = MapSettings::load_for(o.map)?;
        if let Some(i) = o.interval {
            settings.contours.interval = i;
        }
        contour_terrain::build(&map, &settings.contours, o.cell).heights
    };
    let heights_time = t.elapsed();
    println!(
        "{:?} map 1:{}, ground {:.0} x {:.0} m ({}x{} cells at {:.1} m, {} in {:?})",
        standard,
        map.scale,
        (heights.width - 1) as f64 * heights.cell,
        (heights.height - 1) as f64 * heights.cell,
        heights.width,
        heights.height,
        heights.cell,
        if o.flat { "flat" } else { "from contours" },
        heights_time,
    );

    let mut config = ForestConfig {
        threads: o.threads,
        ..ForestConfig::default()
    };
    if let Some(seed) = o.seed {
        config.seed = seed;
    }
    if let Some(d) = o.density {
        config.density_scale = d;
    }
    let t = Instant::now();
    let forest = build_forest_with(&map, &heights, standard, &config);
    let total_time = t.elapsed();
    let s = &forest.stats;
    println!(
        "forest in {total_time:?} on {} thread(s): mask {:?} ({} cells), scatter {:?}",
        s.threads, s.mask_time, s.mask_cells, s.scatter_time
    );
    println!(
        "{} chunks of {} m with trees, {} instances\n",
        forest.chunks.len(),
        forest.chunk_m,
        forest.total()
    );

    let baked = bake_forest(&forest, o.threads);
    let b = &baked.stats;
    // Position, normal and colour are 40 bytes a vertex, a UV adds 8, and
    // every index is 4.
    let bytes: usize = baked
        .pieces
        .iter()
        .map(|p| {
            p.mesh.vertex_count() * if p.mesh.uvs.is_empty() { 40 } else { 48 }
                + p.mesh.indices.len() * 4
        })
        .sum();
    println!(
        "baked in {:?} on {} thread(s): {} entities to spawn ({} chunks, trees and undergrowth), \
         {} vertices, {} triangles, about {:.0} MB of vertex data\n",
        b.time,
        b.threads,
        b.pieces,
        forest.chunks.len(),
        b.vertices,
        b.triangles,
        bytes as f64 / 1e6,
    );

    // The detailed version of a chunk, baked when the camera comes near:
    // the busiest few and an even spread of the rest.
    let mut order: Vec<usize> = (0..forest.chunks.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(forest.chunks[i].iter().count()));
    let busiest: Vec<usize> = order.iter().copied().take(5).collect();
    let spread: Vec<usize> = (0..forest.chunks.len())
        .step_by(forest.chunks.len().div_ceil(40).max(1))
        .collect();
    let near_stats = |ids: &[usize]| {
        let start = Instant::now();
        let tris: Vec<usize> = ids
            .iter()
            .map(|&i| {
                bake_chunk_near(&forest.chunks[i])
                    .iter()
                    .map(|p| p.mesh.triangle_count())
                    .sum()
            })
            .collect();
        let mean = tris.iter().sum::<usize>() as f64 / tris.len().max(1) as f64;
        let max = tris.iter().copied().max().unwrap_or(0);
        (mean, max, start.elapsed() / ids.len().max(1) as u32)
    };
    let (mean, max, time) = near_stats(&spread);
    println!(
        "near version of a chunk (baked on demand within 55 m): an even sample of {} chunks has \
         mean {mean:.0} triangles, max {max}, {time:?} each",
        spread.len()
    );
    let (mean, max, time) = near_stats(&busiest);
    println!(
        "  the {} busiest chunks: mean {mean:.0} triangles, max {max}, {time:?} each\n",
        busiest.len()
    );

    let grass = build_grass(
        &map,
        &heights,
        standard,
        &GrassConfig {
            threads: o.threads,
            ..GrassConfig::default()
        },
    );
    println!(
        "grass in {:?}: {} clumps in {} chunks of {} m (\
         made and baked on demand within {} m of the camera, none held; {:.1} MB if held as instances)\n",
        grass.stats.time,
        grass.stats.clumps,
        grass.chunks.len(),
        grass.chunk_m,
        contour_world::GRASS_VIEW_M,
        grass.stats.clumps as f64 * std::mem::size_of::<contour_world::Clump>() as f64 / 1e6,
    );

    print_grass_kinds(&grass, &heights);

    println!("by kind");
    for kind in ForestKind::ALL {
        println!("  {:<12} {:>10}", kind.name(), forest.count(kind));
    }

    println!("\nby symbol (free ground only, after clearings around paths, water, buildings...)");
    println!(
        "  {:>5} {:<30} {:>11} {:>9} {:>8} {:>8} {:>9} {:>7}",
        "code", "", "area m2", "trunks", "m2/trunk", "target", "under/m2", "target"
    );
    for c in &s.classes {
        let per_tree = if c.trunks() > 0 {
            format!("{:.1}", 1.0 / c.trunk_density())
        } else {
            "-".to_string()
        };
        let target = match c.class.trunk_density() {
            d if d > 0.0 => format!("{:.1}", 1.0 / d),
            _ => "-".to_string(),
        };
        let code = match c.class {
            VegClass::Unmapped => "white".to_string(),
            class => class.code().to_string(),
        };
        println!(
            "  {:>5} {:<30} {:>11.0} {:>9} {:>8} {:>8} {:>9.3} {:>7.3}",
            code,
            c.class.name(),
            c.free_area_m2,
            c.trunks(),
            per_tree,
            target,
            c.undergrowth_density(),
            c.class.undergrowth_density(),
        );
    }
    Ok(())
}

/// Grass clumps by kind, and what a camera sees of them: the triangles of
/// all the chunks within the view distance, for a sample of camera spots
/// over the grassy ground. "Before" is the old texture quads (4 triangles a
/// clump, no fade); "now" is real blades with the fade and fewer blades far
/// from the eye.
fn print_grass_kinds(grass: &Grass, heights: &Grid<f32>) {
    print!("grass by kind:");
    for k in ClumpKind::ALL {
        print!("  {} {}", k.name(), grass.stats.kinds[k.index()]);
    }
    println!();
    if grass.chunks.is_empty() {
        println!();
        return;
    }
    let step = (grass.chunks.len() / 400).max(1);
    let m = grass.chunk_m as f32;
    let mut spots = 0usize;
    let (mut before, mut before_max) = (0usize, 0usize);
    let (mut now, mut now_max) = (0usize, 0usize);
    let (mut full, mut full_max) = (0usize, 0usize);
    let mut by_kind = [0usize; ClumpKind::ALL.len()];
    let (mut gen_t, mut bake_t) = (std::time::Duration::ZERO, std::time::Duration::ZERO);
    let (mut chunks_baked, mut verts) = (0usize, 0usize);
    for centre in grass.chunks.iter().step_by(step) {
        let eye = [
            (centre.x as f32 + 0.5) * m,
            centre.min[1] + 1.7,
            -(centre.y as f32 + 0.5) * m,
        ];
        let view = GrassView { eye };
        let (mut b, mut n, mut f) = (0usize, 0usize, 0usize);
        let reach = (GRASS_VIEW_M / m).ceil() as i32 + 1;
        for y in centre.y - reach..=centre.y + reach {
            for x in centre.x - reach..=centre.x + reach {
                let t0 = Instant::now();
                let Some(chunk) = grass.chunk(x, y, heights) else {
                    continue;
                };
                let nearest = (0..2)
                    .map(|a| {
                        let e = eye[2 * a];
                        let (lo, hi) = (chunk.min[2 * a], chunk.max[2 * a]);
                        e - e.clamp(lo, hi)
                    })
                    .fold(0.0f32, |acc, d| acc.hypot(d));
                if nearest >= GRASS_VIEW_M {
                    continue;
                }
                b += chunk
                    .clumps
                    .iter()
                    .filter(|c| c.kind == ClumpKind::Grass)
                    .count()
                    * 4;
                gen_t += t0.elapsed();
                f += bake_grass_chunk(&chunk, None).triangle_count();
                let t1 = Instant::now();
                let baked = bake_grass_chunk(&chunk, Some(&view));
                bake_t += t1.elapsed();
                chunks_baked += 1;
                verts += baked.vertex_count();
                n += baked.triangle_count();
                for k in ClumpKind::ALL {
                    let mut only = chunk.clone();
                    only.clumps.retain(|c| c.kind == k);
                    by_kind[k.index()] += bake_grass_chunk(&only, Some(&view)).triangle_count();
                }
            }
        }
        spots += 1;
        before += b;
        before_max = before_max.max(b);
        now += n;
        now_max = now_max.max(n);
        full += f;
        full_max = full_max.max(f);
    }
    let mean = |v: usize| v as f64 / spots as f64;
    println!(
        "grass triangles in view ({} sample spots, chunks within {} m): before (open land grass only, 4 a clump) mean {:.0} max {}; \
         now mean {:.0} max {} (fade and fewer far blades; {:.0} mean, {} max without them)",
        spots,
        GRASS_VIEW_M,
        mean(before),
        before_max,
        mean(now),
        now_max,
        mean(full),
        full_max
    );
    println!(
        "  per chunk: made in {:?}, baked in {:?} (with the fade); {:.0} vertices a view on average",
        gen_t / chunks_baked.max(1) as u32,
        bake_t / chunks_baked.max(1) as u32,
        verts as f64 / spots as f64
    );
    print!("  now, by kind (mean):");
    for k in ClumpKind::ALL {
        print!("  {} {:.0}", k.name(), mean(by_kind[k.index()]));
    }
    println!("\n");
}

//! Developer tool: inspect maps and render them to PNG.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::ExitCode;

mod forest;
mod surroundings;
mod terrain;

use clap::{Parser, Subcommand};
use contour_map::{Geometry, MapStandard, SymbolKind};
use contour_render::{RenderOptions, View, draw_course, render_map};

#[derive(Parser)]
#[command(
    name = "contour",
    about = "Map tools for the contour orienteering game"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Print a summary of a map: scale, size, colours and symbol use.
    Info {
        map: PathBuf,
        /// Also list every symbol, not just the ones in use.
        #[arg(long)]
        all: bool,
    },
    /// Draw a map (and optionally a course) to a PNG.
    Render {
        map: PathBuf,
        /// Output image.
        #[arg(short, long, default_value = "map.png")]
        out: PathBuf,
        /// Purple Pen file with the courses.
        #[arg(long)]
        courses: Option<PathBuf>,
        /// Which course to draw. Defaults to the first one.
        #[arg(long)]
        course: Option<String>,
        /// Pixels per paper millimetre. 11.8 is 300 dpi.
        #[arg(long, default_value_t = 8.0)]
        ppm: f64,
        /// Keep course symbols (701 to 706) that are stored in the map file.
        #[arg(long)]
        keep_course_symbols: bool,
    },
    /// Work out ground heights from the contours and draw them as shaded
    /// relief. Reads corrections from <map>.contour.toml if present.
    Terrain {
        map: PathBuf,
        #[arg(short, long, default_value = "terrain.png")]
        out: PathBuf,
        /// Contour interval in metres, overriding the settings file.
        #[arg(long)]
        interval: Option<f64>,
        /// Grid cell size in metres.
        #[arg(long)]
        cell: Option<f64>,
    },
    /// Scatter trees and undergrowth over the map's vegetation areas and
    /// print the instance counts, densities per symbol and timing.
    Forest {
        map: PathBuf,
        /// `bush` (ISOM 2017-2, white is forest) or `sprint` (ISSprOM
        /// 2019-2, white is open). Guessed from the scale by default.
        #[arg(long)]
        standard: Option<String>,
        /// Contour interval in metres, overriding the settings file.
        #[arg(long)]
        interval: Option<f64>,
        /// Height grid cell size in metres.
        #[arg(long)]
        cell: Option<f64>,
        /// Use flat ground instead of solving the contours (much faster).
        #[arg(long)]
        flat: bool,
        /// Random seed.
        #[arg(long)]
        seed: Option<u64>,
        /// Multiplies every tree density.
        #[arg(long)]
        density: Option<f32>,
        /// Worker threads (default one per core).
        #[arg(long, default_value_t = 0)]
        threads: usize,
    },
    /// Make the land beyond the map's edge, print what it costs, and
    /// optionally draw it: from above, or from a runner's eyes with
    /// `--eye EAST NORTH HEADING`.
    Surroundings {
        map: PathBuf,
        /// `bush` or `sprint`. Guessed from the scale by default.
        #[arg(long)]
        standard: Option<String>,
        /// Contour interval in metres, overriding the settings file.
        #[arg(long)]
        interval: Option<f64>,
        /// Height grid cell size in metres.
        #[arg(long)]
        cell: Option<f64>,
        /// Use flat ground instead of solving the contours (much faster).
        #[arg(long)]
        flat: bool,
        /// Draw a picture to this file.
        #[arg(long)]
        png: Option<PathBuf>,
        /// Metres per pixel of the picture from above.
        #[arg(long, default_value_t = 2.0)]
        mpp: f64,
        /// Draw from a runner's eyes: east, north (ground metres) and
        /// heading in degrees (0 north, 90 east).
        #[arg(long, num_args = 3, allow_negative_numbers = true)]
        eye: Option<Vec<f64>>,
    },
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<(), Box<dyn std::error::Error>> {
    match cli.command {
        Command::Info { map, all } => info(&map, all),
        Command::Terrain {
            map,
            out,
            interval,
            cell,
        } => terrain::run(&map, &out, interval, cell),
        Command::Forest {
            map,
            standard,
            interval,
            cell,
            flat,
            seed,
            density,
            threads,
        } => {
            let standard = match standard.as_deref() {
                None => None,
                Some("bush" | "isom" | "forest") => Some(MapStandard::Isom2017),
                Some("sprint" | "issprom") => Some(MapStandard::Issprom2019),
                Some(other) => {
                    return Err(format!("unknown standard {other}: use bush or sprint").into());
                }
            };
            forest::run(&forest::Options {
                map: &map,
                standard,
                interval,
                cell,
                flat,
                seed,
                density,
                threads,
            })
        }
        Command::Surroundings {
            map,
            standard,
            interval,
            cell,
            flat,
            png,
            mpp,
            eye,
        } => {
            let standard = match standard.as_deref() {
                None => None,
                Some("bush" | "isom" | "forest") => Some(MapStandard::Isom2017),
                Some("sprint" | "issprom") => Some(MapStandard::Issprom2019),
                Some(other) => {
                    return Err(format!("unknown standard {other}: use bush or sprint").into());
                }
            };
            surroundings::run(&surroundings::Options {
                map: &map,
                standard,
                interval,
                cell,
                flat,
                png: png.as_deref(),
                metres_per_pixel: mpp,
                eye: eye.map(|e| (e[0], e[1], e[2])),
            })
        }
        Command::Render {
            map,
            out,
            courses,
            course,
            ppm,
            keep_course_symbols,
        } => {
            let map = contour_formats::read_map(&map)?;
            let event = courses
                .as_ref()
                .map(contour_formats::read_event)
                .transpose()?;
            let options = if keep_course_symbols {
                RenderOptions::default()
            } else {
                RenderOptions::without_course_symbols()
            };
            let chosen = match &event {
                Some(event) => Some(match &course {
                    Some(name) => event
                        .course(name)
                        .ok_or_else(|| format!("no course called {name}"))?,
                    None => event.courses.first().ok_or("the event has no courses")?,
                }),
                None => None,
            };
            // Use the course's print area when there is one, like Purple Pen.
            let print_area = chosen
                .and_then(|c| c.print_area)
                .or_else(|| event.as_ref().and_then(|e| e.print_area));
            let view = match print_area {
                Some(area) => View {
                    area,
                    pixels_per_mm: ppm,
                },
                None => View::fit(&map, ppm),
            };
            let mut image = render_map(&map, &view, &options);
            if let (Some(event), Some(chosen)) = (&event, chosen) {
                let standard = event
                    .standard
                    .unwrap_or_else(|| MapStandard::guess_from_scale(map.scale));
                draw_course(&mut image, &view, event, chosen, standard);
                println!("course {}: {} controls", chosen.name, chosen.controls.len());
            }
            image.save_png(&out)?;
            println!(
                "wrote {} ({}x{})",
                out.display(),
                image.width(),
                image.height()
            );
            Ok(())
        }
    }
}

fn info(path: &PathBuf, all: bool) -> Result<(), Box<dyn std::error::Error>> {
    let map = contour_formats::read_map(path)?;
    let b = map.terrain_bounds();
    println!("scale      1:{}", map.scale);
    println!(
        "terrain    {:.0} x {:.0} m ({:.0} x {:.0} mm on paper)",
        b.width() * map.metres_per_mm(),
        b.height() * map.metres_per_mm(),
        b.width(),
        b.height()
    );
    println!(
        "standard   {:?} (guessed from scale)",
        MapStandard::guess_from_scale(map.scale)
    );
    println!("colours    {}", map.colors.len());
    println!("symbols    {}", map.symbols.len());
    println!("objects    {}", map.objects.len());

    let mut used: BTreeMap<_, usize> = BTreeMap::new();
    for obj in &map.objects {
        *used.entry(obj.symbol).or_default() += 1;
    }
    println!();
    for (i, sym) in map.symbols.iter().enumerate() {
        let count = used
            .get(&contour_map::SymbolId(i as u32))
            .copied()
            .unwrap_or(0);
        if count == 0 && !all {
            continue;
        }
        let kind = match sym.kind {
            SymbolKind::Point(_) => "point",
            SymbolKind::Line(_) => "line",
            SymbolKind::Area(_) => "area",
            SymbolKind::Text(_) => "text",
            SymbolKind::Unsupported => "other",
        };
        let hidden = if sym.hidden { " (hidden)" } else { "" };
        println!(
            "{:>9} {kind:<5} {count:>5}  {}{hidden}",
            sym.code.to_string(),
            sym.name
        );
    }
    let texts = map
        .objects
        .iter()
        .filter(|o| matches!(o.geometry, Geometry::Text { .. }))
        .count();
    println!("\n{texts} text objects (not drawn yet)");
    Ok(())
}

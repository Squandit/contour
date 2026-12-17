# Research

Written October 2026, before any code. Sources are linked at the bottom.

## Other orienteering games

**Catching Features** (2003) is the old standard. Elite runners such as Thierry Gueorgiou have used it for technical training, and it still ran an online World Cup in 2020. Graphics are dated, and the sharp edges between vegetation types make it easier to read than real terrain.

**Virtual-O** by Peter Furucz (Slovakia, released around 2017 after Steam Greenlight) is the closest existing thing to what this game is after. It has LiDAR-based terrain, undergrowth, day and night modes, and a running speed model that depends on map symbol, slope and how long you've been reading the map. Reviews praise its forest and complain about few maps and high hardware needs.

**Orienteering Simulator** is a smaller Unity game on Steam and itch.io.

What this tells us: realistic terrain, believable vegetation and a speed model that punishes map reading are table stakes. The gap worth aiming at is "bring your own map and courses" with good graphics.

## File formats

### OpenOrienteering Mapper (.omap / .xmap)

**Update: we don't read this format.** OOM saves .ocd, so one OCAD reader covers both programs. Kept here for reference.

 Both are XML in the Mapper namespace (.omap is a compressed form, .xmap is plain). The map holds symbol definitions (point, line, area, text, combined), parts (layers) of objects, templates, view settings and georeferencing.

Coordinates are in paper millimetres relative to a reference point, with y pointing to magnetic north. Lines and areas can contain Bézier curves and dash points. We'll flatten curves to polylines on import.

There's an MIT-licensed Rust crate called `omap` (0.12.2, September 2026) that reads and writes these files. It turns Béziers into `geo` LineStrings and Polygons. That's fine for us, but it may not expose everything we need, such as full symbol definitions and colours for drawing the map. Phase 1 starts by testing it against your real maps. If it falls short, we write our own reader on `quick-xml`, using Mapper's `XMLFileImporter` source as the reference.

### OCAD (.ocd)

**Our only map format.** Checked against a real club sprint map with a throwaway script: it's OCAD 9.4, and the header, symbol index blocks and object index blocks sit where Mapper's and ocad2geojson's readers say they do. 237 symbols, 1471 objects. Symbol numbers are stored as code × 1000 + sub-number, so 501.201 is paved area variant 201. Club maps use lots of sub-numbers and a few non-standard codes (541 play equipment, 544 pole), so the importer maps by main code and keeps the rest as custom symbols.

A binary format with no public spec. OCAD 10, 11, 12 and 2018 are covered by open readers: `ocad2geojson` (JavaScript, the most complete), `panmap` (JavaScript) and Mapper's own `libocad` (C). We port from those. OCAD 9 isn't covered by ocad2geojson, but Mapper's OCD importer handles 8 through 12 and 2018, so we port from both.

### Courses

**IOF XML 3.0** (`CourseData`) is the standard. Purple Pen, OCAD and Condes all export it. It holds control positions, courses, control order and leg lengths, so it's our first course format.

**Purple Pen (.ppen)** is Purple Pen's own XML event file (root element `course-scribe-event`). Read from a real event file:

- `event` has the title, the map file and scale, and `standards map="Spr2019"` or `"2017"`, which tells us sprint or forest.
- `control` elements have a kind (normal, start, finish, map-issue), a code, a `location` in map mm (the same space as the OCAD file), and IOF description boxes C to H as `iof-2004-ref` codes.
- `course` elements name the course and point at the first `course-control`. Each course-control points at a control and at the `next` one, so a course is a linked list. Map exchanges are a flag on a course-control.
- `leg` elements carry bends and gaps in the drawn course line.
- `special-object` elements include `boundary` lines (uncrossable), description blocks and text.

It holds more than the IOF export, so .ppen is the main course format and IOF XML is the fallback.

## Terrain data

The map gives us features but not real ground height. Orienteering contours don't usually carry elevation values. So we have two ways to get a heightmap:

1. **From a DEM.** If the map is georeferenced, we sample a real elevation model under it. Finland (NLS) and Sweden (Lantmäteriet) publish free country-wide LiDAR (0.5 to 1 points per m²) as LAZ tiles, plus ready-made DEM grids. Norway (Kartverket, hoydedata.no) has similar data. Most modern maps are drawn on top of LiDAR anyway, so this will often be the most accurate option. The `las` crate reads LAS/LAZ, and `tiff` reads GeoTIFF DEMs.
2. **From the contours alone.** We work out relative heights from contour nesting, index contours, slope ticks, knolls, depressions and water, then fill the gaps between contour lines with a smooth surface (a Laplace or thin-plate spline solve). It's the biggest technical risk in the project.

**Decision:** contours first. Your maps aren't georeferenced and you don't have the LiDAR, so the game must work from the map alone. Contour interval defaults to 5 m, with an override on import for sprint maps drawn with 1 m contours. DEM import becomes an optional extra late in the roadmap.

## Engine

Decision: **Bevy**, pure Rust. Latest stable is 0.19.1 (September 2026). Releases come about every 4 to 5 months and each one breaks things.

Why it fits:

- You know some Rust, and I'll write most of the code. A code-first engine with no editor suits that: everything lives in text files I can read and change.
- Most of this game is custom work no engine gives you for free: map parsing, ISOM rendering, terrain from contours, the runnability model, course rules. That code is plain Rust and doesn't depend on Bevy.
- It runs on Vulkan through wgpu, which works well on Arch with an AMD card (Mesa RADV). Windows comes almost free later through DX12/Vulkan.
- It has the things we need for the look: a procedural atmosphere (0.16 and later, improved in 0.18), cascaded shadows, fog, automatic GPU instancing.

Risks and how we handle them:

- **Breaking upgrades.** We pin one Bevy version and only upgrade between phases, never in the middle of one.
- **No terrain or forest system built in.** The community crates (`bevy_terrain`, `bevy_mesh_terrain`) lag behind Bevy versions. Our terrain is a single heightfield of a few km², so a chunked mesh with distance LOD is enough, and we write it ourselves. Forests are the real work: instancing, LOD meshes, impostors (flat billboards) in the distance, and culling. Phase 6 is entirely about this.
- **Physics.** We probably don't need a physics engine for the runner. The ground is a heightfield, and obstacles (trees, boulders, cliffs, fences) are 2D shapes on the map plane. A custom character controller doing 2D collision plus height lookup is simpler and faster than `avian3d`. We'll revisit if we need it.

Godot with Rust bindings was the main alternative. It has a mature editor and renderer, but the editor-driven workflow is something you'd have to do by hand, and Rust there is a guest language. Unreal would give the best forest out of the box but means C++ and a heavy Linux toolchain.

## Arch notes

- Packages for building Bevy on Arch: `base-devel`, `pkgconf`, `alsa-lib`, `systemd-libs` (for libudev), `vulkan-radeon`, `vulkan-icd-loader`, `libxkbcommon`, `wayland`, plus `libx11`/`libxcursor`/`libxrandr`/`libxi` if you want X11 too.
- Since Rust 1.90, `x86_64-unknown-linux-gnu` links with `rust-lld` by default, so we don't need to set up `mold` for fast links. We can still try it if link times hurt.
- Bevy needs its `wayland` feature turned on for native Wayland. Without it, it runs through XWayland.

## Licensing (since we might sell it)

- Bevy, `omap`, `quick-xml`, `las`, `geo`: MIT or MIT/Apache. All fine for a commercial game.
- 3D assets: CC0 only (Poly Haven, Kenney, Quaternius) or things we make. No "non-commercial" packs.
- Maps: your own maps are yours. Any map we ship with the game needs written permission from whoever owns it, usually the club.

## Sources

- [Virtual-O, the most realistic orienteering simulator (World of O)](https://news.worldofo.com/2015/09/21/virtual-o-the-most-realistic-orienteering-simulator/)
- [Virtual-O: your only weapons are a map and a compass (World of O)](https://news.worldofo.com/2016/02/16/virtual-o-your-only-weapons-are-a-map-and-a-compass)
- [Orienteering Simulator on itch.io](https://miragedev.itch.io/orienteering-simulator)
- [omap crate docs](https://docs.rs/omap) / [omap-rs on GitHub](https://github.com/yvind/omap-rs)
- [Mapper XMLFileFormat API docs](https://www.openorienteering.org/api-docs/mapper/classOpenOrienteering_1_1XMLFileFormat.html)
- [ocad2geojson](https://github.com/perliedman/ocad2geojson)
- [panmap](https://github.com/kiwirm/panmap)
- [Purple Pen source](https://github.com/petergolde/PurplePen)
- [ISOM 2017-2 symbols on the IOF O-Map Wiki](https://omapwiki.orienteering.sport/symbols/406-vegetation-slow-running/)
- [NLS Finland open data](https://www.maanmittauslaitos.fi/en/node/10680)
- [Lantmäteriet Laser data Download, NH](https://lantmateriet.se/en/geodata/geodata-products/product-list/laser-data-download-nh)
- [Bevy news and release history](https://bevy.org/news/)
- [bevy_terrain development notes](https://github.com/kurtkuehnert/bevy_terrain/blob/main/docs/development.md)
- [CDLOD paper and source](https://github.com/fstrugar/CDLOD)

# contour

A first-person orienteering game for people who actually orienteer. Load your own OCAD map (or save one as .ocd from OpenOrienteering Mapper), bring your Purple Pen courses, and run them in a 3D world built from the map: hills from the contours, buildings, walls, stairs, forest and greens from the symbols.

`contour` is a working codename. The code is public to read but proprietary: it has no open-source licence.

Written in Rust on [Bevy](https://bevy.org) 0.19. Arch Linux first (Hyprland/Wayland, AMD), Windows later.

## Where it's at

Phases 0 to 7 of the [roadmap](docs/roadmap.md) are built and playable; Phase 8 (realistic art and sound) has started. Everything is still low-poly.

- **Maps:** OCAD 9 and newer, ISOM 2017-2 (bush) and ISSprOM 2019-2 (sprint), drawn the way OCAD prints them. Heights are solved from the contours, with top/bottom marks to fix any hill the solver gets backwards.
- **The world:** terrain, buildings, canopies, walls, fences, stairs that climb, raised garden beds for olive green, picnic tables, boundary tape, and a generated bush forest with solid trunks. Natural ground colours (or the map on the ground, for testing). Generated land beyond the map edge: forest round bush maps, a small town round sprint maps. Atmospheric haze.
- **Running:** your own pace, sprint, jump (over passable walls and fences), speed from the ground under your feet and the slope, out-of-bounds and uncrossable lines as DSQs, a world border at the map edge.
- **Map reading:** hold right mouse to raise the map, always set to north, with a thumb compass at your thumb and the control descriptions on your forearm (IOF 2018 symbols or text).
- **Race:** a 5 second start countdown, SIAC punching, floating control numbers near flags, splits with standing time, your route on the map afterwards, saved runs.
- **Menus:** run setup with course previews, pause, full-screen results, settings (pace, mouse, field of view, fullscreen, descriptions, map on the ground, end the race on a DSQ), fades between screens.
- **Course setter:** a Purple Pen-style editor: controls, courses, descriptions from a searchable symbol list, leg bends, boundaries, out-of-bounds areas, a map check for descriptions that don't match the map. Saves .ppen and exports IOF XML.
- **Map import screen:** contour interval, hill top and bottom marks, re-solve, saved to `map.contour.toml`.

## Try it

    # The game: opens the main menu.
    cargo run --release -p contour-game
    # Straight to a course, skipping the menu.
    cargo run --release -p contour-game -- maps/puit-de-laven/map.ocd --course "La paix et les enfers"
    # The old 2D map viewer.
    cargo run --release -p contour-game -- --viewer

On Windows (not tested yet), from the repo folder: `powershell -ExecutionPolicy Bypass -File scripts\windows-run.ps1` (add `-Map puit-de-laven` to go straight to a map, or `-Render` to just save a picture of the start as `screenshot.png` and open it). It says what to install if Rust is missing.

Run it from the repo root: the menu lists every `maps/*/map.ocd`. The first build compiles Bevy and takes several minutes.

**Controls:** WASD to run, mouse to look, Shift to sprint, Space to jump, hold right mouse for the map (wheel to hold it nearer or further), C for the compass on its own, R to restart, Esc to pause, F11 for fullscreen.

**Map tools** (`contour`, no Bevy):

    cargo run --release -p contour-cli -- info maps/puit-de-laven/map.ocd
    cargo run --release -p contour-cli -- render maps/puit-de-laven/map.ocd \
        --courses maps/puit-de-laven/courses.ppen --course "La paix et les enfers" -o course.png
    cargo run --release -p contour-cli -- terrain maps/puit-de-laven/map.ocd
    cargo run --release -p contour-cli -- forest maps/puit-de-laven/map.ocd
    cargo run --release -p contour-cli -- surroundings maps/puit-de-laven/map.ocd

## Building on Arch

    sudo pacman -S --needed base-devel rustup pkgconf alsa-lib systemd-libs \
        vulkan-radeon vulkan-icd-loader libxkbcommon wayland
    rustup default stable

The toolchain is pinned in `rust-toolchain.toml`.

## Checks

- `scripts/check.sh`: fmt, clippy and tests on every crate except the game. Seconds. Run before every commit.
- `scripts/smoke.sh`: plays the whole game headless (no window or GPU) through every screen and fails on any panic. Needs the full Bevy build. CI runs both on every push.

## Docs

- [docs/design.md](docs/design.md): decisions, world model, speed model, map reading, control descriptions, course rules
- [docs/roadmap.md](docs/roadmap.md): the phases, what's done and what's next
- [docs/isom-mapping.md](docs/isom-mapping.md): how each ISOM and ISSprOM symbol behaves in the game
- [docs/curating-maps.md](docs/curating-maps.md): hand-tuning one map's 3D world, and shipping it
- [docs/research.md](docs/research.md): other O-games, formats, terrain data, why Bevy
- [docs/open-questions.md](docs/open-questions.md)
- [CLAUDE.md](CLAUDE.md): working rules for the agents that build this

## Layout

    crates/
      contour-map/       map and course model, editing, official symbol lists
      contour-formats/   OCAD reader, Purple Pen and IOF XML read and write
      contour-terrain/   heights from contours, rasters, collision
      contour-rules/     speed model, race, start, flags, settings, replays
      contour-world/     3D geometry: buildings, stairs, forest, town, tape
      contour-render/    maps, courses and description sheets to images (tiny-skia)
      contour-game/      the Bevy game (the only crate that uses Bevy)
      contour-cli/       map tools (binary: contour)
    maps/                test maps you can share; your own go in maps/local-*/ (gitignored)
    assets/              models, textures, sounds
    crates/contour-game/assets/  what the game loads at run time (menu music)
    scripts/             check.sh, smoke.sh
    docs/                design, roadmap, research

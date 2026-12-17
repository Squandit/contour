# Handoff

Written 9 October 2026 at the end of a long session, for whoever picks the project up in a fresh chat. Read this, then CLAUDE.md, then `docs/roadmap.md`. The working rules (how the owner wants work run) live in CLAUDE.md; this file is the state of play and the history behind it.

## Where things stand right now

Updated 11 October 2026. Work is running again: the owner said "move onto whatever is next in the roadmap", gave free rein, and asked for an email when huge features are done.

- `next` has, on top of `90308cb`: the 5 s countdown, the gentler uphill (30% of the effort cost), the owner's menu music, control labels showing the code only and pinned to their flags (they were off by `UiScale`), and no finish in the first 10 s of a course. `main` gets fast-forwarded to `next` once CI is green on it.
- Phase 8 sound is with an agent on branch `sound`. Footsteps, wind and birds from CC0 recordings (Kenney, OpenGameArt; freesound and sonniss are blocked from the container), beeps made in code with the owner's SIAC rhythm (see design.md).
- The hourly routine "contour keep going (hourly)" is `trig_01WXRrUf1sqmrSzeordhbNxC`, bound to `session_01QEA9zETLKPuuAPCTB6uVDW`. In a new chat, create a fresh one bound to that chat (same prompt, quoted below) and delete this one.
- The cloud container needs `libwayland-dev libasound2-dev libudev-dev libxkbcommon-dev pkg-config` (apt) before game clippy will build; a fresh container doesn't have them.

The routine's prompt:

> Hourly keep-going check (owner's standing instruction in CLAUDE.md "Working while the owner is away"): check every contour agent and worktree. Any that died, failed, or show "stopped/cancelled by the user" without the owner saying why: commit its WIP on its branch and relaunch it on Sonnet from that branch. Merge finished work into next after check.sh + game clippy, and into main when a batch is ready to test. If nothing is running, start the next piece of the roadmap (Phase 8 sound, then the rest of Phase 8 art, then the HANDOFF backlog, then Phase 9 forest perfected, and so on). Email the owner ("[contour] ..." subject) when huge features are done or CI is red. Never sit idle.

### Remote branches

`STEP-5` (and the `KIMI-K3` it grew from) is a cheaper model's run at the backlog plus Phases 9 to 15 in one go, about 15 000 lines. The owner didn't like it and it was reviewed on 11 October 2026: only the 5 s countdown, the gentler uphill cost and the menu music (the owner's own track) were taken; everything else was dropped on the owner's word ("discard everything else"). Don't merge or cherry-pick from it. Reasons, in case the same ideas come up again: CI and `check.sh` were both red at its tip, every run opened with a 3 minute call-up you couldn't skip, the boundary tape was cut at every path instead of at crossing points (710), and most of the Phase 13 to 15 code (competitors, GPX, mistake estimates, route analysis) wasn't wired into the game, one file not even compiled.

Everything else is merged except `faster-heights-wip` (`62b1607`), a half-done rewrite of the contour height solver for speed. The owner stopped that agent and said they "couldn't care less" about it, so leave it unmerged unless they bring it up.

## What the game is today

Phases 0 to 7 of the roadmap are built. Phase 8 (realistic art and sound) has its first art step merged. README.md has the player-facing summary; this is the developer view.

- **Maps.** OCAD 9+ reader (`contour-formats`), ISOM 2017-2 and ISSprOM 2019-2 symbol lists in `contour-map/src/standard.rs`, drawn the way OCAD prints them (`contour-render`). An audit replaced every leftover ISOM 2000 number (broken ground 113/114, knolls and depressions, 708, 711, 411 sprint-only) with tests.
- **Heights.** Solved from contours in `contour-terrain`, interval from the import screen (the sprint test map is 1 m). Top and bottom marks fix hills the solver reads backwards. Saved to `maps/<name>/map.contour.toml`.
- **World** (`contour-world`, engine-free, then turned into Bevy meshes in `contour-game/src/world.rs`). Terrain, buildings with window bands, canopies, walls, metal grate fences everywhere, stairs that climb, olive green as raised garden beds, 531 man-made features as picnic tables, red and white boundary tape on uncrossable lines (thick purple course lines), passages through olive, a generated bush forest with solid trunks and four crown shapes per family, grass clumps baked near the camera, land beyond the map edge (forest round bush maps, a small town round sprint maps), and a world border at the edge.
- **Running** (`contour-rules`, `contour-terrain/air.rs`). Pace from the player's own setting, sprint, jump over passable walls and fences, speed from ground type and slope (paths and open ground are both 1.0, at the owner's call), DSQ for out of bounds with a 0.5 m margin (`DSQ_MARGIN_M` in `sim.rs`) because the camera has no body yet.
- **Map reading.** Hold right mouse to raise the map. It's always north-up, drifts part of the way with the runner (`FOLLOW_SHARE 0.5`, `FOLLOW_S 1.5` in `held_map.rs`) and swings around the grip when you turn. A Silva-style thumb compass sits fixed at the left thumb with its straight edge pointing where you face. Control descriptions sit on an arm that rises from the bottom of the screen with the map, in IOF 2018 symbols or text (a setting).
- **Race.** 5 s start countdown (`contour-rules/start.rs`), SIAC punching, control numbers floating over flags when you're near, splits with standing time, route on the map afterwards, saved runs, optional end-the-race-on-DSQ.
- **Menus.** Run setup with course previews and drone shots of a random map behind the menu (cutting every ~5 s), pause (stops `Time<Virtual>`), full-screen results, settings, fades between screens, F11 fullscreen. The owner said the menu style is fine for now but will likely change.
- **Course setter.** Purple Pen-style: controls, courses, descriptions picked from a searchable list of every symbol, leg bends, boundaries, out-of-bounds areas, a map check for descriptions that don't match the map. Saves .ppen, exports IOF XML.
- **Map import screen.** Contour interval, hill top and bottom marks, re-solve, saved to `map.contour.toml`.
- **Atmosphere.** Distance haze, `HAZE_VISIBILITY_M = 400` in `main.rs` (the owner asked for it foggier close in).
- **Tests.** `scripts/check.sh` for the engine-free crates, `scripts/smoke.sh` for a headless play-through of the whole game (`crates/contour-game/src/smoke.rs`).
- **Screenshots.** `CONTOUR_SCREENSHOT=out.png` saves the race start and quits. `scripts/shots.sh [outdir]` (env `CONTOUR_SHOTS=<dir>`, `crates/contour-game/src/shots.rs`) saves a gallery of both test maps, `<map>-<pose>.png` for the start, each ground layer, the feet, a boulder, a trunk and the forest, to compare texture work view by view. Needs a GPU.

## Backlog when work resumes

Roughly in the order I'd do them. Phase 8 is current.

1. **Phase 8 sound.** In progress (branch `sound`). Recorded CC0 footsteps by ground type, the SIAC beep in the owner's rhythm, start beeps (the `play_start_sound` hook in `race_ui.rs`), map rustle, ambience, volume settings. Sounds must be CC0 or made for the game.
2. **Rest of Phase 8 art.** Grass in the forest floor, wind, fading grass at the 40 m edge (grass currently pops in), lighting and post-processing, real models for 541 play equipment and 526 cairns, runner model.
3. **Wire `map.contour.toml` per-symbol overrides into the game.** The parser exists but the game passes an empty override map, so curation in that file has no effect in game yet. Then per-object overrides as described in `docs/curating-maps.md` section 4.
4. **Start procedure extras.** Start box on the ground, call-up at -3 min, start kite. The owner wants beeps here once sound exists.
5. **The "Resource does not exist" panic.** The owner hit it once after starting a run on Puit de Laven from the menu (Puit de Laven was the backdrop). Neither the owner nor another bot has been able to reproduce it since, so it's parked. Outside the smoke test, Bevy's error handler only warns (`main.rs`, `build_app`), so if it happens again it shows as a warning naming the system, not a crash. Ask the owner for that warning before digging.
6. **Smaller known issues:**
   - Tape has no gaps at crossing points.
   - Fences in the town beyond the edge are still the old style, not grate.
   - Control labels show through trees.
   - Column F dimensions in descriptions aren't read yet. Boulder heights should come from them later.
   - Font licence for text-mode descriptions needs checking before anything ships.
   - Frame rate has never been measured. Puit de Laven is about 11 M triangles, so Phase 9 (instancing, LODs, impostors) matters.
   - The sprint test map uses club symbol 501.100. Its 410 uses first-edition ISSprOM 2019 numbering, and the owner hasn't decided how to treat it.
   - The import screen can't flip a whole contour group yet.

Decisions I took that the owner might want to undo are all noted in `docs/design.md` and `docs/roadmap.md`. The ones they've already approved: fences are grate everywhere, 531 is always a picnic table, open ground runs at path speed, 418 is a small tree, the haze.

## History, briefly

The session ran from about Phase 2 to the start of Phase 8 over roughly a week. The pattern that worked: I (the lead, on Opus) wrote short briefs, ran Sonnet agents in worktrees on descriptively named branches, reviewed their diffs, ran checks, merged into `next`, fast-forwarded `main` when the owner wanted to test, and emailed them. Small fixes I did myself.

What went wrong and what we learned:

- **Agents died a lot** (rate limits, container restarts, the owner hitting stop by accident about 1 time in 20). Early deaths lost uncommitted work. Since then every brief says "commit early and often", and when an agent dies its work is pushed as `<branch>-wip` and a new agent continues from there.
- **The owner pulled `main` and features were missing** because they'd only been merged into `next`. When the owner says they're about to test, make sure `main` has everything they expect.
- **The game crashed at startup** on the owner's machine with "Bundle ... duplicate components": the fade overlay had `BackgroundColor` twice in one spawn. Clippy can't catch that. It led to the headless smoke test, which immediately found a second one (a duplicate `Node` in setter labels) and a grass system panic.
- **The smoke test broke when the start countdown landed**: the runner tried to walk before "Go". `wait_for_go()` in `smoke.rs` fixes that; any future change to the start needs the smoke test updated with it.
- **Description symbols were drawn from memory and looked off.** The owner was annoyed because the IOF spec is public. They were redrawn from the IOF 2018 PDF and Purple Pen's `symbols.xml`. That's where the "Research before guessing" rule in CLAUDE.md came from. Note: Purple Pen calls olive out-of-bounds 5.25, the spec calls it 5.23.
- **The map-follow feature** (compass sliding across the map to your position) was hated: terrible when zooming or rotating, and it gives away where you are. It was cut back to a partial drift of the map only, with the compass fixed at the thumb.
- **False clippy errors and a test failing only in the full run** were both stale build artefacts from deleted worktrees. `cargo clean -p <our crates>` fixed both (see CLAUDE.md).
- **Overnight, once, nothing happened** after the usage limit reset, and the owner was angry about it. That's why the standing "keep going" instruction and the hourly routine exist.

## Useful facts

- The owner's PC: Arch, Dusky (Hyprland, Wayland), AMD RX 9070, Ryzen 5 9600X. They run `cargo run --release -p contour-game` from the repo root.
- Their laptop is Windows. PowerShell scripts go in a .ps1 file run with `-File`, never inline commands with `$` variables.
- Email: the owner, subject starting "[contour]".
- Coordinates: ground metres = paper mm × k (k = scale / 1000). Bevy world is (x east, height, −y north). Heading is radians clockwise from north.
- The cloud container has 4 cores. A full Bevy release build takes ages here, so agents mostly run clippy on the game, and smoke runs in CI.

# Roadmap

Each phase ends with something you can run and judge. We don't start a phase until the one before it is done, and Bevy is only upgraded between phases.

Phases 1 to 4 together are the **first playable**: your own map, your own course, run it in first person, get a time.

## Next up (owner, 31 October 2026)

1. **Drone view to check the contours.** A camera you fly over the 3D terrain with the map's contour lines draped on the ground (and the option to show a coloured height map), so the owner can see straight away whether the generated landform matches the map: hills, reentrants, spurs, the contour interval. Reach it from the map import screen and from the pause menu. The Phase 2 free-fly camera (`viewer.rs`) is a start.
2. **Runner body and hands, second attempt.** The first textures pass (branch `runner-textures`, not merged) was rejected: "this is not better". Photo fabric on swept tubes can't look like a real runner: that takes a real character mesh with painted kit textures, lit like the world. Next attempt: a CC0 rigged human model with a painted O-kit (striped top, shorts or tights, O shoes) and lit arms, driven by the existing gait and arm maths.
   - Built on branch `runner-model` (31 October 2026): a CC0 character model with a painted kit, posed by `rig.rs` from `gait` and `arm`, fists when swinging and a light grip on the map, arms lit like the world. The owner tried it: "a bit better" but "kinda weird" and "why is he lwk ripped". Second pass (1 November): a lean MakeHuman (CC0) body in place of the superhero, the shoulder (`arm::shoulder`) moved to where a real one is so he no longer shrugs, the body going back under the eyes looking down so the chest barely shows, a pinker top with thin stripes and a text print. See design.md "The runner's body and arms". To look at: `scripts/shots.sh` (the `runner-*` views) and a run. Not seen on a GPU yet; how bright the arms are next to the world is the thing most likely to need a tweak.
   - Done 1 November: the running swing was cut (0.36 rad each way, elbow 1.15, elbows further out) so the forward fist stays in the lower outer part of the view looking down.


## Phase 0: Setup (this one)

Research, decisions, docs, and an empty Cargo workspace that builds on Arch.

- [x] Research other orienteering games, formats, terrain data, engine options
- [x] Answer the first round of design questions
- [x] Workspace with the six crates, toolchain pin, fmt/clippy config, CI on an Arch container
- [x] Test maps: your own sprint map and course, plus open bush and forest maps (see [maps/README.md](../maps/README.md))
- [x] Checked the OCAD 9 header, symbol and object index layout against the sprint map file with a throwaway script
- [x] You answer the first round of [open-questions.md](open-questions.md)
- [x] You correct the speed table (white forest 0.9, open land 0.95, rest as drafted)
- [x] You export the .omap test maps to .ocd in OOM (Puit de Laven done; the others when needed)

## Phase 1: Read and draw the map

Goal: open one of your maps and see it drawn correctly, with a course on top.

Status: done apart from polish. OCAD 9+ reader, Purple Pen and IOF XML import, renderer, CLI and the Bevy viewer all work; the viewer is tested on the owner's Arch machine. Left for later: text on the map, corner symbols on lines, and checking IOF XML against a real export.

- OCAD reader in `contour-formats` for versions 9, 10, 11, 12 and 2018+: header, colours, symbols (point, line, area, text), objects with Bézier curves flattened. Ported from Mapper's OCD importer and ocad2geojson, which read the same layouts.
- Map model in `contour-map`: symbols with their ISOM or ISSprOM code and sub-number, colours, objects, paper mm to ground metres. Unknown club symbols (like 541 play equipment) are kept and flagged, not dropped.
- Purple Pen .ppen import: controls, courses (stored as a linked list of course-controls), descriptions, leg bends and gaps, map exchanges, boundary and out-of-bounds specials. Coordinates are map mm, the same space as the OCAD file.
- IOF XML 3.0 course import.
- `contour-cli render` draws the map and course to a PNG.
- The same map drawn as a texture in a Bevy window you can pan and zoom.

Done when: the sprint test map and Puit de Laven, drawn by our renderer, look close enough to OOM's print that you'd race on them.

## Phase 2: Terrain from the map

Goal: fly over a 3D version of your map.

Status: mostly done. Contour solver with top/bottom marks, ground rasters, collision, terrain mesh and 3D buildings/walls/trees are merged, and the import screen exists for contour interval and top/bottom marks. Left: per-symbol and per-object overrides on the import screen, the LiDAR check at Puit de Laven, and level of detail for big bush maps.

- Contour solver as described in [design.md](design.md#heights-from-contours): nesting tree, up/down inference, smooth fill.
- Import screen for manual corrections: contour interval (default 5 m), flipping a wrongly guessed hill or hollow, and per-symbol overrides (speed, passable, DSQ, height). Saved next to the map in `map.contour.toml`. See [design.md](design.md#fixing-what-the-importer-gets-wrong).
  - Built (Phase 7 pulled it forward, "with top of hill markings"; compiled and clippy-clean, not yet run): main menu "Import / fix map" (`import.rs`). Pick a map, toggle between the map and a height picture (colour ramp, hillshade, contours on top; lines the solver couldn't place are red), contour interval stepper (1, 2, 2.5, 5, 10 m), Mark top / Mark bottom tools (click to place, click a mark to remove it, clicks snap to the solver's own faint T and B hints), Re-solve off the main thread with its time, Save to `map.contour.toml` (comments in an existing file are kept), and a question before leaving with unsaved changes.
  - Still to do on the screen: per-symbol overrides (speed, passable, DSQ, height), per-object overrides (see Curated maps), flipping a whole contour group by clicking it, and group offsets.
- Check the solver against real IGN LiDAR for the Puit de Laven area, so we know how far off it is.
- **Contour solver rework (owner, 12 October 2026: the solver "doesn't work like ever"; "I go down a hill and a river is a hill instead of a ditch").** Cause: neighbours are found by casting rays sideways from each line, and the solver assumes the slope keeps going the same way from one contour to the next, so two contours at the same height either side of a stream, a saddle or a ridge are forced a level apart and the mistake spreads through the group. Levels are also settled one pair at a time, never revisited, and separate groups don't relate to each other. Plan, in order (starting 12 October, after the owner's usage reset):
  1. A test harness that scores the solver: Puit de Laven against IGN LiDAR HD, and contours generated from real elevation data with the heights thrown away. Share of lines at the right level, and height error in metres.
  2. Neighbours from the regions between contours (a contour tree) instead of rays, so equal neighbours are allowed where they are; a global solve over whole-number levels instead of greedy spreading.
  3. More clues: index contours (level fixed mod 5), stream V shapes pointing upstream and streams as low ground, cliff and earth bank tags facing downhill, gullies running downhill, lakes and marshes low, reentrant and spur shapes, contour values and spot heights.
  4. A smoother fill (rounded tops, a dome inside every top contour, a dip in every hollow, streams running downhill).
  5. Better fixing tools: flip a group with one click, a heat map of conflicting clues, a choice between the solver's best answers.
  If that still isn't good enough, a small model next (the owner's idea): trained on the same generated maps, voting on each line's slope direction alongside the other clues, run with a pure Rust inference crate such as `tract` so it stays sellable.
- Chunked terrain mesh with simple distance LOD.
- Bake the map rasters: runnability, visibility, ground type, forbidden areas.
- Ground coloured by ground type, the map draped on the terrain as a debug view.
- Free-fly camera.

Done when: you fly over Puit de Laven and the hills, reentrants and spurs are where they should be.

## Phase 3: Runner

Goal: run around your map in first person.

Status: in progress (first-person runner, held map, compass and race being built together with Phase 4).

- First-person controller on the heightfield, 2D collision against features.
- Speed model: runnability, slope, base pace from a profile.
- Base pace setting (pace on a flat path) with a first-run prompt.
- Hold-to-read map with the reading penalty, always set to north and turning with you.
- Thumb compass on its own key, sitting on the map when both are up.
- Low-poly placeholders for trees, boulders, cliffs, fences, buildings. Tree density from the vegetation raster.
- Footstep sounds by ground type.

Done when: running through white forest, then green 2, then up a steep slope feels right to you, relative to each other.

## Phase 4: Course and race

Goal: the first playable.

- Controls placed in 3D from the course, flags and punch units.
- SIAC-style punching when you get close, order check, mispunch.
- DSQ for forbidden areas and uncrossable boundaries.
- Start, timing, finish.
- Results screen with splits.
- Start procedure (owner request): a proper start, not just "Go!". Call-up at -3 min into a start box, map handed out (face down until the start, or at -1 min where the event does that), and a big countdown (5 s, the owner's call; it was 10); the clock starts on the beep, the runner leaves through the start kite. Beeps for the last 5 seconds and the start come with Phase 8 sound.
  - Built (branch `race-polish`, compiled and clippy-clean, not yet run): the runner starts in a start box straight behind the start triangle (3.5 m back, or closer if something is in the way), facing the first control, and can look round but not walk. The countdown (`contour-rules` `start.rs`, engine-free, with tests) begins once the mouse is captured: 5 down to 1 in big orange numbers (it was 10, with only the last five orange), then a green "Go!" that fades. The held map shows the blank back of the paper until zero. At zero the race clock starts (`Race::start_at`, so the start time is the countdown's zero) and walking unlocks. Restart (R or the pause menu) repeats it. The countdown runs on game time, so pausing stops it. The beeps have marked hooks: `play_start_sound` in `race_ui.rs`, called for every number (with `emphasised` for the last five) and for zero.
  - Left for later: the call-up at -3 min, the map handed out at -1 min on events that do that, a start kite to leave through, a drawn start box on the ground, and the description holder staying hidden until the start (it shows with the map now).
- Man-made x features (531) are usually picnic tables (owner): build them as tables instead of placeholder boxes.
  - Built (branch `race-polish`, clippy-clean, not yet run): 531 is `Feature::PicnicTable`, and `World::picnic_tables` holds one instance per symbol, turned by its rotation. The model (`contour-world` `picnic_table.rs`): a top and two benches with an end frame each, 1.8 by 1.5 m, 0.75 m tall, seven boxes, long axis along the symbol's 0 degree direction. It blocks as a circle of 0.9 m radius (collision circles can't turn, so this covers the table's length; ISOM 2017-2 and ISSprOM 2019-2 both number it 531, "Prominent man-made feature - x") and keeps trees 1.2 m off. The 530 ring and the other markers are still grey boxes.
- Control labels: within about 15 m of a flag, its control code ("34") floats above it, fading in with distance. Owner request. Code only, no course number (owner's call, 11 October 2026; a control with no code shows its number instead). The labels also drifted off their flags as you ran up, because the screen position wasn't divided by `UiScale`; fixed the same day.
  - Built (branch `race-polish`, clippy-clean, not yet run): `control_labels.rs` in the game. UI text moved every frame to the flag's place on screen with the camera's `world_to_viewport`, so it faces the camera and stays one size. Fully there within 8 m, fading in to nothing at 15 m (`contour-rules` `flags.rs`: `label_opacity`, `control_labels`, with tests). A control visited twice shows "3/7". Controls on the event but not on your course show their code only. For that the game now draws those controls' flags too (they were not drawn before, though the race let you punch them). Labels show through trees and hills; only distance hides them.
- Control descriptions on an arm holder that comes up with the map (see [design.md](design.md#control-descriptions)).
- Replay recording at 10 Hz and route trace on the map after the run.

Done when: you run a full course on your own map and the result screen is believable.

## Phase 5: Menus

Moved up by the owner: the game needs a front end before the bigger content phases. Claude designs it and the owner critiques.

Status: built and played by the owner, who likes the layout but isn't sold on the printed-map style. Keep it for now; expect a restyle later (likely alongside the moving background and music). Look: off-white paper panels, black text, thin rules, the course purple as the only accent. Main menu (Run, Settings, Quit) over drone shots of the loaded map, cut every 5 s (high orbit, low glide along a path, push-in over a hill, pass over the start; with no map loaded yet, the last map run, else a random one, loads in the background for it); run setup (maps in `maps/*/map.ocd` plus the one on the command line, courses with length, climb and controls, a course preview, pace); loading screen (the map loads off the main thread); pause menu (Esc; the race clock stops while paused, owner's call); full-screen results; settings (mouse sensitivity, field of view, pace; saved in `~/.config/contour/profile.toml`). Key bindings and graphics settings are still to do.

- Main menu: pick a map, pick a course, set your pace (saved in your profile), go.
- Pause menu (Esc): resume, restart, settings, quit to menu.
- Full-screen results: splits, standing time per leg, and the route map, replacing the panel over the game.
- Settings: mouse sensitivity, field of view, key bindings, graphics basics.
- Later: a recorded run as the menu background. (Menu music is in, see Phase 8.)

## Phase 6: The forest, first pass

Goal: a playable bush forest from the map alone. Perfecting it comes after the art phase (Phase 9).

Status: the engine-free forest generator is written (`contour-world` `vegetation.rs`, `contour forest` in the CLI): trees and undergrowth from the vegetation symbols, in 64 m chunks. The game draws it on bush (ISOM) maps: the forest is built while loading with every control of the event kept clear (4 m), each chunk is baked into one tree mesh and one undergrowth mesh (`forest_mesh.rs`, vertex colours, one shared material), trees are hidden beyond 250 m and undergrowth beyond 80 m. Puit de Laven is about 1 760 entities and 5.3 million vertices (roughly 290 MB of vertex data). Not yet compiled or run on the owner's machine, so frame rate is unmeasured. Sprint maps get no forest yet.

- **Forest trunks are solid.** `contour-world` `trunks.rs` has `TrunkIndex`: conifers, broadleaves, young trees and fruit trees (about 315 000 trunks at Puit de Laven) in a 2 m grid, built while loading and kept on `Loaded::trunks` (about 16 ms and 8 MB; a query is about 0.1 microseconds). `sim.rs` runs it alongside `Obstacles`, so you slide round trunks. Not compiled into a running game yet. Undergrowth and vines are not solid; they only slow you through the ground speed raster. Still to do: slowing by the actual bushes nearby, if the raster turns out too coarse.

## Phase 7: Course setter in game

- Place controls on the map, build courses, legs and control descriptions. Modelled on Purple Pen's layout and workflow.
- **v1 is in** (main menu, "Course setter"): pick a map and a course file (or none), then the map large in the middle (drag to pan, wheel to zoom), the course list at the left, the course's description sheet and a control editor at the right. Tools: select and drag, add control, add start, add finish (a click beside a leg puts the control into that leg; a click on another course's control adds that one). Delete, reorder, remove from course, add and rename courses, code and description editing (column D and G from short lists, other boxes by typing the ref), undo and redo, Save to `courses-edited.ppen` beside the map (asks before replacing a file it didn't write), Export IOF XML, Run this course. The editing is in `contour-map` (`edit.rs`), the file writers in `contour-formats` (`ppen::write`, `iof::write`, `files.rs`).
- **v2 (branch `course-setter-v2`, compiled and clippy-clean but not yet run):**
  - Description boxes: clicking a box opens a list of every IOF 2018 symbol for that column (drawn symbol, number, English name), with a search field (number, name, words like "boulder" or "north"), arrows and Enter to pick, Esc to close. Directional symbols are listed once per direction. The list is `contour-map` `describe.rs`, from Purple Pen's symbol table; a ref not in it can still be typed whole. This replaced the click-through steppers.
  - Leg bends (drag a leg, drag a bend), uncrossable boundaries and out-of-bounds areas (Boundary and Out of bounds tools, drag corners, Delete), all saved the way Purple Pen saves them (`<leg><bends>`, `<special-object kind="boundary">` and `"out-of-bounds">`); a new one shows on all courses, like Purple Pen's, and can be narrowed to the course in view. Flagging and leg gaps follow a bend. Model: `contour-map` `shapes.rs`. Courses now show only the boundaries and areas that are on them; areas are hatched.
  - Control numbers can be dragged (stored as Purple Pen's `number-location`, a distance from the control).
  - A click on a row of the description sheet selects its control; the course list, the sheet and the picker scroll with the wheel.
  - The map is redrawn at the zoom in view on a background task (`setter_detail.rs`), laid over the whole-map picture.
  - After "Run this course" the results screen has "Back to setter" (the event, its undo history and the zoom are kept).
  - "Map check" under the course list: a column D feature with no symbol of its own kind within the control circle (`contour-map` `check.rs`, symbol numbers per standard from OpenOrienteering Mapper's ISOM 2017-2 and ISSprOM 2019-2 sets). Landforms the contours show, and vegetation areas, are not judged.
- **Left for later:** print areas, courses in parts, relay and score courses, column F sizes (the text of 9.x boxes) in the picker, per-course choice of where a boundary shows beyond "this course only", the running game still drawing every boundary whatever the course.
- Courses made in the setter now show in the run menu (owner bug, 12 October 2026: "they don't sync over to the run a course menu"). The setter saves to `courses-edited.ppen` (never over Purple Pen's own `courses.ppen`), but the menu only read `courses.ppen`. The catalog (`contour-formats` `catalog.rs`) now lists a map once for every Purple Pen file beside it, named after the file ("puit-de-laven: courses-edited"); each map is read once for all of them, and the import screen lists each map once.
- Kept from Purple Pen files since v1.5: control gaps, punch cards, description placement and custom symbol text (the `extras` in `Event`).
- The map import screen with top and bottom markings was built alongside this phase (see Phase 2).
- Description style per course: symbols, text, or both.
- Save and load our own course format, export IOF XML.
- Training course types: corridor, contour-only, window, line.

## Phase 8: Realistic art and sound

Moved up by the owner, straight after the course setter. Until here everything is low-poly. This phase replaces it with realistic assets, and adds sound.

- Realistic trees, undergrowth, rocks, buildings and ground textures (CC0 or made for the game).
- **Owner requests, 11 October 2026** (in the order they're being done):
  - Grass as real geometry, not a texture: "right now it's pixels and you can really tell". The clumps were a 64 px alpha-masked blade texture. With the grass agent (branch `grass-finish`), alongside the fade at the 40 m edge and the forest floor.
  - More realistic ground textures: grass, paving, gravel, sand, forest floor, rock. Was flat colour by ground type with noise (`natural_ground.rs`).
    - **Built (branch `ground-textures`, clippy-clean, never run on a GPU):** nine CC0 ambientCG surfaces (grass, rough grass, forest floor, undergrowth, marsh, sand, rock, path, paving; 13.0 MB, sources in `crates/contour-game/assets/textures/README.md`) with normal maps, water a plain glossy blue. With no shader: the terrain mesh is cut into one mesh per ground type (`contour-world` `ground_layers.rs` and `terrain_layers.rs`, tested), each with its own `StandardMaterial`. Borders blend through alpha-blended overlay meshes whose vertex alpha is the neighbouring type's weight (a blend about a metre either side). No visible tiling: vertex colour wanders in brightness at 40, 9 and 2.5 m, big natural layers get a second, larger, turned copy of the texture at 40 percent within 180 m, and every texture has mips and 16x anisotropy. The map-on-the-ground look is unchanged. Numbers, repeats and colours, and what it costs (Puit de Laven 541 502 to 1 324 685 vertices, 462 to 3 337 meshes), are in [design.md](design.md#ground-textures).
    - Decisions to look at: grass, forest floor, undergrowth and marsh are tinted to the colours the flat ground had (so grass blades and the land beyond the map's edge still match), not the photos' own colours; paving is lifted from the photo; the texture breakers (about two thirds of the extra vertices) are the first thing to drop if it is slow (`BREAK_VIEW_M` in `world.rs`, `break_up` in `ground_layers.rs`).
    - Left: look at it on a GPU (the bump direction may need `flip_normal_map_y`; the repeat sizes and the tints are guesses), the flat land beyond the map's edge against the textured ground, wind and wet patches, a texture for water.
    - **Photo ground pass (branch `ground-photo`, built and looked at on the owner's GPU):** new CC0 sets (mostly Poly Haven: red-brown leaf litter, brown earth path with stones, pale sandy gravel, lichen rock, mossy forest ground, wet mud; ambientCG lawn and asphalt) at 2K with normal, roughness, occlusion and height maps, 53 MB; photos keep their own colours (tints are a gentle correction); a small terrain shader (`ground.wgsl`) for anti-tiling (replaces the break pieces, half the ground triangles), per-pixel roughness and occlusion, and ragged height-and-noise borders (grass grows into paths in clumps, stones sit on top). Bump direction checked in the shots (right as it was). Details in [design.md](design.md#ground-textures). Still short of the goal: no parallax depth in the leaf litter, and the lighting is flat.
  - Better leaves and tree trunks: the crowns and trunks of Step 1 were low-poly vertex colour. Built on branch `better-trees` (Step 2 below, compiled and clippy-clean, not yet run on the owner's machine).
  - The runner's own body, seen when looking down. Built on branch `runner-body` (compiled and clippy-clean, never run on a GPU): legs in tights, gaiters and studded O shoes and the lower torso in an O-top, a stride that follows the real speed (still standing, walk, run, sprint, tucked in a jump), feet on the ground height under them. Details and numbers in [design.md](design.md#the-runners-body-and-arms).
  - A real arm holding the control descriptions, in place of the plain sleeve (`descriptions.rs`). Built on `runner-body`: a real left forearm and hand in the O-top sleeve with the holder strapped on its back with elastic, coming up with the map, and a matching right hand on the paper. Map, compass and holder positions are unchanged.
  - Moving arms (owner, 12 October 2026: "make there be moving runner arms if you look down too"). Built on `runner-body`: with the map down both arms swing with the legs (opposite arm to foot, elbows near a right angle running, bigger when sprinting, still at rest), staying at the edges of the view; with the map up they blend into the holding pose and back. Same sleeves and hands as the holder arm.
  - Breathing: "I do want breathing". A real CC0 recording, louder and faster with effort and sprinting, quiet standing still.
  - Runner body and arms, still to do: look at it on a real screen (proportions, how close the arms feel at the owner's field of view, whether the chest sits right when looking straight down), a head and shadow if wanted, the holder on the swinging arm, kit colours and a build or kit choice in settings, bushes brushing the legs. A tiled photo-fabric texture pass on the tube meshes (branch `runner-textures`, 31 October 2026) was rejected by the owner; the tubes were replaced by a CC0 character model on branch `runner-model` (see "Next up" at the top).
- **Step 1 built and merged (smoke-tested headless, not yet seen on the owner's machine):** all procedural, no asset files.
  - Trees at eye level (`contour-world` `forest_mesh.rs`): conifers and broadleaf trees have a five-sided trunk that tapers and bows, a crown lifted to at least 2.8 m (or half the tree), a few low branches (dead stubs on conifers, one or two limbs on broadleaf), four crown shapes each (layered spruce, slender fir, pine, broad spruce; clumped oak, spreading, tall oval, birch with pale bark), young trees three shapes and fruit trees two, bark and leaf brightness and hue varied per tree in the vertex colours. Puit de Laven went from 7.36 M to 9.36 M vertices (8.81 M to 11.09 M triangles; the young trees and bushes, the bulk, cost what they did).
  - Fences: every fence (sprint and bush, owner's call) is metal grate: posts every 2.5 m, top and bottom rail, a mesh panel textured with a wire grid made in code, alpha blended. The town beyond the map edge still draws its own fences.
  - Buildings: window bands on every floor with piers between, a dark foot and a darker edge under a darker roof, all vertex colour (`MeshData` can carry colours now).
  - Grass (`grass.rs` in both crates): real blade geometry, no texture. The owner said the old 64 px alpha-masked texture showed pixels up close, so a clump is now 4 to 14 thin tapered strips (two segments and a point, bent a little, darker at the root, lighter at the tip, each blade a little different in brightness), all in vertex colour on one plain opaque material. Open land and rough open land as before (rough about four times as dense and taller). Kept as instances in 16 m chunks and baked into meshes only within 40 m of the camera.
  - No pop-in at the edge: clumps shrink smoothly to nothing over the last 14 m of the 40 m (`GRASS_FADE_M`), and clumps farther than 14 m from the eye get 60 percent of their blades, beyond 26 m 40 percent as single triangles, wider to keep the cover. All of it depends on the camera, so a chunk is rebaked when the camera has moved 2 m since its last bake (max 12 chunks a frame, new chunks first; chunks nearer than 12 m all round are left alone). Change `GRASS_FADE_M`, `LOD_MID_M`, `REBAKE_M`, `BAKES_PER_FRAME`.
  - Forest floor (`floor_of`): first built as shade tufts, small ferns and flat moss and leaf-litter patches (<0.45 m). **Replaced (branch `forest-plants`, see below).** The flat patches looked like plastic discs and are gone.
  - Wind: not done. It needs a vertex shader (WGSL) or rebaking meshes every frame, and nothing in the cloud container can check a shader on a GPU. If wanted later, a small `Material` extension that sways vertices by height above the foot would do it.
- **Owner feedback on Step 2 (12 October 2026, from a render of the Puit de Laven start):** "that looks good, only problem is":
  - The leaves should be denser closer to the trunk: crowns are too even, the inner crown too open. **Done 16 October 2026** (branch `tree-crowns`, see design.md "Tree branches and crown density"): near crowns are packed toward the middle, with real limbs, twigs and leaf clusters on them (broadleaf) and bark branches plus fuller inner sprays (conifers).
  - Trunks shouldn't be perfectly tapered: today the radius shrinks in a straight line. Real trunks flare at the base, stay thick most of the way, then narrow into the crown, with bumps and uneven sections.
  - Trunks shouldn't shrink to nothing: the top should end at a sensible minimum width where the leader goes into the crown.
- **Step 2 built (branch `better-trees`, not yet seen on the owner's machine): textured trunks, real needles and leaves.**
  - Textures (CC0, listed with sources in `crates/contour-game/assets/textures/README.md`, about 6 MB): four 512 px bark tiles (spruce, pine, oak, birch), a 1600 x 1728 atlas of needle sprays and fuller branch cards (fir, pine), and a 2048 x 1024 atlas of leaf clusters of about 80 real leaves (oak, birch, beech, hazel; an open card and a dense card for each). Both foliage atlases are alpha cutouts at high resolution, so edges stay crisp close up. `scripts/prepare_tree_textures.py` builds them from the sources; `scripts/render_tree.py` and the `tree_dump` example draw one tree on the CPU for a look without a GPU.
  - Mips: Bevy makes none, so `tree_textures.rs` builds the chain, and for the cutouts it scales each level's alpha so the same share passes the 0.5 mask as at full size. Without that a far crown fades below the mask and vanishes.
  - Trunks: ten sides close up and five far away, bark wrapped a whole number of times round and up at 1.2 m a tile (a thin trunk shrinks the tile instead of stretching it), a root flare on tall trees, a bow, and per-tree brightness and warmth in the vertex colours. Conifers: spruce and fir bark, pine bark on pines; broadleaf: oak bark, pale birch bark with black marks on birches. Dead stubs and limbs are real tubes close up.
  - Conifer crowns: tiers of drooping, folded spray cards round the trunk (a tier about every metre close up, the lowest cards fuller branches), a leader on top, and the trunk shows between tiers. Broadleaf crowns: hundreds of small open leaf cards scattered through two or three ellipsoids per tree, dark inside and underneath and light on the rim and top (vertex colour; the texture's mean colour is divided out so a tree's colour is still its model colour times a per-tree tint).
  - Two levels of detail (`forest_mesh.rs`, `forest.rs`). Far (every chunk, built when the map loads): a tall tree is a textured trunk and about 20 crossed or folded cards, 100 to 120 triangles. Near (chunks within 55 m of the camera, baked on demand on the task pool, three at a time, like the grass; dropped past 75 m): the full detail above, about 700 to 1 800 triangles a tall tree. The two are built from the same per-tree numbers (shape, lean, colour, bark offset), so the swap changes detail and not the tree. The far pieces of a chunk are hidden three frames after its near pieces are on show. Young trees and bushes (the bulk) stay the old vertex-colour blob far away.
  - Crowded chunks: the young trees and bushes of one chunk share a budget of 160 000 triangles close up (cards thin out, never below a third), so a fight-forest chunk with 4 500 small plants doesn't cost a million triangles.
  - Puit de Laven (`contour forest maps/puit-de-laven/map.ocd`): far meshes went from 9.36 M vertices and 11.09 M triangles to 15.57 M vertices and 13.04 M triangles (+18 percent triangles; vertices rose more because cards are four vertices to two triangles and each vertex now carries a UV, so about 850 MB of vertex data and indices against about 510 MB before). Near chunks: an even sample has a mean of 138 000 triangles (max 283 000), the five busiest 354 000 (max 416 000), about 20 ms to bake (60 ms for the busiest), so 4 to 9 chunks are near at a time: about 1 to 3 million triangles on top.
  - Choices the owner may want to undo: foliage cards cast shadows (alpha masked, like trunks); the detailed ring is 55 m (`NEAR_M` in `forest.rs`); far young trees stay blobs; the PNGs are compiled into the game (`include_bytes!`) so the asset folder isn't needed for them.
  - Left: wind; seeing it on a real GPU (colours, density of crowns and the 55 m swap are only checked on a CPU render); the 850 MB of far vertex data is held in memory while a map loads and could be cut by packing colours and normals; birch leaves are lighter than the other broadleaves only through the texture; no autumn colours.
- Real grass: built as real blade geometry (see Step 1); the forest floor, rough open land and raised beds now have textured plants (bilberry, ferns, saplings, tufts; see "Undergrowth on the ground" below). The "Map on the ground" setting off texture the terrain by ground type (see the ground textures item above); the plants sit on top of that. Left: wind.
- **Undergrowth on the ground in all forest types (branch `forest-plants`, built, clippy-clean, looked at on the owner's GPU).** The owner's words: "undergrowth on the ground in all forest types", after seeing the flat green moss and leaf polygons ("plastic discs") and asking for a floor carpeted in knee-high bilberry shrubs with small leaves and dark berries, denser in the undergrowth areas, with gaps of dark earth, plus ferns and bilberry banks along paths.
  - Done: the flat patches are removed. Plants are alpha-cutout cards from a 2048 px CC0 atlas (`assets/textures/plants.png`, `scripts/prepare_plant_textures.py`, sources in the textures README: Poly Haven periwinkle, shrub 01, shrub 04, fern 02 and grass medium 02 scans cut up, with stems and berries drawn in): bilberry shrubs (the carpet), ferns, saplings, sedge tufts, and garden cover for raised beds. White forest is a patchy carpet with bare gaps; 406 to 410 each denser, 408 and 410 up to 0.8 to 0.9 m (was capped at 0.45 m, noted in design.md, **the owner may want to change that**); rough open land gets tufts, low shrubs, ferns and saplings among the tall grass; the olive raised-bed tops of sprint maps are planted. Same chunked camera-baked scheme, 40 m fade, and a 2.5 ms bake budget a frame. Plants are made per chunk when the camera comes near instead of stored (7.1 million at Puit de Laven would be 257 MB). Numbers in design.md ("Plants") and `docs/isom-mapping.md`.
  - Left: wind; shadows from plants (they only receive); bilberry banks along paths and bilberry that grows thicker under the 410 bush objects (the tree worker's bushes are a different system and are still dark blobs next to the plants); more variants per kind (4 bilberry sprigs); plants on the land beyond the map's edge; checking the cost on a weaker GPU than the RX 9070.
- Runner model and animations for competitors and multiplayer.
- **Lighting and post-processing pass (branch `lighting-pass`, compiled and clippy-clean, never run on a GPU).** Details and every number in [design.md](design.md#lighting-and-sky).
  - A warm sun from the south west, 42 degrees up, 55 000 lux, with shadows from three cascades over the nearest 150 m (was three to 220 m). New "Shadows" row in Settings, on by default, applies at once.
  - A sky behind everything, made in code (`contour-world` `sky.rs`, tested): pale horizon matching the haze, soft blue above, a glow round the sun, soft clouds. The menu's drone camera has it too.
  - Soft light in the shade: the sky and ground give light by direction (blue from above, dim bounce from below) through Bevy's `EnvironmentMapLight`, replacing the flat ambient.
  - Exposure EV 13.5 on the world cameras, TonyMcMapface tone map, colour at 94 percent.
  - Not done: ambient occlusion in dense forest (SSAO needs multisampling off), bloom (needs HDR, which would also need the held-map camera reworked), moving clouds, a time of day or weather setting, and a check of the horizon seam between sky and haze. Owner to critique: sun direction and height, how dark the shade is, the exposure, the cloud amount.
- The town beyond a sprint map's edge still draws its own old-style fences; make them grate too.
- More tree model variation (species, shapes, dead trees, stumps).
- Real models for the placeholder markers: play equipment (541), memorials and cairns (526). They're grey boxes for now. Man-made x features (531) are low-poly picnic tables already.

Sound (built on branch `sound`, compiled and clippy-clean, not yet heard; decisions in docs/design.md "Sound"):

- Done: footsteps by ground type (path, paving, grass, forest floor, undergrowth, rock, sand, marsh, water) from real CC0 recordings, one per stride so the cadence rises when sprinting, heavier landing from a jump, silent in the air.
- Done: the map rustling when it comes up and going down.
- Done: the SIAC beep on every punch in the owner's rhythm (tested), the countdown and start beeps, the finish beep. No flash yet.
- Done: ambience: wind loop (stronger on bush maps), birds now and then on bush maps, distant traffic on sprint maps. Rain later with weather.
- Done: Sound volume and Music volume on the settings page.
- Done (branch `breathing`, compiled by clippy only, not heard): the runner's breathing from a real CC0 recording (Owlish Media, 16 breaths cut apart). Silent standing still, comes in as you run, harder and faster when sprinting or climbing, settles over about 20 s after stopping, cut off by pause. Details and the numbers to tune are in design.md "Sound".
- Left: listen to the breathing and tune `BREATH_LEVEL` and the effort numbers in `breath.rs`. The SIAC pitch (2.6 kHz) is a guess. Listen to every surface and swap weak recordings (`scripts/prepare_sounds.py` has the cut list). A flash on the punch. Birds on the sprint maps with trees, and a different wind for each map.
- Menu music: done. The owner's own track, looped under every menu page (`music.rs`, `crates/contour-game/assets/music/`). Its source and licence still need recording before anything ships.
- All sounds CC0 or made for the game.

## Phase 9: The forest, perfected

Goal: with the real art in, a forest that looks and runs like the real thing, and stays above 60 fps.

- Density, species and undergrowth per ISOM class, tuned with the owner against real forests.
- Undergrowth that actually blocks view where the map says visibility is poor.
- Instanced rendering, mesh LODs, impostors in the distance, culling.
- Graphics presets.
- Frame time measurement built in, with a benchmark flythrough.

Done when: 60 fps at 1080p high on your PC in your densest map, and the owner says the greens feel right.

## Phase 10: Sprint, perfected

Partly done early, because the sprint test map needed it: buildings, canopies, walls, fences and the sprint speed and DSQ rules exist.

- 3D sprint world from ISSprOM symbols: stairs, paved surfaces and the rest of the set. See [design.md](design.md#sprint).
- Sprint speed table and DSQ rules, tuned by feel.
- The owner's sprint map (local only) as the test map.

## Phase 11: Light, weather, night


- Sun and moon from time, date and map location.
- Procedural sky and atmosphere, fog.
- Weather: rain, mist, wind in trees, wet ground.
- Night-O with a headlamp. Reflective control flags.

## Phase 12: Multiplayer

- Mass start, chase start, relay.
- LAN first, then online.

## Phase 13: Ghosts and route analysis

- Race against earlier runs.
- Route comparison: two traces on the map, time per leg, where time was lost.
- Time standing still per leg.
- Mistake estimates from the trace (slow, twisting movement in a small area near a control).
- Livelox-style analysis after a race: replay your route over the map leg by leg with a time slider, compare with other runs, see where time went.
- Import a real GPX track and compare it to a game run on the same map.

## Phase 14: Polish and Windows

- Multi-level areas: undercrofts, bridges over paths, multi-storey car parks and buildings with walkways, where a path runs over another. Needs more than one ground height per spot, so the height grid, collision and the map import all change. Long-term.
- Optional DEM import for georeferenced maps.
- Windows build and testing.
- Gamepad.
- Steam integration, if we go that way.

## Phase 15: Competitors

Other runners out in the terrain with you, run by the computer.

- Each competitor runs a real course from the event: some on yours, some on others. You can follow one and only find out at the next control that they're on a different course, like in a real race.
- Route choice and mistakes that feel human: different route choices, hesitation in tricky areas, the odd mistake.
- Pace spread from slow to elite.
- They show up in results and splits next to you.
- Builds on the ghost and replay work from Phase 13.

## Curated maps (ongoing)

Hand-tuned 3D versions of a few good maps, made with [curating-maps.md](curating-maps.md), and shipped with the game where the map owner agrees. Needs per-object overrides (building heights, wall and fence materials, stair direction, boulder sizes) built as maps call for them.

## Test maps

The repo is private, so commit test maps and courses straight into `maps/`. That's how I get them, since I work in a fresh cloud checkout each session. One catch: git keeps history forever, so if the repo ever goes public, we either strip `maps/` from history first or only ship maps whose owners said yes. See [maps/README.md](../maps/README.md).

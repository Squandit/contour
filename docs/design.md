# Design

Working codename: **contour**. We pick a real name before anything is public.

## Decisions so far

| Topic | Decision |
|---|---|
| Realism | Full sim. Real ISOM maps and IOF rules. Map reading is the game. |
| Map format | OCAD (.ocd) only, version 9 and newer. OOM saves .ocd, so one reader covers both programs. |
| Courses | Purple Pen (.ppen) and IOF XML 3.0 import, plus an in-game course setter later. |
| Heights | From contours. Assume no georeferencing and no LiDAR. Contour interval defaults to 5 m with an override on the import screen. |
| Map types | Bush/forest (ISOM 2017-2) first. Sprint (ISSprOM 2019-2) after, one thing at a time. |
| Engine | Bevy, pure Rust, one pinned version per phase. |
| Platform | Arch Linux first: Dusky (Hyprland, Wayland), AMD GPU, Vulkan. Windows later. |
| Camera | First person. |
| Map reading | Hold a key to raise the map. You keep moving, but slower, and the map covers part of your view. The map is always set to north. |
| Compass | Thumb compass with its own key to raise and lower it. |
| Punching | SIAC style: automatic when you get close to the control. |
| Base pace | Player setting, given as your pace on a flat path. |
| Input | Keyboard and mouse first. Gamepad later. |
| Art | Low-poly for everything until the art phase (Phase 8), then realistic assets. |
| Multiplayer | Later phase. The core is built so ghosts, replays and netcode can slot in. |
| Goal | Might be sold on Steam one day, so every asset and dependency has to allow that. Repo stays private, no open-source licence. |
| Realism judge | You. You run at national level and draw your own maps, so your maps are the test set and your feel for the terrain is the bar. |

## The core loop

Load a map and a course. Stand in the start box behind the triangle, map face down, through a 5 second countdown (10 felt too long, owner's call); the clock starts at zero. Read the map, pick a route, run it, find the flag, punch, and do that again until the finish. Get your time, splits and a replay of your route drawn on the map.

Everything else (weather, night, multiplayer, story) hangs off that loop. The first phases do nothing but make that loop feel right.

## Map is the truth

The imported map decides what's in the world. If the map shows a boulder, there's a boulder. If it shows green 2, the forest is thick there and you're slow. The 3D world is generated from the map; it's never authored by hand.

This means the world is only as good as the map, which is exactly how the real sport works. A runner should be able to trust the map the same way they trust a good real one. Where we add randomness (exact tree positions, rock shapes), it's seeded from the map so the same map always builds the same world.

## World model

The game world is a 2D map plane plus a height function. That's the key choice that keeps everything simple and fast.

- **Map plane.** Ground coordinates in metres, derived from paper mm × map scale. North is up (magnetic north from the map's grid; we track declination for the compass).
- **Height.** A heightfield sampled on a regular grid (target 1 m, maybe 0.5 m for sprint), built from the contours. The contour interval is 5 m unless the import screen says otherwise; sprint maps often use 1 m or 2.5 m. A DEM can be dropped in later as an optional upgrade, but nothing depends on one.
- **Rasters.** On load we bake the map's areas into grids that are cheap to sample at runtime: runnability (speed factor), visibility (how dense the undergrowth is), ground type (for textures and footstep sounds), and forbidden areas. Speed comes only from the ground under your feet: walls, fences and buildings never write a speed (collision keeps you out of them), so a 2 m passage between two buildings runs at the paving speed.
- **Features.** Point and line symbols become placed objects (boulders, knolls, pits, fences, cliffs, buildings) with 2D collision shapes where they block you.

**Beyond the edge.** The height grid ends at the map's edge, and the runner is held in by an invisible wall, but the eye sees past it. The land out to 1.2 km is made up (`contour-world` surroundings): ground rings that get coarser with distance and join the terrain mesh without cracks, heights that carry the edge on into gentle noise (a few metres on sprint maps, about a third of the map's relief on bush maps), natural colours, and trees thinned with distance (white forest on bush maps). It's seeded from the map name, so it never changes, and nothing in it is on the map.

**A town beyond a sprint map** (`contour-world` `town.rs`, `town_map.rs`; compiled and clippy-clean, not yet run in the game). On sprint maps the land beyond the edge is a made-up town instead of open grass, so the world reads as going on. An 11.6 m ring road (pavement, road, pavement) runs round the height grid and nothing else comes within 15 m of the edge. Streets run in a grid turned to the dominant direction of the map's own buildings, paved areas and paths (read from the 521, 501 and 505 to 507 symbols, weighted to those near the edge; a map square to the page stays square), 72 to 128 m apart, every fifth or so a wider tree-lined main street. Roads and paths of the map that meet its edge (a paved area touching it, or a path line crossing or stopping at it) carry on outward as streets until they meet the grid. Blocks are houses (a ring of lots, 1 to 2 storeys, gable, hip or flat roofs, wings, front fences and hedges, garden trees), terraces, flats (3 to 5 storeys as a perimeter or slabs, more likely further out), a school or shop with a car park, or a park. Detail falls with distance from the edge: windows, fences and rooftop boxes within 200 m, every building to 620 m, and beyond that a block is four rows of boxes. Everything is merged to one mesh per 128 m chunk and layer (roads, buildings, detail), with the game hiding chunks beyond 1100 m (320 m for detail), and the street, garden and park trees join the surroundings' forest. No collision. Bush maps keep their forest. It is all invented: heights, colours and layout come from the map name's seed. The `contour surroundings` command prints the counts and draws the town from above (`--png`) or from a runner's eyes (`--eye`).

The runner moves in 2D, with height looked up from the heightfield and speed scaled by slope and the runnability raster. Collision is 2D against feature shapes. No physics engine needed.

**Grass and forest floor** (`contour-world` `grass.rs` and `plants.rs`, `contour-game` `grass.rs` and `plant_textures.rs`; built and looked at on the owner's GPU). Meadow grass is still real blades in vertex colour (the owner could see the pixels of the old blade texture). Everything else on the ground is now a **plant** (see "Plants" below): cards with CC0 leaf pictures, replacing the flat green moss and leaf polygons, which looked like plastic discs and are gone. Cover is 16 m chunks, baked into one mesh per chunk within 40 m of the camera. The edge fades by shrinking the plants to nothing over the last 14 m, and the far band gets fewer cards, so there is no pop-in. Chunks are rebaked as the camera moves (every 2 m, at most 12 a frame and at most about 2.5 ms of a frame, so thick forest keeps up). Decided without asking: plants have no collision and no wind (needs a shader). **The old cap of 0.45 m (knee height) on the forest floor is lifted for the greens**: 408 and 410 now grow shrubs to 0.8 to 0.9 m and saplings to about a metre, 409 and the "good visibility" greens stay lower, and white forest stays under 0.65 m. The owner asked for "dense and taller" in the difficult forest and said 0.6 to 0.8 m is fine; change the shrub height ranges in `floor_of` if it is too much.

**Plants** (`contour-world` `plants.rs`, atlas `contour-game/assets/textures/plants.png`, made by `scripts/prepare_plant_textures.py`). The goal was a real forest floor: knee-high bilberry carpeting the ground with gaps of dark earth, ferns, and the odd sapling. Nobody sells a scanned bilberry, so the sprigs are built from CC0 scans: the script cuts single leaves out of Poly Haven's periwinkle, shrub and fern sheets, grades them to a fresh bilberry green, sets them along drawn stems (alternate leaves on side shoots) and paints dark blue berries (a bloom and a highlight) on some. The atlas is 2048 by 2048 RGBA (2.2 MB): four bilberry sprigs (two with berries), two sapling sprigs, two garden sprigs (one with periwinkle flowers, for raised beds), four green and two dry tufts of scanned blades, five fern fronds, and a solid white block that the vertex-coloured meadow blades sample, so a chunk is still one mesh and one draw. A **bilberry shrub** is 6 arched cards (3 far away) that radiate from the foot, each 3 rows so it bends twice; a **sapling** is 4 crossed upright cards; **garden cover** 5 low wide arched cards; a **tuft** 3 crossed cards; a **fern** 6 fronds (ribbons that rise and arch over). Colour in the vertices multiplies the atlas: darker at the root (a cheap occlusion), a little different from plant to plant, a touch of yellow for dry. Normals point mostly up and the same on both faces, so a card is lit like the ground. The material is alpha-masked (cutoff 0.5) and double-sided (no culling); the atlas's mips keep the alpha coverage like the tree foliage does (`tree_textures.rs`, shared `mipmapped`), so far plants do not thin out. They do not cast shadows (they do get them).

How much and what, per forest class, and rough open land and raised beds: see `docs/isom-mapping.md` ("Forest floor and grass in 3D"). White forest is a patchy carpet (2 plants a m2 at the average, with bare leaf-litter gaps from a faster noise field, about 40 percent of the ground), each green denser and, from 408, taller; 410 is 6 a m2 and a wall of shrubs and saplings. Rough open land is still mostly tall meadow grass with tufts, low shrubs, ferns and saplings among it. **Raised beds**: the olive green tops of sprint maps (`raised_bed_tops` of the world: a flat mulch mesh) are planted by `plant_beds` with garden ground cover, low shrubs, tufts and ferns, 3 a m2 on the bed's top, thinned by a patchy field so there is mulch between.

**Plants are made when the camera comes near, not stored.** A plant is a pure function of the map, the seed and its chunk, so `build_grass` makes every chunk once at load only to find where the plants are (a box per chunk) and how many there are of each kind, then drops them; the game calls `Grass::chunk` for the few chunks within 40 m (about 0.1 ms each) and keeps them while the camera stays. Puit de Laven has 7.1 million plants now (it had 0.9 million, held as 40 MB); stored they would be 257 MB. Only the beds' plants (a few thousand) are kept. Load takes 0.25 s on 12 threads (it was 0.05 s).

Cost (Puit de Laven, `contour forest --flat`, 410 camera spots over the grassy ground, chunks within 40 m): triangles in view mean 134 000, worst 486 000 (before: 12 000 mean, 21 000 worst, all of it grass and the old floor); 189 000 vertices on average. Shrubs are 61 percent of that. One chunk is made in about 0.10 ms and baked in about 0.09 ms on average (thick forest chunks cost several times that). In the game the gallery (`scripts/shots.sh`) holds the 60 Hz vsync on the RX 9070 in every view, the thickest forest ones included (worst frame 18 ms of 16.7; it prints the frame times of each pose). Open to change if it is slow on a weaker GPU: `BED_PER_M2`, the `per_m2` of each class in `floor_of`, the card counts in `plants.rs`.

## Heights from contours

Orienteering contours don't carry height values, so we work them out. The plan:

1. **Collect** contours (101), index contours (102) and form lines (103, worth half an interval). Close open contours along the map edge.
2. **Nest** them. Closed contours form a tree: each one sits inside another or inside the map edge. Neighbours in the tree are exactly one interval apart.
3. **Pick up or down** for each step. The clues: slope ticks (101.1, 103.1) point downhill, index contours fall every 5th line, depression symbols (111 small depression, 112 pit, 203 rocky pit) and water (301, 302) are low, knolls (109, 110) are high, and contour values (102.1) or spot heights (603) give absolute anchors. Where the clues run out, guess, and let the import screen flip a hill into a hollow with one click.
4. **Fill** the space between lines. Burn the contours into the height grid at their levels and solve for the smoothest surface that passes through them (a Laplace or biharmonic solve). That gives rounded spurs and reentrants instead of terraces.
5. **Detail.** Add point features (knolls, pits) as local bumps and dips, earth banks as steps, and noise where the map shows broken ground.

The interval is 5 m by default and set on the import screen when it's different. The Puit de Laven test map was drawn from open LiDAR, so we can download the real ground for that area and measure how far off this method is.

## Fixing what the importer gets wrong

The importer guesses a lot: which standard the map follows, what a club's own symbols mean (541 play equipment, 544 pole), the contour interval, which way each slope goes, how tall a building or wall is. It'll be wrong sometimes, so the map import screen lets you correct anything by hand:

- Contour interval, and flipping any hill or hollow the solver got backwards.
- What each symbol does in the game: runnable speed, passable or blocking, DSQ or not, height. Defaults come from [isom-mapping.md](isom-mapping.md); you override per symbol, including club sub-symbols.
- Per-object fixes for one-offs, like a single wall that's actually climbable, or a stairway that goes the other way or climbs further.

Corrections are saved in a small file next to the map (`map.ocd` gets `map.contour.toml`), never written into the .ocd itself. Re-importing an updated map keeps your corrections, and you can share the file with the map.

## Sprint

**Bush comes first; sprint follows once bush works.** Sprint maps (ISSprOM 2019-2) are a different world to build:

- Buildings (521) are extruded from their outlines. Canopies (522) are roofs on posts you can run under.
- Walls and fences are extruded lines. Passable ones (513, 516) are 0.5 m high: they stop you on foot but you can jump over them (Space). Impassable ones (515, 518) and buildings block you at any height, and crossing them is a DSQ.
- Stairways (532) become steps that really climb. Contours smooth away the step a stairway climbs, so the importer puts it back: it decides which end is up (the solved ground, else a building at one end, else a flight it joins at a landing, else a guess), gives it a rise from its length (0.17 m risers on 0.30 m treads, at most one 1 m interval unless the ground climbs more), and levels that ramp into the height grid. A bent or curved stairway line becomes a flight per straight piece, and a stairway drawn as an area runs along its long axis. Treads the grid would bury are raised so every step shows. Stairs are taken at a fixed pace, 0.75 of flat going up and 0.85 going down, whatever the ramp's gradient (the slope curve is not used on them). Paved areas (501) are flat hard ground with a fast pace.
- Out-of-bounds areas (520) are a DSQ on entry, same as the forest rules. Olive green is drawn in colour priority like everything else: a paved area, footpath or stairway the map draws above the olive is a way through it (it is cut out of the DSQ area and the raised bed), while one drawn under the olive stays out of bounds.
- Multi-level structures and undercrofts (the sprint test map has both) come later.

The sprint test map still gets used from Phase 1, because it's our only OCAD 9 file and the map renderer should draw sprint symbols correctly anyway. Only the 3D sprint world waits.

ISOM and ISSprOM reuse symbol numbers with different meanings, so every map is tagged with its standard on import. The .ppen says which (`standards map="Spr2019"` or `"2017"`), and the scale is a strong hint (1:4000 and below is almost always sprint).

## Running speed model

A starting point to tune against your feel:

    speed = base_pace × runnability(ground) × slope_factor(gradient) × reading_penalty × fatigue

- `runnability` comes from the ISOM vegetation and ground classes. ISOM itself gives ranges: 406/407 "slow running" is 60 to 80%, 408/409 "walk" is 20 to 60%, 410 "fight" is under 20%. See [isom-mapping.md](isom-mapping.md).
- `slope_factor` is asymmetric. Uphill takes only 30% of the full running effort cost (`UPHILL_COST_SHARE` in `speed.rs`; the owner's call after the first play tests, since the whole cost made every hill crawl). That gives 0.94 of flat speed at 5% up, 0.89 at 10%, 0.82 at 20% and 0.73 at 50%. Downhill is fastest at 5% down, back to flat speed at 10% down, then slower, in the style of Tobler's hiking function scaled for running.
- `reading_penalty` applies while the map is raised: 80% speed (owner's call after the first test; 60% felt too slow).
- `sprint`: holding Shift runs at 135%, but you can't read the map while sprinting.
- `jump`: Space, 3.5 m/s up under 9.81 m/s² of gravity (about 0.6 m high, a third of a second above 0.5 m). One jump at a time, no double jumps. Walking off a step or ledge falls instead of snapping down. Only the feet leave the ground: DSQ rules stay on the map plane.
- `stairs`: 0.75 of flat pace going up, 0.85 going down, fixed. The ramp a flight is levelled into is as steep as the steps (57% for 0.17 m risers on 0.30 m treads), so the slope curve would crawl; on stairs only the direction of the gradient is used.
- `fatigue` is off in the first playable. Maybe later.

**Base pace** is your pace on a flat path, set in the player profile. The first-run screen asks you to pick your own and gives examples: about 4:00/km for quick runners, 5:15/km for steadier ones. Every runnability factor is relative to that flat-path pace, so white forest sits below 1.0. Until the first-run screen exists, the default is 4:00/km (5:00 felt far too slow in first person). Set your own in the run setup or Settings screen (5 s steps) or with `--pace M:SS`; it is saved in `~/.config/contour/profile.toml` for next time, along with mouse sensitivity, field of view, the map run last (the menu flies over it on the next start) and "Map on the ground" (off by default: the terrain wears photo textures by ground type, see [Ground textures](#ground-textures); on draws the map itself on the terrain). The runner is stopped at an invisible wall a metre inside the bounding box of what the map draws.

## Map reading

Hold a key (right mouse button by default) to raise the map. It comes up from the bottom of the screen and covers maybe half of it. You keep running at a penalty.

The map is always set to north. When you turn, the map turns on screen with you, so the direction you're facing is always up the page and north on the map always points at real north in the world. That's how a good runner holds a map, so the game does it for you instead of making it a control to fiddle with.

**Compass.** A thumb compass, raised and lowered with its own key (C by default). The needle points to magnetic north from the map's north lines. When the map is up too, the compass sits on it at your thumb, like in real life.

Later: thumbing (a marker for where you think you are), folding, and map zoom with a different key.

There is no "you are here" dot, ever. No minimap.

## Course and rules

- Controls are flags with a stand and punch unit, placed at the map position of the control circle centre. The feature in the control description decides how it sits (e.g. "south side of boulder").
- The course file puts the control circle on the feature, so a flag is moved to the nearest spot a runner can stand beside it: at least 0.6 m outside every out-of-bounds area, and not inside a tree, boulder, wall or building. It is never moved across an uncrossable line, and the race punches it where it stands. Each move is logged ("control 58 moved 0.8 m out of out-of-bounds"); when the description names a side ("south side"), a flag that has to leave a tree goes to that side.
- Out-of-bounds areas forgive brushing the edge: the runner's centre must be 0.5 m inside before it's a DSQ, until there's a body model to judge with.
- Uncrossable boundaries the course setter draws (thick purple lines) are red and white tape on posts in the world.
- Punching is SIAC style: get within about a metre of the unit and it punches, with a beep and a flash. No key press.
- Controls must be punched in order. Wrong control: logged, doesn't count. Missing control: mispunch at the finish.
- Entering 520 (area that shall not be entered), 709 (out of bounds) or crossing 708 (out-of-bounds boundary) disqualifies you. Crossing 515/518 impassable walls and fences is blocked by collision.
- Timing starts at the zero of the start countdown (the runner waits in a start box behind the triangle) and stops at the finish line. The finish can't be reached in the first 10 s of the clock (`RaceConfig::finish_lockout_s`, the owner's rule), so a finish beside the start, 0.65 m away on Puit de Laven, doesn't end the run as it begins.
- Control descriptions are chosen per course (symbols, text, or both), the same choice Purple Pen gives. The in-game course setter (Phase 7) should look and work like Purple Pen, since that's what course setters already know.
- Results: total time and splits come first. Later, from the replay data: time spent standing still per leg, and estimated mistakes. A mistake guess could be "slow speed and lots of turning in a small area near the control", like circling in a boulder field. Long-term, nice-to-have.

## Control descriptions

Decided with the owner (no code yet):

- Descriptions come from the course file. Purple Pen files already carry every box (columns C to H, e.g. D "5.9", G "11.1S"); both test events use the IOF 2018 description standard. 2024 symbols aren't needed yet.
- Drawn by us as vector symbols from the IOF specification, through the same renderer as the map, so they stay sharp at any zoom. Text descriptions need a proper proportional font (licence to check).
- Shown on a description holder on the runner's left forearm, which comes up together with the map. No separate key. The held map moves further right to make room.
- Symbols or text: the course file sets the default, and the player can override it in settings.
- The world follows the descriptions. Map symbols don't carry accurate sizes (a boulder is a boulder whether it's 1 m or 2 m), so a control described as "boulder, 1.5 m high" gets a 1.5 m boulder, a "north side" flag goes on the north side, and so on. Column C ("which of similar") and D (the feature) should also decide what the flag stands on.
- Later, with the course setter: warn when a description doesn't match the map (a "boulder" control with no boulder under the circle).

Version 1 (built, not yet play-tested):

- `contour-render` draws the sheet (header, rows A to H, the special-instruction and finish lines) to a pixmap: symbols, text or both, optionally in several columns of rows. Symbols are our own line drawings, redrawn against the pictograms of the IOF International Specification for Control Descriptions 2018 (proportions, stroke weight, dot size, arrow heads, the column G marks and the whole-line symbols across the eight boxes); anything not drawn shows its code. `cargo run -p contour-render --example description_symbols -- chart.png` draws every symbol in the order of the specification, each labelled with its spec number, plus the whole-line symbols in `chart.png.lines.png`, for checking against the PDF.
- Which ref means what: Purple Pen stores the IOF 2004 numbers, even for the 2018 standard (its `symbols.xml` says it "uses the 2004 ids only"), so lookups use those and `refs.rs` maps each to the 2018 number. Where they differ: 5.23, 5.24 and 5.25 are the 2018 spec's 5.21 canopy (Purple Pen calls it "building pass-through"), 5.22 stairway and 5.23 out of bounds area (a flower bed; olive green on a sprint map); the bend is 11.7 (2018: 11.1, in column F); column G is 11.1 to 11.15 (2018: 12.1 to 12.14, without the 11.7 bend); column H 12.1, 12.2 and 12.4 (2018: 13.1 to 13.3; the 2004 radio or TV control 12.3 is gone); the whole-line symbols are 13.1 to 13.5 (2018: 15.1 to 15.5), 13.6 (2018: 14.1, the distance from the timed start to the start triangle, which Purple Pen draws for a map issue point) and 14.1 to 14.3 (2018: 16.1 to 16.3, the finish). Sources: Purple Pen's `symbols.xml` (github.com/petergolde/PurplePen, `src/PurplePenCore`) for the numbers and names, the 2018 PDF for the pictograms and wording. Purple Pen's newer 5.26 (railway), 13.5control and 15.6 (map flip) are not in the 2018 PDF and show their code.
- Text uses a small built-in stroke font, capitals only (the unit after a distance is a lowercase m, as in the specification). A proper proportional font is still to do (licence to check, so none is bundled).
- Not read yet: dimension numbers (column F, "1.5 m high") and the taped-route distances of the 13.1, 13.2 and 13.5 lines; the map issue and finish lines get their distances from the course.
- The game shows the sheet on a holder at the left of the view, with the map moved right to make room. The holder is a clear-plastic board strapped to the back of the runner's real left forearm (see "The runner's body and arms" below), which rises from the bottom left of the screen with the map and swings with the stride when the map is down. The settings page has Descriptions: course default, symbols or text, applied from the next start.

## The runner's body and arms

The maths is in `contour-world` (`gait.rs`, `arm.rs`, `body.rs`, `xform.rs`) with tests, unchanged from the first version (branch `runner-body`). What is drawn changed on 31 October 2026 (branch `runner-model`): the generated swept tubes were replaced by a real character model, after the owner rejected photo fabric on the tubes ("this is not better"; see "Next up" in the roadmap). `contour-world` `rig.rs` poses the model from the maths; the Bevy side (`runner_body.rs`, `runner_arms.rs`, `descriptions.rs`) skins and places it. Compiled and clippy-clean; the pictures came from a software renderer (see "Checking it by eye"), not a GPU.

- **Stride** (`gait.rs`). A cycle wound forward by the distance run, so the legs turn exactly as fast as the runner travels: one step is `0.30 + 0.26 * speed` metres, the same formula the footstep sounds use (a test keeps them equal), so the cadence you see is the cadence you hear. Standing, the feet are side by side under the hips. Walking, running and sprinting blend by speed (walk to run around 1.6 to 3.4 m/s, run to sprint around 5.2 to 7.6): shorter time on the ground (62, 32, 22 percent of the cycle), a higher heel kick (7, 22, 30 cm), a forward lean (0, 3.4, 9 degrees), a crouch and a bob (a small rise at mid-stance walking, a dip running). A foot on the ground moves back exactly as fast as the body goes forward, so it never skates (tested). Each leg is solved with two bones (thigh and shin 0.44 m) so the foot reaches its spot; the knee only bends forward. Feet are set on the terrain height under them (and tilted to its slope), and the hips sink when a foot is on ground lower than the legs reach. In a jump or fall the legs tuck up and come back on landing. Walking backwards or sideways runs the cycle on the line of travel.
- **The model** (`crates/contour-game/assets/models/`, source and licence in the README there). Made from **MakeHuman**'s CC0 assets (base mesh, targets, default skeleton and weights) by `scripts/prepare_runner_model.py`, which adds the targets itself (no MakeHuman code): a young man, average muscle, low weight, narrower shoulders, a flatter chest, less V-shape, slimmer upper arms. A lean runner. MakeHuman's 163-bone skeleton is folded into 65 joints with the names `rig.rs` uses. The model is scaled so its eyes are where the gait has them (0.77 m above the hip joints; they then sit 0.147 m ahead of them, against the gait's 0.15), bones stretched to the maths' lengths (thigh and shin 0.44 m, upper arm 0.29, forearm 0.27, ankle 0.072 m above the sole; MakeHuman's arms were already within a centimetre), forearms 0.92 as thick so they fit under the holder, the head cut off 11.5 cm under the eyes with the jaw and the hole closed, the bare feet with toes pushed out onto a smooth shoe shape. It faces -Z with the origin between the hip joints, in two parts: body (legs and torso) and arms. The first version (31 October) was Quaternius' CC0 "Superhero Male"; the owner found it far too muscular ("why is he lwk ripped") and its shoulders shrugged, so it was replaced on 1 November.
- **Kit** (painted by the same script, colours are constants at its top). Painted by where each texel sits on the body in 3D, not in the texture's own layout, so stripes run round the body and prints sit where they should. Softened on 1 November: a pinkish-red short-sleeved O-top (sRGB 222, 92, 100) with thin light stripes (1.1 cm every 4.5 cm), a darker collar, cuffs and hem, and "CONTOUR" in a block font (drawn in the script, no font file) small on the chest and bigger across the shoulder blades; knee-length tights in a light grey-blue (sRGB 122, 136, 160, lightened on the owner's call) with a chevron print down the outer thigh; white ankle socks, cut low (3.5 cm above the ankle joint, `SOCK_TOP_M`); orange O shoes with laces, a dark toe bumper, heel cup and sole, and studs painted under the sole. MakeHuman has no skin texture, so skin is painted: one tone (sRGB 206, 152, 118) with very soft warm and cool patches, fine pores, a touch warmer on the fingers, creases darker (worked out from the mesh's own hollows), and on the hands creases across each finger joint, slightly red knuckles and pale pink nails with a faint cuticle line (all worked out from the skin weights, in `hand_detail`). A gentle normal map (1024 px, `NORMAL_STRENGTH` 0.6) carries the same: faint pores and landform, joint creases, knuckle bumps and raised nails. A stronger first try (pores at full strength) came out hairy and blotchy, so the pores are almost only colour now. `scripts/retexture_runner.py` repaints the three textures from the finished `runner.glb` without MakeHuman's data (for when only the painting changes; checked to reproduce the old base texture exactly before the edits). Hand detail is only checked by eye on the close-up previews, the fist hides most of it; cloth is matt (0.66 to 0.72), skin 0.62, the shoes a bit glossier (0.5), the sole matt.
- **Posing** (`rig.rs`). For every joint a rigid move from the T-pose to the pose; the skin follows its joints by its weights (four per vertex), worked out on the CPU each frame (about 10 000 vertices) and written into two meshes. Thigh, shin and foot are aimed from `body::leg_xforms`, so knees and ankles land exactly where `gait` puts them (tested), each leg moved 2.4 cm out because the model's hips are wider than the maths' (0.119 against 0.095 m). The torso leans with the stride. Upper arm, forearm and hand are aimed from `arm`'s shoulder, elbow, wrist and hand directions (tested); the upper arm is turned so the inside of the elbow faces where the forearm goes, so the elbow bends the right way. The collarbone turns about its inner end and stretches so its outer end reaches `arm`'s shoulder. That shoulder (`arm::shoulder`) moved on 1 November to where a real one is and where the model has it: 19 cm out, 26.5 cm under the eyes, 11.5 cm behind them (it was 17 cm under and 6 cm in front of that, 12 cm too high, which made the model shrug). No arm test needed a new number; the held pose works its elbow and shoulder back from the holder, so the map, compass and holder are where they were. Both meshes come from the same joint moves, the body's in the hips' frame and the arms' turned into the camera's (`rig::reframe`), so they always meet. Nothing comes nearer the eyes than 15 cm, and nothing more than 2 cm ahead of them is less than 40 cm under them (tested at every pace; the chest is level with the eyes).
- **Looking down** (`rig::look_down_shift`). Looking down, a runner bends the neck and the eyes go out over the chest, so the chest barely shows. The camera stays where it is, so the body and the swinging arms go back under it instead: nothing above 20 degrees down, smoothly to 10 cm by 75 degrees (`LOOK_DOWN_SHIFT_M`). Looking straight down you see a strip of chest, the feet and the hands.
- **Hands.** The fingers bend about their own joints (`rig::HandShape`): swinging, a runner's loose fist (knuckles 1.05 rad, a bit more each finger towards the little one, middle joints 1.45, tips 0.75, the thumb turned 1.3 rad in across the palm and curled onto the fingers); holding, a light grip (0.35, 0.45, 0.25, thumb 0.2 in). Standing still, relaxed (0.25, 0.4, 0.25), closing into the fist as the legs start moving (`HandShape::swinging`). The shape blends with the map, like the arms.
- **Body** (`runner_body.rs`). One mesh in the world, so it is lit and fogged like the world; it casts no shadow, because a shadow of legs and a torso with no head would look wrong. It hangs from the eyes as before (eye height 1.7 m, 0.15 m ahead of the hip joints, `EYE_FWD_M`), so it only shows when looking down.
- **Arms** (`arm.rs`, `runner_arms.rs`). Shoulder to elbow 0.29 m, elbow to wrist 0.27 m. The arms' mesh is drawn by the overlay camera (the same one as the held map, compass and holder) as a child of the world camera, so the world never pokes through them. They are now lit like the world: that camera has the world's exposure and sky light (`lighting::held_camera_look`), and a copy of the sun lights only that layer (`lighting::held_sun`, no shadows, left alone by the Shadows setting; Bevy gives each camera only the lights on its layers, so the world's sun never reached the arms). The held map, compass and holder are unlit, which neither exposure nor lights touch, and the camera keeps its default tone mapping, so they look exactly as before. Each frame the swing is worked out level with the body and turned by the camera's pitch, so the arms hang out of view looking ahead and come into view looking down. Invisible bone entities still follow `ArmPose::parts`, for the holder to hang from.
  - **Swing.** Opposite arm to leg: the right hand is forward when the left foot lands (cycle 0), and the cycle is the legs' own, so arms and legs cannot drift apart (a test checks it frame by frame against the legs). At rest the arms hang by the sides, elbows a little bent. The upper arm swings 0.28 rad each way walking, 0.36 running, 0.48 sprinting (cut on 1 November: the forward fist rose into the middle of the view looking down); the elbow bends 0.45, 1.15 and 1.25 rad (running a bit more open than a right angle) and the elbows are held further out (out-swing 0.14, 0.24, 0.30 rad), so the fists stay in the lower outer part of the view and closes a little as the arm comes forward; the elbows are held out 8 to 17 degrees. Hands never come nearer the middle line than 14 cm either side, so they stay at the edges of the view (tested for every pace and phase).
  - **Holding the map.** With the map up, `arm::held_poses` puts the left forearm along the description holder, 4.5 cm behind it (the holder is a child of the forearm, so the two cannot come apart), the wrist just above the holder's top edge, the back of the hand to the eyes, the hand reaching right to the paper's left edge. The right hand is at the paper's lower right, forearm coming in from the bottom right. Both hands are behind the paper's plane, so the paper covers them and only what sticks out past its edges shows (thumbs and fingertips); the paper turns as you turn, so it is never exactly the same. The map, compass and holder are exactly where they were (the owner had tuned them); only the arms moved to fit.
  - **Blend.** The pose is `blend(swing, held, HeldMap::eased())`: the arms rise from swinging to holding as the map rises and go back as it goes down, with the bones kept at their lengths. The holder is shown while the map is up.
  - Two thin elastic bands show round the forearm under the holder (they are hidden when the sheet is tall enough to cover the forearm). They follow the model's forearm (`Rig::forearm_section`); a test checks the forearm stays behind the holder's sheet.
- **Checking it by eye.** `cargo run --release -p contour-world --example runner_preview -- out_dir` draws the model with its textures, normal map, a sun and a sky light, with the same pose code as the game: from the eyes standing, walking, running, sprinting and looking straight down, the map up and on its way up, and from outside (side, behind, front, the feet and the hands close up). In the game, `scripts/shots.sh` ends with five `runner-*` views (looking down standing, running, running looking straight down, sprinting, the map up), with the stride held still.
- **Not done, on purpose.** No head or shadow. The holder is only shown with the map up (a real runner wears it all the time; showing it on the swinging arm would put a plastic board in the corner of the view). No second hand pose for the compass thumb: the compass strap is left as it was. Wind on clothes, legs touching bushes, and a different build or kit colours in settings are all later. The old tube meshes in `body.rs` and `arm.rs` are no longer drawn; they are kept for their tests until the model has been seen on a real screen.

## Replays and route analysis

Every run records your position, facing and map-up state at a fixed rate (10 Hz is plenty). That gives us:

- A route trace drawn on the map after the race, like Livelox or 2DRerun.
- Ghosts: race against an earlier run.
- The groundwork for multiplayer, since a remote player is just a live stream of the same records.

This is cheap to build early and very useful for testing, so it comes in the first playable.

## Sound

A first attempt made every sound in code and the owner disliked all of it except the SIAC rhythm. So now: footsteps, wind, birds, traffic and the map rustle are **real recordings, CC0 only** (`crates/contour-game/assets/sounds/`, every file's source and author in the README there, rebuilt from the downloads by `scripts/prepare_sounds.py`). Only the beeps are made in code, because they are just tones (`contour-sound`, `beeps.rs`).

- **SIAC punch.** Plays on every punch, right or wrong control, as a real card does. Nine beeps of 50 ms; the silences between them, in seconds, are 0.07, 0.20, 0.20, 0.07, 0.20, 0.07, 0.11, 0.11, which reads "two quick, one, two quick, two quick, one, one". That is the owner's own count from a real card and is tested. The pitch is a guess: SPORTident publish no figure (their datasheet and user guide say only that the card gives an acoustic signal), so it is 2.6 kHz, in the 2 to 4 kHz band small piezo beepers ring in, a sine with a little third harmonic and 3 ms ramps so it is clean, not shrill. One constant (`SIAC_HZ`) to change.
- **Start.** A short 1 kHz beep for each of the last five numbers of the countdown, a long 0.9 s 1.5 kHz beep at zero. The finish is one 0.55 s 2.6 kHz beep, not played when a DSQ ends the race. The pitches are picked, not copied from a real start unit.
- **Footsteps.** One step per stride travelled, so standing against a wall is silent. The stride grows with speed more slowly than the speed does (0.30 m + 0.26 m per m/s), so cadence rises from about 2 a second at a jog to over 3 flat out; harder at speed. The surface comes from the baked ground raster under the feet: path, paving, grass, forest floor, undergrowth, rock, sand, marsh, water (buildings count as paving, "other" as path; where nothing is drawn it is forest on a bush map and grass on a sprint map; stairs are paving). Three to eight recorded variants per surface, never the same twice in a row, with a random pitch of about 7 percent and volume of 15 percent. Silent in the air; a landing from a fall faster than 1.5 m/s is a heavier, lower step with a short landing layer. Every recording is high-passed at 150 Hz (the landing layer at 260 Hz): the owner found a deep thud too much, so they are crisp.
- **Map.** A rustle when it comes up, a quieter one going down (they follow `Hands::reading_map`).
- **Ambience.** Wind loops under every run, louder on bush maps and with slow swells; on bush maps a bird phrase calls every 6 to 20 seconds from a random spot 10 to 40 m away (spatial, so it pans and fades with distance); on sprint maps a quiet distant traffic loop. All of it ends with the run.
- **Settings.** Sound volume and Music volume, 0 to 100 percent in steps of ten, both default 100, saved in `profile.toml` (older profiles load with the defaults). The music keeps its own base level (0.42) and the setting scales it.
- **Breathing.** The owner wanted it back ("I do want breathing"). An earlier synthesised attempt was rejected, so this is a **real CC0 recording**: 16 single breaths cut from Owlish Media's `breath-male.wav` (OpenGameArt "Sound Effects Pack", CC0), 20 s of a man getting his breath back, hard breaths at the start slowing to calm ones. Each file is a faint in-breath then the out-breath, numbered calmest to hardest by loudness (`assets/sounds/breath/breath_01..16.ogg`, cut by `breaths()` in `scripts/prepare_sounds.py`; the natural gap in loudness is kept at half strength). The logic is in `contour-sound` `breath.rs` and is tested. Effort runs 0 to 1: a flat run at your own pace is 0.45 (speed over your flat pace), Shift adds 0.45 once you are really moving (not crawling through bush), and uphill adds 2.5 per unit of gradient (a 10% climb is +0.25, capped at 30%); downhill adds nothing. Effort rises with a 1.2 s time constant and falls with a 5 s one plus a floor of 0.03 a second, so after a full sprint it is still clearly heard at 10 s and silent at about 20 s. Below 0.05 there is no sound at all, so standing still is silent. The wait between breaths goes from 2.2 s at the lowest effort to 0.8 s at full (about 1.5 s at a jog), with 8 percent random timing; the volume rises with effort; the clip is picked at random from the five nearest the effort on the calm to hard scale, never the same twice in a row, with a pitch within 3 percent. In `sound.rs` each breath is a one-shot scaled by "Sound volume", and entering the pause cuts off any that is still sounding. The gradient is measured 2 m ahead along the direction of travel.
- **Not built, on purpose:** anything made up in code that is not a tone. The sounds are chosen by measurement (level, brightness, bass), not by ear, since this was built without a way to listen; the owner should say which to swap. The breathing in particular is unheard: the recording is close-miked and may be too puffy or too loud next to the steps (`BREATH_LEVEL` in `sound.rs`).

## Lighting and sky

A bright day, a little hazy, with some cloud. Built blind (no GPU where it was written), from the Bevy 0.19.1 source, so the numbers are a first guess for the owner to critique. Everything is constants at the top of `crates/contour-game/src/lighting.rs`; the sky's colours are in `crates/contour-world/src/sky.rs` (`SkyLook::default`).

- **Sun.** One warm directional light (sRGB 1.0, 0.95, 0.86) at 55 000 lux, from the south west (bearing 225 degrees) and 42 degrees up. That gives shadows about 1.1 times as long as the thing casting them, long enough to read in the forest and across paving. World north is minus z, east is plus x.
- **Shadows.** Three cascades of 2048 pixels covering the nearest 150 m (the first one ends at 10 m), so the cost follows what a runner sees; the haze hides the rest. Before: three cascades to 220 m. Trees, buildings, walls and hills cast; bushes, the ground beyond the map edge, the town beyond it, grass and the fence mesh do not (unchanged). Bevy's default shadow filter (Gaussian) and bias are kept. The "Shadows" row in Settings (on by default, saved as `shadows` in `profile.toml`, older profiles read as on) turns the sun's shadow maps off and on at once.
- **Sky.** A cube map made in code (`contour-world` `sky.rs`, 512 px a face, drawn once at start-up in about 0.3 s): the haze's colour at the horizon, going up to a soft blue, a warm glow round the sun, and a layer of soft clouds (cover 0.5, partly cloudy). Clouds do not move. The horizon colour is the haze's in-scattering colour (sRGB 0.76, 0.83, 0.92) so far land melts into the sky; the haze goes through the tone map and the sky does not, so expect a faint seam to tune by eye. Drawn with Bevy's `Skybox`. The menu's drone camera gets the same sky.
- **Shade.** A second small cube map (16 px a face) holds the light the sky and ground give a surface facing each way, worked out by averaging the whole sphere weighted by how squarely it faces each way. Bevy uses it as `EnvironmentMapLight` on the camera: tops of things get blue sky light, sides less, undersides a dim green-brown bounce. The sky gives 0.47 of its own brightness as light (`SKY_LIGHT_SHARE`), which makes a sunlit top surface about four times as bright as the same surface in shade. A tiny uniform ambient (1.2 percent of white) is left so nothing is ever black. This replaced the old flat ambient (250 cd/m2 at the old exposure, about a quarter of white everywhere).
- **Exposure and tone.** A fixed exposure of EV 13.5 (Bevy's default was 9.7, set for a dim studio scene; sunlight is 15, overcast 12) with the sun at 55 000 lux, which puts a light surface in sun at about 0.8 of white. Tone map TonyMcMapface (Bevy's default, kept on purpose: its own notes say it does not add contrast or saturation and stays close to the input, so greens and paving are not pushed) and `post_saturation` 0.94 to calm the greens. If the owner wants a flatter, more muted film look, `Tonemapping::AgX` is the swap (Bevy notes it is neutral and somewhat desaturated). Exposure is on the world and menu cameras only; the held map, compass and description holder are unlit and are not touched.
- **Left alone.** The cameras are not HDR, so there is no bloom: Bevy then tone maps inside each material, which keeps the held-map camera on top working as it does. Multisampling (4x) is kept. Screen-space ambient occlusion was not added: Bevy requires multisampling off for it (its source warns "SSAO is being used which requires Msaa::Off") and it is a real cost. Contact shadows (`ContactShadows` on the camera) were not added either: Bevy's example runs them with multisampling off and temporal anti-aliasing. Ambient occlusion would help most in dense forest, where shade is now the same brightness under a tree as in a clearing; the next step is darkening the sky light with tree density rather than a screen-space pass.

## Ground textures

The terrain with "Map on the ground" off (the default) wears photo-scanned textures, one set for each kind of ground, so there is detail at a runner's feet. The aim is ground that holds up close: leaf litter with depth, a brown earth path with stones, a pale gravel track whose edge is ragged where the grass grows into it. The map-on-the-ground look is untouched: one big texture over one mesh, as before.

**The textures.** Nine CC0 sets, mostly Poly Haven, two from ambientCG (sources, authors and licence in `crates/contour-game/assets/textures/README.md`), made by `scripts/prepare_ground_textures.py` from the 2K downloads: a 2048 px colour map (palette PNG), a 1024 px normal map (x and y only; the shader works out z) and a 512 px packed map (roughness, ambient occlusion, height). 53 MB on disk. The script also takes the broad light and dark patches out of each tile (anything over about an eighth of the tile, 80 percent of it), which are what make a repeat stand out; the game puts its own broad variation back. The ground raster becomes ten layers (`contour-world` `ground_layers.rs`):

| Layer | From | Texture | Repeat | Reads as (sRGB) |
|---|---|---|---|---|
| Grass | grass at speed 0.88 or more | ambientCG Grass004 (lush lawn) | 2.0 m | 92, 130, 50 |
| RoughGrass | grass slower than that (403, 404, cultivated) | Poly Haven grass_ground (drier meadow) | 2.5 m | 116, 120, 62 |
| ForestFloor | forest (white forest on bush maps) | Poly Haven dry_decay_leaves (red-brown leaf litter) | 2.0 m | 116, 80, 52 |
| Undergrowth | slow and difficult undergrowth | Poly Haven forest_leaves_02 (moss, leaves, sticks) | 3.0 m | 92, 100, 52 |
| Marsh | marsh | Poly Haven mud_forest (dark wet mud), glossier | 2.35 m | 66, 58, 40 |
| Sand | sand | Poly Haven coast_sand_03 (pale sandy gravel) | 3.0 m | 176, 162, 130 |
| Rock | rock | Poly Haven mossy_rock (grey rock with lichen) | 3.0 m | 116, 116, 106 |
| Water | water | none, glossy | | 62, 112, 164 |
| Path | paths, tracks, other ground | Poly Haven rocky_trail_02 (brown earth, small stones) | 2.0 m | 118, 88, 62 |
| Paving | paved, and under buildings | ambientCG Asphalt031 | 2.0 m | 128, 127, 124 |

Repeats are about the scanned size of each patch. The leaf litter, undergrowth, path and rough grass have their normal maps strengthened a little (1.2 to 1.4), so the ground has depth in low sun.

**Colours.** The old textures were tinted hard towards the flat colours the ground used to have, so a path and the grass beside it barely differed. Now each photo keeps its own colour and the target is only a gentle correction towards how the surface should read (the "reads as" column; the tint is target over the file's mean, clamped to 0.2 to 3.5 times). Grass stays the green the grass blades (`grass.rs`) are; the land beyond the map's edge takes the grass, rough grass, forest floor and undergrowth targets through `open_colour`, so it follows any change here. If a surface looks wrong, change its target in `ground_layers.rs`.

**The shader** (`crates/contour-game/src/ground.wgsl`, an `ExtendedMaterial<StandardMaterial, GroundExtension>` in `ground_material.rs`). It samples the textures itself and hands the result to Bevy's normal lighting, so shadows, fog and the sky light work as on everything else.

- *No tiling.* Each texture is read twice at two of eight offsets, chosen by a noise about one tile across, and blended between (after Inigo Quilez's "texture repetition", technique 3), so the repeat never lines up into a grid. This replaces the old "break" pieces (a second, larger, turned copy of the texture over the whole ground), which doubled the ground's triangles and were the costliest part. The vertex colour still wanders in brightness at 40, 9 and 2.5 m.
- *Roughness and occlusion* per pixel from the packed map (each layer maps the roughness map into its own range: grass 0.75 to 1, marsh 0.3 to 0.9 for a wet sheen, water a flat 0.12).
- *Ragged borders.* See below.
- Texture coordinates come from the world position (east along x, south along z) and the tangent is east laid flat on the surface, so the meshes carry no UVs or tangents and the texture runs on across chunks with no seam.
- *Normal map direction, checked on a GPU:* in the path shot (looking south-east with the sun to the south-west, so from the right) the stones are lit on their right; with the map's x and y flipped they are lit on the left and look like dents. The maps are OpenGL style (green towards the top of the image, which is north).

**Cutting the mesh.** The terrain is the same lattice mesh in the same 100 m chunks, cut into one mesh per layer (`contour-world` `terrain_layers.rs`, tested). Every triangle goes to the layer with the most weight over its three corners (ties to the later layer in the table, so a narrow path or paved strip beats the grass beside it). Every vertex has a weight for each layer: its own cell counts double and the 3 by 3 vertices round it share the rest. A triangle of layer A with some weight for B at a corner is also in B's edge piece *for A* (`Role::Edge { under: A }`), drawn over it with alpha blending; the vertex alpha is B's share `wB / (wA + wB)`.

**Ragged borders.** The shader of an edge piece reads its own height map and that of the layer under it, and works out how much of the later layer of the two (in table order) shows: its share, pushed by the difference in height of the two textures (35 percent), a noise at about 0.4 m and 0.1 m (55 percent) and a small lean towards the later layer (paths, sand, paving and rock come after the vegetation, so a path one cell wide stays a band), all faded to nothing where one layer has it all, then made sharp. So stones sit on top of the grass, grass grows into a path in clumps, and the overlay ends where its piece does. The same sum from both sides of a border, with the sign turned round, gives the same colour from both, so there is no seam where the base triangles change layer. Where three layers meet it is a close approximation, as before. Edge pieces cast no shadow and get a few units of depth bias so they pass the depth test over their base.

**Cost** (`cargo run --release -p contour-world --example terrain_layers`; frame times from a release build on the owner's machine, RX 9070, 4K, no vsync, the shot gallery's Puit de Laven poses):

| | Plain terrain | Before (break pieces, no shader) | Now |
|---|---|---|---|
| Sprint test map: vertices | 204 932 | 421 919 | 280 215 |
| Sprint test map: meshes | 24 | 198 | 261 |
| Puit de Laven: vertices | 541 502 | 1 324 685 | 770 296 |
| Puit de Laven: triangles | 1 020 650 | 2 200 133 | 1 203 030 |
| Puit de Laven: meshes | 462 | 3 337 | 3 628 |
| Puit de Laven: vertex data | 30 MB | 99 MB | 45 MB |
| Puit de Laven: frame time per pose | | 3.6 to 10.8 ms | 1.6 to 6.0 ms |

Cutting takes about 30 ms (the sprint map) and 90 ms (Puit de Laven) on the loading thread; the 27 texture files are read on one thread each, about 0.1 s. On the GPU the textures with their mips take about 300 MB.

**Not done.** Wind, wet patches and puddles, a texture for the water, blending the land beyond the map's edge with the textures (it is flat vertex colour at the same average colour), snow and seasons, and anything finer than the 1 m lattice in where a border runs (the raggedness is within the blend zone of about a metre either side). Parallax or real displacement for the leaf litter would give it more depth still.

## Bark and boulders

- Bark textures are 1024 px (the sources' own 1K) with OpenGL normal maps (`bark_*_normal.png`), loaded with their own mip chains in `tree_textures.rs`. Bark pieces get mikktspace tangents when baked (`forest.rs` `pending_piece`). No roughness map: bark stays fully rough. The foot of a near trunk is darker and greener in the vertex colours (a cheap moss).
- Boulders are six procedural rocks (`contour-world/src/boulder.rs`): a cube-sphere cut by random planes plus noise, flattened and sunk 14% into the ground, one unit across; variant picked from the position, size and turn from the instance. UVs are a baked box projection. Texture: ambientCG Rock022 (2K colour as a 256-colour palette PNG, 1K normal). Moss is a vertex colour: green on up-facing faces and a little at the foot, grey rock on the sides. Roughness is a constant 0.92.
- Other rock symbols (cliffs, big boulders, boulder clusters) are not changed; clusters share the boulder model.

## Tree branches and crown density

Owner feedback (16 October 2026): "branches coming out and leaves more dense closer to the trunks". Near level of detail only, tall trees only (`detailed_trunk`); the far level and young trees and bushes are unchanged, so the swap still changes detail and not the tree.

- **Broadleaf**: `crown_skeleton` makes 3 to 6 limbs per tree from the tree's own seed. They leave the trunk from just under the leaves up to near the top, run out and then turn up (4-point paths), end at side-lobe centres of the crown first and otherwise towards the main ellipsoid's rim, and each carries three twigs. Limbs are 5-sided tapered tubes, twigs 4-sided cones, bark-textured. Leaf clusters (4 to 5 small cards) sit along each limb, at twig tips and on the leader, so the rim is carried by branches. The free-floating ellipsoid cards are spread evenly through the radius (not a shell) between 0.08 and 0.75 of it, and bigger and darker towards the middle, so the inner crown is solid and the trunk no longer shows through. Dark inside and light on the rim is unchanged (vertex shade from distance out).
- **Conifers**: every near branch gets a dark bark tube along the inner 60 percent of its ridge, and every third branch of the lower three quarters gets a second short, fuller spray (turned 15 to 30 degrees, darker) on the inner half, so the crown is thick near the trunk.
- **Round 2 (owner: branches must read at 5 to 15 m)**: limbs fork from 30 percent of the tree's height (not under the leaves), 4 to 6 of them, base radius 40 percent of the trunk's there, out first and then up. Free leaf cards only where the crown is upper and inner (the lower half of the ellipsoid keeps about 40 percent); the lower and outer crown is bare limb with leaf clusters on the outer half and at twig tips. The old 1 to 2 m dead "Limbs" on broadleaf trunks are gone (they looked like spikes) and conifer/birch stubs are 5 to 15 cm. Conifers: a 3-sided bark limb that bends down with its spray under every other branch. Far broadleaf crowns (and fruit trees) are four lumps of five cards inside the envelope instead of one ball: far broadleaf is 105 to 149 triangles a tree (was 75 to 109), Puit de Laven far total 14.67 M triangles and 18.8 M vertices (was 13.04 M and 15.57 M, +12 percent).
- Shot poses `crown` and `conifer` in `shots.rs`: 6 m from the nearest tall (14 m+) broadleaf or conifer, looking up 20 degrees.
- Budget: the near triangle test now allows 1 800 (conifer, was 1 200) and 2 500 (broadleaf, was 1 850). A 20 m tree is 860 to 1 620 triangles (conifers) and 1 380 to 1 910 (broadleaf), about 1.3 to 1.5 times before.
- Not done: bark cards on far trees, secondary twigs on conifers, leaves hanging on limbs of young trees.

## Sprint structure textures

- Building meshes are split by material in `contour-world` `build.rs` so each gets a texture: `building_walls` (one mesh per `WallStyle`: red brick, cream brick, render; chosen from the position of the outline's first point, tinted in the vertex colours with a per-building brightness jitter and, for render, a pick of five paint colours), `building_feet` (concrete), `building_edges` (corrugated metal fascia), `building_glass` (window texture), `building_roofs` (smooth concrete). `World::buildings` still holds all of them in one mesh, for height queries and tests, and `raised_beds` likewise (`raised_bed_sides` concrete, `raised_bed_tops` mulch).
- Wall UVs are in metres: u along the wall, v is the negated height, so brick courses line up between quads and a floor's pattern is continuous. Window UVs count panes (about 1.1 m each) in u and run 0..1 in v. `MeshData::push_box` UVs are metres per face (picnic tables use planks turned so the grain runs along the table).
- Window: drawn, not scanned (see `scripts/prepare_structure_textures.py`): aluminium frame with a transom, glass with a sky reflection baked into the colour (so it reads as glass even where the sun's highlight isn't on it), roughness/metal map with glass at 0.06.
- Textures are all CC0 Poly Haven; sources and sizes in `crates/contour-game/assets/textures/README.md`.

## Code layout

A Cargo workspace. Only `contour-game` depends on Bevy, so the hard logic builds and tests fast without the engine.

| Crate | What it does | Depends on Bevy |
|---|---|---|
| `contour-map` | The map model: symbols with ISOM codes, objects, geometry in ground metres, georeferencing, the course model. | No |
| `contour-formats` | Readers: .ocd (OCAD 9 and newer), .ppen, IOF XML 3.0. They all output `contour-map` types. | No |
| `contour-terrain` | Heightfield from contours (DEM optional), rasters baked from map areas, feature placement. | No |
| `contour-rules` | Runner speed model, punching, course rules, DSQ, timing, results, replay records. | No |
| `contour-sound` | The beeps made as samples, footstep timing and surfaces, breathing effort. | No |
| `contour-game` | The Bevy app: rendering, input, camera, UI, audio. | Yes |
| `contour-cli` | Dev tool: inspect a map, render it to PNG, export the heightfield, run checks on a folder of maps. | No |

Data flows one way: file → `contour-formats` → `contour-map` → `contour-terrain` + `contour-rules` → `contour-game`.

## Performance target

Your Arch PC with its AMD card on Hyprland, 1080p, 60 fps on high, in the densest forest on your maps. A gaming PC about five years old is the stretch goal for medium settings. We measure from Phase 9 (the forest, perfected) on.

## Linux and Wayland

Dusky runs Hyprland, which is Wayland only. Bevy's `wayland` feature goes on from the first build so the game runs natively instead of through XWayland. First-person mouse look uses a locked cursor (`CursorGrabMode::Locked`), which Hyprland supports through Wayland's pointer lock. Fullscreen should be borderless, which Hyprland handles best.

## Things to keep out of scope until much later

Story mode, character customisation, online rankings, procedural maps. (Computer-run competitors are planned, as the last phase, Phase 15.) They're all fun, and none of them matter until running a real course on your map feels right.

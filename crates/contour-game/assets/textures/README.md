# Textures

Every texture here is CC0 (public domain). They live in the game crate, not the
repo's `assets/`, because Bevy 0.19 looks for assets under `CARGO_MANIFEST_DIR`
when run through cargo.

## Ground (`ground/`)

Photo-scanned ground surfaces for the terrain (`src/ground_textures.rs`,
`src/ground_material.rs`, `src/ground.wgsl`). Made by
`scripts/prepare_ground_textures.py` (run it with `--fetch <empty dir>` to
download the sources, then again to build) from the 2K JPG sets below. Every
source is CC0 1.0: Poly Haven (https://polyhaven.com, licence
https://polyhaven.com/license) and ambientCG (https://ambientcg.com, run by
Lennart Demes and Struffel Productions; the assets are credited to
ambientCG, licence https://docs.ambientcg.com/license/).

Three files per layer:

- `<layer>_color.png`: the colour map, 2048 px, saved as a palette PNG (256
  colours, dithered: it halves the file and does not show on photo grain).
- `<layer>_normal.png`: the OpenGL (green up) normal map, 1024 px, with x in
  the grey channel and y in alpha; the shader works out z.
- `<layer>_rah.png`: 512 px, red the roughness map, green the ambient
  occlusion, blue the height (displacement) map stretched to the full range.
  Poly Haven's AO and roughness come from its packed "arm" map.

Nothing else was changed. Total on disk 53 MB.

| Layer | Used for | Source | Author | Scanned size | Page |
|---|---|---|---|---|---|
| `grass` | Lawn and open land | ambientCG Grass004 | ambientCG | 1.4 m | https://ambientcg.com/a/Grass004 |
| `rough_grass` | Rough open land | Poly Haven "Grass Ground" | Charlotte Baglioni | 2.5 m | https://polyhaven.com/a/grass_ground |
| `forest_floor` | Forest floor | Poly Haven "Dry Decay Leaves" | Amal Kumar | 2 m | https://polyhaven.com/a/dry_decay_leaves |
| `undergrowth` | Slow and difficult undergrowth | Poly Haven "Forest Leaves 02" | Rob Tuytel | 3 m | https://polyhaven.com/a/forest_leaves_02 |
| `marsh` | Marsh | Poly Haven "Mud Forest" | eye-candy.xyz | 2.35 m | https://polyhaven.com/a/mud_forest |
| `sand` | Sand | Poly Haven "Coast Sand 03" | Rob Tuytel | 3 m | https://polyhaven.com/a/coast_sand_03 |
| `rock` | Rock | Poly Haven "Mossy Rock" | Rob Tuytel | 3 m | https://polyhaven.com/a/mossy_rock |
| `path` | Paths, tracks, other ground | Poly Haven "Rocky Trail 02" | Amal Kumar | 2 m | https://polyhaven.com/a/rocky_trail_02 |
| `paving` | Paved areas, roads, under buildings | ambientCG Asphalt031 | ambientCG | | https://ambientcg.com/a/Asphalt031 |

Water has no texture (a plain glossy blue material).

The files are read from disk by `ground_textures.rs` while a map loads, which
builds the mip chains. The colour maps are tinted gently in the mesh's vertex
colours (by `contour-world` `ground_layers.rs`) so each surface reads as the
colour its ground type should. The average colour of each file (linear RGB)
is a constant there; the script prints it, so if a file is replaced, change
it. Layer names, repeat sizes, roughness ranges and target colours are in
that file too.

## Trees

Made by `scripts/prepare_tree_textures.py` from the sources below (run it
with `--fetch <empty dir>` to download them, then again to build). The
numbers `contour-world`'s `tree_atlas.rs` needs (cell rectangles, mean
colours) are printed by the same script.

| File | Size | What it is | Source |
|---|---|---|---|
| `bark_spruce.png` | 1024x1024, tiles, 1.2 m of bark | spruce and fir trunks | ambientCG "Bark 014", <https://ambientcg.com/a/Bark014>, CC0 1.0 |
| `bark_pine.png` | 1024x1024, tiles | pine trunks | Poly Haven "Pine Bark", <https://polyhaven.com/a/pine_bark>, Dimitrios Savva, CC0 |
| `bark_oak.png` | 1024x1024, tiles | oak and other broadleaf trunks | Poly Haven "Bark Brown 01", <https://polyhaven.com/a/bark_brown_01>, Rob Tuytel, CC0 |
| `bark_birch.png` | 1024x1024, tiles | birch trunks: Poly Haven "Tree Bark 03" (<https://polyhaven.com/a/tree_bark_03>, Rob Tuytel, CC0) lightened to pale bark, with the black marks drawn on by the script | CC0, derived |
| `bark_<kind>_normal.png` | 1024x1024 RGB | OpenGL normal maps for the four barks, from the same sets (Bark014 NormalGL, and the Poly Haven `nor_gl` maps) | as the bark above |
| `rock_boulder.png`, `rock_boulder_normal.png` | 2048 (256-colour palette) and 1024 | boulders (`contour-world` `boulder.rs`, `world.rs` `spawn_boulders`) | ambientCG "Rock022", <https://ambientcg.com/a/Rock022>, CC0 1.0, 2K set, colour and NormalGL only |
| `foliage_conifer.png` | 1600x1728, RGBA | needle sprays (fir, pine) cut out of the twig scans, and fuller branch cards made from them | Poly Haven models "Fir Tree 01" (<https://polyhaven.com/a/fir_tree_01>) and "Pine Tree 01" (<https://polyhaven.com/a/pine_tree_01>), photography Rob Tuytel, modelling Rico Cilliers, CC0 (only their twig diffuse and alpha maps are used) |
| `foliage_broadleaf.png` | 2048x1024, RGBA | clusters of about 80 leaves (oak, birch, beech, hazel), two per species: an open one and a dense one | ambientCG leaf sets "Leaf Set 016" (oak), "Leaf Set 014" (birch), "Leaf Set 024" (beech), "Leaf Set 009" (hazel), <https://ambientcg.com/a/LeafSet016> and so on, CC0 1.0 |

ambientCG and Poly Haven both publish every asset under CC0 1.0
(<https://creativecommons.org/publicdomain/zero/1.0/>). The ambientCG
download data names no author per asset.

The two foliage files are alpha cutouts at high resolution so the edges of
needles and leaves stay crisp up close; the game builds their mip chains
itself and keeps the cutout's coverage (`tree_textures.rs`). Colour is
bled into the see-through pixels so the mips don't go grey.

## Plants

`plants.png` (2048x2048 RGBA, 2.2 MB) is the one atlas for the plants on the forest floor, rough open land and raised beds (`contour-game` `plant_textures.rs`, `contour-world` `plants.rs`, which holds the cell table). Made by `scripts/prepare_plant_textures.py` (`uv run --with numpy --with pillow python scripts/prepare_plant_textures.py --fetch <empty dir>` to download the sources, then again to build; `--debug <dir>` saves contact sheets of the cut-out leaves and a preview of the atlas).

No scanned bilberry exists as CC0, so the sprigs are put together by the script from scans: single leaves are cut out of the sheets below, graded to a fresh green (keeping their own veins and shading), set along drawn stems, and the dark blue berries (with their dusty bloom, a highlight and a crown) are painted. The fern fronds and grass blades are scans, only cut out and arranged. The colour is bled into the see-through pixels so mips don't go grey.

All CC0 1.0, from Poly Haven (<https://polyhaven.com>, licence <https://polyhaven.com/license>). Only their diffuse and alpha (or opacity) maps are used.

| Cells | What | Poly Haven asset, authors |
|---|---|---|
| 4 shrub cells (512 px) | bilberry sprigs, two with berries | leaves of "Periwinkle Plant" (<https://polyhaven.com/a/periwinkle_plant>, Amal Kumar) and "Shrub 04" (<https://polyhaven.com/a/shrub_04>, Rico Cilliers) |
| 2 sapling cells | broadleaf sprigs | leaves of "Shrub 01" (<https://polyhaven.com/a/shrub_01>, Rico Cilliers) |
| 2 garden cells | glossy-leaved ground cover, one with flowers | leaves and flowers of "Periwinkle Plant" |
| 5 fern cells (192x512) | single fronds | "Fern 02" (<https://polyhaven.com/a/fern_02>, scanning Rob Tuytel, modelling Rico Cilliers) |
| 4 tuft cells | green sedge and grass tufts | blades of "Grass Medium 02" (<https://polyhaven.com/a/grass_medium_02>, Rico Cilliers) |
| 2 dry tuft cells | dry grass tufts | the same blades with the asset's dry diffuse map |
| 1 white cell | solid white, sampled by the vertex-coloured meadow blades | not a scan |

Like the tree foliage atlases the file is a cutout (alpha mask at 0.5) and the game keeps the alpha coverage in every mip level.

## Structures (`structures/`)

Built things on sprint maps: building walls, roof fascia and roofs, raised bed
walls and tops, canopies, stairs, low walls, picnic tables. Made by
`scripts/prepare_structure_textures.py` (run with `--fetch <empty dir>`, then
again to build). All are Poly Haven scans (CC0 1.0, <https://polyhaven.com>),
1K diffuse as a 1024 px 256-colour palette PNG and the `nor_gl` normal map
resized to 512 px RGB. `contour-game` `structure_textures.rs` compiles them in
and scales the metre UVs by the size in the last column. Total 9.9 MB.

| Files (`<name>_color.png`, `<name>_normal.png`) | Used for | Poly Haven asset, author | One repeat |
|---|---|---|---|
| `brick_red` | red face brick walls | `red_brick_03`, Rob Tuytel | 1.0 m |
| `brick_cream` | cream/yellow brick walls | `yellow_bricks`, Rob Tuytel | 2.0 m |
| `render` | painted/rendered walls | `painted_plaster_wall`, Amal Kumar | 2.0 m |
| `concrete` | wall foot, bed retaining walls, low walls, stairs | `concrete_wall_007`, Dario Barresi (processing), Charlotte Baglioni (photography), Rico Cilliers (tiling) | 2.16 m |
| `concrete_smooth` | roofs, canopies | `plastered_wall_04`, Rob Tuytel | 3.2 m |
| `metal` | roof fascia | `corrugated_iron_02`, Jenelle van Heerden (processing), Sergej Majboroda (photography) | 2.7 m |
| `wood` | picnic tables | `brown_planks_03`, Rob Tuytel | 1.0 m |
| `mulch` | raised bed tops | `aerial_wood_snips`, Rob Tuytel | 3.0 m (the scan covers 30 m; used zoomed in) |
| `window_color`, `window_normal`, `window_mr` | window panes | not a scan: drawn by the script (frame, transom, glass with a baked sky reflection; `window_mr` is glTF roughness in green, metal in blue) | one pane (about 1.1 m) |

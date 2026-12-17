# Curating a map

How an agent (or a person) turns one real map into a hand-tuned 3D world that's better than the automatic import, good enough to ship with the game. Read [design.md](design.md) first, especially "Heights from contours" and "Fixing what the importer gets wrong".

The automatic import gets the layout right and guesses everything a map doesn't say: how tall a building is, which way a stairway climbs, whether a fence is metal grate or wood, how big a boulder really is, how dense a green really is. Curation replaces those guesses with facts, and keeps every fact in a small text file next to the map so it survives a map update.

## 1. What you need

Best to worst:

1. **The .ocd** (OCAD 9 or newer, or exported from OOM), plus a PDF or print of the same map as a reference. This is the only real input: the game reads .ocd, and every symbol keeps its meaning.
2. **Only a PDF.** Ask the mapper or club for the .ocd first. It's usually a one-line email, and you need their permission to ship the map anyway (section 6). If the .ocd is gone for good, the owner can trace the PDF in OOM with the PDF as a template, which is a few evenings for a sprint map. A vector PDF exported from OCAD or OOM keeps every line and fill with its colour, so a tool could pre-trace it into symbols by colour, width and pattern. That tool doesn't exist yet, it breaks the ".ocd only" rule, and it would only ever be an internal curation aid, so check with the owner before building it.
3. **A scanned PDF or photo of a print.** Tracing by hand in OOM is the only route.

Useful extra sources, used as reference only and never shipped:

- Open elevation data (for example IGN LiDAR HD in France, or state LiDAR in Australia), if the map is georeferenced. That gives real heights instead of heights solved from contours.
- Aerial photos and street-level photos, for building heights, roof shapes, fence types and tree species.
- The owner's own knowledge of the area. Ask them, and treat their answer as the truth.

## 2. Folder layout

```
maps/<name>/
  map.ocd              the map
  courses.ppen         courses (or courses.xml)
  map.contour.toml     every curation fact, nothing else
  README.md            sources, permission, what was curated and why
  reference/           photos, notes, PDF (never shipped)
```

`map.contour.toml` is the single place for curation. Never edit the .ocd to fix the 3D world. If the map itself is wrong, tell the owner, because the map is the truth for navigation.

## 3. The checklist

Work through these in order. Use the CLI to check each step: `contour info`, `contour render`, `contour terrain` and `contour forest`.

1. **Standard and scale.** ISOM 2017-2 (bush) or ISSprOM 2019-2 (sprint). The .ppen usually says which. Their symbol numbers mean different things, so get this right first.
2. **Contour interval.** Read it from the map's legend or margin and set `[contours] interval`. It's not always 5 m: sprint maps are often 1 m.
3. **Hills and hollows.** Render the solved heights and compare them with the map. Add `[[contours.marks]]` tops and bottoms where the solver got a hill backwards, and `flip` or `offset` lines it misread. Done means the owner would agree every spur, re-entrant and knoll is where it should be.
4. **Real elevation, if any.** If open LiDAR covers the area and the map is georeferenced, prefer it over solved heights. *(Not built yet: DEM import is planned for Phase 14.)*
5. **Buildings.** Height per building from photos: storeys × about 3.2 m. Note flat or pitched roofs, and canopies you can run under. *(Per-object heights: planned. Today, `Sizes` sets one height per symbol.)*
6. **Walls and fences.** Real height, and whether a passable one can be jumped. Material: metal grate, wood, mesh, brick. The sprint test map's fences are all metal grate. *(Per-object material and height: planned.)*
7. **Stairs.** Which end is up, and how far it climbs. The importer guesses from the ground; correct any it got wrong. *(Per-object stair direction and rise: planned. The design already calls for it.)*
8. **Out-of-bounds areas.** What they really are: raised garden beds (with height), private gardens, crops. Check every way through that the map draws on top of them.
9. **Point features.** Boulder sizes from the control descriptions and photos; the map symbol alone doesn't say. Prominent trees: species and height. Club symbols like 541 play equipment or 544 pole: what they really are.
10. **Vegetation.** Compare the generated forest with photos and the owner's memory: density per green, conifer or broadleaf, undergrowth height. Tune with `ForestConfig` (density scale, conifer share) for the whole map, and per area where needed. *(Per-area overrides: planned.)*
11. **Ground.** With "Map on the ground" off, check that grass, paving, gravel, sand and forest floor look right. Fix any symbol the ground colouring misreads.
12. **Courses.** Load every course. Check each flag sits where the setter meant it to (the game prints every flag it moves), the boundary tape follows the uncrossable lines, and the world border is at the map edge.
13. **Play it.** Run every course end to end at your own pace. Note anything that felt wrong and fix it, or write it down for the owner.

Each "planned" item above means the curation file can't express that fact yet. When a map needs one, build the override properly: engine-free, in the crate that owns that feature, read from `map.contour.toml`, with a test. Then use it. Don't hard-code a fix for one map in the game.

## 4. How overrides should look

Per-symbol overrides apply to every object of a symbol. Per-object overrides target one object by a stable reference: the symbol code plus a point on or inside the object in paper mm, because OCAD object indexes change when the map is edited. For example:

```toml
[[objects]]
symbol = "521.0"
at = [123.4, 56.7]
height = 9.6            # three storeys

[[objects]]
symbol = "532.2"
at = [68.1, 78.0]
up_end = "north"
rise = 2.4
```

The game matches each entry to the object of that symbol nearest the point, and warns if none is within a few millimetres, so a stale override never silently does nothing.

## 5. When it's done

- `README.md` lists the sources, the permission, and a short log of what was curated and why.
- Every course loads and runs, with no warnings about flags or overrides.
- The owner has walked it in the game and is happy with it.

## 6. Shipping a map with the game

Only with written permission from whoever owns the map's copyright, usually the club or the mapper. A map they've released under CC0 is fine. Note the permission and the credit line in the map's README, and show the credit in the game's map list. Maps without permission stay in `maps/local-*/` (gitignored): they are never committed and never ship.

# ISOM 2017-2 and ISSprOM 2019-2 to game behaviour

**Symbol numbers are checked; the speeds are still a draft.** Every number in this file is a symbol of its standard: the official lists are in `crates/contour-map/src/standard.rs` and tests in `contour-rules`, `contour-world` and `contour-map` fail if code uses a number its standard doesn't have, or if a behaviour sits on the wrong name. Sources: the IOF specifications (ISOM 2017-2, January 2019 adjusted version; ISSprOM 2019-2 revision 6, January 2024, read in the Czech and Polish editions) and the symbol sets of OpenOrienteering Mapper (`symbol sets/src/ISOM 2017-2_15000.xmap`, `ISSprOM 2019_4000.xmap`). An earlier version of this file, and some of the code, used a mix of ISOM 2000 numbers (earth bank 106, small knoll 111, broken ground 115 and 116); those were wrong for 2017-2 and are fixed.

**Please check and correct the speeds.** The runnability numbers are my first guesses, taken from the middle of the ranges ISOM gives. You know how these feel in real terrain better than any spec, so change anything that's off.

Speed is a factor on your base pace on flat ground (1.0 = full speed). (`contour-rules` rescales this: its base pace is a flat path, so white forest 405 is 0.9 there (set by the owner) and every terrain number below is multiplied by 0.9. Paths and paved ground are set directly against a path.) Visibility is how far you can see through it, roughly. "Blocks" means 2D collision; you cannot pass.

## Landforms (100)

| Code | Symbol | In game |
|---|---|---|
| 101 | Contour | Shapes the heightfield. Not drawn in 3D. |
| 101.1 | Slope line, contour | Tells the contour solver which side is downhill. |
| 102 | Index contour | Same, and anchors height inference (every 5th contour). |
| 102.1 | Contour value | Absolute height anchor if present. |
| 103 | Form line | Half-interval shape hint for the heightfield. |
| 103.1 | Slope line, form line | As 101.1. |
| 104 | Earth bank | Small step in the heightfield, steep mesh edge. |
| 105 | Earth wall | Raised ridge in the heightfield. |
| 106 | Ruined earth wall | Low ridge. |
| 107 | Erosion gully | Cut in the heightfield. |
| 108 | Small erosion gully | Narrow cut. |
| 109 | Small knoll | Mound, about 1 to 2 m. High mark for the contour solver. |
| 110 | Small elongated knoll | Elongated mound, rotated as drawn. High mark. |
| 111 | Small depression | Shallow dip. Low mark. |
| 112 | Pit | Steep-sided hole, about 1 m deep. Low mark. |
| 113 | Broken ground | Noise in the heightfield, speed 0.85. |
| 114 | Very broken ground | Stronger noise, speed 0.7. |
| 115 | Prominent landform feature | Generic object, check the map's description. |

## Rock and boulders (200)

| Code | Symbol | In game |
|---|---|---|
| 201 | Impassable cliff | Vertical step in terrain, blocks. |
| 202 | Cliff | Rock face, passable only at gaps, speed 0.3 if scrambled. |
| 203 | Rocky pit or cave | Hole with rock walls. Low mark for the contour solver. |
| 204 | Boulder | 1 to 1.5 m rock, blocks. |
| 205 | Large boulder | About 2 m, blocks. |
| 206 | Gigantic boulder | Mapped as area, blocks. |
| 207 | Boulder cluster | 3 to 5 small rocks. 207.1 is the large cluster. |
| 208 | Boulder field | Scattered rocks, speed 0.75. 208.1 and 208.2 are single triangles (a point), built as large clusters. |
| 209 | Dense boulder field | Dense rocks, speed 0.4. |
| 210 | Stony ground, slow running | Speed 0.75. |
| 211 | Stony ground, walk | Speed 0.4. |
| 212 | Stony ground, fight | Speed 0.15. |
| 213 | Sandy ground | Speed 0.8, open. |
| 214 | Bare rock | Speed 1.0, open, rock texture. |
| 215 | Trench | Narrow cut, blocks along its length except at gaps. |

## Water and marsh (300)

| Code | Symbol | In game |
|---|---|---|
| 301 | Uncrossable body of water | Water surface, blocks. |
| 302 | Shallow body of water | Water, speed 0.3. |
| 303 | Waterhole | Small pond. |
| 304 | Crossable watercourse | Stream, speed 0.5 while crossing. |
| 305 | Small crossable watercourse | Speed 0.8 while crossing. |
| 306 | Minor/seasonal water channel | Shallow ditch, cosmetic. |
| 307 | Uncrossable marsh | Blocks. |
| 308 | Marsh | Speed 0.6, wet ground sounds. |
| 309 | Narrow marsh | Speed 0.7 crossing. |
| 310 | Indistinct marsh | Speed 0.85. |
| 311 | Well, fountain or water tank | Object. |
| 312 | Spring | Object. |
| 313 | Prominent water feature | Object. |

## Vegetation (400)

| Code | Symbol | Speed | Visibility | Notes |
|---|---|---|---|---|
| 401 | Open land | 1.0 | Open | Grass. |
| 402 | Open land with scattered trees | 1.0 | Open | Sparse trees. |
| 403 | Rough open land | 0.85 | Open | Long grass, heather. |
| 404 | Rough open land with scattered trees | 0.85 | Open | |
| 405 | Forest | 1.0 | Good | White forest. Base tree density. |
| 406 | Vegetation: slow running | 0.7 | Poor | Thick young trees. Respect the white stripe direction for "better running one way". |
| 407 | Vegetation: slow running, good visibility | 0.7 | Good | Undergrowth, brambles. |
| 408 | Vegetation: walk | 0.4 | Poor | |
| 409 | Vegetation: walk, good visibility | 0.4 | Good | |
| 410 | Vegetation: fight | 0.15 | Very poor | |
| 411 | Impassable vegetation | 0 | None | **Sprint maps only.** Blocks. ISOM 2017 had it; ISOM 2017-2 does not. |
| 412 | Cultivated land | 0.9 | Open | Field. |
| 413 | Orchard | combine | Open | Rows of trees. Combine with 407/409 runnability if overlaid. |
| 414 | Vineyard or similar | combine | | Rows, with a better running direction. |
| 415 | Distinct cultivation boundary | | | Visible edge. |
| 416 | Distinct vegetation boundary | | | Make the edge sharp in 3D. Without it, blend edges a few metres. |
| 417 | Prominent large tree | | | Single large tree object. |
| 418 | Prominent bush or tree | | | Object. |
| 419 | Prominent vegetation feature | | | Object. |

### Trees and undergrowth in 3D (bush maps)

`contour-world`'s `vegetation.rs` scatters trees over these areas (`contour forest <map.ocd>` prints what it made). White, where nothing is drawn, is 405. Densities are one plant per N square metres of free ground (paths, water, buildings, cliffs, boulders and a metre around them are kept clear), averaged over a whole class: the forest is deliberately uneven, with big patches, small clumps, open gaps and groves of one species, so a 20 m square can hold half or double the average. Trees are placed as a hard-core random scatter (no two closer than about 2 m in white, about 0.5 m in impassable), not a grid. Forest classes (white and the greens) are 1.4 times what they were in the first draft, and white has more young trees among the tall ones. **Draft: tell me what looks too thick or too thin.**

| Symbol | Tall trees (14 to 26 m, a few small) | Young trees (2 to 7 m) | Undergrowth bushes |
|---|---|---|---|
| White / 405 | 1 per 26 | 1 per 160 | none |
| 402 open, scattered trees | 1 per 250 (8 to 18 m) | none | none |
| 404 rough open, scattered trees | 1 per 300 | none | 1 per 120 (0.8 to 2 m) |
| 401, 403, 412 | none | none | none |
| 406 slow running | 1 per 32 | 1 per 10 | 1 per 7 (0.8 to 1.8 m) |
| 407 slow running, good visibility | 1 per 26 | 1 per 57 | 1 per 6.5 (0.4 to 1 m) |
| 408 walk | 1 per 39 | 1 per 5 | 1 per 4.3 (1 to 2 m) |
| 409 walk, good visibility | 1 per 29 | 1 per 36 | 1 per 3.2 (0.4 to 1 m) |
| 410 fight | 1 per 64 | 1 per 2.5 | 1 per 2.1 (1 to 2.5 m) |
| 411 impassable (sprint maps only) | none | 1 per 1.8 | 1 per 1.4 (1.5 to 3 m) |
| 413 orchard | fruit trees in rows, 5 m apart, rows 6 m apart | | |
| 414 vineyard | | | vines in rows, 1.5 m apart, rows 2.5 m apart |

Orchard and vineyard rows run along the longest edge of the area.

What a tree looks like (`forest_mesh.rs`; textures in `crates/contour-game/assets/textures/`):

| Kind | Shapes | Trunk | Crown |
|---|---|---|---|
| Conifer | layered spruce, slender fir, pine with a high crown, broad spruce | spruce bark (pine bark on pines), root flare, dead stubs on the clear trunk | tiers of drooping needle sprays (fir or pine), a leader on top |
| Broadleaf | clumped oak, spreading beech, tall oval, slender birch | oak bark (pale birch bark with black marks on birches), one or two live limbs | leaf cards of oak, beech or birch scans in two or three ellipsoids, dark inside |
| Young tree | round, sapling cone, thin birch | thin trunk with bark | vertex-colour blob far away, small leaf cards or twig tips close up |
| Fruit tree | round, flat | bark, crown lifted to 1.8 m | beech leaf cards |
| Undergrowth, vine | one bush shape | none | vertex-colour blob far away, hazel leaf cards close up |

Colour: each tree has its own leaf hue and brightness, and its own bark brightness and warmth, hashed from its position (same map, same trees). Every kind has a far version (the whole forest, built at load) and a near version (chunks within 55 m, built when you come close); both come from the same per-tree numbers.

### Forest floor and grass in 3D

`contour-world`'s `grass.rs` lays plants on the ground (`contour forest <map.ocd>` prints the counts and the triangles a camera sees). They are cards with real CC0 leaf pictures on them (see design.md, "Plants"): bilberry-like shrubs (the carpet, with a few dark blue berries), ferns, saplings and sedge tufts. Plants per square metre at the average of a patchy field (a 20 m square can hold a third or double that), with bare gaps of leaf litter between patches (the "Gaps" column is how much of the ground is bare: 0.55 is a bit under half in white forest). Open land has grass instead; 411, 412, 413 and 414 have none yet. **Draft: tell me what looks too bare or too busy, too tall or too short.**

| Symbol | Plants per m2 | Tufts | Ferns | Shrubs | Saplings | Shrub height | Gaps |
|---|---|---|---|---|---|---|---|
| White / 405 | 2.0 | 20% | 10% | 62% | 8% | 0.25 to 0.50 m | 0.55 |
| 407 slow running, good visibility | 2.4 | 22% | 10% | 60% | 8% | 0.20 to 0.38 m | 0.40 |
| 406 slow running | 3.2 | 14% | 8% | 64% | 14% | 0.28 to 0.55 m | 0.30 |
| 409 walk, good visibility | 3.6 | 18% | 8% | 64% | 10% | 0.25 to 0.50 m | 0.25 |
| 408 walk | 4.6 | 8% | 8% | 62% | 22% | 0.40 to 0.80 m | 0.15 |
| 410 fight | 6.0 | 4% | 8% | 54% | 34% | 0.50 to 0.90 m | 0.05 |
| 401, 402 open land | 0.08 grass | | | | | | |
| 403, 404 rough open land | 0.30: 60% tall grass, 16% tufts, 12% low shrubs, 6% ferns, 6% saplings | | | | | 0.20 to 0.45 m | |
| Raised bed (olive on sprint maps) | 3.0 on the bed's top: 42% garden ground cover (a few flowers), 22% low shrubs, 24% tufts, 12% ferns | | | | | 0.22 to 0.45 m | patchy |

The shares move with noise fields: shrubs like damp patches, tufts drier ground, and ferns only grow in groves. Saplings are about 10 percent taller than the shrubs (0.30 m up to a metre in 410); tufts and ferns scale with the height range. **The 0.45 m cap on the floor is gone for 406 to 410** (the owner's "dense and taller": 408 and 410 go to 0.8 to 0.9 m, saplings to about a metre); white forest stays below 0.65 m. Plants have no collision and do not change speed or visibility, which come from the map's symbols alone. Same map, same seed, same plants.



## Man-made (500)

| Code | Symbol | In game |
|---|---|---|
| 501 | Paved area | Speed 1.0, hard ground. Its lines (501.2, the bounding line) do nothing. |
| 502 | Wide road | Speed 1.0. |
| 503 | Road | Speed 1.0. |
| 504 | Vehicle track | Speed 0.98, overrides vegetation under it. |
| 505 | Footpath | Speed 1.0, overrides vegetation. |
| 506 | Small footpath | Speed 0.95, overrides vegetation. |
| 507 | Less distinct small footpath | Speed 0.9. |
| 508 | Narrow ride | Speed slightly better than white forest. |
| 509 | Railway | Speed 0.72, crossing allowed unless marked. |
| 510 | Power line, cableway or skilift | Poles and wires. |
| 511 | Major power line | Pylons. |
| 512 | Bridge / tunnel | Crossing point over water or under roads. |
| 513 | Wall | Low wall, crossable, speed hit while crossing. |
| 514 | Ruined wall | Crossable. |
| 515 | Impassable wall | Blocks. Crossing it is not allowed. |
| 516 | Fence | Crossable, speed hit while crossing. |
| 517 | Ruined fence | Crossable. |
| 518 | Impassable fence | Blocks. |
| 519 | Crossing point | Gap in a blocking line. |
| 520 | Area that shall not be entered | DSQ on entry. Usually private gardens, crops. |
| 521 | Building | Blocks. |
| 522 | Canopy | Roof object, passable under. |
| 523 | Ruin | Low walls. |
| 524 | High tower | Object, visible from far. |
| 525 | Small tower | Object (hunting stand). |
| 526 | Cairn | Object. |
| 527 | Fodder rack | Object. |
| 528 | Prominent line feature | Generic line object. |
| 529 | Prominent impassable line feature | Blocks. |
| 530 | Prominent man-made feature, ring | Object. |
| 531 | Prominent man-made feature, x | Object. |
| 532 | Stairway | Speed 0.75. Steps are only built on sprint maps. |

## Technical (600)

601 magnetic north lines give us the map's north and declination for the compass. 602 registration marks and 603 spot heights (ISOM only) are not drawn in 3D. Spot heights are absolute height anchors for the contour solver.

## Course overprint (700)

| Code | Symbol | In game |
|---|---|---|
| 701 | Start | Start triangle, clock starts here. |
| 702 | Map issue point | Where you get the map, if separate from start. |
| 703 | Control point | Flag and punch unit at the circle centre. |
| 704 | Control number | Text. |
| 705 | Course line | Map only. |
| 706 | Finish | Finish line, clock stops. |
| 707 | Marked route | Part of the course. Nothing to enforce here. |
| 708 | Out-of-bounds boundary | DSQ on crossing. Physical tape in 3D. |
| 709 | Out-of-bounds area | DSQ on entry. Tape or marking in 3D. |
| 710 | Crossing point | Gap in a boundary. |
| 711 | Out-of-bounds route | You may cross it but not run along it. Not enforced yet. |
| 712 | First aid post | Object. |
| 713 | Refreshment point | Object (drinks table). |

(In ISOM 2000, 707 was the uncrossable boundary and 708 the crossing point. They are 708 and 710 now, in both standards.)

## Questions for you

- Are the speed factors in the right order relative to each other? E.g. is 408 at 0.4 too harsh or too soft compared with 406 at 0.7?
- How much slower is running through marsh 308 in your experience compared with 406?
- Paths: should a small path in green be close to full speed, or does it depend on how distinct it is?
- The sprint table above is the differences only. Anything that looks wrong for a sprint map, such as 213 sand at 0.8, or a number your maps use differently, say so.

# ISSprOM 2019-2 (sprint)

Sprint maps reuse most ISOM numbers, with the same meaning, and the game looks them up in the same table. The differences, which the code branches on `MapStandard` for, are these (from the ISSprOM 2019-2 specification, revision 6):

| Code | ISSprOM 2019-2 | Compared with ISOM 2017-2 |
|---|---|---|
| 105 | Small earth wall | ISOM: earth wall. ISOM also has 106 ruined earth wall, which sprint maps don't. |
| 107 | Erosion gully or trench | ISOM has the trench as 215. |
| 112 | Pit or hole | Same number. |
| 113 | Broken ground | One grade. There is no 114 very broken ground. |
| 202 | Passable rock face | ISOM: cliff. |
| 208 | Boulder field | One grade. There is no 209. |
| 210 | Stony ground | One grade. There are no 211 and 212. |
| 213 | Open sandy ground | ISOM: sandy ground. |
| 302 | Crossable body of water | ISOM: shallow body of water. |
| 304 | (none) | ISOM: crossable watercourse. Sprint has only 305. |
| 410 | Vegetation: fight | Same as ISOM. (ISSprOM 2019, the first edition, had impassable vegetation here. Maps drawn to it, and Mapper's symbol set, still do.) |
| 411 | Impassable vegetation | Sprint only. Blocks. |
| 501 | Paved area. 501.1 and 501.2 are the step or edge of one (lines), 501.3 has scattered trees | ISOM 501 is a paved area with a bounding line. Sprint maps have no 502, 503 or 504. |
| 505 | Unpaved footpath or track | ISOM: footpath. |
| 509 | Railway (509.1), tramway (509.2) | |
| 513 | Passable wall | ISOM: wall. There is no 514 ruined wall or 517 ruined fence. |
| 516 | Passable fence or railing | ISOM: fence. |
| 523 | (none) | ISOM: ruin. |
| 526 | Cairn, memorial, small monument or boundary stone | |
| 533 | Area with obstacles | Sprint only. Not modelled yet. |
| 714 | Temporary construction or closed area | Sprint only. DSQ on entry. |

The sprint test map also carries club sub-symbols the game reads by their major number: 501.0 to 501.302 (paved variants), 532.0 to 532.7 (stairways by width), 541 (play equipment, blocks) and 544 (pole or small pylon, blocks). Its 501.100 is the step or edge of a paved area, and 304.2 and 304.3 (an impassable body of water at 75% and a white mask) are not symbols of the standard, so they do nothing.


# Test maps

One folder per map. `map.ocd` is what the game reads. Courses are Purple Pen files (`courses.ppen`), or IOF XML 3.0 (`courses.xml`) if that's all there is.

The repo is public, so only maps whose owners allow sharing are committed. Your own maps go in `maps/local-<name>/`, which git ignores; the menu still finds them. Tests that need the sprint test map look for `maps/local-sprint/` and skip without it.

## The maps

| Folder | Type | Scale | Contours | Format | Course | Licence |
|---|---|---|---|---|---|---|
| `puit-de-laven` | Mediterranean scrub ("garrigue"), near Montpellier, France | 1:10000 | 5 m (assumed) | .ocd (exported from OOM by the owner) and .omap | La paix et les enfers | CC0 |
| `domaine-mas-nau` | Mediterranean scrub, France, unfinished | 1:5000 | 5 m (assumed) | .omap, **needs .ocd export** | none | CC0 |
| `oom-forest-sample` | Forest sample shipped with OOM | 1:10000 | 5 m (assumed) | .omap, **needs .ocd export** | none | GPL-3 (part of Mapper) |
| `croatia-park` | Park/sprint, near Zagreb, Croatia | 1:1500 | ? | .omap, **needs .ocd export** | none | README says CC-BY-SA, LICENSE file says GPL-3 |
| `fixtures/ocad2geojson` | Tiny feature tests: fences, stairs, double lines, railway, buildings | n/a | n/a | OCAD 12 and 2018 | none | AGPL-3 (from ocad2geojson's tests) |

The importer only reads `.ocd`. The four .omap maps need a one-off export in OOM: open the file, then File → Save as → OCAD (version 12 is fine), save it as `map.ocd` in the same folder and commit. Keep the .omap next to it.

## Notes per map

**puit-de-laven.** The bush test map. Georeferenced (UTM 31N) and drawn from IGN LiDAR HD, which is open data. That means we can download the real elevation for this exact area and measure how close our contour-only heights get. 1284 objects, 40 controls in the .ppen.

**fixtures.** Small enough to use in automated tests for the OCAD 12 and 2018 readers. Never ship them with the game (AGPL).

## Sources

- Puit de Laven and Domaine de Mas Nau: [dmkaplan2000/orienteering-maps](https://github.com/dmkaplan2000/orienteering-maps)
- Forest sample: [OpenOrienteering/mapper examples](https://github.com/OpenOrienteering/mapper/tree/master/examples)
- Croatia park: [dtutic/Orienteering-Maps](https://github.com/dtutic/Orienteering-Maps)
- Fixtures: [perliedman/ocad2geojson test data](https://github.com/perliedman/ocad2geojson/tree/master/test/data)

# Open questions

Answer inline (edit this file) or just tell me in chat.

## Still open

1. **Speed table.** Go through [isom-mapping.md](isom-mapping.md) and correct the numbers. Read every factor as relative to your pace on a flat path (1.0), since that's what base pace means now.
2. **Name.** No rush. The code says `contour` until we pick.
3. **Time.** Roughly how many evenings a week are you putting in? It changes how big each phase should be.
4. **.ocd exports.** Save the .omap test maps as `map.ocd` in OOM (see [maps/README.md](../maps/README.md)). Puit de Laven matters most, since bush comes first.

## Answered

| Question | Answer |
|---|---|
| Realism | Full sim, real ISOM rules. |
| Map format | .ocd only. OOM saves .ocd. |
| Heights | From contours, 5 m default, override on import. No georef or LiDAR assumed. |
| Bush or sprint first | **Bush first.** Sprint later, one thing at a time. |
| Engine | Bevy, pure Rust. |
| Camera | First person. |
| Input | Keyboard and mouse first. |
| GPU / desktop | AMD, Arch with Dusky (Hyprland, so Wayland). |
| Art | Low-poly first, realistic later. |
| Multiplayer | Later phase. |
| Base pace | Player setting, measured as pace on a flat path. The first-run screen suggests picking your own, with examples (around 4:00/km for quick runners, 5:15/km for others). |
| Map holding | Map always set to north. Turning your runner turns the map on screen so the direction you face is up and the map's north matches the world's north. |
| Compass | Thumb compass with its own key to bring it up and put it away. |
| Punching | SIAC style: punches automatically when you're close to the control. |
| Control descriptions | Chosen per course (symbols, text, or both) like in Purple Pen. The in-game course setter should feel like Purple Pen. |
| Results | Splits first. Later: time spent standing still, and estimated mistakes (e.g. circling in one spot in a boulder area). |
| Licence | Private repo, proprietary. Maybe sold on Steam later. No open-source licence. |
| Git | Push to `main`. Descriptive branch names only for experimental work. |

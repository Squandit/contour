# Sounds

Every recording here is CC0 (public domain), checked on the download page of
each pack. Nothing was changed except by `scripts/prepare_sounds.py`: cut,
high-passed so no step has a deep thud, trimmed, faded and level-matched, and
saved as Ogg Vorbis. Run that script on the unpacked downloads to rebuild the
folder. The beeps (SIAC, countdown, start, finish) are not files: they are
tones made in code (`crates/contour-sound/src/beeps.rs`).

| Files | Source | Author | Licence |
|---|---|---|---|
| `steps/paving_1..5`, `steps/grass_1..5` | Kenney, Impact Sounds (`footstep_concrete_000..004`, `footstep_grass_000..004`). https://kenney.nl/assets/impact-sounds | Kenney | CC0 |
| `steps/path_1` (gravel), `steps/forest_1..2` (leaves), `steps/rock_5` (stone) | "Different steps on wood, stone, leaves, gravel and mud". https://opengameart.org/content/different-steps-on-wood-stone-leaves-gravel-and-mud | TinyWorlds (qubodup) | CC0 |
| `steps/path_2..3`, `steps/rock_1..4`, `steps/grass_6..7`, `steps/sand_6..8` | "Fantozzi's Footsteps (Grass/Sand & Stone)". https://opengameart.org/content/fantozzis-footsteps-grasssand-stone (from Fantozzi's pack on freesound) | Fantozzi, uploaded by qubodup | CC0 |
| `steps/sand_1..5` | "Water Splash and sand footsteps", `sand_footsteps_0.mp3`, beach steps cut apart. https://opengameart.org/content/water-splash-and-sand-footsteps | Peludo | CC0 |
| `steps/forest_3..6`, `steps/undergrowth_1..5` | "20 Rustles of dry leaves", cut into crunches and longer brushes. https://opengameart.org/content/20-rustles-dry-leaves | qubodup | CC0 |
| `steps/marsh_1..4` | A mud squelch from "25 CC0 mud sfx" (https://opengameart.org/content/25-cc0-mud-sfx, rubberduck) under a small splash from "6 Short water splashes" (https://opengameart.org/content/6-short-water-splashes, ezwa) or "40 CC0 water / splash / slime SFX" (https://opengameart.org/content/40-cc0-water-splash-slime-sfx, rubberduck) | rubberduck, ezwa | CC0 |
| `steps/water_1..4` | Splashes from the two splash packs above | rubberduck, ezwa | CC0 |
| `steps/land.ogg` | "Jump Landing Sound". https://opengameart.org/content/jump-landing-sound (from MentalSanityOff on freesound) | MentalSanityOff, uploaded by qubodup | CC0 |
| `map/map_up.ogg`, `map/map_down.ogg` | "Opening and Closing a Map Sounds". https://opengameart.org/content/opening-and-closing-a-map-sounds | Spring Spring | CC0 |
| `ambience/wind.ogg` | "Park ambiences", `park_ambience_wind.wav`: 42 s of it, looped. https://opengameart.org/content/park-ambiences | Thimras | CC0 |
| `ambience/traffic.ogg` | "High traffic road sounds", 23 s of it with the top end rolled off, looped. https://opengameart.org/content/high-traffic-road-sounds | IgnasD | CC0 |
| `ambience/birds_1..8` | "Ambient Bird Sounds", eight phrases cut from the gaps. https://opengameart.org/content/ambient-bird-sounds | isaiah658 | CC0 |
| `breath/breath_01..16` | "Sound Effects Pack" (Owlish Media), `Human/breath-male.wav`: 20 s of a man getting his breath back, hard breaths slowing to calm ones. Cut breath by breath (a faint in-breath, then the out-breath) and numbered calmest to hardest. https://opengameart.org/content/sound-effects-pack | Owlish Media | CC0 |

The menu music is separate, in `../music/`.

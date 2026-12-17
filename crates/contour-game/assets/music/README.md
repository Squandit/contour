# Menu music

`menu.mp3`: 3:16, 256 kbps, 48 kHz stereo. Looped under the menus by `src/music.rs`.

The owner supplied it and says it is free, no copyright. It came as
`whvle-aboard-a-aurora-game-menu-pulse-203549.mp3`, which reads like a Pixabay
download ("Aboard a Aurora (Game Menu Pulse)" by whvle). Before anything ships,
find the original page and write the author and licence line here.

It lives in the game crate, not the repo's `assets/`, because Bevy 0.19 looks
for assets under `CARGO_MANIFEST_DIR` when run through cargo.

# contour

First-person orienteering sim in Rust and Bevy. Read `HANDOFF.md` (current state, backlog, history), `docs/design.md` and `docs/roadmap.md` before starting work.

## Git

- `main` is the build the owner is testing. Keep building on the `next` branch so work never waits on their play tests, and merge `next` into `main` when a batch is ready to test (then email them). Small fixes to what they're testing go straight to `main` and get merged into `next`.
- Only use a branch for a feature that's experimental or that we're unsure about. Give it a plain descriptive name, like `forest-impostors` or `try-avian-physics`. Never auto-generated names like `claude/...`.
- Before every commit, run `cargo fmt --all` then `scripts/check.sh` (fmt check, clippy and tests on every crate except the Bevy game), and only commit if it prints "checks passed". It takes seconds.
- `scripts/smoke.sh` plays the game through headless (no window or GPU; menus, loading a map, a run, pause, results, course setter, import) and fails on any panic, which clippy can't catch. It needs the full release Bevy build, so it isn't in `scripts/check.sh`. Run it before merging game changes when you can; CI runs it after clippy. When you add a screen or a plugin, extend `crates/contour-game/src/smoke.rs` to visit it.
- Don't wait on full Bevy builds in cloud sessions; they take ages on 4 cores. The owner builds and tests `contour-game` on their own machine, and CI compiles Bevy on every push. Keep Bevy code small and careful, and say clearly when a Bevy change hasn't been compiled.

## Key decisions (see docs/design.md for the full list)

- **Import format is OCAD (.ocd) only.** OOM can save as .ocd, so we don't write an .omap reader. Support OCAD 9 and newer (the owner's own map is OCAD 9.4).
- **Courses:** Purple Pen (.ppen) and IOF XML 3.0.
- **Heights come from contours.** Assume no georeferencing and no LiDAR. Contour interval defaults to 5 m, with an override in the map import screen (sprint maps often use 1 m or 2.5 m).
- **Bush first (ISOM 2017-2), sprint (ISSprOM 2019-2) later.** Their symbol numbers overlap but don't mean the same thing, so the importer must know which standard a map uses.
- **Arch Linux first:** the owner runs Dusky (Hyprland, Wayland) with an AMD GPU. Bevy's `wayland` feature stays on. Windows later.
- **The repo is public, and proprietary.** No open-source licence: never add one. Never write the owner's surname, location, school, age or other personal details into any file, commit message or branch name. Never commit a map without written permission to share it: the owner's own maps live in `maps/local-*/`, which git ignores.
- Only `contour-game` depends on Bevy. Keep the other crates engine-free.
- Nothing goes in that would stop the game from being sold: CC0 assets, MIT/Apache crates.

## Working while the owner is away (standing instruction)

The owner is often asleep or away for hours while the usage limit runs out and the session auto-resumes, sometimes several times. Whatever happens, keep making progress:

- A resumed session, a "cancelled by user" or "stopped by the user" message, an agent that died, or any odd error is never a reason to stop. Unless the owner has said in their own words why they stopped something, treat it as accidental: save the agent's work on its branch, relaunch it, and carry on.
- Don't wait for answers. If a decision is needed, pick the sensible option, note it in the email and in the docs, and keep going.
- Work through docs/roadmap.md in order (Phases 0 to 7 are done; Phase 8 realistic art and sound is current, then Phase 9 forest perfected, and so on), merging finished work into `next` and `main` as described above.
- Email the owner ("[contour] ..." subject) on big updates: something ready to test, an agent relaunched, CI red, a decision taken that the owner may want to undo.
- Keep a 30-minute check-in scheduled (send_later) while agents run, and the hourly "keep going" routine enabled. Routines are bound to one session: in a new chat, create a new hourly routine bound to it and delete the old one (HANDOFF.md has the prompt and the old ID).
- The owner can pause this on purpose, in their own words ("we aren't gonna do anything else for the week", "I'm too close to the usage limit"). Then disable the routine, delete check-ins, and wait for them to say go. A pause they explain is real; an unexplained stop is not.
- Prefer Sonnet for agents; Opus only for genuinely hard parts.

## How the lead works (the owner asked for this)

The main session is the lead and reviewer. It doesn't write most of the code itself.

- **Features go to subagents** (Agent tool, Sonnet, `isolation: "worktree"`), one feature per agent, on a descriptively named branch. Briefs are short: the goal in the owner's words, the files that matter, the checks to run, "commit early and often", "don't touch X". Agents in worktrees share the build cache, so tell them to run `scripts/check.sh` and game clippy, not a full release build.
- **Small fixes the lead does directly** (a constant, a one-line bug, a doc edit, a setting). The owner said a whole subagent for those is a waste.
- **Review every agent diff** before merging: read it, run `cargo fmt --all`, `scripts/check.sh`, and game clippy (`cargo clippy -p contour-game --all-targets -- -D warnings`). Then merge into `next`, push, remove the worktree (`git worktree remove`, add `-f -f` if it's locked) and delete the merged branch.
- **When an agent dies** (rate limit, container restart, accidental stop), commit whatever is in its worktree, push it as `<branch>-wip`, and launch a new agent from that branch with a note on what's done. Don't restart from scratch.
- **When the owner says they're going to test**, fast-forward `main` to `next` and push, then email them what's new and what to look at. Check `main` really has what they expect; once they pulled and found features only on `next`.
- **Usage.** The lead's own tokens are the main cost, not the agents'. When the owner says usage is high (they paste `/usage`), run one agent at a time, keep briefs and reviews short, and don't start anything that can't finish before the limit. The weekly limit resets Monday 12:00 AM. If they ask to keep one agent and stop the rest, make the others commit and push first.
- **Emails** are short: what changed, how to test it (the exact `cargo run` line), anything decided for them.
- **Every decision gets written down** in `docs/design.md` or `docs/roadmap.md` in the same commit, so the next session doesn't re-ask.

## Build gotchas

- **Never put the same component twice in one Bevy spawn bundle.** It compiles, passes clippy, and panics at runtime ("duplicate components"). It has crashed the owner's game twice (`BackgroundColor` in the fade overlay, `Node` in setter labels). Spawn, then `.insert(...)` the second one.
- **Stale artefacts from deleted worktrees** cause clippy errors about code that exists ("no `build_tape` in the root") and tests that fail only in the full `check.sh` run (a test binary still pointing at a deleted worktree's `CARGO_MANIFEST_DIR`). Fix: `cargo clean -p contour-map -p contour-formats -p contour-terrain -p contour-rules -p contour-world -p contour-render -p contour-cli` (and `-p contour-game` for the shared `./target`), with `CARGO_TARGET_DIR=target-lite` for the check.sh build.
- **Changing the race start or a screen means updating `smoke.rs`.** The smoke test walks the runner, so it has to wait for "Go" (`wait_for_go()`); a new screen or plugin needs a visit added.
- **CI has a newer Rust than the cloud container.** CI installs Arch's `rust` package (1.99 on 12 October 2026, it ignores `rust-toolchain.toml`); the container had 1.97. New clippy lints then pass here and fail there (`chunks_exact_to_as_chunks` did). Run `rustup update stable` at the start of a session, or check with `cargo +1.99.0 clippy --workspace --all-targets -- -D warnings` (own `CARGO_TARGET_DIR`, it rebuilds Bevy) before pushing game code.
- `scripts/check.sh` builds into `target-lite/`, the game into `target/`. Both are gitignored (`/target-*/`).
- Never `git add -A`; add files by name so worktrees, renders and scratch files stay out.

## Research before guessing

When something follows a public standard (ISOM 2017-2, ISSprOM 2019-2, IOF control descriptions, IOF XML, OCAD and Purple Pen formats, Bevy APIs), look it up first: the IOF publishes its specifications, and Purple Pen and OOM are open source. Never draw a symbol or encode a rule from memory when the real spec is a search away. Say which source you used.

## The owner

Runs orienteering at national level, draws maps and sets courses. Trust their judgement on how terrain and rules should feel, and ask them when unsure.

- Tests on Arch (Dusky, Hyprland, Wayland), AMD RX 9070, Ryzen 5 9600X. Runs `cargo run --release -p contour-game` from the repo root. Their laptop is Windows: for PowerShell, write a .ps1 file and run it with `-File`, never inline commands with `$` variables.
- Gives feedback in quick bursts while playing. Write each point down (roadmap or design doc) before acting, and fix the small ones straight away.
- Will tell you when an idea is bad ("terrible", "couldn't care less"). Take it at face value and remove or drop it; don't argue for keeping it.
- A bad attempt at a feature is not the owner rejecting the feature. When they reject someone's work (another model's branch, an agent's first pass), the feature stays on the roadmap and gets done properly; only drop a feature when the owner says so about the feature itself. Breathing was nearly lost this way after the owner rejected a cheaper model's synthesised sounds.
- Wants to critique rather than design: "you have better judgement than me, you make it and I'll critique". Make a sensible first version instead of asking.
- Doesn't want to be waited on. Keep building on `next` while they test `main`.
- Times: always tell the owner times in their local time, never UTC.
- Writing to them: plain words, no em dashes, no buzzwords, no corporate tone. Their style rules are in their own Claude settings.
- Never store a colour preference about them ("they like X colour"). They go through phases and want things to look different each time.

## Test data

`maps/` (see `maps/README.md`). `maps/local-sprint` is the owner's real sprint map (local only, gitignored: tests that need it skip without it). `maps/puit-de-laven` is the bush test map (OCAD export from OOM). To hand-tune a map's 3D world, follow `docs/curating-maps.md`.

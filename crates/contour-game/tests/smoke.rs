//! Plays the whole game headless (no window, no GPU) and fails on any
//! panic: menus, loading a map, a run, pause, settings, results,
//! the course setter and the import screen. The playing is in
//! `src/smoke.rs`; this runs it as a child process, in the repository
//! folder (the maps are found there) and with the settings and saved runs
//! pointed at a throwaway folder.
//!
//! It loads a real map, which is slow without optimisation, so it only
//! runs in release builds: `cargo test --release -p contour-game --test
//! smoke` (or `scripts/smoke.sh`). Plain `cargo test` skips it.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// The longest the child may run before it is killed. The child has its
/// own, shorter limit; this one catches it hanging before it can use that.
const LIMIT: Duration = Duration::from_secs(1200);

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "loads a real map; run with --release (scripts/smoke.sh)"
)]
fn the_game_plays_through_headless() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let home = scratch_dir();
    let mut child = Command::new(env!("CARGO_BIN_EXE_contour-game"))
        .arg("--smoke")
        .current_dir(&repo)
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env("XDG_DATA_HOME", home.join("data"))
        .env("HOME", &home)
        // Keeps wgpu and winit from looking for a display that isn't there.
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("DISPLAY")
        .stdin(Stdio::null())
        .spawn()
        .expect("start contour-game --smoke");
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().expect("wait for contour-game") {
            break status;
        }
        if started.elapsed() > LIMIT {
            let _ = child.kill();
            let _ = child.wait();
            let _ = std::fs::remove_dir_all(&home);
            panic!("the smoke test was still running after {LIMIT:?}");
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    let _ = std::fs::remove_dir_all(&home);
    assert!(
        status.success(),
        "the smoke test failed ({status}); the panic is in the output above \
         (run `scripts/smoke.sh` to see all of it)"
    );
}

/// An empty folder of its own for this run's settings and saved runs.
fn scratch_dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("contour-smoke-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create a scratch folder");
    dir
}

//! The smoke test: plays the game through every screen with no window and
//! no GPU, and fails on any panic.
//!
//! clippy can't see Bevy's runtime panics (a bundle with the same component
//! twice, a system parameter that isn't there, a command on an entity that
//! is gone), and nobody can open a window in CI. So `contour-game --smoke`
//! builds the whole game headless (see `build_app` in `main.rs`: the real
//! plugins, but no window, renderer, audio or gamepads) and drives it by
//! hand, frame by frame, the way a player would: the keyboard through the
//! menus, the real loading of a map, a run (looking, walking,
//! sprinting, the map, a full course teleported punch by punch, a DSQ), the
//! pause menu and settings, the results, the course setter and the import
//! screen. Anything that panics takes the process down with it.
//!
//! Run it with `scripts/smoke.sh`; `tests/smoke.rs` runs it as a cargo
//! test (in release builds only, since loading a map is slow in debug).
//!
//! Time is simulated at 60 frames a second whatever the machine does, so
//! the fades and the race clock behave the same on every run. While a
//! background load is under way the driver sleeps a little each frame so
//! it doesn't spin.
//!
//! Needs `XDG_CONFIG_HOME` and `XDG_DATA_HOME` to point somewhere
//! disposable, because the game saves its settings and finished runs
//! there. `tests/smoke.rs` and `scripts/smoke.sh` do that.

use std::time::{Duration, Instant};

use bevy::app::PluginsState;
use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput, NativeKey};
use bevy::input::mouse::{MouseButtonInput, MouseMotion, MouseWheel};
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use bevy::window::PrimaryWindow;
use contour_rules::{PlayerSettings, RaceConfig, RaceResult, StartPhase};

use crate::fade::{Fade, FadeTo, Then};
use crate::loaded::Args;
use crate::race_ui::{Countdown, LastResult, RaceRes};
use crate::runner::{Disqualified, Player};
use crate::settings::Settings;
use crate::sim::Violation;
use crate::ui_style::{Focus, Focusable};
use crate::world::MapWorldBuilt;
use crate::{Game, MenuPage, Play, Screen, SetterPage};

/// One frame of simulated time.
const FRAME: Duration = Duration::from_millis(16);
/// The map every run is on, by folder name under `maps/`: your own sprint
/// map in `maps/local-sprint/` when it's there, otherwise Puit de Laven.
/// `SMOKE_MAP` picks another.
fn map() -> String {
    std::env::var("SMOKE_MAP").unwrap_or_else(|_| {
        let sprint = std::path::Path::new("maps/local-sprint/map.ocd");
        if sprint.exists() {
            "local-sprint"
        } else {
            "puit-de-laven"
        }
        .to_string()
    })
}
/// Longest to wait for a map to load, a world to build or a page to open.
const LOAD_LIMIT: Duration = Duration::from_secs(240);
/// Longest to wait for anything that should take a moment.
const QUICK_LIMIT: Duration = Duration::from_secs(60);
/// The whole smoke test must be done by now, or it is stuck.
const EVERYTHING_LIMIT: Duration = Duration::from_secs(900);

/// Plays the game through, exiting with an error on a failed expectation
/// and panicking (so the process fails) on any panic inside the game.
pub fn run() -> AppExit {
    for var in ["XDG_CONFIG_HOME", "XDG_DATA_HOME"] {
        if std::env::var_os(var).is_none_or(|v| v.is_empty()) {
            eprintln!(
                "error: --smoke saves settings and runs, so {var} must point at a disposable \
                 folder. Run scripts/smoke.sh, which does that."
            );
            return AppExit::error();
        }
    }
    // A hung load or a screen that never opens must fail, not hang CI.
    std::thread::spawn(|| {
        std::thread::sleep(EVERYTHING_LIMIT);
        eprintln!("smoke: FAILED, not done after {EVERYTHING_LIMIT:?}");
        std::process::exit(3);
    });
    let started = Instant::now();
    let mut smoke = Smoke::new();
    smoke.play();
    eprintln!(
        "smoke: passed, {} frames in {:.1} s",
        smoke.frames,
        started.elapsed().as_secs_f32()
    );
    AppExit::Success
}

struct Smoke {
    app: App,
    frames: u64,
    started: Instant,
}

impl Smoke {
    fn new() -> Self {
        let settings = Settings(PlayerSettings {
            // The menu flies over this map, and the run setup opens on it.
            last_map: Some(map()),
            // Off, so a stray step over a line doesn't end the walking test
            // early; the DSQ step turns it on.
            end_race_on_dsq: false,
            ..PlayerSettings::default()
        });
        let mut app = crate::build_app(true, settings, &Args::default());
        app.insert_resource(TimeUpdateStrategy::ManualDuration(FRAME));
        while app.plugins_state() == PluginsState::Adding {
            std::thread::sleep(Duration::from_millis(1));
        }
        app.finish();
        app.cleanup();
        Smoke {
            app,
            frames: 0,
            started: Instant::now(),
        }
    }

    // Driving the app.

    /// One frame.
    fn tick(&mut self) {
        self.app.update();
        self.frames += 1;
        if let Some(exit) = self.app.should_exit() {
            panic!("the game quit by itself: {exit:?}");
        }
    }

    fn frames(&mut self, n: u32) {
        for _ in 0..n {
            self.tick();
        }
    }

    /// Frames until `done`, which fails the test if it takes longer than
    /// `limit` in real time.
    fn wait(&mut self, what: &str, limit: Duration, done: impl Fn(&mut World) -> bool) {
        let start = Instant::now();
        while !done(self.app.world_mut()) {
            assert!(
                start.elapsed() < limit,
                "smoke: gave up after {limit:?} waiting for {what} (now {})",
                self.whereabouts()
            );
            self.tick();
            // Loads run on other threads; don't burn the CPU they need.
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Where the game is, for the log and for failures.
    fn whereabouts(&self) -> String {
        let world = self.app.world();
        let mut s = format!("{:?}", world.resource::<State<Screen>>().get());
        if let Some(p) = world.get_resource::<State<MenuPage>>() {
            s += &format!(" / {:?}", p.get());
        }
        if let Some(p) = world.get_resource::<State<SetterPage>>() {
            s += &format!(" / {:?}", p.get());
        }
        if let Some(p) = world.get_resource::<State<Play>>() {
            s += &format!(" / {:?}", p.get());
        }
        s
    }

    fn step(&self, what: &str) {
        eprintln!(
            "smoke: [{:5.1}s, frame {}] {what} ({})",
            self.started.elapsed().as_secs_f32(),
            self.frames,
            self.whereabouts()
        );
    }

    fn screen(world: &World) -> Screen {
        *world.resource::<State<Screen>>().get()
    }

    fn menu_page(world: &World) -> Option<MenuPage> {
        world.get_resource::<State<MenuPage>>().map(|s| *s.get())
    }

    fn setter_page(world: &World) -> Option<SetterPage> {
        world.get_resource::<State<SetterPage>>().map(|s| *s.get())
    }

    fn play_state(world: &World) -> Option<Play> {
        world.get_resource::<State<Play>>().map(|s| *s.get())
    }

    /// No fade is under way, so the menus take input.
    fn fade_idle(world: &World) -> bool {
        !world.resource::<Fade>().busy()
    }

    fn on_main_menu(world: &World) -> bool {
        Self::screen(world) == Screen::Menu
            && Self::menu_page(world) == Some(MenuPage::Main)
            && Self::fade_idle(world)
    }

    // Input.

    fn window(&mut self) -> Entity {
        let world = self.app.world_mut();
        let mut windows = world.query_filtered::<Entity, With<PrimaryWindow>>();
        windows
            .single(world)
            .expect("the primary window should exist as an entity")
    }

    fn key_event(&mut self, key_code: KeyCode, state: ButtonState) {
        let window = self.window();
        self.app.world_mut().write_message(KeyboardInput {
            key_code,
            logical_key: Key::Unidentified(NativeKey::Unidentified),
            state,
            text: None,
            repeat: false,
            window,
        });
    }

    /// Presses and releases a key over two frames.
    fn tap(&mut self, key: KeyCode) {
        self.key_event(key, ButtonState::Pressed);
        self.tick();
        self.key_event(key, ButtonState::Released);
        self.tick();
    }

    /// Holds keys for `frames` frames.
    fn hold(&mut self, keys: &[KeyCode], frames: u32) {
        for &k in keys {
            self.key_event(k, ButtonState::Pressed);
        }
        self.frames(frames);
        for &k in keys {
            self.key_event(k, ButtonState::Released);
        }
        self.tick();
    }

    fn mouse_button(&mut self, button: MouseButton, state: ButtonState) {
        let window = self.window();
        self.app.world_mut().write_message(MouseButtonInput {
            button,
            state,
            window,
        });
    }

    fn mouse_motion(&mut self, delta: Vec2) {
        self.app.world_mut().write_message(MouseMotion { delta });
    }

    fn mouse_wheel(&mut self, y: f32) {
        let window = self.window();
        self.app.world_mut().write_message(MouseWheel {
            unit: bevy::input::mouse::MouseScrollUnit::Line,
            x: 0.0,
            y,
            window,
            phase: bevy::input::touch::TouchPhase::Moved,
        });
    }

    /// The text of an entity and everything under it.
    fn text_under(world: &World, entity: Entity) -> String {
        let mut text = world
            .get::<Text>(entity)
            .map_or(String::new(), |t| t.0.clone());
        if let Some(children) = world.get::<Children>(entity) {
            for child in children.iter() {
                text.push(' ');
                text.push_str(&Self::text_under(world, child));
            }
        }
        text
    }

    /// The labels of the buttons on screen, for a failure message.
    fn button_labels(&mut self) -> Vec<String> {
        let world = self.app.world_mut();
        let found: Vec<Entity> = world
            .query_filtered::<Entity, With<Focusable>>()
            .iter(world)
            .collect();
        found
            .into_iter()
            .map(|e| Self::text_under(world, e).trim().to_string())
            .collect()
    }

    /// Whether a button whose label contains `label` (ignoring case) is up.
    fn has_button(world: &mut World, label: &str) -> bool {
        Self::find_button(world, label).is_some()
    }

    fn find_button(world: &mut World, label: &str) -> Option<(u8, u16)> {
        let label = label.to_lowercase();
        let found: Vec<(Entity, Focusable)> = world
            .query::<(Entity, &Focusable)>()
            .iter(world)
            .map(|(e, f)| (e, *f))
            .collect();
        let labelled: Vec<(String, Focusable)> = found
            .into_iter()
            .map(|(e, f)| (Self::text_under(world, e).trim().to_lowercase(), f))
            .collect();
        // The exact label, else one that has it in it.
        labelled
            .iter()
            .find(|(text, _)| *text == label)
            .or_else(|| labelled.iter().find(|(text, _)| text.contains(&label)))
            .map(|(_, f)| (f.column, f.row))
    }

    /// Focuses the button labelled `label` and presses Enter on it, once
    /// no fade is under way (the menus take no input during one).
    fn click(&mut self, label: &str) {
        // The page may still be coming up, so give the button a moment. A
        // button that never shows is a failure that lists what is there.
        let start = Instant::now();
        while !Self::has_button(self.app.world_mut(), label) {
            if start.elapsed() > QUICK_LIMIT {
                let labels = self.button_labels();
                panic!(
                    "smoke: no button \"{label}\" on {} (there are: {labels:?})",
                    self.whereabouts()
                );
            }
            self.tick();
        }
        self.wait("the fade to end before a click", QUICK_LIMIT, |w| {
            Self::fade_idle(w)
        });
        let at = Self::find_button(self.app.world_mut(), label)
            .unwrap_or_else(|| panic!("smoke: the button \"{label}\" went away"));
        self.app.world_mut().resource_mut::<Focus>().at = Some(at);
        self.tap(KeyCode::Enter);
    }

    // The script.

    fn play(&mut self) {
        self.step("opening on the main menu");
        // The first frames: the fade in, the map catalog being read, the
        // backdrop map starting to load.
        self.frames(200);
        assert_eq!(Self::screen(self.app.world()), Screen::Menu);
        assert_eq!(
            Self::menu_page(self.app.world()),
            Some(MenuPage::Main),
            "the game should open on the main menu"
        );

        self.step("waiting for the map behind the menu to load and its world to build");
        self.wait("the backdrop map", LOAD_LIMIT, |w| {
            w.contains_resource::<MapWorldBuilt>()
        });
        // The drone shots fly over it, and a cut or two happens.
        self.frames(400);
        assert!(self.app.world().contains_resource::<Game>());

        self.menu_settings();
        self.run_setup_and_start();
        self.running_first_time();
        self.pause_and_settings();
        self.dsq_and_results();
        self.course_setter();
        self.import_screen();

        self.step("back on the main menu, last frames");
        self.frames(200);
    }

    /// Main menu, Settings, change every value, back.
    fn menu_settings(&mut self) {
        self.step("settings from the main menu");
        self.click("Settings");
        self.wait("the settings page", QUICK_LIMIT, |w| {
            Self::menu_page(w) == Some(MenuPage::Settings)
        });
        self.frames(30);
        self.change_every_setting();
        self.tap(KeyCode::Escape);
        self.wait("the main menu", QUICK_LIMIT, |w| {
            Self::menu_page(w) == Some(MenuPage::Main)
        });
        self.frames(30);
    }

    /// On a settings page: step each row up, then back down, then leave
    /// the settings as they were.
    fn change_every_setting(&mut self) {
        // The page has 10 value rows and Back; the focus stops at the ends,
        // so a few taps over the count do no harm. Count again when a row
        // is added.
        const TAPS: usize = 12;
        for key in [KeyCode::ArrowRight, KeyCode::ArrowLeft] {
            for _ in 0..TAPS {
                self.tap(key);
                self.tap(KeyCode::ArrowDown);
            }
            for _ in 0..TAPS {
                self.tap(KeyCode::ArrowUp);
            }
        }
        self.frames(10);
        // The toggles are back where they were, bar the one a DSQ test needs.
        let mut settings = self.app.world_mut().resource_mut::<Settings>();
        settings.end_race_on_dsq = false;
    }

    /// Run, the setup page, Start on the picked map and course, loading.
    fn run_setup_and_start(&mut self) {
        self.step("run setup");
        self.click("Run");
        self.wait("the run setup page", QUICK_LIMIT, |w| {
            Self::menu_page(w) == Some(MenuPage::RunSetup)
        });
        // The map list, the course previews being drawn.
        self.frames(120);
        // Esc and back in once, then on: map, course, Start.
        self.tap(KeyCode::Escape);
        self.wait("the main menu again", QUICK_LIMIT, |w| {
            Self::menu_page(w) == Some(MenuPage::Main)
        });
        self.click("Run");
        self.wait("the run setup page", QUICK_LIMIT, |w| {
            Self::menu_page(w) == Some(MenuPage::RunSetup)
        });
        self.frames(60);
        self.step("starting the run (Enter on the map, the course, Start)");
        for _ in 0..3 {
            self.wait("the fade to end", QUICK_LIMIT, |w| Self::fade_idle(w));
            self.tap(KeyCode::Enter);
            self.frames(5);
            if Self::screen(self.app.world()) != Screen::Menu {
                break;
            }
        }
        self.wait("the loading screen", QUICK_LIMIT, |w| {
            matches!(Self::screen(w), Screen::Loading | Screen::Running)
        });
        self.step("loading");
        self.wait("the run to start", LOAD_LIMIT, |w| {
            Self::screen(w) == Screen::Running && w.contains_resource::<MapWorldBuilt>()
        });
        let game = self.app.world().resource::<Game>();
        assert_eq!(game.name, map(), "ran a different map than {}", map());
    }

    /// Looking, walking, sprinting, the map and the compass, restart, then
    /// a full course punched flag by flag to the finish.
    fn running_first_time(&mut self) {
        self.step("running: settling");
        self.wait("the run on screen", QUICK_LIMIT, |w| {
            Self::play_state(w) == Some(Play::Running) && Self::fade_idle(w)
        });
        self.frames(60);

        self.step("running: start countdown");
        self.wait_for_go();

        self.step("running: looking and walking");
        let start = self.app.world().resource::<Player>().pos;
        for _ in 0..30 {
            self.mouse_motion(Vec2::new(6.0, -1.0));
            self.tick();
        }
        self.hold(&[KeyCode::KeyW], 120);
        self.hold(&[KeyCode::KeyW, KeyCode::ShiftLeft], 90);
        self.hold(&[KeyCode::KeyA], 30);
        self.hold(&[KeyCode::KeyS, KeyCode::KeyD], 30);
        self.hold(&[KeyCode::KeyW, KeyCode::Space], 20);
        let moved = self.app.world().resource::<Player>().pos.distance(start);
        eprintln!("smoke: the runner moved {moved:.1} m");
        assert!(
            moved > 0.5,
            "the runner never moved: the mouse isn't captured or walking is broken"
        );

        self.step("running: the map, the compass, the wheel");
        self.mouse_button(MouseButton::Right, ButtonState::Pressed);
        self.frames(30);
        for _ in 0..4 {
            self.mouse_wheel(1.0);
            self.frames(5);
        }
        for _ in 0..4 {
            self.mouse_wheel(-1.0);
            self.frames(5);
        }
        self.mouse_button(MouseButton::Right, ButtonState::Released);
        self.frames(20);
        self.tap(KeyCode::KeyC);
        self.frames(30);
        self.tap(KeyCode::KeyC);
        self.frames(20);

        self.step("running: restart with R");
        self.tap(KeyCode::KeyR);
        self.wait("the restart to finish", QUICK_LIMIT, |w| {
            Self::play_state(w) == Some(Play::Running) && Self::fade_idle(w)
        });
        self.frames(30);

        self.step("running: the whole course, punch by punch");
        self.run_whole_course();
        self.wait("the results screen", QUICK_LIMIT, |w| {
            Self::play_state(w) == Some(Play::Results)
        });
        let result = self.app.world().resource::<LastResult>();
        assert!(
            matches!(result.result, RaceResult::Ok),
            "running every control in order should finish cleanly, got {:?}",
            result.result
        );
        self.step("results of a clean finish");
        self.frames(120);
    }

    /// The runner can't move, and the race doesn't start, until the start
    /// countdown reaches zero.
    fn wait_for_go(&mut self) {
        self.wait("the start countdown to reach Go", QUICK_LIMIT, |w| {
            matches!(
                w.resource::<Countdown>().0.phase(),
                StartPhase::Go | StartPhase::Started
            )
        });
    }

    /// Puts the runner on the start, each flag in turn, then the finish.
    fn run_whole_course(&mut self) {
        self.wait_for_go();
        let (start, flags, finish) = {
            let course = &self.app.world().resource::<Game>().course;
            (course.start, course.flags.clone(), course.finish)
        };
        let mut spots = vec![start];
        // The clock starts on leaving the start, so go to the first flag
        // before anything else.
        spots.extend(flags);
        for spot in spots {
            self.app.world_mut().resource_mut::<Player>().pos = spot;
            self.frames(6);
        }
        // The finish can't be reached in the first seconds of a course
        // (`RaceConfig::finish_lockout_s`), and the flags took far less.
        self.wait("the finish lockout to pass", QUICK_LIMIT, |w| {
            w.resource::<RaceRes>().elapsed_s() >= RaceConfig::default().finish_lockout_s
        });
        self.app.world_mut().resource_mut::<Player>().pos = finish;
        self.frames(6);
        // Stand about while the finish is seen.
        self.frames(10);
        let race = self.app.world().resource::<RaceRes>();
        assert_eq!(
            race.state(),
            contour_rules::RaceState::Finished,
            "the race should be over after the finish"
        );
    }

    /// Run again, then pause, settings from the pause menu, resume.
    fn pause_and_settings(&mut self) {
        self.step("results: run again");
        self.click("Run again");
        self.wait("the second run", QUICK_LIMIT, |w| {
            Self::play_state(w) == Some(Play::Running) && Self::fade_idle(w)
        });
        self.frames(60);
        self.hold(&[KeyCode::KeyW], 60);

        self.step("pause");
        self.tap(KeyCode::Escape);
        self.wait("the pause menu", QUICK_LIMIT, |w| {
            Self::play_state(w) == Some(Play::Paused)
        });
        self.frames(60);

        self.step("settings from the pause menu");
        self.click("Settings");
        self.wait("the settings page", QUICK_LIMIT, |w| {
            Self::play_state(w) == Some(Play::Settings)
        });
        self.frames(30);
        self.change_every_setting();
        self.tap(KeyCode::Escape);
        self.wait("the pause menu again", QUICK_LIMIT, |w| {
            Self::play_state(w) == Some(Play::Paused)
        });
        self.frames(30);

        self.step("resume");
        self.click("Resume");
        self.wait("the run again", QUICK_LIMIT, |w| {
            Self::play_state(w) == Some(Play::Running)
        });
        self.frames(60);

        self.step("pause and restart from the pause menu");
        self.tap(KeyCode::Escape);
        self.wait("the pause menu", QUICK_LIMIT, |w| {
            Self::play_state(w) == Some(Play::Paused)
        });
        self.frames(20);
        self.click("Restart");
        self.wait("the restarted run", QUICK_LIMIT, |w| {
            Self::play_state(w) == Some(Play::Running) && Self::fade_idle(w)
        });
        self.frames(30);
    }

    /// A DSQ ends the run; results; back to the menu.
    fn dsq_and_results(&mut self) {
        self.step("a DSQ");
        // Leave the start so the race is under way.
        let (start, first) = {
            let game = self.app.world().resource::<Game>();
            (
                game.course.start,
                game.course
                    .flags
                    .first()
                    .copied()
                    .unwrap_or(game.course.finish),
            )
        };
        self.app.world_mut().resource_mut::<Player>().pos = start;
        self.frames(5);
        self.app.world_mut().resource_mut::<Player>().pos = first;
        self.frames(10);
        // A DSQ ends the run at once, so the DSQ results can be reached.
        self.app
            .world_mut()
            .resource_mut::<Settings>()
            .end_race_on_dsq = true;
        self.app
            .world_mut()
            .write_message(Disqualified(Violation::CrossedLine));
        self.wait("the results of a DSQ", QUICK_LIMIT, |w| {
            Self::play_state(w) == Some(Play::Results)
        });
        let result = self.app.world().resource::<LastResult>();
        assert!(
            matches!(result.result, RaceResult::Dsq { .. }),
            "expected a DSQ, got {:?}",
            result.result
        );
        self.frames(120);

        self.step("results: back to the menu");
        self.click("Back to menu");
        self.wait("the main menu", QUICK_LIMIT, |w| Self::on_main_menu(w));
        // The map stays built behind the menu.
        assert!(self.app.world().contains_resource::<MapWorldBuilt>());
        self.frames(300);
    }

    /// The course setter: the pick page, opening a map, the editor.
    fn course_setter(&mut self) {
        self.step("course setter");
        self.click("Course setter");
        self.wait("the course setter", QUICK_LIMIT, |w| {
            Self::screen(w) == Screen::Setter && Self::setter_page(w) == Some(SetterPage::Pick)
        });
        self.frames(60);
        self.step("course setter: open the map");
        self.click("Open");
        self.wait("the course editor", QUICK_LIMIT, |w| {
            Self::setter_page(w) == Some(SetterPage::Edit)
        });
        self.step("course setter: editing");
        // The map is drawn in the background, then laid out and fitted.
        let drawing = Instant::now();
        while drawing.elapsed() < Duration::from_secs(8) {
            self.tick();
            std::thread::sleep(Duration::from_millis(2));
        }
        self.frames(60);
        for _ in 0..5 {
            self.mouse_wheel(1.0);
            self.frames(3);
        }
        for key in [
            KeyCode::Digit2,
            KeyCode::Digit3,
            KeyCode::Digit4,
            KeyCode::Digit1,
        ] {
            self.tap(key);
            self.frames(5);
        }
        self.frames(60);

        self.step("course setter: leaving");
        self.app
            .world_mut()
            .write_message(FadeTo(Then::Screen(Screen::Menu)));
        self.wait("the main menu", QUICK_LIMIT, |w| Self::on_main_menu(w));
        self.frames(60);
    }

    /// The import screen: open, let its jobs run, leave.
    fn import_screen(&mut self) {
        self.step("import screen");
        self.click("Import");
        self.wait("the import screen", QUICK_LIMIT, |w| {
            Self::menu_page(w) == Some(MenuPage::Import)
        });
        // The paper map and the heights are worked out in the background.
        let working = Instant::now();
        while working.elapsed() < Duration::from_secs(10) {
            self.tick();
            std::thread::sleep(Duration::from_millis(2));
        }
        self.frames(60);
        self.mouse_wheel(1.0);
        self.frames(10);
        self.mouse_wheel(-1.0);
        self.frames(10);
        self.tap(KeyCode::Escape);
        self.wait("the main menu", QUICK_LIMIT, |w| {
            Self::menu_page(w) == Some(MenuPage::Main)
        });
        self.frames(60);
    }
}

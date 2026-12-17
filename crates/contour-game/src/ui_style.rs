//! The look shared by every menu, and keyboard and mouse navigation.
//!
//! The menus look like a printed orienteering map: off-white paper, black
//! text, thin rules, and the course overprint purple as the only accent
//! (the selected item, the focus ring and the main button). No gradients,
//! no rounded corners. Sizes are in "design pixels" for a 1920 by 1080
//! window; [`UiScale`] scales them so that whole window fits the real one.
//!
//! Navigation works on a grid: every [`Focusable`] has a column and a row.
//! Arrows or WASD move the focus, Enter or Space activates, Esc goes back.
//! A [`Stepper`] row (a value with - and + buttons) takes left and right
//! itself. The mouse focuses what it hovers and activates what it clicks.
//! Focus is kept as a grid position, so a screen can be rebuilt without
//! losing it.

use bevy::input::mouse::AccumulatedMouseMotion;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use contour_render::COURSE_PURPLE;

/// Paper, ink and rules, as on a printed map.
pub const PAPER: Color = Color::srgb_u8(246, 243, 234);
/// Paper a shade darker, for hovered buttons and wells.
pub const PAPER_SHADE: Color = Color::srgb_u8(235, 230, 218);
pub const INK: Color = Color::srgb_u8(29, 29, 27);
/// Secondary text.
pub const MUTED: Color = Color::srgb_u8(104, 100, 92);
/// Thin rules between rows and around panels.
pub const RULE: Color = Color::srgb_u8(196, 189, 174);
/// Behind the pause menu: the world dimmed.
pub const SCRIM: Color = Color::srgba(0.07, 0.07, 0.06, 0.45);

/// The course overprint purple, the same colour the map renderer prints.
pub fn purple() -> Color {
    let [r, g, b] = COURSE_PURPLE.to_srgb();
    Color::srgb_u8(r, g, b)
}

/// The selected row: a tenth of purple over the paper.
pub fn purple_tint() -> Color {
    let [r, g, b] = COURSE_PURPLE.to_srgb();
    let mix = |paper: u8, ink: u8| (f32::from(paper) * 0.88 + f32::from(ink) * 0.12).round() as u8;
    Color::srgb_u8(mix(246, r), mix(243, g), mix(234, b))
}

/// Text sizes, design pixels.
pub const TITLE: f32 = 96.0;
pub const HEADING: f32 = 56.0;
pub const SUBHEADING: f32 = 30.0;
pub const BODY: f32 = 24.0;
pub const SMALL: f32 = 18.0;
pub const LABEL: f32 = 16.0;

/// The window the design pixels are drawn for.
const DESIGN_HEIGHT: f32 = 1080.0;
const DESIGN_WIDTH: f32 = 1920.0;
/// Height of a button or list row.
pub const BUTTON_HEIGHT: f32 = 60.0;
/// The focus ring: its width, and on a filled button the gap between the
/// ring and the edge. The ring is drawn inside the node, never outside, so
/// a parent that clips (a scrolling column, a panel edge, the window edge)
/// cannot cut it off.
const RING_WIDTH: f32 = 3.0;
const RING_GAP: f32 = 3.0;
/// Width of the purple bar on the left of a selected row.
const SELECTED_BAR: f32 = 5.0;

/// A place in the navigation grid.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
#[require(Button, BackgroundColor, Outline = no_ring())]
pub struct Focusable {
    pub column: u8,
    pub row: u16,
}

/// The focus ring, hidden until focused. A negative offset puts the
/// outline inside the node's edge.
fn no_ring() -> Outline {
    Outline::new(px(RING_WIDTH), px(-RING_WIDTH), Color::NONE)
}

impl Focusable {
    pub fn at(column: u8, row: u16) -> Self {
        Focusable { column, row }
    }

    fn key(&self) -> (u8, u16) {
        (self.column, self.row)
    }
}

/// Where focus goes when a screen opens.
#[derive(Component)]
pub struct DefaultFocus;

/// A row in a list that is the chosen one (a map, a course). Moving into
/// its column lands on it.
#[derive(Component)]
pub struct Selected;

/// A row whose value changes with left and right (or its - and + buttons).
#[derive(Component)]
pub struct Stepper;

/// The text showing a [`Stepper`] row's value. Screens update its text in
/// place when the value changes, rather than rebuilding the page.
#[derive(Component)]
pub struct StepValue(pub Entity);

/// The - or + button of a [`Stepper`] row.
#[derive(Component)]
pub struct StepButton {
    pub row: Entity,
    pub by: i32,
}

/// The look of a focusable.
#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    /// Purple fill, paper text: the one main action on a screen.
    Primary,
    /// Paper with a thin ink border.
    Plain,
    /// A row in a list, with a rule under it.
    Row,
}

/// The focused grid position, and whether the keyboard put it there (a
/// list follows keyboard focus with its selection; the mouse only selects
/// on click).
#[derive(Resource, Default)]
pub struct Focus {
    pub at: Option<(u8, u16)>,
    pub by_keyboard: bool,
}

impl Focus {
    pub fn set(&mut self, f: Focusable) {
        self.at = Some(f.key());
        self.by_keyboard = false;
    }

    pub fn is(&self, f: &Focusable) -> bool {
        self.at == Some(f.key())
    }
}

/// What the player did in the menus this frame. Filled afresh in
/// `PreUpdate`, before the frame's state change, and read in `Update`, so
/// a screen never sees a key press meant for the screen before it (as a
/// message could, since messages live for two frames).
#[derive(Resource, Default)]
pub struct UiInput {
    /// Enter, Space or a click on a focusable.
    pub activated: Vec<Entity>,
    /// Left or right on a [`Stepper`] (or its buttons): the row and +1/-1.
    pub steps: Vec<(Entity, i32)>,
    /// Esc.
    pub back: bool,
}

pub struct UiStylePlugin;

impl Plugin for UiStylePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Focus>()
            .init_resource::<UiInput>()
            .add_systems(
                PreUpdate,
                (
                    clear_input,
                    keep_focus,
                    mouse,
                    keyboard,
                    crate::fade::block_input,
                )
                    .chain()
                    .after(bevy::ui::UiSystems::Focus),
            )
            .add_systems(
                Update,
                (
                    scale_with_window,
                    show_focus,
                    fit_images,
                    shade_step_buttons,
                ),
            );
    }
}

fn clear_input(mut input: ResMut<UiInput>) {
    input.activated.clear();
    input.steps.clear();
    input.back = false;
}

/// Scales the design pixels so the whole design window (1920 by 1080)
/// fits the real one, whatever its size or shape: a screen then lays out
/// the same in a small window and in fullscreen.
fn scale_with_window(window: Single<&Window, With<PrimaryWindow>>, mut ui_scale: ResMut<UiScale>) {
    let scale = (window.height() / DESIGN_HEIGHT)
        .min(window.width() / DESIGN_WIDTH)
        .clamp(0.5, 4.0);
    if (ui_scale.0 - scale).abs() > 1e-3 {
        ui_scale.0 = scale;
    }
}

/// Puts the focus somewhere valid when the screen changes under it.
fn keep_focus(mut focus: ResMut<Focus>, all: Query<(&Focusable, Has<DefaultFocus>)>) {
    if focus
        .at
        .is_some_and(|at| all.iter().any(|(f, _)| f.key() == at))
    {
        return;
    }
    let first = all
        .iter()
        .filter(|(_, default)| *default)
        .map(|(f, _)| f.key())
        .min()
        .or_else(|| all.iter().map(|(f, _)| f.key()).min());
    if focus.at != first {
        focus.at = first;
        focus.by_keyboard = false;
    }
}

/// Moving the mouse focuses what it is over; a click activates. Focus only
/// follows the mouse when it moves, so a screen rebuilt under a resting
/// pointer doesn't steal the keyboard's focus.
fn mouse(
    motion: Res<AccumulatedMouseMotion>,
    mut focus: ResMut<Focus>,
    rows: Query<(Entity, &Focusable, Ref<Interaction>)>,
    steps: Query<(&StepButton, Ref<Interaction>)>,
    owners: Query<&Focusable>,
    mut input: ResMut<UiInput>,
) {
    let moved = motion.delta != Vec2::ZERO;
    for (entity, f, interaction) in &rows {
        if moved && *interaction != Interaction::None && !focus.is(f) {
            focus.set(*f);
        }
        if *interaction == Interaction::Pressed && interaction.is_changed() {
            focus.set(*f);
            input.activated.push(entity);
        }
    }
    for (button, interaction) in &steps {
        let Ok(f) = owners.get(button.row) else {
            continue;
        };
        if moved && *interaction != Interaction::None && !focus.is(f) {
            focus.set(*f);
        }
        if *interaction == Interaction::Pressed && interaction.is_changed() {
            focus.set(*f);
            input.steps.push((button.row, button.by));
        }
    }
}

/// Arrows or WASD move, Enter or Space activates, Esc goes back, Tab
/// moves to the next column.
fn keyboard(
    keys: Res<ButtonInput<KeyCode>>,
    mut focus: ResMut<Focus>,
    all: Query<(Entity, &Focusable, Has<Selected>, Has<Stepper>)>,
    mut input: ResMut<UiInput>,
) {
    let pressed = |codes: &[KeyCode]| codes.iter().any(|k| keys.just_pressed(*k));
    if pressed(&[KeyCode::Escape]) {
        input.back = true;
    }
    let Some(at) = focus.at else {
        return;
    };
    let Some((entity, current, _, stepper)) = all.iter().find(|(_, f, _, _)| f.key() == at) else {
        return;
    };
    let up = pressed(&[KeyCode::ArrowUp, KeyCode::KeyW]);
    let down = pressed(&[KeyCode::ArrowDown, KeyCode::KeyS]);
    let left = pressed(&[KeyCode::ArrowLeft, KeyCode::KeyA]);
    let right = pressed(&[KeyCode::ArrowRight, KeyCode::KeyD]);
    let tab = pressed(&[KeyCode::Tab]);

    if pressed(&[KeyCode::Enter, KeyCode::NumpadEnter, KeyCode::Space]) {
        input.activated.push(entity);
        return;
    }
    if stepper && (left || right) {
        input.steps.push((entity, if right { 1 } else { -1 }));
        return;
    }

    let mut target = None;
    if up || down {
        // The nearest row above or below in the same column.
        let same = all
            .iter()
            .map(|(_, f, _, _)| *f)
            .filter(|f| f.column == current.column);
        target = if up {
            same.filter(|f| f.row < current.row).max_by_key(|f| f.row)
        } else {
            same.filter(|f| f.row > current.row).min_by_key(|f| f.row)
        };
    } else if left || right || tab {
        // The next column over (Tab wraps round), landing on its selected
        // row, else the row nearest the current one.
        let mut columns: Vec<u8> = all.iter().map(|(_, f, _, _)| f.column).collect();
        columns.sort_unstable();
        columns.dedup();
        let column = if left {
            columns.iter().rev().find(|c| **c < current.column).copied()
        } else {
            columns
                .iter()
                .find(|c| **c > current.column)
                .copied()
                .or_else(|| tab.then(|| columns.first().copied()).flatten())
        };
        if let Some(column) = column {
            let candidates: Vec<(Focusable, bool)> = all
                .iter()
                .filter(|(_, f, _, _)| f.column == column)
                .map(|(_, f, selected, _)| (*f, selected))
                .collect();
            target = candidates
                .iter()
                .find(|(_, selected)| *selected)
                .or_else(|| {
                    candidates
                        .iter()
                        .min_by_key(|(f, _)| f.row.abs_diff(current.row))
                })
                .map(|(f, _)| *f);
        }
    }
    if let Some(t) = target {
        focus.at = Some(t.key());
        focus.by_keyboard = true;
    }
}

/// Draws the focus ring and the hover shade.
/// What [`show_focus`] reads and paints on each focusable.
type FocusLook<'a> = (
    &'a Focusable,
    &'a Interaction,
    Option<&'a Look>,
    Has<Selected>,
    &'a mut Outline,
    &'a mut BackgroundColor,
);

fn show_focus(focus: Res<Focus>, mut all: Query<FocusLook>) {
    for (f, interaction, look, selected, mut outline, mut bg) in &mut all {
        // A filled button is purple already, so its ring is paper, set in
        // from the edge to show as a frame inside it.
        let (ring, offset) = match look {
            Some(Look::Primary) => (PAPER, px(-(RING_WIDTH + RING_GAP))),
            _ => (purple(), px(-RING_WIDTH)),
        };
        let ring = if focus.is(f) { ring } else { Color::NONE };
        if outline.color != ring {
            outline.color = ring;
        }
        if outline.offset != offset {
            outline.offset = offset;
        }
        let hovered = *interaction != Interaction::None;
        let fill = match look {
            Some(Look::Primary) => purple(),
            Some(Look::Plain) | Some(Look::Row) if selected => purple_tint(),
            Some(Look::Plain) | Some(Look::Row) if hovered => PAPER_SHADE,
            _ => Color::NONE,
        };
        if bg.0 != fill {
            bg.0 = fill;
        }
    }
}

/// An image node that keeps its shape and fits inside its parent, centred.
/// The parent's size must not depend on the image (give it a flex size).
#[derive(Component)]
pub struct FitImage {
    /// Width over height.
    pub aspect: f32,
}

fn fit_images(mut images: Query<(&FitImage, &ChildOf, &mut Node)>, parents: Query<&ComputedNode>) {
    for (fit, parent, mut node) in &mut images {
        let Ok(area) = parents.get(parent.parent()) else {
            continue;
        };
        // Physical pixels to the UI's own pixels.
        let size = area.size() * area.inverse_scale_factor();
        if size.x <= 1.0 || size.y <= 1.0 || fit.aspect <= 0.0 {
            continue;
        }
        let (w, h) = if size.x / size.y > fit.aspect {
            (size.y * fit.aspect, size.y)
        } else {
            (size.x, size.x / fit.aspect)
        };
        let want = (px(w), px(h), px((size.x - w) / 2.0), px((size.y - h) / 2.0));
        if (node.width, node.height, node.left, node.top) != want {
            node.position_type = PositionType::Absolute;
            (node.width, node.height, node.left, node.top) = want;
        }
    }
}

/// Text in a given size and colour.
pub fn text(s: impl Into<String>, size: f32, color: Color) -> impl Bundle {
    (
        Text::new(s),
        TextFont::from_font_size(size),
        TextColor(color),
    )
}

/// A focusable button with a label, left-aligned.
pub fn button(label: impl Into<String>, look: Look, at: Focusable) -> impl Bundle {
    let (fg, border) = match look {
        Look::Primary => (PAPER, Color::NONE),
        Look::Plain => (INK, INK),
        Look::Row => (INK, Color::NONE),
    };
    (
        at,
        look,
        Node {
            height: px(BUTTON_HEIGHT),
            padding: UiRect::horizontal(px(24)),
            border: UiRect::all(px(1)),
            align_items: AlignItems::Center,
            justify_content: JustifyContent::FlexStart,
            ..default()
        },
        BorderColor::all(border),
        BackgroundColor(Color::NONE),
        children![text(label, BODY, fg)],
    )
}

/// A list row: a purple bar on the left when selected, a rule underneath.
pub fn row_node(selected: bool) -> impl Bundle {
    (
        Look::Row,
        Node {
            flex_direction: FlexDirection::Column,
            justify_content: JustifyContent::Center,
            min_height: px(BUTTON_HEIGHT),
            padding: UiRect {
                left: px(18),
                right: px(16),
                top: px(8),
                bottom: px(8),
            },
            border: UiRect {
                left: px(SELECTED_BAR),
                bottom: px(1),
                ..default()
            },
            ..default()
        },
        BorderColor {
            left: if selected { purple() } else { Color::NONE },
            bottom: RULE,
            top: Color::NONE,
            right: Color::NONE,
        },
        BackgroundColor(Color::NONE),
    )
}

/// A thin horizontal rule.
pub fn rule() -> impl Bundle {
    (
        Node {
            height: px(1),
            width: percent(100),
            ..default()
        },
        BackgroundColor(RULE),
    )
}

/// A small heading above a column, like a map legend's.
pub fn label(s: impl Into<String>) -> impl Bundle {
    label_below(s, 0.0)
}

/// A `label` with room above it. (Not a `label` plus a `Node`: a bundle
/// with two `Node`s panics when it is spawned.)
pub fn label_below(s: impl Into<String>, top: f32) -> impl Bundle {
    (
        text(s.into().to_uppercase(), LABEL, MUTED),
        Node {
            margin: UiRect {
                top: px(top),
                bottom: px(10),
                ..default()
            },
            ..default()
        },
    )
}

/// A paper panel with a thin ink border.
pub fn panel(node: Node) -> impl Bundle {
    (
        Node {
            flex_direction: FlexDirection::Column,
            border: UiRect::all(px(1)),
            padding: UiRect::all(px(48)),
            ..node
        },
        BackgroundColor(PAPER),
        BorderColor::all(INK),
    )
}

/// A full-window root node for a screen, drawn above the game's own text
/// (higher `z` is on top). `node` sets the layout inside.
pub fn screen_root(z: i32, node: Node) -> impl Bundle {
    (
        Node {
            position_type: PositionType::Absolute,
            left: px(0),
            top: px(0),
            width: percent(100),
            height: percent(100),
            ..node
        },
        GlobalZIndex(z),
    )
}

/// The gap at the left of the window for a panel, and at the top and
/// bottom of a screen, in design pixels (6 percent of 1920 and 5 percent of
/// 1080). They are plain pixels, not `vw` and `vh`: those follow the
/// window's shape, so the same page sat differently in a window and in
/// fullscreen.
pub const MARGIN_X: f32 = 115.0;
pub const MARGIN_Y: f32 = 54.0;

/// A root that puts one panel at the left of the window, centred top to
/// bottom, like a legend on a map sheet.
pub fn left_panel_root(z: i32) -> impl Bundle {
    screen_root(
        z,
        Node {
            align_items: AlignItems::Center,
            padding: UiRect::left(px(MARGIN_X)),
            ..default()
        },
    )
}

/// Like [`left_panel_root`], but the panel hangs from the top margin
/// instead of being centred. Use it for a page whose height depends on how
/// its text wraps (that differs a little with the window's size, since the
/// text is laid out in whole pixels): nothing above the part that changes
/// moves.
pub fn left_panel_root_from_top(z: i32) -> impl Bundle {
    screen_root(
        z,
        Node {
            align_items: AlignItems::FlexStart,
            padding: UiRect {
                left: px(MARGIN_X),
                top: px(MARGIN_Y),
                ..default()
            },
            ..default()
        },
    )
}

/// A - or + button for a stepper row, drawn with bars rather than glyphs.
pub fn spawn_step_button(commands: &mut Commands, row: Entity, by: i32) -> Entity {
    let size = 44.0;
    let bar = |w: f32, h: f32| {
        (
            Node {
                position_type: PositionType::Absolute,
                width: px(w),
                height: px(h),
                left: px((size - 2.0 - w) / 2.0),
                top: px((size - 2.0 - h) / 2.0),
                ..default()
            },
            BackgroundColor(INK),
        )
    };
    let button = commands
        .spawn((
            Button,
            StepButton { row, by },
            Node {
                width: px(size),
                height: px(size),
                border: UiRect::all(px(1)),
                flex_shrink: 0.0,
                ..default()
            },
            BorderColor::all(INK),
            BackgroundColor(Color::NONE),
            children![bar(16.0, 2.0)],
        ))
        .id();
    if by > 0 {
        commands.spawn((bar(2.0, 16.0), ChildOf(button)));
    }
    button
}

/// Shades a hovered - or + button.
type StepButtonChanged = (With<StepButton>, Changed<Interaction>);

fn shade_step_buttons(mut buttons: Query<(&Interaction, &mut BackgroundColor), StepButtonChanged>) {
    for (interaction, mut bg) in &mut buttons {
        bg.0 = if *interaction == Interaction::None {
            Color::NONE
        } else {
            PAPER_SHADE
        };
    }
}

/// A stepper row: a name and a note on the left, then - value + on the
/// right. Returns the row.
pub fn spawn_stepper(
    commands: &mut Commands,
    parent: Entity,
    at: Focusable,
    name: &str,
    value: String,
    note: Option<&str>,
) -> Entity {
    spawn_stepper_wide(commands, parent, at, name, value, note, 150.0)
}

/// A [`spawn_stepper`] row whose value has `value_width` design pixels to
/// itself, for values longer than a pace.
pub fn spawn_stepper_wide(
    commands: &mut Commands,
    parent: Entity,
    at: Focusable,
    name: &str,
    value: String,
    note: Option<&str>,
    value_width: f32,
) -> Entity {
    let row = commands
        .spawn((
            at,
            Stepper,
            Look::Row,
            Node {
                align_items: AlignItems::Center,
                column_gap: px(16),
                min_height: px(BUTTON_HEIGHT + 12.0),
                padding: UiRect::horizontal(px(18)),
                border: UiRect::bottom(px(1)),
                ..default()
            },
            BorderColor {
                bottom: RULE,
                ..BorderColor::DEFAULT
            },
            BackgroundColor(Color::NONE),
            ChildOf(parent),
        ))
        .id();
    commands.spawn((
        Node {
            flex_direction: FlexDirection::Column,
            flex_grow: 1.0,
            ..default()
        },
        ChildOf(row),
        children![
            text(name, BODY, INK),
            text(note.unwrap_or_default(), LABEL, MUTED),
        ],
    ));
    let minus = spawn_step_button(commands, row, -1);
    commands.entity(minus).insert(ChildOf(row));
    commands.spawn((
        StepValue(row),
        text(value, BODY, INK),
        TextLayout::justify(Justify::Center),
        Node {
            width: px(value_width),
            justify_content: JustifyContent::Center,
            ..default()
        },
        ChildOf(row),
    ));
    let plus = spawn_step_button(commands, row, 1);
    commands.entity(plus).insert(ChildOf(row));
    row
}

/// A thin track with a purple stretch sliding along it, for work that
/// takes a while. `t` is seconds.
pub fn progress_offset(t: f32) -> f32 {
    // A stretch a quarter of the track long, sweeping across every 1.6 s.
    let phase = (t / 1.6).fract();
    -25.0 + phase * 125.0
}

/// "12:34", or "1:02:03" past an hour.
pub fn clock(seconds: f64) -> String {
    let total = seconds.max(0.0).floor() as u64;
    let (h, m, s) = (total / 3600, total % 3600 / 60, total % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

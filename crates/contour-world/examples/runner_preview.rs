//! Draws the runner's body and arms to PNG files with a plain software
//! renderer (z-buffer, textures, normal map, one sun and a sky light), to
//! check the model, the kit and the poses without a GPU. It uses the same
//! model (`crates/contour-game/assets/models/`) and the same pose code as
//! the game.
//!
//! `cargo run -p contour-world --example runner_preview -- out_dir`
//!
//! Writes, from the eyes: `stand.png` and `down_stand.png` (looking down
//! standing), `walk.png`, `run.png`, `down_run.png`, `sprint.png` (the legs
//! and the swinging arms), `hold.png` (map up) and `rise.png` (on the way
//! up); and from outside: `side.png` (the stride from the side) and
//! `behind.png` (from behind and above).

use std::path::Path;

use contour_world::arm::{self, ArmPose, HeldSpot};
use contour_world::gait::{EYE_M, FootGround, Gait, Motion};
use contour_world::rig::{self, HandShape, Part, Rig, SkinMesh, Skinned};
use contour_world::sweep::{V3, add, cross, dot, normalize, scale, sub};
use contour_world::xform::Xf;

const W: usize = 800;
const H: usize = 500;
const SS: usize = 2;

const MODELS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../contour-game/assets/models");

/// A texture as linear floats (colour) or raw 0..1 values (data).
struct Tex {
    w: usize,
    h: usize,
    px: Vec<[f32; 3]>,
}

impl Tex {
    fn load(name: &str, srgb: bool) -> Tex {
        let p = tiny_skia::Pixmap::load_png(Path::new(MODELS).join(name)).expect(name);
        let px = p
            .data()
            .chunks(4)
            .map(|c| {
                [0, 1, 2].map(|k| {
                    let v = f32::from(c[k]) / 255.0;
                    if srgb { v.powf(2.2) } else { v }
                })
            })
            .collect();
        Tex {
            w: p.width() as usize,
            h: p.height() as usize,
            px,
        }
    }

    fn sample(&self, uv: [f32; 2]) -> [f32; 3] {
        let x = (uv[0] * self.w as f32 - 0.5).clamp(0.0, self.w as f32 - 1.001);
        let y = (uv[1] * self.h as f32 - 0.5).clamp(0.0, self.h as f32 - 1.001);
        let (x0, y0) = (x as usize, y as usize);
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let at = |x: usize, y: usize| self.px[y * self.w + x];
        let mix = |a: [f32; 3], b: [f32; 3], t: f32| [0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * t);
        mix(
            mix(at(x0, y0), at(x0 + 1, y0), fx),
            mix(at(x0, y0 + 1), at(x0 + 1, y0 + 1), fx),
            fy,
        )
    }
}

struct Kit {
    base: Tex,
    normal: Tex,
}

/// A camera: a transform from the scene's frame to the camera's, and the
/// vertical field of view.
struct Cam {
    to_cam: Xf,
    fov: f32,
}

impl Cam {
    fn pitched(pitch: f32, fov_deg: f32) -> Cam {
        Cam {
            to_cam: Xf::rot_x(-pitch),
            fov: fov_deg.to_radians(),
        }
    }
}

/// Where the sun is and how bright the sky is, in the scene's frame.
struct Light {
    sun: V3,
}

const SUN: [f32; 3] = [1.0, 0.95, 0.86];
const SKY: [f32; 3] = [0.30, 0.34, 0.40];
const BOUNCE: [f32; 3] = [0.10, 0.08, 0.05];

impl Light {
    fn shade(&self, albedo: [f32; 3], n: V3) -> [f32; 3] {
        let lambert = dot(n, self.sun).max(0.0);
        let up = 0.5 + 0.5 * n[1];
        [0, 1, 2].map(|k| {
            let light = SUN[k] * lambert * 1.1 + SKY[k] * up + BOUNCE[k] * (1.0 - up);
            albedo[k] * light
        })
    }
}

struct Canvas {
    w: usize,
    h: usize,
    rgb: Vec<[f32; 3]>,
    depth: Vec<f32>,
}

/// One vertex ready to draw: screen x, y, depth, and what is interpolated.
#[derive(Clone, Copy)]
struct Vtx {
    s: [f32; 3],
    uv: [f32; 2],
    n: V3,
    t: [f32; 4],
}

impl Canvas {
    fn new(w: usize, h: usize, sky: [f32; 3]) -> Canvas {
        Canvas {
            w,
            h,
            rgb: vec![sky; w * h],
            depth: vec![f32::MAX; w * h],
        }
    }

    fn project(&self, cam: &Cam, p: V3) -> Option<[f32; 3]> {
        let c = cam.to_cam.apply(p);
        if -c[2] < 0.02 {
            return None;
        }
        let f = 1.0 / (cam.fov / 2.0).tan();
        let aspect = self.w as f32 / self.h as f32;
        let x = c[0] * f / aspect / -c[2];
        let y = c[1] * f / -c[2];
        Some([
            (x * 0.5 + 0.5) * self.w as f32,
            (0.5 - y * 0.5) * self.h as f32,
            -c[2],
        ])
    }

    /// Fills a triangle, calling `colour` with the perspective-correct
    /// barycentric weights for every pixel that is nearer than what is
    /// there.
    fn fill(&mut self, s: [[f32; 3]; 3], mut colour: impl FnMut([f32; 3]) -> [f32; 3]) {
        let area =
            (s[1][0] - s[0][0]) * (s[2][1] - s[0][1]) - (s[2][0] - s[0][0]) * (s[1][1] - s[0][1]);
        if area.abs() < 1e-6 {
            return;
        }
        let lo = |k: usize| {
            s.iter()
                .map(|v| v[k])
                .fold(f32::MAX, f32::min)
                .floor()
                .max(0.0) as usize
        };
        let hi = |k: usize, max: usize| {
            (s.iter().map(|v| v[k]).fold(f32::MIN, f32::max).ceil() as i64).clamp(0, max as i64 - 1)
                as usize
        };
        let (x0, x1, y0, y1) = (lo(0), hi(0, self.w), lo(1), hi(1, self.h));
        for y in y0..=y1 {
            for x in x0..=x1 {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let w0 = ((s[1][0] - px) * (s[2][1] - py) - (s[2][0] - px) * (s[1][1] - py)) / area;
                let w1 = ((s[2][0] - px) * (s[0][1] - py) - (s[0][0] - px) * (s[2][1] - py)) / area;
                let w2 = 1.0 - w0 - w1;
                if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                    continue;
                }
                let inv = w0 / s[0][2] + w1 / s[1][2] + w2 / s[2][2];
                let z = 1.0 / inv;
                let i = y * self.w + x;
                if z < self.depth[i] {
                    self.depth[i] = z;
                    let b = [w0 / s[0][2] * z, w1 / s[1][2] * z, w2 / s[2][2] * z];
                    self.rgb[i] = colour(b);
                }
            }
        }
    }

    /// A flat-coloured lit quad (corners counter-clockwise).
    fn quad(&mut self, cam: &Cam, q: [V3; 4], albedo: [f32; 3], light: &Light) {
        let n = normalize(cross(sub(q[1], q[0]), sub(q[2], q[0])));
        let c = light.shade(albedo, n);
        for t in [[0, 1, 2], [0, 2, 3]] {
            let Some(s) = t
                .map(|i| self.project(cam, q[i]))
                .into_iter()
                .collect::<Option<Vec<_>>>()
            else {
                continue;
            };
            self.fill([s[0], s[1], s[2]], |_| c);
        }
    }

    /// An unlit quad, for the paper and the holder (as in the game).
    fn flat(&mut self, cam: &Cam, q: [V3; 4], c: [f32; 3]) {
        for t in [[0, 1, 2], [0, 2, 3]] {
            let Some(s) = t
                .map(|i| self.project(cam, q[i]))
                .into_iter()
                .collect::<Option<Vec<_>>>()
            else {
                continue;
            };
            self.fill([s[0], s[1], s[2]], |_| c);
        }
    }

    /// A posed, textured, normal-mapped mesh placed by `place`.
    fn model(
        &mut self,
        cam: &Cam,
        mesh: &SkinMesh,
        posed: &Skinned,
        place: &Xf,
        kit: &Kit,
        light: &Light,
    ) {
        let verts: Vec<Option<Vtx>> = (0..posed.positions.len())
            .map(|i| {
                let p = place.apply(posed.positions[i]);
                let t = posed.tangents[i];
                let td = place.dir([t[0], t[1], t[2]]);
                Some(Vtx {
                    s: self.project(cam, p)?,
                    uv: mesh.uvs[i],
                    n: place.dir(posed.normals[i]),
                    t: [td[0], td[1], td[2], t[3]],
                })
            })
            .collect();
        for tri in mesh.indices.chunks(3) {
            let Some(v) = [0, 1, 2]
                .map(|k| verts[tri[k] as usize])
                .into_iter()
                .collect::<Option<Vec<Vtx>>>()
            else {
                continue;
            };
            // Back faces are culled, as in the game.
            let e1 = [v[1].s[0] - v[0].s[0], v[1].s[1] - v[0].s[1]];
            let e2 = [v[2].s[0] - v[0].s[0], v[2].s[1] - v[0].s[1]];
            if e1[0] * e2[1] - e1[1] * e2[0] >= 0.0 {
                continue;
            }
            self.fill([v[0].s, v[1].s, v[2].s], |b| {
                let mix2 = |f: &dyn Fn(&Vtx) -> [f32; 2]| {
                    [0, 1].map(|k| b[0] * f(&v[0])[k] + b[1] * f(&v[1])[k] + b[2] * f(&v[2])[k])
                };
                let mix3 = |f: &dyn Fn(&Vtx) -> V3| {
                    [0, 1, 2].map(|k| b[0] * f(&v[0])[k] + b[1] * f(&v[1])[k] + b[2] * f(&v[2])[k])
                };
                let uv = mix2(&|x| x.uv);
                let n = normalize(mix3(&|x| x.n));
                let t = mix3(&|x| [x.t[0], x.t[1], x.t[2]]);
                let t = normalize(sub(t, scale(n, dot(t, n))));
                let bt = scale(cross(n, t), v[0].t[3]);
                let m = kit.normal.sample(uv).map(|c| c * 2.0 - 1.0);
                let nn = normalize(add(add(scale(t, m[0]), scale(bt, m[1])), scale(n, m[2])));
                light.shade(kit.base.sample(uv), nn)
            });
        }
    }

    fn save(&self, path: &Path) {
        let (w, h) = (self.w / SS, self.h / SS);
        let mut pix = tiny_skia::Pixmap::new(w as u32, h as u32).unwrap();
        for y in 0..h {
            for x in 0..w {
                let mut c = [0.0f32; 3];
                for dy in 0..SS {
                    for dx in 0..SS {
                        let p = self.rgb[(y * SS + dy) * self.w + x * SS + dx];
                        for k in 0..3 {
                            c[k] += p[k] / (SS * SS) as f32;
                        }
                    }
                }
                // A soft shoulder instead of clipping, then sRGB.
                let to8 = |v: f32| {
                    let v = v / (1.0 + 0.25 * v);
                    (v.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0 + 0.5) as u8
                };
                let i = (y * w + x) * 4;
                let d = pix.data_mut();
                d[i] = to8(c[0]);
                d[i + 1] = to8(c[1]);
                d[i + 2] = to8(c[2]);
                d[i + 3] = 255;
            }
        }
        pix.save_png(path).unwrap();
    }
}

fn lin(r: f32, g: f32, b: f32) -> [f32; 3] {
    [r.powf(2.2), g.powf(2.2), b.powf(2.2)]
}

/// Leaf-litter ground as squares, at height `y`, in the scene's frame.
fn ground(c: &mut Canvas, cam: &Cam, y: f32, centre: [f32; 2], light: &Light) {
    let n: i32 = 14;
    for i in -n..n {
        for j in -n..n {
            let (x0, z0) = (centre[0] + i as f32 * 0.5, centre[1] + j as f32 * 0.5);
            let dark = (i + j).rem_euclid(2) == 0;
            let col = if dark {
                lin(0.40, 0.27, 0.18)
            } else {
                lin(0.45, 0.31, 0.21)
            };
            c.quad(
                cam,
                [
                    [x0, y, z0],
                    [x0, y, z0 + 0.5],
                    [x0 + 0.5, y, z0 + 0.5],
                    [x0 + 0.5, y, z0],
                ],
                col,
                light,
            );
        }
    }
}

fn run_gait(speed: f32, seconds: f32) -> Gait {
    let mut g = Gait::new();
    let dt = 1.0 / 120.0;
    for _ in 0..(seconds / dt) as usize {
        g.update(Motion {
            moved_m: speed * dt,
            velocity: [speed, 0.0],
            airborne: false,
            dt,
        });
    }
    g
}

struct Scene {
    rig: Rig,
    body: SkinMesh,
    arms: SkinMesh,
    kit: Kit,
}

/// One frame of the runner: the stride, the arms in the camera's frame,
/// and the camera's pitch, as the game has them.
struct Frame<'a> {
    gait: &'a Gait,
    arms: [ArmPose; 2],
    hands: [HandShape; 2],
    pitch: f32,
}

impl Scene {
    /// Draws the body and the arms. `place` takes the eyes' level frame to
    /// the scene's; `arms_on_top` draws the arms over everything, as the
    /// game's overlay camera does.
    fn draw(
        &self,
        c: &mut Canvas,
        cam: &Cam,
        f: &Frame,
        place: &Xf,
        arms_on_top: bool,
        light: &Light,
    ) {
        let pose = f.gait.pose([FootGround::default(); 2]);
        let to_cam = rig::hips_to_camera(&pose, f.pitch);
        let bones = self
            .rig
            .pose_bones(&pose, &rig::arms_to_hips(&f.arms, &to_cam), &f.hands);
        let hips = place.then_after(&Xf::rot_x(f.pitch).then_after(&to_cam));
        let mut out = Skinned::default();
        self.body.skin(&bones, &mut out);
        c.model(cam, &self.body, &out, &hips, &self.kit, light);
        if arms_on_top {
            c.depth.fill(f32::MAX);
        }
        self.arms.skin(&bones, &mut out);
        c.model(cam, &self.arms, &out, &hips, &self.kit, light);
    }
}

fn sun_from(bearing_deg: f32, up_deg: f32) -> V3 {
    let (b, u) = (bearing_deg.to_radians(), up_deg.to_radians());
    normalize([b.sin() * u.cos(), u.sin(), -b.cos() * u.cos()])
}

fn look_down(sc: &Scene, path: &Path, speed: f32, pitch_deg: f32) {
    let g = run_gait(speed, 0.75 + 0.07 * speed);
    let mut c = Canvas::new(W * SS, H * SS, lin(0.62, 0.74, 0.88));
    let cam = Cam::pitched(pitch_deg.to_radians(), 70.0);
    let light = Light {
        sun: sun_from(200.0, 42.0),
    };
    ground(&mut c, &cam, -EYE_M, [-3.5, -3.5], &light);
    let f = swinging(&g, pitch_deg.to_radians());
    sc.draw(&mut c, &cam, &f, &Xf::IDENTITY, true, &light);
    c.save(path);
}

/// The arms swinging with the stride, seen from a camera pitched by `pitch`.
fn swinging(g: &Gait, pitch: f32) -> Frame<'_> {
    Frame {
        gait: g,
        arms: rig::swing_in_camera(g, pitch),
        hands: [HandShape::swinging(g.moving()); 2],
        pitch,
    }
}

/// From outside: `eye` is where the camera is relative to the runner's
/// eyes, looking at `at`.
fn outside(sc: &Scene, path: &Path, speed: f32, eye: V3, at: V3, fov: f32) {
    let g = run_gait(speed, 0.9);
    let mut c = Canvas::new(W * SS, H * SS, lin(0.62, 0.74, 0.88));
    let fwd = normalize(sub(at, eye));
    let right = normalize(cross(fwd, [0.0, 1.0, 0.0]));
    let up = cross(right, fwd);
    // World to camera: rows are the camera's axes.
    let rot = Xf {
        cols: [
            [right[0], up[0], -fwd[0]],
            [right[1], up[1], -fwd[1]],
            [right[2], up[2], -fwd[2]],
        ],
        t: [0.0; 3],
    };
    let cam = Cam {
        to_cam: rot.then_after(&Xf::at(scale(eye, -1.0))),
        fov: fov.to_radians(),
    };
    let light = Light {
        sun: sun_from(200.0, 42.0),
    };
    ground(&mut c, &cam, -EYE_M, [-3.5, -3.5], &light);
    sc.draw(
        &mut c,
        &cam,
        &swinging(&g, 0.0),
        &Xf::IDENTITY,
        false,
        &light,
    );
    c.save(path);
}

/// The arms with the map `m` of the way up (1 is fully up), pitched by
/// `pitch_deg`; the sheets are drawn only when fully up.
fn hold(sc: &Scene, path: &Path, m: f32, pitch_deg: f32) {
    let mut c = Canvas::new(W * SS, H * SS, lin(0.45, 0.55, 0.40));
    let cam = Cam::pitched(0.0, 70.0);
    // The sun in the camera's frame for a runner looking 30 degrees down.
    let light = Light {
        sun: Xf::rot_x(30f32.to_radians()).dir(sun_from(200.0, 42.0)),
    };
    // The same layout as the game: paper at 0.32 m, a third right of
    // centre, tilted back by 0.3 rad; the holder left of it, tilted by 0.35
    // and rolled by -0.1.
    let tilt = Xf::rot_x(-0.3);
    let d = 0.32;
    let paper_centre = [0.34 * d, -0.12 * d, -d];
    let (pw, ph) = (0.32f32, 0.2f32);
    let corners = [
        (-pw / 2.0, -ph / 2.0),
        (pw / 2.0, -ph / 2.0),
        (pw / 2.0, ph / 2.0),
        (-pw / 2.0, ph / 2.0),
    ]
    .map(|(x, y)| add(paper_centre, tilt.apply([x, y, 0.0])));
    let holder_rot = Xf::rot_x(-0.35).then_after(&Xf::rot_z(-0.1));
    let (hw, hh) = (0.14f32, 0.154f32);
    let holder_centre = [-0.075 - hw / 2.0, -0.04, -0.3];
    let hcorners = [
        (-hw / 2.0, -hh / 2.0),
        (hw / 2.0, -hh / 2.0),
        (hw / 2.0, hh / 2.0),
        (-hw / 2.0, hh / 2.0),
    ]
    .map(|(x, y)| add(holder_centre, holder_rot.dir([x, y, 0.0])));
    let spot = HeldSpot {
        holder_centre,
        holder_up: holder_rot.dir([0.0, 1.0, 0.0]),
        holder_normal: holder_rot.dir([0.0, 0.0, 1.0]),
        holder_height: hh,
        paper_centre,
        paper_right: tilt.dir([1.0, 0.0, 0.0]),
        paper_up: tilt.dir([0.0, 1.0, 0.0]),
        paper_normal: tilt.dir([0.0, 0.0, 1.0]),
    };
    let held = arm::held_poses(&spot);
    let g = run_gait(4.5, 0.9);
    let pitch = pitch_deg.to_radians();
    let swing = swinging(&g, pitch);
    let f = Frame {
        arms: [0, 1].map(|i| arm::blend(&swing.arms[i], &held[i], m)),
        hands: [HandShape::swinging(g.moving()).lerp(&HandShape::GRIP, m); 2],
        ..swing
    };
    // The scene is the camera's frame here: turn the eyes' level frame by
    // the pitch.
    sc.draw(&mut c, &cam, &f, &Xf::rot_x(-pitch), true, &light);
    if m >= 1.0 {
        c.flat(&cam, hcorners, lin(0.96, 0.96, 0.94));
        c.flat(&cam, corners, lin(0.9, 0.86, 0.7));
    }
    c.save(path);
}

fn main() {
    let dir = std::env::args().nth(1).unwrap_or_else(|| ".".into());
    let dir = Path::new(&dir);
    std::fs::create_dir_all(dir).unwrap();
    let bytes = std::fs::read(Path::new(MODELS).join("runner.glb")).expect("runner.glb");
    let rig = Rig::from_glb(&bytes).expect("runner.glb parses");
    let sc = Scene {
        body: rig.part(Part::Body),
        arms: rig.part(Part::Arms),
        rig,
        kit: Kit {
            base: Tex::load("runner_base.png", true),
            normal: Tex::load("runner_normal.png", false),
        },
    };
    look_down(&sc, &dir.join("stand.png"), 0.0, -60.0);
    look_down(&sc, &dir.join("down_stand.png"), 0.0, -80.0);
    look_down(&sc, &dir.join("down_run.png"), 4.5, -80.0);
    look_down(&sc, &dir.join("walk.png"), 1.8, -60.0);
    look_down(&sc, &dir.join("run.png"), 4.5, -55.0);
    look_down(&sc, &dir.join("sprint.png"), 7.0, -65.0);
    outside(
        &sc,
        &dir.join("side.png"),
        4.5,
        [3.4, -0.7, 0.4],
        [0.0, -0.75, 0.15],
        40.0,
    );
    outside(
        &sc,
        &dir.join("behind.png"),
        3.0,
        [0.9, 0.5, 2.6],
        [0.0, -0.75, 0.1],
        40.0,
    );
    outside(
        &sc,
        &dir.join("front.png"),
        0.0,
        [0.4, -0.4, -2.6],
        [0.0, -0.75, 0.1],
        40.0,
    );
    // Close on the right hand mid-swing, from in front, the side and above.
    let wrist = arm::swing_poses(&run_gait(4.5, 0.9))[1].wrist;
    for (name, off) in [
        ("hand_front.png", [0.05, 0.05, -0.45]),
        ("hand_side.png", [0.45, 0.0, -0.05]),
        ("hand_top.png", [0.05, 0.4, -0.1]),
    ] {
        outside(&sc, &dir.join(name), 4.5, add(wrist, off), wrist, 30.0);
    }
    // The standing feet, close, from the front and above.
    outside(
        &sc,
        &dir.join("feet.png"),
        0.0,
        [0.25, -1.2, -0.75],
        [0.0, -1.62, -0.12],
        30.0,
    );
    let wrist = arm::swing_poses(&run_gait(4.5, 0.9))[0].wrist;
    outside(
        &sc,
        &dir.join("hand_left.png"),
        4.5,
        add(wrist, [-0.3, 0.1, -0.35]),
        wrist,
        30.0,
    );
    hold(&sc, &dir.join("hold.png"), 1.0, 0.0);
    hold(&sc, &dir.join("rise.png"), 0.5, -30.0);
    println!("wrote the images to {}", dir.display());
}

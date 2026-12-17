//! The runner's body as a skinned character model, posed by the stride
//! ([`crate::gait`]) and the arm maths ([`crate::arm`]). No engine in it.
//!
//! The model (`runner.glb`, made by `scripts/prepare_runner_model.py` from
//! a CC0 character) is already in the runner's own frame: metres, Y up,
//! facing -Z, the origin at the middle between the hip joints, standing in
//! a T-pose with palms down. Its bones are stretched to the lengths the
//! maths uses (thigh and shin [`crate::gait::THIGH_M`], upper arm and
//! forearm [`crate::arm::UPPER_ARM_M`] and [`crate::arm::FOREARM_M`]).
//!
//! Posing works out, for every joint, a rigid move from where it is in the
//! T-pose to where the pose puts it ([`Rig::pose_bones`]);
//! the skin follows its joints by its weights
//! ([`SkinMesh::skin`]). Each limb bone is aimed from the joint the maths
//! gives to the next one, so knees, ankles, elbows and wrists land exactly
//! where `gait` and `arm` say. Joints the maths does not drive (the spine,
//! the toes) move with their parent; fingers bend about their own joints
//! for a [`HandShape`].
//!
//! The model has two parts: the body (legs and torso, drawn in the world)
//! and the arms (drawn by the overlay camera with the held map).

use crate::arm::ArmPose;
use crate::body::leg_xforms;
use crate::gait::{BodyPose, HIP_HALF_M};
use crate::sweep::{V3, add, cross, dot, length, normalize, scale, sub};
use crate::xform::Xf;

/// Which part of the model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// Legs and torso.
    Body,
    /// Both arms and hands.
    Arms,
}

/// One joint of the skeleton, with where it is in the T-pose.
#[derive(Clone, Debug)]
pub struct Joint {
    pub name: String,
    pub parent: Option<usize>,
    pub head: V3,
}

/// A skinned mesh: the T-pose and, per vertex, up to four joints and
/// their weights.
#[derive(Clone, Debug, Default)]
pub struct SkinMesh {
    pub positions: Vec<V3>,
    pub normals: Vec<V3>,
    /// Tangent and the sign of the bitangent (glTF's convention).
    pub tangents: Vec<[f32; 4]>,
    pub uvs: Vec<[f32; 2]>,
    pub joints: Vec<[u16; 4]>,
    pub weights: Vec<[f32; 4]>,
    pub indices: Vec<u32>,
}

/// A posed mesh: positions, normals and tangents, the rest as in the
/// [`SkinMesh`].
#[derive(Clone, Debug, Default)]
pub struct Skinned {
    pub positions: Vec<V3>,
    pub normals: Vec<V3>,
    pub tangents: Vec<[f32; 4]>,
}

impl SkinMesh {
    /// Poses the mesh: every vertex moved by its joints' moves, mixed by
    /// its weights.
    pub fn skin(&self, bones: &[Xf], out: &mut Skinned) {
        let n = self.positions.len();
        out.positions.resize(n, [0.0; 3]);
        out.normals.resize(n, [0.0; 3]);
        out.tangents.resize(n, [0.0; 4]);
        for i in 0..n {
            let m = blend(bones, self.joints[i], self.weights[i]);
            out.positions[i] = m.apply(self.positions[i]);
            out.normals[i] = normalize(m.dir(self.normals[i]));
            let t = self.tangents[i];
            let d = normalize(m.dir([t[0], t[1], t[2]]));
            out.tangents[i] = [d[0], d[1], d[2], t[3]];
        }
    }

    /// The vertices of the triangles in `indices`, renumbered.
    fn subset(&self, indices: &[u32]) -> SkinMesh {
        let mut map = vec![u32::MAX; self.positions.len()];
        let mut out = SkinMesh::default();
        for &i in indices {
            let i = i as usize;
            if map[i] == u32::MAX {
                map[i] = out.positions.len() as u32;
                out.positions.push(self.positions[i]);
                out.normals.push(self.normals[i]);
                out.tangents.push(self.tangents[i]);
                out.uvs.push(self.uvs[i]);
                out.joints.push(self.joints[i]);
                out.weights.push(self.weights[i]);
            }
            out.indices.push(map[i]);
        }
        out
    }
}

/// The weighted mix of up to four joints' moves.
fn blend(bones: &[Xf], joints: [u16; 4], weights: [f32; 4]) -> Xf {
    let mut m = Xf {
        cols: [[0.0; 3]; 3],
        t: [0.0; 3],
    };
    for k in 0..4 {
        let w = weights[k];
        if w <= 0.0 {
            continue;
        }
        let b = &bones[joints[k] as usize];
        for c in 0..3 {
            m.cols[c] = add(m.cols[c], scale(b.cols[c], w));
        }
        m.t = add(m.t, scale(b.t, w));
    }
    m
}

/// A turn by `angle` radians about the unit `axis` (right-handed).
pub fn axis_angle(axis: V3, angle: f32) -> Xf {
    let k = normalize(axis);
    let (s, c) = angle.sin_cos();
    let col = |e: V3| {
        // Rodrigues: e cos + (k x e) sin + k (k . e)(1 - cos).
        add(
            add(scale(e, c), scale(cross(k, e), s)),
            scale(k, dot(k, e) * (1.0 - c)),
        )
    };
    Xf {
        cols: [
            col([1.0, 0.0, 0.0]),
            col([0.0, 1.0, 0.0]),
            col([0.0, 0.0, 1.0]),
        ],
        t: [0.0; 3],
    }
}

/// How far along the forearm either side of a cross-section its vertices
/// are looked at (the mesh has a ring every few centimetres).
const SECTION_HALF_M: f32 = 0.025;

/// The smallest turn that takes the direction `from` onto `to`.
fn turn_onto(from: V3, to: V3) -> Xf {
    let (a, b) = (normalize(from), normalize(to));
    let axis = cross(a, b);
    let s = length(axis);
    if s < 1e-6 {
        return Xf::IDENTITY;
    }
    axis_angle(axis, s.atan2(dot(a, b)))
}

/// Stretches by `k` along `axis` (about the origin), leaving the rest.
fn along_scale(axis: V3, k: f32) -> Xf {
    let a = normalize(axis);
    let col = |e: V3| add(e, scale(a, dot(a, e) * (k - 1.0)));
    Xf {
        cols: [
            col([1.0, 0.0, 0.0]),
            col([0.0, 1.0, 0.0]),
            col([0.0, 0.0, 1.0]),
        ],
        t: [0.0; 3],
    }
}

/// `turn` about the point `at`.
fn about(at: V3, turn: &Xf) -> Xf {
    Xf::at(at).then_after(&turn.then_after(&Xf::at(scale(at, -1.0))))
}

/// How a hand is closed: the bend of each finger's three joints (knuckle,
/// middle, tip) and of the thumb's, in radians towards the palm, and how
/// far the thumb is turned in across the palm.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HandShape {
    pub fingers: [f32; 3],
    /// Each finger's knuckle a little more than the one before it, index
    /// to little finger (a fist closes more at the little finger).
    pub fan: f32,
    pub thumb: [f32; 3],
    pub thumb_in: f32,
}

impl HandShape {
    /// A runner's loosely closed hand: fingers curled into the palm, the
    /// thumb resting along the index finger.
    pub const FIST: HandShape = HandShape {
        fingers: [1.05, 1.45, 0.75],
        fan: 0.08,
        thumb: [0.2, 0.5, 0.5],
        thumb_in: 1.3,
    };
    /// Holding the edge of the map or the holder: fingers a little bent,
    /// the thumb a little in.
    pub const GRIP: HandShape = HandShape {
        fingers: [0.35, 0.45, 0.25],
        fan: 0.05,
        thumb: [0.1, 0.15, 0.1],
        thumb_in: 0.2,
    };

    /// Standing: fingers hanging a little curled.
    pub const RELAXED: HandShape = HandShape {
        fingers: [0.25, 0.4, 0.25],
        fan: 0.06,
        thumb: [0.1, 0.15, 0.1],
        thumb_in: 0.3,
    };

    /// The hands swinging: relaxed standing, a fist once moving
    /// (`moving` 0 to 1, as `Gait::moving`).
    pub fn swinging(moving: f32) -> HandShape {
        HandShape::RELAXED.lerp(&HandShape::FIST, moving)
    }

    pub fn lerp(&self, other: &HandShape, t: f32) -> HandShape {
        let l = |a: f32, b: f32| a + (b - a) * t;
        HandShape {
            fingers: [0, 1, 2].map(|i| l(self.fingers[i], other.fingers[i])),
            fan: l(self.fan, other.fan),
            thumb: [0, 1, 2].map(|i| l(self.thumb[i], other.thumb[i])),
            thumb_in: l(self.thumb_in, other.thumb_in),
        }
    }
}

/// The joints the posing needs, by side (0 left, 1 right).
#[derive(Clone, Debug)]
struct Limbs {
    thigh: usize,
    calf: usize,
    foot: usize,
    clavicle: usize,
    upperarm: usize,
    lowerarm: usize,
    hand: usize,
    /// Index, middle, ring, little: knuckle, middle and tip joints.
    fingers: [[usize; 3]; 4],
    thumb: [usize; 3],
}

/// The runner's model: skeleton, mesh, and which triangles are arms.
#[derive(Clone, Debug)]
pub struct Rig {
    pub joints: Vec<Joint>,
    mesh: SkinMesh,
    body: Vec<u32>,
    arms: Vec<u32>,
    root: usize,
    limbs: [Limbs; 2],
    /// Joints in an order where every parent comes before its children.
    order: Vec<usize>,
}

impl Rig {
    /// Reads the model from the bytes of `runner.glb`.
    pub fn from_glb(bytes: &[u8]) -> Result<Rig, String> {
        let glb = glb::Glb::parse(bytes)?;
        let j = &glb.json;
        let skin = &j["skins"][0];
        let joint_nodes: Vec<usize> = skin["joints"]
            .as_array()
            .ok_or("no skin")?
            .iter()
            .map(|v| v.as_u64().unwrap_or(0) as usize)
            .collect();
        let nodes = j["nodes"].as_array().ok_or("no nodes")?;
        let mut parent_node = vec![None; nodes.len()];
        for (i, n) in nodes.iter().enumerate() {
            if let Some(kids) = n["children"].as_array() {
                for k in kids {
                    if let Some(k) = k.as_u64() {
                        parent_node[k as usize] = Some(i);
                    }
                }
            }
        }
        let local = |node: usize| -> V3 {
            let t = &nodes[node]["translation"];
            [0, 1, 2].map(|i| t[i].as_f64().unwrap_or(0.0) as f32)
        };
        let mut joints = Vec::with_capacity(joint_nodes.len());
        for &node in &joint_nodes {
            let parent = parent_node[node].and_then(|p| joint_nodes.iter().position(|&n| n == p));
            // The rest pose has no turns, so a joint's place is the sum of
            // the translations down to it.
            let mut head = local(node);
            let mut up = parent_node[node];
            while let Some(p) = up {
                head = add(head, local(p));
                up = parent_node[p];
            }
            joints.push(Joint {
                name: nodes[node]["name"].as_str().unwrap_or("").to_string(),
                parent,
                head,
            });
        }

        let prims = j["meshes"][0]["primitives"]
            .as_array()
            .ok_or("no primitives")?;
        let attrs = &prims[0]["attributes"];
        let get = |name: &str| {
            attrs[name]
                .as_u64()
                .map(|a| a as usize)
                .ok_or(name.to_string())
        };
        let mesh = SkinMesh {
            positions: glb.vec3(get("POSITION")?)?,
            normals: glb.vec3(get("NORMAL")?)?,
            tangents: glb.vec4(get("TANGENT")?)?,
            uvs: glb.vec2(get("TEXCOORD_0")?)?,
            joints: glb.joints(get("JOINTS_0")?)?,
            weights: glb.vec4(get("WEIGHTS_0")?)?,
            indices: Vec::new(),
        };
        let mut body = Vec::new();
        let mut arms = Vec::new();
        for p in prims {
            let part = p["extras"]["part"].as_str().unwrap_or("body");
            let idx = glb.indices(p["indices"].as_u64().ok_or("no indices")? as usize)?;
            if part == "arms" {
                arms = idx;
            } else {
                body = idx;
            }
        }
        let n = mesh.positions.len();
        if [
            mesh.normals.len(),
            mesh.tangents.len(),
            mesh.uvs.len(),
            mesh.joints.len(),
            mesh.weights.len(),
        ]
        .iter()
        .any(|&l| l != n)
        {
            return Err("attribute counts differ".into());
        }
        if body.iter().chain(&arms).any(|&i| i as usize >= n)
            || mesh
                .joints
                .iter()
                .any(|js| js.iter().any(|&k| k as usize >= joints.len()))
        {
            return Err("index out of range".into());
        }
        Rig::assemble(joints, mesh, body, arms)
    }

    fn assemble(
        joints: Vec<Joint>,
        mesh: SkinMesh,
        body: Vec<u32>,
        arms: Vec<u32>,
    ) -> Result<Rig, String> {
        let find = |name: &str| {
            joints
                .iter()
                .position(|j| j.name == name)
                .ok_or(format!("no joint {name}"))
        };
        let limbs = |s: &str| -> Result<Limbs, String> {
            let finger = |f: &str| -> Result<[usize; 3], String> {
                Ok([
                    find(&format!("{f}_01_{s}"))?,
                    find(&format!("{f}_02_{s}"))?,
                    find(&format!("{f}_03_{s}"))?,
                ])
            };
            Ok(Limbs {
                thigh: find(&format!("thigh_{s}"))?,
                calf: find(&format!("calf_{s}"))?,
                foot: find(&format!("foot_{s}"))?,
                clavicle: find(&format!("clavicle_{s}"))?,
                upperarm: find(&format!("upperarm_{s}"))?,
                lowerarm: find(&format!("lowerarm_{s}"))?,
                hand: find(&format!("hand_{s}"))?,
                fingers: [
                    finger("index")?,
                    finger("middle")?,
                    finger("ring")?,
                    finger("pinky")?,
                ],
                thumb: finger("thumb")?,
            })
        };
        let root = joints
            .iter()
            .position(|j| j.parent.is_none())
            .ok_or("no root joint")?;
        // Parents first.
        let mut order = Vec::with_capacity(joints.len());
        let mut done = vec![false; joints.len()];
        while order.len() < joints.len() {
            let before = order.len();
            for (i, j) in joints.iter().enumerate() {
                if !done[i] && j.parent.is_none_or(|p| done[p]) {
                    done[i] = true;
                    order.push(i);
                }
            }
            if order.len() == before {
                return Err("the skeleton has a loop".into());
            }
        }
        Ok(Rig {
            limbs: [limbs("l")?, limbs("r")?],
            joints,
            mesh,
            body,
            arms,
            root,
            order,
        })
    }

    /// The mesh of one part, with only its own vertices.
    pub fn part(&self, part: Part) -> SkinMesh {
        self.mesh.subset(match part {
            Part::Body => &self.body,
            Part::Arms => &self.arms,
        })
    }

    pub fn joint(&self, name: &str) -> Option<usize> {
        self.joints.iter().position(|j| j.name == name)
    }

    fn head(&self, j: usize) -> V3 {
        self.joints[j].head
    }

    /// The left forearm's cross-section `y` metres from the elbow, in the
    /// forearm bone's frame (as `ArmPose::parts` places it: Y along the
    /// bone, Z out of the back of the hand, X across): its middle and its
    /// half-widths along X and Z. `None` past the ends.
    pub fn forearm_section(&self, y: f32) -> Option<([f32; 2], [f32; 2])> {
        let l = &self.limbs[0];
        let frame = Xf::along(
            self.head(l.lowerarm),
            sub(self.head(l.hand), self.head(l.lowerarm)),
            [0.0, 1.0, 0.0],
        )
        .inverse();
        let j = l.lowerarm as u16;
        let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
        for (i, p) in self.mesh.positions.iter().enumerate() {
            let w: f32 = (0..4)
                .filter(|&k| self.mesh.joints[i][k] == j)
                .map(|k| self.mesh.weights[i][k])
                .sum();
            let q = frame.apply(*p);
            if w < 0.5 || (q[1] - y).abs() > SECTION_HALF_M {
                continue;
            }
            for (k, c) in [q[0], q[2]].into_iter().enumerate() {
                lo[k] = lo[k].min(c);
                hi[k] = hi[k].max(c);
            }
        }
        (lo[0] < hi[0]).then(|| {
            (
                [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0],
                [(hi[0] - lo[0]) / 2.0, (hi[1] - lo[1]) / 2.0],
            )
        })
    }

    /// How far each hip joint is from the middle in the model.
    pub fn hip_half_m(&self) -> f32 {
        self.head(self.limbs[0].thigh)[0].abs()
    }

    /// Every joint's move, from the joints given outright (`fixed`) or
    /// bent from their parent (`bend`); any other joint moves with its
    /// parent, and the root by `root`.
    fn resolve(&self, root: Xf, fixed: &[Option<Xf>], bend: &[Option<Xf>]) -> Vec<Xf> {
        let mut out = vec![Xf::IDENTITY; self.joints.len()];
        for &j in &self.order {
            out[j] = if let Some(f) = fixed[j] {
                f
            } else {
                let parent = self.joints[j].parent.map_or(root, |p| out[p]);
                match bend[j] {
                    Some(b) => parent.then_after(&b),
                    None => parent,
                }
            };
        }
        out
    }

    /// The moves that put the whole body in a pose, in the hips' frame
    /// (origin at the middle between the hip joints, level, facing -Z, the
    /// ground [`BodyPose::hip_height`] below).
    ///
    /// The torso leans with `legs`; each leg's joints land where `gait`
    /// puts them, moved out by the difference between the model's hips and
    /// the maths'. The arms' joints land where `arms` (left, then right, in
    /// the hips' frame: see [`arms_to_hips`]) puts them, the shoulders'
    /// flesh going with the shoulder joints; `hands` closes each hand.
    ///
    /// The game draws the body with these in the world and the arms with
    /// the same moves turned into the camera's frame ([`reframe`]), so the
    /// two always meet.
    pub fn pose_bones(
        &self,
        legs: &BodyPose,
        arms: &[ArmPose; 2],
        hands: &[HandShape; 2],
    ) -> Vec<Xf> {
        let n = self.joints.len();
        let mut fixed = vec![None; n];
        let mut bend = vec![None; n];
        let torso = Xf::rot_x(-legs.lean);
        fixed[self.root] = Some(torso);
        self.place_legs(legs, &mut fixed);
        self.place_arms(arms, &torso, hands, &mut fixed, &mut bend);
        self.resolve(torso, &fixed, &bend)
    }

    fn place_legs(&self, pose: &BodyPose, fixed: &mut [Option<Xf>]) {
        let out = self.hip_half_m() - HIP_HALF_M;
        for (k, side) in [(0usize, -1.0f32), (1, 1.0)] {
            let l = &self.limbs[k];
            let (frames, ankle) = leg_xforms(&pose.legs[k], side);
            let shift = Xf::at([side * out, 0.0, 0.0]);
            let [thigh, shin, shoe] = frames.map(|f| shift.then_after(&f));
            let ankle = shift.apply(ankle);
            let fwd = [0.0, 0.0, -1.0];
            let (rh, rk, ra) = (self.head(l.thigh), self.head(l.calf), self.head(l.foot));
            fixed[l.thigh] = Some(aim(
                Xf::along(thigh.t, sub(shin.t, thigh.t), thigh.dir(fwd)),
                Xf::along(rh, sub(rk, rh), fwd),
            ));
            fixed[l.calf] = Some(aim(
                Xf::along(shin.t, sub(ankle, shin.t), shin.dir(fwd)),
                Xf::along(rk, sub(ra, rk), fwd),
            ));
            fixed[l.foot] = Some(aim(shoe, Xf::at(ra)));
        }
    }

    fn place_arms(
        &self,
        poses: &[ArmPose; 2],
        turn: &Xf,
        hands: &[HandShape; 2],
        fixed: &mut [Option<Xf>],
        bend: &mut [Option<Xf>],
    ) {
        for k in 0..2 {
            let l = &self.limbs[k];
            let p = &poses[k];
            let (rs, re, rw) = (
                self.head(l.upperarm),
                self.head(l.lowerarm),
                self.head(l.hand),
            );
            // The collarbone turns about its inner end (on the breastbone)
            // and stretches so its outer end reaches the shoulder joint, as
            // a shrug does; the flesh over the shoulder goes with it.
            let rc = self.head(l.clavicle);
            let want = sub(turn.inverse().apply(p.shoulder), rc);
            let have = sub(rs, rc);
            let swing = turn_onto(have, want);
            let stretch = along_scale(have, length(want) / length(have));
            fixed[l.clavicle] = Some(turn.then_after(&about(rc, &swing.then_after(&stretch))));
            // The upper arm turns so the elbow bends the way it does: the
            // inside of the elbow faces where the forearm goes. In the
            // T-pose it faces forward.
            let upper = sub(p.elbow, p.shoulder);
            let fore = sub(p.wrist, p.elbow);
            let ua = normalize(upper);
            let mut inside = sub(fore, scale(ua, dot(fore, ua)));
            if length(inside) < 0.02 * length(fore) {
                inside = turn.dir([0.0, 0.0, -1.0]);
            }
            fixed[l.upperarm] = Some(aim(
                Xf::along(p.shoulder, upper, inside),
                Xf::along(rs, sub(re, rs), [0.0, 0.0, -1.0]),
            ));
            // Forearm and hand: the back of the hand where the pose says
            // (up in the T-pose, palms down).
            fixed[l.lowerarm] = Some(aim(
                Xf::along(p.elbow, fore, p.hand_up),
                Xf::along(re, sub(rw, re), [0.0, 1.0, 0.0]),
            ));
            let rest_hand = Xf::along(rw, sub(self.head(l.fingers[1][0]), rw), [0.0, 1.0, 0.0]);
            fixed[l.hand] = Some(aim(Xf::along(p.wrist, p.hand_dir, p.hand_up), rest_hand));
            self.close_hand(l, &rest_hand, &hands[k], bend);
        }
    }

    /// Bends the finger and thumb joints of one hand, in the T-pose's
    /// frame, towards the palm.
    fn close_hand(&self, l: &Limbs, rest_hand: &Xf, shape: &HandShape, bend: &mut [Option<Xf>]) {
        let palm = rest_hand.dir([0.0, 0.0, -1.0]);
        let along = rest_hand.dir([0.0, 1.0, 0.0]);
        for (f, chain) in l.fingers.iter().enumerate() {
            for (i, &j) in chain.iter().enumerate() {
                let next = if i + 1 < 3 {
                    self.head(chain[i + 1])
                } else {
                    // The tip: carry on the way the last bone goes.
                    add(self.head(j), sub(self.head(j), self.head(chain[i - 1])))
                };
                let dir = normalize(sub(next, self.head(j)));
                // About the knuckle line, so the finger folds onto the palm.
                let axis = cross(dir, palm);
                let mut a = shape.fingers[i];
                if i == 0 {
                    a += shape.fan * f as f32;
                }
                bend[j] = Some(about(self.head(j), &axis_angle(axis, a)));
            }
        }
        // The thumb: turned in across the palm about the hand's own line,
        // then each joint bent towards the palm.
        let [t1, t2, t3] = l.thumb;
        let side = dot(sub(self.head(t1), self.head(l.hand)), cross(along, palm)).signum();
        let roll = axis_angle(scale(along, -side), shape.thumb_in);
        for (i, &j) in [t1, t2, t3].iter().enumerate() {
            let next = if i < 2 {
                self.head([t1, t2, t3][i + 1])
            } else {
                add(self.head(t3), sub(self.head(t3), self.head(t2)))
            };
            let dir = normalize(sub(next, self.head(j)));
            let curl = axis_angle(cross(dir, palm), shape.thumb[i]);
            let turn = if i == 0 { roll.then_after(&curl) } else { curl };
            bend[j] = Some(about(self.head(j), &turn));
        }
    }
}

/// The move that takes a bone's rest frame to its posed one.
fn aim(posed: Xf, rest: Xf) -> Xf {
    posed.then_after(&rest.inverse())
}

/// The same joint moves, seen from another frame: `frame` takes the hips'
/// frame to it (the camera's, for the arms).
pub fn reframe(bones: &[Xf], frame: &Xf) -> Vec<Xf> {
    bones.iter().map(|b| frame.then_after(b)).collect()
}

/// Arm poses given in a camera's frame, moved into the hips' frame;
/// `hips_to_camera` takes the hips' frame to the camera's.
pub fn arms_to_hips(poses: &[ArmPose; 2], hips_to_camera: &Xf) -> [ArmPose; 2] {
    let back = hips_to_camera.inverse();
    [poses[0].transformed(&back), poses[1].transformed(&back)]
}

/// How far the body moves back under the eyes when looking down, at most.
pub const LOOK_DOWN_SHIFT_M: f32 = 0.10;

/// How far back the body (and the swinging arms) sit under the eyes for a
/// camera pitch (radians, negative looks down). Looking down, a runner
/// bends the neck and the eyes go out over the chest, so the chest barely
/// shows; the camera stays put, so the body goes back instead. Nothing
/// above 20 degrees down, all of [`LOOK_DOWN_SHIFT_M`] by 75.
pub fn look_down_shift(pitch: f32) -> f32 {
    let t = ((-pitch - 0.35) / (1.31 - 0.35)).clamp(0.0, 1.0);
    LOOK_DOWN_SHIFT_M * t * t * (3.0 - 2.0 * t)
}

/// Where the eyes are in the hips' frame, for a pose standing level (the
/// way the game hangs the body under the eyes).
pub fn eye_in_hips(pose: &BodyPose) -> V3 {
    [
        0.0,
        crate::gait::EYE_M - pose.hip_height,
        -crate::body::eye_ahead_of_hips(pose.lean, pose.hip_height),
    ]
}

/// The move from the hips' frame to a camera at the eyes pitched by
/// `pitch` (negative looks down), with the body moved back by
/// [`look_down_shift`].
pub fn hips_to_camera(pose: &BodyPose, pitch: f32) -> Xf {
    let eye = add(eye_in_hips(pose), [0.0, 0.0, -look_down_shift(pitch)]);
    Xf::rot_x(-pitch).then_after(&Xf::at(scale(eye, -1.0)))
}

/// The arms swinging with the stride, in the camera's frame for `pitch`:
/// `arm::swing_poses` moved back with the body ([`look_down_shift`]) and
/// turned by the pitch.
pub fn swing_in_camera(gait: &crate::gait::Gait, pitch: f32) -> [ArmPose; 2] {
    let to_cam = Xf::rot_x(-pitch).then_after(&Xf::at([0.0, 0.0, look_down_shift(pitch)]));
    crate::arm::swing_poses(gait).map(|p| p.transformed(&to_cam))
}

/// A small reader for the binary glTF the script writes: one buffer,
/// tightly packed accessors.
mod glb {
    use serde_json::Value;

    pub struct Glb<'a> {
        pub json: Value,
        bin: &'a [u8],
    }

    fn u32_at(b: &[u8], at: usize) -> Result<u32, String> {
        b.get(at..at + 4)
            .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
            .ok_or_else(|| "truncated".to_string())
    }

    impl<'a> Glb<'a> {
        pub fn parse(b: &'a [u8]) -> Result<Glb<'a>, String> {
            if u32_at(b, 0)? != 0x4654_6C67 {
                return Err("not a binary glTF".into());
            }
            let json_len = u32_at(b, 12)? as usize;
            if u32_at(b, 16)? != 0x4E4F_534A {
                return Err("no JSON chunk".into());
            }
            let json_bytes = b.get(20..20 + json_len).ok_or("truncated")?;
            let json: Value = serde_json::from_slice(json_bytes).map_err(|e| e.to_string())?;
            let at = 20 + json_len;
            let bin_len = u32_at(b, at)? as usize;
            if u32_at(b, at + 4)? != 0x004E_4942 {
                return Err("no BIN chunk".into());
            }
            let bin = b.get(at + 8..at + 8 + bin_len).ok_or("truncated")?;
            Ok(Glb { json, bin })
        }

        /// The bytes of an accessor, its count, components and component type.
        fn raw(&self, acc: usize) -> Result<(&'a [u8], usize, usize, u64), String> {
            let a = &self.json["accessors"][acc];
            let view =
                &self.json["bufferViews"][a["bufferView"].as_u64().ok_or("no view")? as usize];
            if view.get("byteStride").is_some() {
                return Err("strided accessors are not read".into());
            }
            let count = a["count"].as_u64().ok_or("no count")? as usize;
            let comps = match a["type"].as_str() {
                Some("SCALAR") => 1,
                Some("VEC2") => 2,
                Some("VEC3") => 3,
                Some("VEC4") => 4,
                Some("MAT4") => 16,
                _ => return Err("odd accessor type".into()),
            };
            let ctype = a["componentType"].as_u64().ok_or("no type")?;
            let size = match ctype {
                5121 => 1,
                5123 => 2,
                5125 | 5126 => 4,
                _ => return Err("odd component type".into()),
            };
            let start = view["byteOffset"].as_u64().unwrap_or(0) as usize
                + a["byteOffset"].as_u64().unwrap_or(0) as usize;
            let bytes = self
                .bin
                .get(start..start + count * comps * size)
                .ok_or("accessor past the buffer")?;
            Ok((bytes, count, comps, ctype))
        }

        fn floats<const N: usize>(&self, acc: usize) -> Result<Vec<[f32; N]>, String> {
            let (b, count, comps, ctype) = self.raw(acc)?;
            if comps != N || ctype != 5126 {
                return Err("expected floats".into());
            }
            Ok((0..count)
                .map(|i| {
                    std::array::from_fn(|k| {
                        let o = (i * N + k) * 4;
                        f32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
                    })
                })
                .collect())
        }

        pub fn vec2(&self, acc: usize) -> Result<Vec<[f32; 2]>, String> {
            self.floats::<2>(acc)
        }

        pub fn vec3(&self, acc: usize) -> Result<Vec<[f32; 3]>, String> {
            self.floats::<3>(acc)
        }

        pub fn vec4(&self, acc: usize) -> Result<Vec<[f32; 4]>, String> {
            self.floats::<4>(acc)
        }

        pub fn joints(&self, acc: usize) -> Result<Vec<[u16; 4]>, String> {
            let (b, count, comps, ctype) = self.raw(acc)?;
            if comps != 4 {
                return Err("expected four joints".into());
            }
            let at = |o: usize| -> u16 {
                match ctype {
                    5121 => u16::from(b[o]),
                    _ => u16::from_le_bytes([b[o * 2], b[o * 2 + 1]]),
                }
            };
            Ok((0..count)
                .map(|i| std::array::from_fn(|k| at(i * 4 + k)))
                .collect())
        }

        pub fn indices(&self, acc: usize) -> Result<Vec<u32>, String> {
            let (b, count, comps, ctype) = self.raw(acc)?;
            if comps != 1 || ctype != 5125 {
                return Err("expected u32 indices".into());
            }
            Ok((0..count)
                .map(|i| u32::from_le_bytes([b[i * 4], b[i * 4 + 1], b[i * 4 + 2], b[i * 4 + 3]]))
                .collect())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arm::{self, HeldSpot};
    use crate::body::eye_ahead_of_hips;
    use crate::gait::{EYE_M, FootGround, Gait, Motion};

    fn rig() -> Rig {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../contour-game/assets/models/runner.glb"
        );
        Rig::from_glb(&std::fs::read(path).expect("runner.glb")).expect("parses")
    }

    fn gait_at(speed: f32, seconds: f32) -> Gait {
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

    fn close(a: V3, b: V3, tol: f32) -> bool {
        length(sub(a, b)) < tol
    }

    /// The whole body for a stride, arms swinging with it, as in the game
    /// with the camera level.
    fn body_bones(r: &Rig, pose: &BodyPose) -> Vec<Xf> {
        let g = Gait::new();
        let to_cam = hips_to_camera(pose, 0.0);
        let arms = arms_to_hips(&arm::swing_poses(&g), &to_cam);
        r.pose_bones(pose, &arms, &[HandShape::FIST; 2])
    }

    /// The bones for arm poses in a level camera's frame, in that frame.
    fn arm_bones(r: &Rig, poses: &[ArmPose; 2], hands: &[HandShape; 2]) -> Vec<Xf> {
        let pose = Gait::new().pose([FootGround::default(); 2]);
        let to_cam = hips_to_camera(&pose, 0.0);
        let bones = r.pose_bones(&pose, &arms_to_hips(poses, &to_cam), hands);
        reframe(&bones, &to_cam)
    }

    #[test]
    fn the_model_loads_whole() {
        let r = rig();
        assert!(r.joints.len() > 50);
        let body = r.part(Part::Body);
        let arms = r.part(Part::Arms);
        assert!(body.indices.len() > 3000 && arms.indices.len() > 3000);
        for m in [&body, &arms] {
            for w in &m.weights {
                let s: f32 = w.iter().sum();
                assert!((s - 1.0).abs() < 0.01, "weights sum to {s}");
            }
        }
        // No head: nothing in the T-pose much above the shoulders.
        let top = body.positions.iter().map(|p| p[1]).fold(f32::MIN, f32::max);
        // No head: nothing within 10 cm of the eyes' height (0.77 m up).
        assert!(top < 0.67, "top of the body {top}");
    }

    #[test]
    fn the_bones_are_the_lengths_the_maths_uses() {
        let r = rig();
        let h = |n: &str| r.head(r.joint(n).unwrap());
        let d = |a: &str, b: &str| length(sub(h(a), h(b)));
        assert!((d("thigh_l", "calf_l") - crate::gait::THIGH_M).abs() < 0.002);
        assert!((d("calf_l", "foot_l") - crate::gait::SHIN_M).abs() < 0.002);
        assert!((d("upperarm_r", "lowerarm_r") - arm::UPPER_ARM_M).abs() < 0.002);
        assert!((d("lowerarm_r", "hand_r") - arm::FOREARM_M).abs() < 0.002);
    }

    #[test]
    fn standing_feet_are_on_the_ground_where_the_gait_puts_them() {
        let r = rig();
        let g = Gait::new();
        let pose = g.pose([FootGround::default(); 2]);
        let bones = body_bones(&r, &pose);
        let body = r.part(Part::Body);
        let mut out = Skinned::default();
        body.skin(&bones, &mut out);
        let lowest = out.positions.iter().map(|p| p[1]).fold(f32::MAX, f32::min);
        assert!(
            (lowest + pose.hip_height).abs() < 0.02,
            "soles at {lowest}, ground at {}",
            -pose.hip_height
        );
        // Each ankle joint goes where the leg maths puts it.
        for (k, side) in [(0, -1.0f32), (1, 1.0)] {
            let (_, ankle) = leg_xforms(&pose.legs[k], side);
            let want = add(ankle, [side * (r.hip_half_m() - HIP_HALF_M), 0.0, 0.0]);
            let got = bones[r.limbs[k].foot].apply(r.head(r.limbs[k].foot));
            assert!(close(got, want, 1e-4), "{got:?} {want:?}");
            let knee = bones[r.limbs[k].calf].apply(r.head(r.limbs[k].calf));
            let thigh_end = bones[r.limbs[k].thigh].apply(r.head(r.limbs[k].calf));
            assert!(close(knee, thigh_end, 1e-3), "the knee comes apart");
        }
    }

    #[test]
    fn nothing_is_in_front_of_or_near_the_eyes() {
        let r = rig();
        let body = r.part(Part::Body);
        let mut out = Skinned::default();
        for speed in [0.0, 1.8, 4.5, 7.0] {
            for t in 0..12 {
                let g = gait_at(speed, 0.5 + t as f32 * 0.05);
                let pose = g.pose([FootGround::default(); 2]);
                body.skin(&body_bones(&r, &pose), &mut out);
                // The eye in the hips' frame.
                let eye = [
                    0.0,
                    EYE_M - pose.hip_height,
                    -eye_ahead_of_hips(pose.lean, pose.hip_height),
                ];
                for p in &out.positions {
                    let d = sub(*p, eye);
                    assert!(d[1] < -0.06, "a vertex {:.2} m under the eye", -d[1]);
                    assert!(length(d) > 0.15, "a vertex {:.2} m from the eye", length(d));
                    // Nothing more than 2 cm ahead of the eye higher than
                    // 40 cm under it (the chest is level with the eyes).
                    assert!(d[2] > -0.02 || d[1] < -0.4, "{d:?} at speed {speed}");
                }
            }
        }
    }

    #[test]
    fn arm_joints_land_on_the_pose() {
        let r = rig();
        let g = gait_at(4.5, 0.8);
        let poses = arm::swing_poses(&g);
        let hands = [HandShape::FIST; 2];
        let bones = arm_bones(&r, &poses, &hands);
        for (l, p) in r.limbs.iter().zip(&poses) {
            let at = |j: usize| bones[j].apply(r.head(j));
            assert!(close(at(l.upperarm), p.shoulder, 1e-4));
            assert!(close(at(l.lowerarm), p.elbow, 1e-4));
            assert!(close(at(l.hand), p.wrist, 1e-4));
        }
    }

    #[test]
    fn a_fist_brings_the_fingertips_to_the_palm() {
        let r = rig();
        let poses = arm::swing_poses(&Gait::new());
        let tip = |shape: HandShape| {
            let bones = arm_bones(&r, &poses, &[shape; 2]);
            let l = &r.limbs[1];
            let j = r.joint("middle_04_leaf_r").unwrap();
            length(sub(
                bones[j].apply(r.head(j)),
                bones[l.hand].apply(r.head(l.hand)),
            ))
        };
        let open = HandShape {
            fingers: [0.0; 3],
            fan: 0.0,
            thumb: [0.0; 3],
            thumb_in: 0.0,
        };
        assert!(tip(HandShape::FIST) < 0.75 * tip(open));
        assert!(tip(HandShape::GRIP) < tip(open));
    }

    /// The game's holder, roughly: in front, to the left, leaning back.
    fn spot() -> HeldSpot {
        let tilt = Xf::rot_x(-0.3);
        let d = 0.32;
        let holder = Xf::rot_x(-0.35).then_after(&Xf::rot_z(-0.1));
        HeldSpot {
            holder_centre: [-0.075 - 0.07, -0.04, -0.3],
            holder_up: holder.dir([0.0, 1.0, 0.0]),
            holder_normal: holder.dir([0.0, 0.0, 1.0]),
            holder_height: 0.154,
            paper_centre: [0.34 * d, -0.12 * d, -d],
            paper_right: tilt.dir([1.0, 0.0, 0.0]),
            paper_up: tilt.dir([0.0, 1.0, 0.0]),
            paper_normal: tilt.dir([0.0, 0.0, 1.0]),
        }
    }

    #[test]
    fn the_body_goes_back_only_looking_down() {
        assert_eq!(look_down_shift(0.3), 0.0);
        assert_eq!(look_down_shift(-0.3), 0.0);
        assert!((look_down_shift(-1.4) - LOOK_DOWN_SHIFT_M).abs() < 1e-6);
        let mut last = 0.0;
        for i in 0..=30 {
            let s = look_down_shift(-0.05 * i as f32);
            assert!(s >= last);
            last = s;
        }
        // The swinging arms go back with the body: their shoulders stay on
        // the body's.
        let g = gait_at(4.5, 0.8);
        let pose = g.pose([FootGround::default(); 2]);
        for pitch in [0.0, -0.8, -1.4] {
            let to_cam = hips_to_camera(&pose, pitch);
            let arms = arms_to_hips(&swing_in_camera(&g, pitch), &to_cam);
            let level = arms_to_hips(&swing_in_camera(&g, 0.0), &hips_to_camera(&pose, 0.0));
            assert!(close(arms[0].shoulder, level[0].shoulder, 1e-4), "{pitch}");
        }
    }

    #[test]
    fn the_forearm_fits_under_the_holder() {
        let r = rig();
        for y in [0.08, 0.15, 0.22] {
            let (centre, radii) = r.forearm_section(y).expect("a section");
            // The holder lies FOREARM_BEHIND_HOLDER_M out along Z.
            assert!(centre[1] + radii[1] < arm::FOREARM_BEHIND_HOLDER_M, "{y}");
            assert!(radii[0] > 0.015 && radii[0] < 0.05, "{radii:?}");
        }
        assert!(r.forearm_section(0.6).is_none());
    }

    #[test]
    fn the_forearm_stays_behind_the_holder() {
        let r = rig();
        let s = spot();
        let poses = arm::held_poses(&s);
        let bones = arm_bones(&r, &poses, &[HandShape::GRIP; 2]);
        let arms = r.part(Part::Arms);
        let mut out = Skinned::default();
        arms.skin(&bones, &mut out);
        let right = cross(s.holder_up, s.holder_normal);
        for p in &out.positions {
            let d = sub(*p, s.holder_centre);
            let (x, y, z) = (dot(d, right), dot(d, s.holder_up), dot(d, s.holder_normal));
            if x.abs() < 0.06 && y.abs() < s.holder_height / 2.0 {
                assert!(z < -0.001, "the arm pokes {z:.3} m through the holder");
            }
        }
    }
}

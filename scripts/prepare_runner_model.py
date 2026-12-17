#!/usr/bin/env python3
"""Builds the runner's model and kit in crates/contour-game/assets/models/.

The body is MakeHuman's base mesh with its targets, skeleton and weights
(all CC0, see the README next to the output), put together here the way
MakeHuman would, without its code. The MakeHuman repository is not kept
here. Download https://github.com/makehumancommunity/makehuman (the
`master` tarball), unpack it, and run:

    uv run --with numpy --with pillow python -I scripts/prepare_runner_model.py \
        <unpacked>/makehuman/data crates/contour-game/assets/models

It writes:

* `runner.glb`: the body as one skinned mesh in the runner's own frame
  (metres, Y up, facing -Z, origin at the middle between the hip joints),
  scaled so the eyes are 0.77 m above the hips, with the head cut off
  under the jaw and the hole closed, the bones stretched to the lengths
  `contour-world` uses (thigh and shin 0.44 m, upper arm 0.29, forearm
  0.27, ankle 0.072 m above the sole), and shoes built over the feet. Two
  primitives: the body (legs and torso, drawn in the world) and the arms
  (drawn by the overlay camera). MakeHuman's skeleton is folded into 65
  joints with Unreal-style names (`thigh_l`, `index_01_l`, ...).
* `runner_base.png`: the painted kit and skin (sRGB, 2048 px).
* `runner_normal.png`: the normal map (OpenGL, green up; gentle skin detail), 1024 px.
* `runner_mr.png`: roughness in green, metal (none) in blue, 1024 px.

The kit is painted by where each texel sits on the body in 3D, not in the
texture's own layout, so stripes run round the body and the print sits
where it should. The colours are the constants under "Kit" below.
"""

import argparse
import json
import math
import os
import struct
import sys

import numpy as np
from PIL import Image, ImageDraw, ImageFilter

# --- Kit -------------------------------------------------------------------
# sRGB colours, 0 to 255. Change these and run the script again.
TOP_MAIN = (222, 92, 100)  # the O-top, a pinkish red
TOP_STRIPE = (246, 214, 214)  # its thin stripes
TOP_DARK = (176, 58, 70)  # collar, cuffs and hem
TOP_PRINT = (252, 250, 248)  # the text on the chest and the back
TOP_TEXT = "CONTOUR"
TOP_STRIPE_M = 0.011  # stripe height
TOP_STRIPE_EVERY_M = 0.045  # stripe spacing
CREASE_DARK = 1.6
NORMAL_STRENGTH = 0.6  # the skin's normal map, 0 flat; kept gentle on purpose
TIGHTS = (122, 136, 160)  # knee-length tights, a grey-blue
TIGHTS_PRINT = (226, 228, 232)  # the print down the outer side
SOCK = (236, 236, 232)
SOCK_TOP_M = 0.035  # how far above the ankle joint the sock reaches (ankle socks)
SHOE = (250, 96, 32)  # the shoe's upper
SHOE_DARK = (32, 32, 36)  # heel cup, toe bumper and sole
SHOE_LACE = (245, 245, 240)
STUD = (120, 120, 124)
# Skin: the pack's light skin, nudged to this mean colour.
SKIN_MEAN = (206, 152, 118)

# --- Shape -------------------------------------------------------------------
THIGH_M = 0.44
SHIN_M = 0.44
ANKLE_M = 0.072
UPPER_ARM_M = 0.29
FOREARM_M = 0.27
# The eyes above the hip joints standing (`contour-world` gait: eye height
# 1.7 m, hips 0.93): the model is scaled to it.
EYE_ABOVE_HIPS_M = 0.77
# Fine shaping after the targets: 1 leaves it as MakeHuman makes it.
HAND_SCALE = 1.0
UPPER_ARM_GIRTH = 1.0
FOREARM_GIRTH = 0.92
CHEST_DEPTH = 1.0
CHEST_WIDTH = 1.0
# The shoe is the foot grown by this much, and the sole this much more.
SHOE_GROW_M = 0.007
SOLE_GROW_M = 0.006
# Where the neck is cut off, below the eyes, metres (about the jaw).
NECK_CUT_BELOW_EYE_M = 0.115

# --- Build (MakeHuman) ---------------------------------------------------------
# A young man; the macro sliders run 0 to 1 with 0.5 the average.
BODY_MUSCLE = 0.5
BODY_WEIGHT = 0.15
# Further targets (path under data/targets, weight 0 to 1): a runner's
# build, narrow shoulders, a flat chest, slim arms.
BODY_TARGETS = [
    ("measure/measure-shoulder-dist-decr.target", 0.4),
    ("torso/torso-muscle-pectoral-decr.target", 0.5),
    ("torso/torso-vshape-decr.target", 0.3),
    ("measure/measure-upperarm-circ-decr.target", 0.3),
]
FINGERS = ("thumb", "index", "middle", "ring", "pinky")

TEX = 2048

ARM_BONES = ("upperarm", "lowerarm", "hand", "thumb", "index", "middle", "ring", "pinky")


def side_of(name):
    return name.endswith("_l"), name.endswith("_r")


def is_arm(name):
    return name.startswith(ARM_BONES)


# --- MakeHuman reading -----------------------------------------------------------

def read_target(path):
    idx, off = [], []
    for line in open(path):
        if line.startswith("#") or not line.strip():
            continue
        p = line.split()
        idx.append(int(p[0]))
        off.append([float(p[1]), float(p[2]), float(p[3])])
    return np.array(idx, np.int64), np.array(off, np.float64).reshape(-1, 3)


def split_weights(x):
    """A slider (0 to 1, 0.5 the average) as weights of its min, average
    and max targets."""
    if x < 0.5:
        return {"min": 1 - 2 * x, "average": 2 * x}
    return {"average": 2 - 2 * x, "max": 2 * x - 1}


def build_targets(data):
    """The targets that make the runner, with their weights: a young man,
    the three ethnic mixes equally, little muscle and little weight, then a
    few measures to make him a lean runner."""
    out = []
    macro = os.path.join(data, "targets", "macrodetails")
    muscle = split_weights(BODY_MUSCLE)
    weight = split_weights(BODY_WEIGHT)
    for mk, mw in muscle.items():
        for wk, ww in weight.items():
            if mw * ww > 0:
                out.append((os.path.join(macro, f"universal-male-young-{mk}muscle-{wk}weight.target"), mw * ww))
    for race in ("african", "asian", "caucasian"):
        out.append((os.path.join(macro, f"{race}-male-young.target"), 1 / 3))
    for rel, w in BODY_TARGETS:
        out.append((os.path.join(data, "targets", rel), w))
    return out


def load_makehuman(data):
    """The MakeHuman base mesh with the runner's targets applied, its
    default skeleton folded into the joints `contour-world` poses, and the
    weights to match. Positions in metres, MakeHuman's frame (Y up, facing
    +Z, the character's left at +X)."""
    V, VT, faces = [], [], []
    group = None
    for line in open(os.path.join(data, "3dobjs", "base.obj")):
        if line.startswith("v "):
            V.append([float(x) for x in line.split()[1:4]])
        elif line.startswith("vt "):
            VT.append([float(x) for x in line.split()[1:3]])
        elif line.startswith("g "):
            group = line.split()[1]
        elif line.startswith("f ") and group == "body":
            faces.append([tuple(int(x) - 1 for x in c.split("/")[:2]) for c in line.split()[1:]])
    V = np.array(V)
    for path, w in build_targets(data):
        idx, off = read_target(path)
        V[idx] += w * off
    V *= 0.1  # MakeHuman works in decimetres.

    skel = json.load(open(os.path.join(data, "rigs", "default.mhskel")))
    joint_pos = {k: V[v].mean(0) for k, v in skel["joints"].items()}
    head_of = lambda b: joint_pos[skel["bones"][b]["head"]]
    tail_of = lambda b: joint_pos[skel["bones"][b]["tail"]]

    # Our skeleton: (name, parent, position).
    joints = []

    def add(name, parent, pos):
        joints.append((name, parent, np.asarray(pos)))

    hips = (head_of("upperleg01.L") + head_of("upperleg01.R")) / 2
    add("root", None, hips)
    add("pelvis", "root", head_of("spine05"))
    add("spine_01", "pelvis", head_of("spine04"))
    add("spine_02", "spine_01", head_of("spine03"))
    add("spine_03", "spine_02", head_of("spine02"))
    add("neck_01", "spine_03", head_of("neck01"))
    add("Head", "neck_01", head_of("head"))
    for S, s in (("L", "l"), ("R", "r")):
        add(f"clavicle_{s}", "spine_03", head_of(f"clavicle.{S}"))
        add(f"upperarm_{s}", f"clavicle_{s}", head_of(f"upperarm01.{S}"))
        add(f"lowerarm_{s}", f"upperarm_{s}", head_of(f"lowerarm01.{S}"))
        add(f"hand_{s}", f"lowerarm_{s}", head_of(f"wrist.{S}"))
        for k, f in enumerate(FINGERS, 1):
            parent = f"hand_{s}"
            for j in (1, 2, 3):
                add(f"{f}_0{j}_{s}", parent, head_of(f"finger{k}-{j}.{S}"))
                parent = f"{f}_0{j}_{s}"
            add(f"{f}_04_leaf_{s}", parent, tail_of(f"finger{k}-3.{S}"))
        add(f"thigh_{s}", "pelvis", head_of(f"upperleg01.{S}"))
        add(f"calf_{s}", f"thigh_{s}", head_of(f"lowerleg01.{S}"))
        add(f"foot_{s}", f"calf_{s}", head_of(f"foot.{S}"))
        add(f"ball_{s}", f"foot_{s}", head_of(f"toe3-1.{S}"))
        add(f"ball_leaf_{s}", f"ball_{s}", tail_of(f"toe3-3.{S}"))
    names = [j[0] for j in joints]
    jx = {n: i for i, n in enumerate(names)}
    parents = [jx[j[1]] if j[1] else -1 for j in joints]
    heads = np.array([j[2] for j in joints])
    eye = (head_of("eye.L") + head_of("eye.R")) / 2

    def ours(bone):
        side = {"L": "_l", "R": "_r"}.get(bone[-1], "") if "." in bone else ""
        b = bone.split(".")[0]
        if b in ("root", "spine05", "pelvis"):
            return "pelvis"
        if b == "spine04":
            return "spine_01"
        if b == "spine03":
            return "spine_02"
        if b in ("spine02", "spine01", "breast"):
            return "spine_03"
        if b.startswith("neck"):
            return "neck_01"
        if b in ("clavicle", "shoulder01"):
            return "clavicle" + side
        if b.startswith("upperarm"):
            return "upperarm" + side
        if b.startswith("lowerarm"):
            return "lowerarm" + side
        if b in ("wrist",) or b.startswith("metacarpal"):
            return "hand" + side
        if b.startswith("finger"):
            k, j = b[6:].split("-")
            return f"{FINGERS[int(k) - 1]}_0{j}{side}"
        if b.startswith("upperleg"):
            return "thigh" + side
        if b.startswith("lowerleg"):
            return "calf" + side
        if b == "foot":
            return "foot" + side
        if b.startswith("toe"):
            return "ball" + side
        return "Head"

    wts = json.load(open(os.path.join(data, "rigs", "default_weights.mhw")))["weights"]
    W = np.zeros((len(V), len(names)))
    for bone, pairs in wts.items():
        j = jx[ours(bone)]
        for v, w in pairs:
            W[v, j] += w

    # Vertices: one per corner kind (position and UV), triangles from the
    # quads.
    corner = {}
    pos_i, uv_i, tris = [], [], []
    for f in faces:
        ids = []
        for v, t in f:
            if (v, t) not in corner:
                corner[(v, t)] = len(pos_i)
                pos_i.append(v)
                uv_i.append(t)
            ids.append(corner[(v, t)])
        for k in range(1, len(ids) - 1):
            tris.append([ids[0], ids[k], ids[k + 1]])
    pos_i = np.array(pos_i)
    Wv = W[pos_i]
    top = np.argsort(-Wv, 1)[:, :4]
    tw = np.take_along_axis(Wv, top, 1)
    tw /= np.maximum(tw.sum(1, keepdims=True), 1e-9)
    uv = np.array(VT)[uv_i]
    m = {
        "P": V[pos_i].copy(),
        "UV": np.c_[uv[:, 0], 1 - uv[:, 1]],
        "J": top,
        "W": tw,
        "I": np.array(tris, np.int64),
    }
    m["N"] = smooth_normals(m["P"], m["I"])
    return names, parents, heads, eye, m


def smooth_normals(P, I):
    """Area-weighted normals, shared by every vertex at the same spot (so
    UV seams don't show)."""
    key = {}
    wid = np.array([key.setdefault(tuple(np.round(p, 6)), len(key)) for p in P])
    fn = np.cross(P[I[:, 1]] - P[I[:, 0]], P[I[:, 2]] - P[I[:, 0]])
    acc = np.zeros((len(key), 3))
    for k in range(3):
        np.add.at(acc, wid[I[:, k]], fn)
    return normalize(acc[wid])


# --- Geometry ----------------------------------------------------------------

def normalize(v):
    return v / np.maximum(np.linalg.norm(v, axis=-1, keepdims=True), 1e-12)


def affine_about(origin, axis, along, across, shift=np.zeros(3)):
    """A 4x4 matrix that scales by `along` on `axis` and `across` off it,
    about `origin`, then shifts."""
    a = axis / np.linalg.norm(axis)
    lin = across * np.eye(3) + (along - across) * np.outer(a, a)
    m = np.eye(4)
    m[:3, :3] = lin
    m[:3, 3] = origin - lin @ origin + shift
    return m


def bone_weights(names, m, pred):
    cols = np.array([pred(n) for n in names])
    return (m["W"] * cols[m["J"]]).sum(1)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("src", help="MakeHuman's data folder (makehuman/data in its repository)")
    ap.add_argument("out", help="output folder (crates/contour-game/assets/models)")
    args = ap.parse_args()
    names, parents, heads, eye, m = load_makehuman(args.src)
    jx = {n: i for i, n in enumerate(names)}

    # Into the runner's frame: turned to face -Z, hip joints' middle at 0,
    # scaled so the eyes are where the gait has them.
    flip = np.diag([-1.0, 1.0, -1.0])
    hip_mid = (heads[jx["thigh_l"]] + heads[jx["thigh_r"]]) / 2
    k = EYE_ABOVE_HIPS_M / (eye[1] - hip_mid[1])
    heads = (heads - hip_mid) @ flip.T * k
    m["P"] = (m["P"] - hip_mid) @ flip.T * k
    m["N"] = m["N"] @ flip.T
    eye = (eye - hip_mid) @ flip.T * k
    print(f"scaled by {k:.3f}; eyes {np.round(eye, 3)} from the hip joints")

    cut_head(names, jx, m, eye[1] - NECK_CUT_BELOW_EYE_M)
    grow_shoes(names, m)

    # Per-bone reshaping, applied by the skin weights.
    A = np.tile(np.eye(4), (len(names), 1, 1))
    new = heads.copy()

    def child(n):
        return heads[jx[n]]

    for s in ("l", "r"):
        hip, knee, ankle = child(f"thigh_{s}"), child(f"calf_{s}"), child(f"foot_{s}")
        t = affine_about(hip, knee - hip, THIGH_M / np.linalg.norm(knee - hip), 1.0)
        A[jx[f"thigh_{s}"]] = t
        knee2 = (t @ np.append(knee, 1))[:3]
        c = affine_about(knee, ankle - knee, SHIN_M / np.linalg.norm(ankle - knee), 1.0, knee2 - knee)
        A[jx[f"calf_{s}"]] = c
        ankle2 = (c @ np.append(ankle, 1))[:3]
        # The sole of the shoe, before the foot is squashed to fit.
        foot_w = bone_weights(names, m, lambda n, s=s: n in (f"foot_{s}", f"ball_{s}", f"ball_leaf_{s}"))
        sole = m["P"][foot_w > 0.5, 1].min()
        squash = ANKLE_M / (ankle[1] - sole)
        f = affine_about(ankle, np.array([0.0, 1.0, 0.0]), squash, 1.0, ankle2 - ankle)
        for n in (f"foot_{s}", f"ball_{s}", f"ball_leaf_{s}"):
            A[jx[n]] = f

        sh, el, wr = child(f"upperarm_{s}"), child(f"lowerarm_{s}"), child(f"hand_{s}")
        u = affine_about(sh, el - sh, UPPER_ARM_M / np.linalg.norm(el - sh), UPPER_ARM_GIRTH)
        A[jx[f"upperarm_{s}"]] = u
        el2 = (u @ np.append(el, 1))[:3]
        fa = affine_about(el, wr - el, FOREARM_M / np.linalg.norm(wr - el), FOREARM_GIRTH, el2 - el)
        A[jx[f"lowerarm_{s}"]] = fa
        wr2 = (fa @ np.append(wr, 1))[:3]
        h = np.eye(4)
        h[:3, :3] *= HAND_SCALE
        h[:3, 3] = wr - HAND_SCALE * wr + (wr2 - wr)
        for n in names:
            if n.endswith(f"_{s}") and n.startswith(("hand", "thumb", "index", "middle", "ring", "pinky")):
                A[jx[n]] = h

    # A slimmer chest: squash spine_02 and spine_03 about the spine.
    chest = np.eye(4)
    centre = heads[jx["spine_03"]]
    chest[:3, :3] = np.diag([CHEST_WIDTH, 1.0, CHEST_DEPTH])
    chest[:3, 3] = centre - chest[:3, :3] @ centre
    for n in ("spine_03", "clavicle_l", "clavicle_r"):
        A[jx[n]] = chest
    half = np.eye(4) * 0.5 + chest * 0.5
    A[jx["spine_02"]] = half

    for i, n in enumerate(names):
        new[i] = (A[i] @ np.append(heads[i], 1))[:3]
    # The upper arm bone stays at the pack's shoulder; the chest squash moves
    # the clavicle region by about a centimetre, inside the deltoid.
    apply_skin_affine(m, A)

    ground = new[jx["foot_l"]][1] - ANKLE_M
    shape_shoes(names, jx, new, m, ground)
    tangents = compute_tangents(m)
    arm_w = bone_weights(names, m, is_arm)
    tri_arm = arm_w[m["I"]].mean(1) > 0.5
    painted = paint(names, jx, new, m, ground)

    os.makedirs(args.out, exist_ok=True)
    write_glb(os.path.join(args.out, "runner.glb"), names, parents, new, m, tangents, tri_arm)
    for name, img in painted.items():
        img.save(os.path.join(args.out, name), optimize=True)
    print(f"verts {len(m['P'])}, body tris {int((~tri_arm).sum())}, arm tris {int(tri_arm.sum())}")
    print(f"ground {ground:.3f} m below the hip joints, hip joints at x = ±{abs(new[jx['thigh_l']][0]):.3f}")
    for n in ("upperarm_l", "lowerarm_l", "hand_l", "calf_l", "foot_l", "ball_l"):
        print(f"  {n:11s} {np.round(new[jx[n]], 3)}")


def apply_skin_affine(m, A):
    P4 = np.c_[m["P"], np.ones(len(m["P"]))]
    W, J = m["W"], m["J"]
    out = np.zeros_like(m["P"])
    nout = np.zeros_like(m["N"])
    inv_t = np.linalg.inv(A[:, :3, :3]).transpose(0, 2, 1)
    for k in range(4):
        w = W[:, k:k + 1]
        Ak = A[J[:, k]]
        out += w * np.einsum("nij,nj->ni", Ak, P4)[:, :3]
        nout += w * np.einsum("nij,nj->ni", inv_t[J[:, k]], m["N"])
    m["P"] = out
    m["N"] = normalize(nout)


def cut_head(names, jx, m, cut):
    """Drops everything above the collar and closes the hole with a flat
    cap whose vertices copy the weights of the edge they close."""
    P, I = m["P"], m["I"]
    # Above the cut, and the jaw and chin (the head's own flesh) below it.
    head_w = bone_weights(names, m, lambda n: n == "Head")
    keep = (P[I][:, :, 1] <= cut).all(1) & (head_w[I] < 0.5).all(1)
    I = I[keep]
    # Boundary edges near the cut, with vertices welded by position (UV
    # seams split them, which would look like edges of the mesh).
    key = lambda v: tuple(np.round(P[v], 5))
    weld = {}
    wid = np.array([weld.setdefault(key(v), len(weld)) for v in range(len(P))])
    edges = {}
    for t in I:
        for a, b in ((t[0], t[1]), (t[1], t[2]), (t[2], t[0])):
            wa, wb = wid[a], wid[b]
            edges.setdefault((min(wa, wb), max(wa, wb)), []).append((a, b))
    boundary = [v[0] for k, v in edges.items() if len(v) == 1]
    boundary = [(a, b) for a, b in boundary if P[a, 1] > cut - 0.08 and P[b, 1] > cut - 0.08]
    nxt = {}
    for a, b in boundary:
        nxt[key(a)] = (key(b), a, b)
    if not nxt:
        m["I"] = I
        return
    start = next(iter(nxt))
    loop = [start]
    reps = {start: nxt[start][1]}
    k = nxt[start][0]
    while k != start and k in nxt and len(loop) < 10000:
        loop.append(k)
        reps[k] = nxt[k][1]
        k = nxt[k][0]
    ring = [reps[k] for k in loop]
    centre = P[ring].mean(0)
    base = len(P)
    newP = [P[v] for v in ring] + [centre]
    newN = [[0.0, 1.0, 0.0]] * (len(ring) + 1)
    # The cap's texture spot is set when painting (the "cap" marker).
    newUV = [[-1.0, -1.0]] * (len(ring) + 1)
    newJ = [m["J"][v] for v in ring] + [m["J"][ring[0]]]
    newW = [m["W"][v] for v in ring] + [m["W"][ring[0]]]
    c = base + len(ring)
    # The boundary runs the way the kept triangles do; a cap facing out
    # (up) runs the other way round.
    tris = [[base + (i + 1) % len(ring), base + i, c] for i in range(len(ring))]
    m["P"] = np.vstack([P, newP])
    m["N"] = np.vstack([m["N"], newN])
    m["UV"] = np.vstack([m["UV"], newUV])
    m["J"] = np.vstack([m["J"], newJ])
    m["W"] = np.vstack([m["W"], newW])
    m["I"] = np.vstack([I, tris])
    # Drop vertices no triangle uses.
    used = np.zeros(len(m["P"]), bool)
    used[m["I"].ravel()] = True
    remap = np.cumsum(used) - 1
    for k2 in ("P", "N", "UV", "J", "W"):
        m[k2] = m[k2][used]
    m["I"] = remap[m["I"]]
    m["cap_from"] = int(remap[base])
    m["cut"] = cut


def grow_shoes(names, m):
    """Swells the feet into shoes: out along the normal, more under the sole."""
    w = bone_weights(names, m, lambda n: n.startswith(("foot", "ball")))
    # And the bottom of the calf (the shoe's collar), fading out upwards.
    grow = np.clip(w * 1.5, 0, 1)[:, None]
    m["P"] = m["P"] + grow * SHOE_GROW_M * m["N"]
    down = np.clip(-m["N"][:, 1:2], 0, 1)
    m["P"][:, 1:2] -= grow * down * SOLE_GROW_M


def shape_shoes(names, jx, heads, m, ground):
    """Turns the bare feet (with toes) into shoes: every vertex of the foot
    is pushed out from the middle of the foot onto a smooth shoe-shaped
    surface (a rounded box, widest at the ball, low at the toe, flat
    underneath), fading back to the leg at the ankle."""
    for s in ("l", "r"):
        ankle = heads[jx[f"foot_{s}"]]
        w = bone_weights(names, m, lambda n, s=s: n in (f"foot_{s}", f"ball_{s}", f"ball_leaf_{s}"))
        near = (np.abs(m["P"][:, 0] - ankle[0]) < 0.09) & (m["P"][:, 1] < ankle[1] + 0.06)
        sel = near & (w > 0.05)
        P = m["P"][sel]
        cx = P[:, 0][P[:, 1] < ankle[1] - 0.02].mean()
        toe = P[:, 2].min() - 0.010
        heel = P[:, 2].max() + 0.006
        length = heel - toe
        zmid = (heel + toe) / 2
        yc = ground + 0.034

        def size(z):
            # Along the foot, 0 at the heel to 1 at the toe.
            t = np.clip((heel - z) / length, 0, 1)
            half_w = np.interp(t, [0, 0.15, 0.6, 0.78, 0.95, 1], [0.030, 0.034, 0.046, 0.047, 0.036, 0.02])
            top = np.interp(t, [0, 0.2, 0.45, 0.7, 1], [0.072, 0.075, 0.060, 0.042, 0.030])
            return half_w, top - 0.034

        def f(p):
            half_w, up = size(p[..., 2])
            dx = np.abs(p[..., 0] - cx) / half_w
            dy = p[..., 1] - yc
            dyn = np.where(dy > 0, dy / up, -dy / 0.034)
            ny = np.where(dy > 0, 2.4, 8.0)
            dz = np.abs(p[..., 2] - zmid) / (length / 2)
            return dx ** 2.4 + np.abs(dyn) ** ny + dz ** 6

        core = np.stack([np.full(len(P), cx), np.full(len(P), yc + 0.004),
                         np.clip(P[:, 2], toe + 0.05, heel - 0.035)], -1)
        d = normalize(P - core)
        lo = np.zeros(len(P))
        hi = np.full(len(P), 0.2)
        for _ in range(40):
            mid = (lo + hi) / 2
            inside = f(core + d * mid[:, None]) < 1.0
            lo = np.where(inside, mid, lo)
            hi = np.where(inside, hi, mid)
        hull = core + d * lo[:, None]
        # The surface's normal, from the gradient.
        e = 1e-4
        grad = np.stack([
            (f(hull + np.array([e, 0, 0])) - f(hull - np.array([e, 0, 0]))),
            (f(hull + np.array([0, e, 0])) - f(hull - np.array([0, e, 0]))),
            (f(hull + np.array([0, 0, e])) - f(hull - np.array([0, 0, e]))),
        ], -1)
        n = normalize(grad)
        # All of the foot up to 5 cm, fading out by the shoe's collar.
        k = smoothstep(ground + 0.075, ground + 0.05, P[:, 1]) * np.clip(w[sel] * 4, 0, 1)
        m["P"][sel] = P + (hull - P) * k[:, None]
        m["N"][sel] = normalize(m["N"][sel] + (n - m["N"][sel]) * k[:, None])


def compute_tangents(m):
    P, UV, N, I = m["P"], m["UV"], m["N"], m["I"]
    t = np.zeros_like(P)
    b = np.zeros_like(P)
    p0, p1, p2 = P[I[:, 0]], P[I[:, 1]], P[I[:, 2]]
    u0, u1, u2 = UV[I[:, 0]], UV[I[:, 1]], UV[I[:, 2]]
    e1, e2 = p1 - p0, p2 - p0
    d1, d2 = u1 - u0, u2 - u0
    r = d1[:, 0] * d2[:, 1] - d2[:, 0] * d1[:, 1]
    r = np.where(np.abs(r) < 1e-12, 1e-12, r)
    # glTF UVs have v down; the tangent frame follows the texture's own v.
    sdir = (e1 * d2[:, 1:2] - e2 * d1[:, 1:2]) / r[:, None]
    tdir = (e2 * d1[:, 0:1] - e1 * d2[:, 0:1]) / r[:, None]
    for k in range(3):
        np.add.at(t, I[:, k], sdir)
        np.add.at(b, I[:, k], tdir)
    t = normalize(t - N * (N * t).sum(1, keepdims=True))
    w = np.where((np.cross(N, t) * b).sum(1) < 0.0, -1.0, 1.0)
    return np.c_[t, w]


# --- Painting ----------------------------------------------------------------

def raster(m, size):
    """For every texel: which triangle covers it and where on it (barycentric)."""
    tri = np.full((size, size), -1, np.int64)
    bary = np.zeros((size, size, 3), np.float32)
    UV = m["UV"] * size
    for t, (a, b, c) in enumerate(m["I"]):
        if m["UV"][a, 0] < 0:
            continue
        pa, pb, pc = UV[a], UV[b], UV[c]
        x0 = int(max(0, math.floor(min(pa[0], pb[0], pc[0]))))
        x1 = int(min(size - 1, math.ceil(max(pa[0], pb[0], pc[0]))))
        y0 = int(max(0, math.floor(min(pa[1], pb[1], pc[1]))))
        y1 = int(min(size - 1, math.ceil(max(pa[1], pb[1], pc[1]))))
        if x1 < x0 or y1 < y0:
            continue
        xs, ys = np.meshgrid(np.arange(x0, x1 + 1) + 0.5, np.arange(y0, y1 + 1) + 0.5)
        den = (pb[1] - pc[1]) * (pa[0] - pc[0]) + (pc[0] - pb[0]) * (pa[1] - pc[1])
        if abs(den) < 1e-12:
            continue
        l0 = ((pb[1] - pc[1]) * (xs - pc[0]) + (pc[0] - pb[0]) * (ys - pc[1])) / den
        l1 = ((pc[1] - pa[1]) * (xs - pc[0]) + (pa[0] - pc[0]) * (ys - pc[1])) / den
        l2 = 1 - l0 - l1
        eps = -1.0 / size
        inside = (l0 >= eps) & (l1 >= eps) & (l2 >= eps)
        sub = tri[y0:y1 + 1, x0:x1 + 1]
        sub[inside] = t
        bsub = bary[y0:y1 + 1, x0:x1 + 1]
        bsub[inside] = np.stack([l0, l1, l2], -1)[inside]
    return tri, bary


def srgb_to_lin(c):
    c = np.asarray(c, np.float64) / 255.0
    return np.where(c <= 0.04045, c / 12.92, ((c + 0.055) / 1.055) ** 2.4)


def lin_to_srgb(c):
    c = np.clip(c, 0, 1)
    return np.where(c <= 0.0031308, c * 12.92, 1.055 * c ** (1 / 2.4) - 0.055)


# A 5 by 7 block font for the print on the top (only the letters it needs).
GLYPHS = {
    "C": ["01111", "10000", "10000", "10000", "10000", "10000", "01111"],
    "O": ["01110", "10001", "10001", "10001", "10001", "10001", "01110"],
    "N": ["10001", "11001", "10101", "10011", "10001", "10001", "10001"],
    "T": ["11111", "00100", "00100", "00100", "00100", "00100", "00100"],
    "U": ["10001", "10001", "10001", "10001", "10001", "10001", "01110"],
    "R": ["11110", "10001", "10001", "11110", "10100", "10010", "10001"],
}


def logo_image(text, px=24):
    """The top's print: `text` in a plain block font, white on black, `px`
    pixels a block row, with a thin line under it."""
    cell = px // 7 or 1
    w = len(text) * 6 * cell
    h = 10 * cell
    img = np.zeros((h, w))
    for i, ch in enumerate(text):
        for r, row in enumerate(GLYPHS[ch]):
            for c, bit in enumerate(row):
                if bit == "1":
                    img[r * cell:(r + 1) * cell, (i * 6 + c) * cell:(i * 6 + c + 1) * cell] = 1
    img[8 * cell:9 * cell, : w - cell] = 1
    big = Image.fromarray((img * 255).astype(np.uint8)).resize((w * 4, h * 4), Image.NEAREST)
    soft = big.filter(ImageFilter.GaussianBlur(cell * 0.6))
    return np.asarray(soft, np.float64) / 255.0



def sample(img, u, v):
    """Bilinear sample of a 2D array at u, v in 0..1 (outside gives 0)."""
    h, w = img.shape[:2]
    x = u * (w - 1)
    y = v * (h - 1)
    ok = (x >= 0) & (x <= w - 1) & (y >= 0) & (y <= h - 1)
    x = np.clip(x, 0, w - 1)
    y = np.clip(y, 0, h - 1)
    x0 = np.floor(x).astype(int)
    y0 = np.floor(y).astype(int)
    x1 = np.minimum(x0 + 1, w - 1)
    y1 = np.minimum(y0 + 1, h - 1)
    fx, fy = x - x0, y - y0
    v = (img[y0, x0] * (1 - fx) + img[y0, x1] * fx) * (1 - fy) + (img[y1, x0] * (1 - fx) + img[y1, x1] * fx) * fy
    return np.where(ok, v, 0.0)


def smoothstep(e0, e1, x):
    t = np.clip((x - e0) / (e1 - e0), 0, 1)
    return t * t * (3 - 2 * t)


def value_noise(P, scale, seed):
    """Smooth noise in 3D, about -1 to 1, features about `scale` metres."""
    rng = np.random.default_rng(seed)
    grid = rng.uniform(-1, 1, (32, 32, 32))
    q = P / scale + 16.0
    i = np.floor(q).astype(int)
    f = q - i
    f = f * f * (3 - 2 * f)
    out = 0.0
    for dx in (0, 1):
        for dy in (0, 1):
            for dz in (0, 1):
                w = (f[..., 0] if dx else 1 - f[..., 0]) * (f[..., 1] if dy else 1 - f[..., 1]) * (f[..., 2] if dz else 1 - f[..., 2])
                out = out + w * grid[(i[..., 0] + dx) % 32, (i[..., 1] + dy) % 32, (i[..., 2] + dz) % 32]
    return out


def cavity(m):
    """How far each vertex sits in a hollow (positive) or on a bump, from
    its neighbours along the normal: darkens creases like ambient
    occlusion would."""
    P, N, I = m["P"], m["N"], m["I"]
    key = {}
    wid = np.array([key.setdefault(tuple(np.round(p, 6)), len(key)) for p in P])
    n = len(key)
    acc = np.zeros(n)
    cnt = np.zeros(n)
    pos = np.zeros((n, 3))
    nor = np.zeros((n, 3))
    pos[wid] = P
    nor[wid] = N
    for a, b in ((0, 1), (1, 2), (2, 0), (1, 0), (2, 1), (0, 2)):
        va, vb = wid[I[:, a]], wid[I[:, b]]
        d = pos[vb] - pos[va]
        np.add.at(acc, va, (d * nor[va]).sum(1) / np.maximum(np.linalg.norm(d, axis=1), 1e-6))
        np.add.at(cnt, va, 1)
    c = acc / np.maximum(cnt, 1)
    # Spread it a little, so it is soft.
    for _ in range(3):
        s = np.zeros(n)
        k = np.zeros(n)
        for a, b in ((0, 1), (1, 2), (2, 0)):
            va, vb = wid[I[:, a]], wid[I[:, b]]
            np.add.at(s, va, c[vb])
            np.add.at(k, va, 1)
            np.add.at(s, vb, c[va])
            np.add.at(k, vb, 1)
        c = 0.5 * c + 0.5 * s / np.maximum(k, 1)
    return c[wid]


def height_to_normals(h, covered, strength):
    """A tangent-space normal map (OpenGL, green up) from a height field in
    texture space. `h` is in about -1..1; texels at an island's edge get no
    slope, so seams stay flat."""
    gy, gx = np.gradient(h)
    ok = covered.copy()
    for dy, dx in ((0, 1), (0, -1), (1, 0), (-1, 0)):
        ok &= np.roll(np.roll(covered, dy, 0), dx, 1)
    gx = np.where(ok, gx, 0.0) * strength * 4.0
    gy = np.where(ok, gy, 0.0) * strength * 4.0
    n = np.dstack([-gx, gy, np.ones_like(gx)])  # v runs down the image
    n /= np.linalg.norm(n, axis=-1, keepdims=True)
    return n


def hand_detail(names, jx, heads, W, wsum, P, N, y):
    """Knuckles, finger creases and nails, from the skin weights: a colour
    multiplier (..., 3) for the skin and a height field. All soft."""
    tint = np.ones(y.shape + (3,))
    height = np.zeros(y.shape)
    back = np.clip(N[..., 1] * 2.0, 0, 1)  # the back of the hand faces up in the bind pose
    wh = wsum(lambda n: n.startswith("hand_"))
    for f in FINGERS:
        for k in (1, 2):
            wa = wsum(lambda n, f=f, k=k: n.startswith(f"{f}_0{k}_"))
            wb = wsum(lambda n, f=f, k=k: n.startswith(f"{f}_0{k + 1}_"))
            j = np.clip(4.0 * wa * wb, 0, 1)
            # A crease across the joint, with a soft ridge each side.
            tint = tint * (1 - 0.10 * j * (0.4 + 0.6 * back))[..., None]
            height = height - 0.6 * j
        # The knuckle where the finger meets the hand: a touch redder, a bump.
        wa = wsum(lambda n, f=f: n.startswith(f"{f}_01_"))
        kn = np.clip(4.0 * wa * wh, 0, 1) * back
        tint = tint * (1 + 0.06 * kn[..., None] * np.array([0.5, -0.5, -0.5]))
        height = height + 0.4 * kn
    # Nails on the backs of the last finger bones: a little lighter and
    # pinker, a faint cuticle line at the root, a slightly raised surface.
    nail_mask = np.zeros(y.shape)
    cuticle = np.zeros(y.shape)
    for f in FINGERS:
        for s in ("l", "r"):
            tipj = f"{f}_03_{s}"
            if tipj not in jx:
                continue
            wd = wsum(lambda n, tipj=tipj: n == tipj)
            dist = np.linalg.norm(P - heads[jx[tipj]], axis=-1)
            face = smoothstep(0.35, 0.6, N[..., 1]) * smoothstep(0.7, 0.95, wd)
            nail_mask = np.maximum(nail_mask, smoothstep(0.004, 0.007, dist) * face)
            cuticle = np.maximum(cuticle, np.exp(-(((dist - 0.0055) / 0.0013) ** 2)) * face)
    tint = tint * (1 + 0.07 * nail_mask[..., None] * np.array([0.5, 0.9, 1.0]))
    tint = tint * (1 - 0.08 * cuticle[..., None])
    height = height + 0.25 * nail_mask - 0.4 * cuticle
    return {"tint": tint, "height": height}


def paint(names, jx, heads, m, ground, cap_uv=None):
    size = TEX
    # Give the cap a spot of its own: the first texel no triangle covers
    # (or, repainting a finished glb, the texel its UVs already name).
    tri, bary = raster(m, size)
    if cap_uv is None:
        free = np.argwhere(tri < 0)
        cy, cx = free[len(free) // 2]
        cap_uv = np.array([(cx + 0.5) / size, (cy + 0.5) / size])
        if "cap_from" in m:
            m["UV"][m["cap_from"]:] = cap_uv
    else:
        cx, cy = int(cap_uv[0] * size), int(cap_uv[1] * size)

    covered = tri >= 0
    t = np.where(covered, tri, 0)
    I = m["I"][t]
    b = bary[..., :, None]
    P = (m["P"][I] * b).sum(-2)
    N = normalize((m["N"][I] * b).sum(-2))
    hollow = (cavity(m)[I] * bary).sum(-1)
    W = np.zeros(covered.shape + (len(names),))
    for k in range(3):
        for c in range(4):
            jj = m["J"][I[..., k], c]
            ww = m["W"][I[..., k], c] * bary[..., k]
            np.put_along_axis(W, jj[..., None], np.take_along_axis(W, jj[..., None], -1) + ww[..., None], -1)

    def wsum(pred):
        cols = np.array([pred(n) for n in names], np.float64)
        return (W * cols).sum(-1)

    x, y, z = P[..., 0], P[..., 1], P[..., 2]
    side = np.sign(x)
    w_leg = wsum(lambda n: n.startswith(("thigh", "calf")))
    w_foot = wsum(lambda n: n.startswith(("foot", "ball")))
    w_arm = wsum(is_arm)
    w_upper = wsum(lambda n: n.startswith("upperarm"))
    w_hand = wsum(lambda n: n.startswith(("hand", "thumb", "index", "middle", "ring", "pinky", "lowerarm")))
    w_fingers = wsum(lambda n: n.startswith(("thumb", "index", "middle", "ring", "pinky")))
    knee_y = heads[jx["calf_l"]][1]
    ankle_y = heads[jx["foot_l"]][1]
    shoulder_y = heads[jx["upperarm_l"]][1]
    cut = m.get("cut", shoulder_y + 0.1)

    lin = lambda c: srgb_to_lin(c)
    # Skin: one tone with a gentle, large-scale variation, a touch warmer
    # on the hands, darker in creases.
    var = 0.06 * value_noise(P, 0.09, 1) + 0.025 * value_noise(P, 0.025, 2)
    skin = lin(SKIN_MEAN) * (1 + var)[..., None]
    skin = skin * (1 + 0.08 * w_fingers[..., None] * np.array([0.6, -0.3, -0.5]))
    # A painted-skin look: very soft warm and cool patches, a touch redder
    # over joints and the backs of the hands, fine pores. Nothing blotchy.
    warm = value_noise(P, 0.045, 3)
    skin = skin * (1 + 0.025 * warm[..., None] * np.array([0.5, -0.1, -0.5]))
    pores = value_noise(P, 0.0045, 4) * 0.6 + value_noise(P, 0.011, 5) * 0.4
    skin = skin * (1 + 0.014 * pores)[..., None]
    height = 0.04 * pores + 0.08 * value_noise(P, 0.03, 6)  # for the normal map
    hand_tex = hand_detail(names, jx, heads, W, wsum, P, N, y)
    skin = skin * hand_tex["tint"]
    height = height + hand_tex["height"]
    col = skin
    rough = np.full(covered.shape, 0.62)
    cloth = np.zeros(covered.shape)

    # Tights: hips to just below the knee.
    tights = (y < 0.06) & (y > knee_y - 0.07) & (w_arm < 0.5) & (w_foot < 0.5)
    tcol = np.broadcast_to(lin(TIGHTS), col.shape).copy()
    # The side print: a narrow band down the outer thigh, chevrons in it.
    lat = N[..., 0] * side
    band = smoothstep(0.72, 0.8, lat)
    chev = (np.mod((y * 22.0) + np.abs(z) * 30.0, 1.0) < 0.5).astype(float)
    print_mask = band * (0.5 + 0.5 * chev) * smoothstep(knee_y + 0.02, knee_y + 0.08, y) * smoothstep(0.02, -0.04, y)
    tcol = tcol * (1 - print_mask[..., None]) + lin(TIGHTS_PRINT) * print_mask[..., None]
    hem = smoothstep(knee_y - 0.055, knee_y - 0.065, y)  # 1 at the cuff
    tcol = tcol * (1 - 0.35 * hem[..., None])
    col = np.where(tights[..., None], tcol, col)
    cloth = np.where(tights, 1.0, cloth)
    rough = np.where(tights, 0.72, rough)

    # The O-top: from just below the hip joints up, short sleeves.
    shoulder_x = abs(heads[jx["upperarm_l"]][0])
    sleeve_end = shoulder_x + 0.12
    on_torso = (y >= 0.03) & (w_leg < 0.5) & ((w_arm < 0.5) | ((w_upper > 0.3) & (np.abs(x) < sleeve_end)))
    on_torso &= (w_hand < 0.4)
    # Thin light stripes round the body from the hem to the chest.
    stripe_top = shoulder_y - 0.09
    stripes = (np.mod(y - 0.06, TOP_STRIPE_EVERY_M) < TOP_STRIPE_M) & (y > 0.07) & (y < stripe_top)
    ccol = np.broadcast_to(lin(TOP_MAIN), col.shape).copy()
    ccol = np.where(stripes[..., None], lin(TOP_STRIPE), ccol)
    collar = y > cut - 0.035
    cuff = (w_upper > 0.3) & (np.abs(x) > sleeve_end - 0.02) & (np.abs(x) < sleeve_end)
    hemband = y < 0.05
    ccol = np.where((collar | cuff | hemband)[..., None], lin(TOP_DARK), ccol)
    # The print: small on the chest, bigger across the shoulder blades.
    logo = logo_image(TOP_TEXT)
    aspect = logo.shape[1] / logo.shape[0]
    front = N[..., 2] < -0.3
    h_front = 0.022
    chest_u = -x / (h_front * aspect) + 0.5
    chest_v = 0.5 - (y - (shoulder_y - 0.06)) / h_front
    a = sample(logo, chest_u, chest_v) * front
    back = N[..., 2] > 0.3
    h_back = 0.04
    back_u = x / (h_back * aspect) + 0.5
    back_v = 0.5 - (y - (shoulder_y - 0.035)) / h_back
    a = np.maximum(a, sample(logo, back_u, back_v) * back)
    ccol = ccol * (1 - a[..., None]) + lin(TOP_PRINT) * a[..., None]
    col = np.where(on_torso[..., None], ccol, col)
    cloth = np.where(on_torso, 1.0, cloth)
    rough = np.where(on_torso, 0.66, rough)
    # Socks and shoes.
    sock = ((w_foot > 0.3) | (y < ankle_y + SOCK_TOP_M)) & (y < ankle_y + SOCK_TOP_M)
    sock &= (w_arm < 0.5)
    col = np.where(sock[..., None], lin(SOCK), col)
    rough = np.where(sock, 0.9, rough)
    cloth = np.where(sock, 1.0, cloth)
    shoe = sock & ((y < ankle_y + 0.025) | (w_foot > 0.6))
    scol = np.broadcast_to(lin(SHOE), col.shape).copy()
    # Toe bumper and heel cup.
    foot_z = z - heads[jx["foot_l"]][2]
    toe = (foot_z < -0.155) & (y < ground + 0.03)
    heel = (foot_z > 0.03) & (y < ground + 0.055)
    scol = np.where((toe | heel)[..., None], lin(SHOE_DARK), scol)
    # Laces: on top of the foot, ahead of the ankle, near the middle line.
    foot_x = x - abs(heads[jx["foot_l"]][0]) * side
    lace = (N[..., 1] > 0.55) & (np.abs(foot_x) < 0.022) & (foot_z < -0.02) & (foot_z > -0.11)
    lace_rows = np.mod(foot_z * 90.0, 1.0) < 0.55
    scol = np.where((lace & lace_rows)[..., None], lin(SHOE_LACE), scol)
    # A swoosh-free side stripe: two thin lines along the side.
    side_line = (np.abs(N[..., 0]) > 0.6) & (np.abs(y - (ground + 0.045)) < 0.005)
    scol = np.where(side_line[..., None], lin(SHOE_LACE), scol)
    sole = y < ground + 0.016
    scol = np.where(sole[..., None], lin(SHOE_DARK), scol)
    studs = sole & (N[..., 1] < -0.6) & ((np.mod(foot_x * 55.0, 1.0) - 0.5) ** 2 + (np.mod(foot_z * 45.0, 1.0) - 0.5) ** 2 < 0.07)
    scol = np.where(studs[..., None], lin(STUD), scol)
    col = np.where(shoe[..., None], scol, col)
    rough = np.where(shoe, np.where(sole, 0.92, 0.5), rough)
    cloth = np.where(shoe, 1.0, cloth)

    # Creases a little darker (between fingers, armpits, behind the knee),
    # less so on cloth.
    shade = np.clip(1 - CREASE_DARK * np.clip(hollow, 0, None) * np.where(cloth > 0, 0.5, 1.0), 0.55, 1.0)
    col = col * shade[..., None]

    # The cap and anything left uncovered: the collar colour.
    col[cy, cx] = lin(TOP_DARK)
    covered[cy, cx] = True

    # Normals: flat (the mesh carries the shape); kept as a map so detail
    # can be painted in later.
    height = np.where(cloth > 0, 0.0, height)
    nm = height_to_normals(height, covered, strength=NORMAL_STRENGTH)

    base = fill_gutters(lin_to_srgb(col), covered)
    nrm = fill_gutters(nm * 0.5 + 0.5, covered)
    mr = np.zeros(covered.shape + (3,))
    mr[..., 1] = rough
    mr[..., 0] = 1.0
    mr = fill_gutters(mr, covered)

    def rgba(a):
        a8 = (np.clip(a, 0, 1) * 255 + 0.5).astype(np.uint8)
        return Image.fromarray(np.dstack([a8, np.full(a8.shape[:2], 255, np.uint8)]), "RGBA")

    return {
        "runner_base.png": rgba(base),
        "runner_normal.png": rgba(nrm).resize((size // 2, size // 2), Image.LANCZOS),
        "runner_mr.png": rgba(mr).resize((size // 2, size // 2), Image.LANCZOS),
    }


def fill_gutters(img, covered, rounds=24):
    """Spreads the painted texels into the empty space round each island,
    so filtering and mipmaps never pull in a wrong colour."""
    img = img.copy()
    have = covered.copy()
    for _ in range(rounds):
        acc = np.zeros_like(img)
        cnt = np.zeros(have.shape)
        for dy, dx in ((0, 1), (0, -1), (1, 0), (-1, 0), (1, 1), (-1, -1), (1, -1), (-1, 1)):
            sh = np.roll(np.roll(have, dy, 0), dx, 1)
            acc += np.roll(np.roll(img * have[..., None], dy, 0), dx, 1)
            cnt += sh
        grow = (~have) & (cnt > 0)
        img[grow] = acc[grow] / cnt[grow][:, None]
        have |= grow
    # Whatever is still empty takes the average.
    img[~have] = img[have].mean(0)
    return img


# --- glTF writing ----------------------------------------------------------------

def write_glb(path, names, parents, heads, m, tangents, tri_arm):
    buf = bytearray()
    views, accessors = [], []

    def add(arr, ctype, gltype, target=None, minmax=False):
        arr = np.ascontiguousarray(arr)
        while len(buf) % 4:
            buf.append(0)
        off = len(buf)
        buf.extend(arr.tobytes())
        view = {"buffer": 0, "byteOffset": off, "byteLength": arr.nbytes}
        if target:
            view["target"] = target
        views.append(view)
        acc = {"bufferView": len(views) - 1, "componentType": ctype, "count": int(arr.shape[0]), "type": gltype}
        if minmax:
            acc["min"] = arr.min(0).tolist()
            acc["max"] = arr.max(0).tolist()
        accessors.append(acc)
        return len(accessors) - 1

    F, U8, U16, U32 = 5126, 5121, 5123, 5125
    pos = add(m["P"].astype(np.float32), F, "VEC3", 34962, True)
    nor = add(m["N"].astype(np.float32), F, "VEC3", 34962)
    tan = add(tangents.astype(np.float32), F, "VEC4", 34962)
    uv = add(m["UV"].astype(np.float32), F, "VEC2", 34962)
    jnt = add(m["J"].astype(np.uint8), U8, "VEC4", 34962)
    wgt = add(m["W"].astype(np.float32), F, "VEC4", 34962)
    body_i = add(m["I"][~tri_arm].astype(np.uint32).ravel(), U32, "SCALAR", 34963)
    arm_i = add(m["I"][tri_arm].astype(np.uint32).ravel(), U32, "SCALAR", 34963)
    ibm = np.tile(np.eye(4, dtype=np.float32), (len(names), 1, 1))
    ibm[:, :3, 3] = -heads
    ibm_acc = add(ibm.transpose(0, 2, 1).reshape(len(names), 16), F, "MAT4")

    attrs = {"POSITION": pos, "NORMAL": nor, "TANGENT": tan, "TEXCOORD_0": uv, "JOINTS_0": jnt, "WEIGHTS_0": wgt}
    nodes = []
    for i, n in enumerate(names):
        p = parents[i]
        t = heads[i] - (heads[p] if p >= 0 else 0)
        node = {"name": n, "translation": [float(v) for v in t]}
        kids = [k for k in range(len(names)) if parents[k] == i]
        if kids:
            node["children"] = kids
        nodes.append(node)
    root = parents.index(-1)
    mesh_node = len(nodes)
    nodes.append({"name": "Runner", "mesh": 0, "skin": 0})
    gltf = {
        "asset": {"version": "2.0", "generator": "contour scripts/prepare_runner_model.py"},
        "scene": 0,
        "scenes": [{"nodes": [root, mesh_node]}],
        "nodes": nodes,
        "skins": [{"joints": list(range(len(names))), "inverseBindMatrices": ibm_acc, "skeleton": root}],
        "meshes": [{"name": "Runner", "primitives": [
            {"attributes": attrs, "indices": body_i, "material": 0, "extras": {"part": "body"}},
            {"attributes": attrs, "indices": arm_i, "material": 0, "extras": {"part": "arms"}},
        ]}],
        "materials": [{"name": "Kit", "pbrMetallicRoughness": {
            "baseColorTexture": {"index": 0}, "metallicRoughnessTexture": {"index": 2}},
            "normalTexture": {"index": 1}}],
        "textures": [{"source": 0}, {"source": 1}, {"source": 2}],
        "images": [{"uri": "runner_base.png"}, {"uri": "runner_normal.png"}, {"uri": "runner_mr.png"}],
        "buffers": [{"byteLength": len(buf)}],
        "bufferViews": views,
        "accessors": accessors,
        "extras": {"source": "Quaternius, Universal Base Characters, Superhero_Male_FullBody (CC0)"},
    }
    js = json.dumps(gltf, separators=(",", ":")).encode()
    while len(js) % 4:
        js += b" "
    while len(buf) % 4:
        buf.append(0)
    total = 12 + 8 + len(js) + 8 + len(buf)
    with open(path, "wb") as f:
        f.write(struct.pack("<III", 0x46546C67, 2, total))
        f.write(struct.pack("<II", len(js), 0x4E4F534A))
        f.write(js)
        f.write(struct.pack("<II", len(buf), 0x004E4942))
        f.write(bytes(buf))


if __name__ == "__main__":
    main()

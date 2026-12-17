#!/usr/bin/env python3
"""A small software renderer to look at trees without a GPU.

    cargo run --release -p contour-world --example tree_dump -- conifer 0 near 20 /tmp/t.txt
    python3 -I scripts/render_tree.py crates/contour-game/assets/textures /tmp/t.png /tmp/t.txt \
        --eye 14 1.7 -3 --target 12.5 8 -7.25

Perspective camera, one sun, z-buffer, alpha cut at 0.5, mip-mapped
textures (the same box filter as the game's), vertex colours multiplied by
the texture, double-sided triangles. Several dump files can be given (they
are drawn together, each moved by --shift dx dz in turn). It does not try
to match the game's lighting, only to show shape, texture and density.

Needs Pillow and numpy.
"""

import argparse
import math
import os
import sys

import numpy as np
from PIL import Image


def srgb_to_linear(a):
    a = np.asarray(a, dtype=np.float32)
    return np.where(a <= 0.04045, a / 12.92, ((a + 0.055) / 1.055) ** 2.4)


def linear_to_srgb(a):
    a = np.clip(a, 0, 1)
    return np.where(a <= 0.0031308, a * 12.92, 1.055 * a ** (1 / 2.4) - 0.055)


class Texture:
    def __init__(self, path):
        img = Image.open(path).convert("RGBA")
        arr = np.asarray(img, dtype=np.float32) / 255.0
        lin = np.dstack([srgb_to_linear(arr[..., :3]), arr[..., 3]])
        self.levels = [lin]
        while lin.shape[0] > 1 and lin.shape[1] > 1:
            h, w = lin.shape[0] // 2, lin.shape[1] // 2
            lin = lin[: h * 2, : w * 2].reshape(h, 2, w, 2, 4).mean(axis=(1, 3))
            self.levels.append(lin)
        self.size = (img.width, img.height)

    def sample(self, u, v, lod, wrap=True):
        lod = int(min(max(lod, 0), len(self.levels) - 1))
        lv = self.levels[lod]
        h, w = lv.shape[:2]
        x = u * w - 0.5
        y = v * h - 0.5
        x0 = np.floor(x).astype(int)
        y0 = np.floor(y).astype(int)
        fx = (x - x0)[:, None]
        fy = (y - y0)[:, None]
        if wrap:
            def at(xx, yy):
                return lv[yy % h, xx % w]
        else:
            def at(xx, yy):
                return lv[np.clip(yy, 0, h - 1), np.clip(xx, 0, w - 1)]
        return (
            at(x0, y0) * (1 - fx) * (1 - fy)
            + at(x0 + 1, y0) * fx * (1 - fy)
            + at(x0, y0 + 1) * (1 - fx) * fy
            + at(x0 + 1, y0 + 1) * fx * fy
        )


def load_dump(path, shift):
    meshes = []
    cur = None
    for line in open(path):
        parts = line.split()
        if not parts:
            continue
        if parts[0] == "m":
            cur = {"material": parts[1], "v": [], "f": []}
            meshes.append(cur)
        elif parts[0] == "v":
            cur["v"].append([float(x) for x in parts[1:]])
        elif parts[0] == "f":
            cur["f"].append([int(x) for x in parts[1:]])
    for m in meshes:
        m["v"] = np.array(m["v"], dtype=np.float32)
        m["v"][:, 0] += shift[0]
        m["v"][:, 2] += shift[1]
        m["f"] = np.array(m["f"], dtype=np.int64)
    return meshes


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("textures")
    ap.add_argument("out")
    ap.add_argument("dumps", nargs="+")
    ap.add_argument("--eye", nargs=3, type=float, default=[14, 1.7, -3])
    ap.add_argument("--target", nargs=3, type=float, default=[12.5, 8, -7.25])
    ap.add_argument("--fov", type=float, default=60.0, help="vertical, degrees")
    ap.add_argument("--size", nargs=2, type=int, default=[900, 700])
    ap.add_argument("--ss", type=int, default=2, help="supersampling")
    ap.add_argument("--shift", nargs=2, type=float, action="append", default=[])
    ap.add_argument("--sun", nargs=3, type=float, default=[-0.5, -0.8, -0.35])
    ap.add_argument("--ground", action="store_true", help="draw a ground plane")
    args = ap.parse_args()

    W, H = args.size[0] * args.ss, args.size[1] * args.ss
    textures = {}
    meshes = []
    for i, d in enumerate(args.dumps):
        shift = args.shift[i] if i < len(args.shift) else (0.0, 0.0)
        meshes += load_dump(d, shift)
    for m in meshes:
        if m["material"] != "plain" and m["material"] not in textures:
            textures[m["material"]] = Texture(os.path.join(args.textures, m["material"] + ".png"))

    eye = np.array(args.eye, dtype=np.float32)
    fwd = np.array(args.target, dtype=np.float32) - eye
    fwd /= np.linalg.norm(fwd)
    right = np.cross(fwd, [0, 1, 0])
    right /= np.linalg.norm(right)
    up = np.cross(right, fwd)
    f = 1.0 / math.tan(math.radians(args.fov) / 2)
    aspect = W / H
    sun = np.array(args.sun, dtype=np.float32)
    sun /= np.linalg.norm(sun)
    to_sun = -sun

    # Sky.
    yy = np.linspace(0, 1, H)[:, None]
    sky = np.zeros((H, W, 3), np.float32)
    top = np.array([0.35, 0.55, 0.9], np.float32)
    low = np.array([0.75, 0.85, 0.95], np.float32)
    sky[:] = (top * (1 - yy) + low * yy)[:, None, :] if False else (top[None, None, :] * (1 - yy[..., None]) + low[None, None, :] * yy[..., None])
    color = sky.copy()
    depth = np.full((H, W), np.inf, np.float32)

    def project(p):
        d = p - eye
        x = d @ right
        y = d @ up
        z = d @ fwd
        return x, y, z

    if args.ground:
        # A simple ground: dark green-brown plane, drawn per pixel.
        px, py = np.meshgrid(np.arange(W), np.arange(H))
        ndc_x = (px + 0.5) / W * 2 - 1
        ndc_y = 1 - (py + 0.5) / H * 2
        ray = fwd[None, None, :] + right[None, None, :] * (ndc_x[..., None] * aspect / f) + up[None, None, :] * (ndc_y[..., None] / f)
        t = -eye[1] / np.where(np.abs(ray[..., 1]) < 1e-6, -1e-6, ray[..., 1])
        hit = (t > 0) & (ray[..., 1] < 0)
        gx = eye[0] + ray[..., 0] * t
        gz = eye[2] + ray[..., 2] * t
        checker = (((np.floor(gx / 2) + np.floor(gz / 2)) % 2) * 0.03 + 0.2)
        g = np.stack([checker * 1.1, checker * 1.2, checker * 0.7], -1)
        color = np.where(hit[..., None], g, color)
        depth = np.where(hit, t * (ray @ fwd), depth)

    for m in meshes:
        v = m["v"]
        pos = v[:, 0:3]
        nrm = v[:, 3:6]
        col = v[:, 6:9]
        uv = v[:, 9:11]
        vx, vy, vz = project(pos)
        zc = np.maximum(vz, 1e-3)
        sx = (vx / zc * (f / aspect) * 0.5 + 0.5) * W
        sy = (0.5 - vy / zc * f * 0.5) * H
        tex = textures.get(m["material"])
        for tri in m["f"]:
            a, b, c = tri
            if vz[a] < 0.05 or vz[b] < 0.05 or vz[c] < 0.05:
                continue
            x0, x1 = int(max(0, math.floor(min(sx[a], sx[b], sx[c])))), int(min(W - 1, math.ceil(max(sx[a], sx[b], sx[c]))))
            y0, y1 = int(max(0, math.floor(min(sy[a], sy[b], sy[c])))), int(min(H - 1, math.ceil(max(sy[a], sy[b], sy[c]))))
            if x1 < x0 or y1 < y0:
                continue
            ax, ay, bx, by, cx, cy = sx[a], sy[a], sx[b], sy[b], sx[c], sy[c]
            den = (by - cy) * (ax - cx) + (cx - bx) * (ay - cy)
            if abs(den) < 1e-9:
                continue
            gx, gy = np.meshgrid(np.arange(x0, x1 + 1) + 0.5, np.arange(y0, y1 + 1) + 0.5)
            w0 = ((by - cy) * (gx - cx) + (cx - bx) * (gy - cy)) / den
            w1 = ((cy - ay) * (gx - cx) + (ax - cx) * (gy - cy)) / den
            w2 = 1 - w0 - w1
            inside = (w0 >= 0) & (w1 >= 0) & (w2 >= 0)
            if not inside.any():
                continue
            # Perspective-correct weights.
            iz = np.array([1 / vz[a], 1 / vz[b], 1 / vz[c]])
            pw0, pw1, pw2 = w0 * iz[0], w1 * iz[1], w2 * iz[2]
            norm = pw0 + pw1 + pw2
            pw0, pw1, pw2 = pw0 / norm, pw1 / norm, pw2 / norm
            z = 1 / (w0 * iz[0] + w1 * iz[1] + w2 * iz[2])
            ys, xs = np.nonzero(inside)
            zz = z[ys, xs]
            ty, tx = ys + y0, xs + x0
            near = zz < depth[ty, tx]
            if not near.any():
                continue
            ys, xs, zz, ty, tx = ys[near], xs[near], zz[near], ty[near], tx[near]
            q0, q1, q2 = pw0[ys, xs], pw1[ys, xs], pw2[ys, xs]
            c_rgb = q0[:, None] * col[a] + q1[:, None] * col[b] + q2[:, None] * col[c]
            if tex is not None:
                u = q0 * uv[a, 0] + q1 * uv[b, 0] + q2 * uv[c, 0]
                vv = q0 * uv[a, 1] + q1 * uv[b, 1] + q2 * uv[c, 1]
                # Mip level from how many texels a pixel spans.
                tw, th = tex.size
                du1 = np.hypot((uv[b, 0] - uv[a, 0]) * tw, (uv[b, 1] - uv[a, 1]) * th)
                du2 = np.hypot((uv[c, 0] - uv[a, 0]) * tw, (uv[c, 1] - uv[a, 1]) * th)
                s1 = math.hypot(bx - ax, by - ay) / args.ss
                s2 = math.hypot(cx - ax, cy - ay) / args.ss
                ratio = max(du1 / max(s1, 1e-3), du2 / max(s2, 1e-3))
                lod = max(0.0, math.log2(max(ratio, 1e-3)) - 0.5) if ratio > 0 else 0.0
                texel = tex.sample(u, vv, lod, wrap=not m["material"].startswith("foliage"))
                keep = texel[:, 3] >= 0.5 if m["material"].startswith("foliage") else np.ones(len(zz), bool)
                albedo = texel[:, :3] * c_rgb
            else:
                keep = np.ones(len(zz), bool)
                albedo = c_rgb
            n = q0[:, None] * nrm[a] + q1[:, None] * nrm[b] + q2[:, None] * nrm[c]
            n /= np.maximum(np.linalg.norm(n, axis=1, keepdims=True), 1e-6)
            # Double sided: face the viewer.
            vpos = q0[:, None] * pos[a] + q1[:, None] * pos[b] + q2[:, None] * pos[c]
            view = eye[None, :] - vpos
            flip = (n * view).sum(1) < 0
            n[flip] *= -1
            lam = np.clip((n * to_sun[None, :]).sum(1), 0, 1)
            light = 0.35 + 1.5 * lam
            shaded = albedo * light[:, None]
            sel = keep
            depth[ty[sel], tx[sel]] = zz[sel]
            color[ty[sel], tx[sel]] = shaded[sel]

    img = (linear_to_srgb(color) * 255).clip(0, 255).astype(np.uint8)
    out = Image.fromarray(img).resize((args.size[0], args.size[1]), Image.LANCZOS)
    out.save(args.out)


if __name__ == "__main__":
    sys.exit(main())

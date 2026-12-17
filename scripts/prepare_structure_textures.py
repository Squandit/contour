#!/usr/bin/env python3
"""Builds the building, bed, canopy, stair and wood textures in
crates/contour-game/assets/textures/structures/.

Sources are CC0 Poly Haven scans (see the README next to the textures). Not
kept in the repository: fetch them into a fresh directory, then build:

    mkdir /tmp/structure-sources
    python3 -I scripts/prepare_structure_textures.py --fetch /tmp/structure-sources
    python3 -I scripts/prepare_structure_textures.py /tmp/structure-sources crates/contour-game/assets/textures/structures

Needs Pillow and numpy. Colour maps are saved as 256-colour palette PNGs at
1024 px, normal maps (OpenGL, green up) as plain RGB PNGs at 512 px.

The window texture is not a scan: it is drawn here (aluminium frame, a
transom bar, glass with a baked sky reflection) with matching normal and
roughness/metal maps. One repeat is one window pane, about 1.1 m across.
"""

import argparse
import json
import os
import sys
import urllib.request

import numpy as np
from PIL import Image, ImageFilter

UA = {"User-Agent": "contour-game-asset-fetch"}

# output name -> Poly Haven asset id
SOURCES = {
    "brick_red": "red_brick_03",
    "brick_cream": "yellow_bricks",
    "render": "painted_plaster_wall",
    "concrete": "concrete_wall_007",
    "concrete_smooth": "plastered_wall_04",
    "metal": "corrugated_iron_02",
    "wood": "brown_planks_03",
    "mulch": "aerial_wood_snips",
}


def fetch(out):
    os.makedirs(out, exist_ok=True)
    for asset in SOURCES.values():
        req = urllib.request.Request(f"https://api.polyhaven.com/files/{asset}", headers=UA)
        files = json.loads(urllib.request.urlopen(req).read())
        for suffix, key in (("diff", "Diffuse"), ("nor", "nor_gl")):
            url = files[key]["1k"]["jpg"]["url"]
            data = urllib.request.urlopen(urllib.request.Request(url, headers=UA)).read()
            with open(os.path.join(out, f"{asset}_{suffix}.jpg"), "wb") as f:
                f.write(data)
            print(asset, suffix)


def build_scans(src, dst):
    for name, asset in SOURCES.items():
        colour = Image.open(os.path.join(src, f"{asset}_diff.jpg")).convert("RGB")
        colour = colour.resize((1024, 1024), Image.LANCZOS)
        colour.quantize(256, method=Image.Quantize.MEDIANCUT, dither=Image.Dither.NONE).save(
            os.path.join(dst, f"{name}_color.png"), optimize=True
        )
        normal = Image.open(os.path.join(src, f"{asset}_nor.jpg")).convert("RGB")
        normal.resize((512, 512), Image.LANCZOS).save(
            os.path.join(dst, f"{name}_normal.png"), optimize=True
        )


def build_window(dst, n=256):
    """One window pane, n x n pixels, y down. Returns nothing; writes
    window_color.png, window_normal.png, window_mr.png."""
    yy, xx = np.mgrid[0:n, 0:n].astype(np.float32) / n
    side, top, bottom, mid_h = 0.07, 0.07, 0.10, 0.30
    mullion_x, bar = 0.5, 0.025
    in_glass = (xx > side) & (xx < 1 - side) & (yy > top) & (yy < 1 - bottom)
    frame_bar = (np.abs(xx - mullion_x) < bar) | (np.abs(yy - mid_h) < bar)
    glass = in_glass & ~frame_bar
    # Distance to the nearest glass edge, in 0..1 units, for the bevel.
    h = np.where(glass, 1.0, 0.0).astype(np.float32)
    img = Image.fromarray((h * 255).astype(np.uint8))
    soft = np.asarray(img.filter(ImageFilter.GaussianBlur(n * 0.012)), dtype=np.float32) / 255.0

    # Glass: a sky reflection, bright at the top fading to dark room below,
    # with a diagonal streak of glare.
    sky = np.array([0.42, 0.55, 0.70], dtype=np.float32)
    room = np.array([0.05, 0.07, 0.09], dtype=np.float32)
    t = np.clip(yy * 1.5 - 0.1, 0, 1)[..., None]
    g = sky * (1 - t) + room * t
    streak = np.exp(-(((xx + yy * 0.8) % 1.0 - 0.55) / 0.07) ** 2)[..., None] * 0.10
    g = g + streak
    # Upper fanlight (above the bar) reflects a little brighter sky.
    g = np.where((yy < mid_h)[..., None], g * 1.15 + 0.03, g)
    frame = np.array([0.62, 0.63, 0.64], dtype=np.float32)
    frame = np.broadcast_to(frame, g.shape).copy()
    # Sill: a lighter lip along the bottom.
    frame = np.where((yy > 1 - bottom)[..., None], frame * 1.08, frame)
    colour = frame * (1 - soft[..., None]) + g * soft[..., None]
    colour = np.clip(colour, 0, 1) ** (1 / 2.2)
    Image.fromarray((colour * 255).astype(np.uint8)).save(
        os.path.join(dst, "window_color.png"), optimize=True
    )

    # Normal map: glass sits back from the frame, so slopes at its edges.
    gy, gx = np.gradient(soft)
    k = 6.0
    nx, ny, nz = -gx * n * k * 0.05, gy * n * k * 0.05, np.ones_like(soft)
    ln = np.sqrt(nx**2 + ny**2 + nz**2)
    nrm = np.stack([nx / ln, ny / ln, nz / ln], -1) * 0.5 + 0.5
    Image.fromarray((nrm * 255).astype(np.uint8)).save(
        os.path.join(dst, "window_normal.png"), optimize=True
    )

    # glTF style: green is roughness, blue is metallic.
    rough = np.where(soft > 0.5, 0.06, 0.45).astype(np.float32)
    rough = rough * 1.0
    metal = (1 - soft) * 0.8
    mr = np.stack([np.zeros_like(rough), rough, metal], -1)
    Image.fromarray((mr * 255).astype(np.uint8)).save(
        os.path.join(dst, "window_mr.png"), optimize=True
    )


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--fetch", action="store_true")
    p.add_argument("src")
    p.add_argument("dst", nargs="?")
    a = p.parse_args()
    if a.fetch:
        fetch(a.src)
        return
    os.makedirs(a.dst, exist_ok=True)
    build_scans(a.src, a.dst)
    build_window(a.dst)


if __name__ == "__main__":
    sys.exit(main())

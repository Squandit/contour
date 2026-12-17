#!/usr/bin/env python3
"""Builds the plant atlas, crates/contour-game/assets/textures/plants.png.

Every source is CC0 (Poly Haven, see the README next to the textures). The
sources are not kept in the repository: fetch them into a fresh directory,
then build from it:

    mkdir /tmp/plant-sources
    uv run --with numpy --with pillow python scripts/prepare_plant_textures.py --fetch /tmp/plant-sources
    uv run --with numpy --with pillow python scripts/prepare_plant_textures.py /tmp/plant-sources crates/contour-game/assets/textures

Needs Pillow and numpy. The script prints the cell rectangles that
`contour-world`'s `plants.rs` has as `CELLS`; paste them in when the layout
changes. `--debug <dir>` also saves a labelled contact sheet of the leaves and
blades cut out of each source, to pick the ones listed in `LEAVES` below.

What it makes: one 2048 px RGBA atlas of alpha-cutout plant cards, drawn here
from cut-out scans (nobody scanned a whole bilberry, so the sprigs are put
together: stems drawn, scanned leaves set along them, berries painted):

* bilberry sprigs (shrub of the forest floor): small glossy leaves on green
  stems, some with dark blue berries.
* sapling sprigs: serrated broadleaf leaves on a stem.
* garden sprigs: glossy leaves and a few flowers, for raised beds.
* fern fronds (scans, one frond per narrow cell).
* grass and sedge tufts: scanned blades fanned out, fresh and dry.
* one solid white block, which the plain vertex-coloured grass blades sample.

Colour is bled into the transparent pixels, so mip levels and the edges of
cut-out leaves don't turn grey.
"""

import argparse
import json
import math
import os
import random
import sys
import urllib.request
from collections import deque

import numpy as np
from PIL import Image, ImageDraw, ImageFilter

POLY_FILES = "https://api.polyhaven.com/files/{a}"
# (asset, resolution to fetch, maps)
SOURCES = [
    ("fern_02", "2k", ["Diffuse", "Alpha"]),
    ("shrub_01", "2k", ["Diffuse", "Alpha"]),
    ("shrub_04", "2k", ["Diffuse", "Alpha"]),
    ("grass_medium_02", "1k", ["Diffuse", "Alpha", "dry_diff"]),
    ("periwinkle_plant", "1k", ["Diffuse", "opacity"]),
]

ATLAS = 2048


def get(url):
    req = urllib.request.Request(url, headers={"User-Agent": "contour-texture-prep/1.0"})
    return urllib.request.urlopen(req)


def fetch(out):
    os.makedirs(out, exist_ok=True)
    for asset, res, maps in SOURCES:
        meta = json.load(get(POLY_FILES.format(a=asset)))
        for key in maps:
            url = meta[key][res]["jpg"]["url"]
            with open(os.path.join(out, f"{asset}_{key}.jpg"), "wb") as f:
                f.write(get(url).read())


# --- small image helpers ---------------------------------------------------


def bleed(rgb, known, iters=24):
    """Fills pixels where `known` is False with the colour of known neighbours."""
    rgb = rgb.astype(np.float32).copy()
    known = known.copy()
    shifts = [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)]
    for _ in range(iters):
        if known.all():
            break
        k = known.astype(np.float32)
        ksum = np.zeros_like(k)
        csum = np.zeros_like(rgb)
        for dy, dx in shifts:
            ks = np.roll(k, (dy, dx), (0, 1))
            ksum += ks
            csum += np.roll(rgb * k[..., None], (dy, dx), (0, 1))
        fill = (~known) & (ksum > 0)
        rgb[fill] = csum[fill] / ksum[fill][:, None]
        known |= fill
    return rgb


def load(src, asset, color, alpha):
    c = Image.open(os.path.join(src, f"{asset}_{color}.jpg")).convert("RGB")
    a = Image.open(os.path.join(src, f"{asset}_{alpha}.jpg")).convert("L")
    if a.size != c.size:
        a = a.resize(c.size, Image.LANCZOS)
    return np.asarray(c, dtype=np.float32), np.asarray(a, dtype=np.float32)


def blobs(alpha, scale, grow=2, threshold=128, min_area=6):
    """Bounding boxes (x0, y0, x1, y1) of separate opaque blobs."""
    h, w = alpha.shape
    small = Image.fromarray((alpha > threshold).astype(np.uint8) * 255).resize(
        (w // scale, h // scale), Image.BOX
    )
    m = np.array(small) > 20
    if grow:
        m = np.array(Image.fromarray((m * 255).astype(np.uint8)).filter(ImageFilter.MaxFilter(2 * grow + 1))) > 0
    lab = np.zeros(m.shape, np.int32)
    out = []
    n = 0
    for y in range(m.shape[0]):
        for x in range(m.shape[1]):
            if m[y, x] and lab[y, x] == 0:
                n += 1
                q = deque([(y, x)])
                lab[y, x] = n
                ys, xs = [], []
                while q:
                    cy, cx = q.popleft()
                    ys.append(cy)
                    xs.append(cx)
                    for dy in (-1, 0, 1):
                        for dx in (-1, 0, 1):
                            ny, nx = cy + dy, cx + dx
                            if 0 <= ny < m.shape[0] and 0 <= nx < m.shape[1] and m[ny, nx] and lab[ny, nx] == 0:
                                lab[ny, nx] = n
                                q.append((ny, nx))
                if len(xs) >= min_area:
                    out.append((min(xs) * scale, min(ys) * scale, (max(xs) + 1) * scale, (max(ys) + 1) * scale))
    # Reading order: rows of about the same height, left to right.
    out.sort(key=lambda b: (round(b[1] / (scale * 24)), b[0]))
    return out


def crop_rgba(rgb, alpha, box, pad=3):
    """A blob as an RGBA image, colour bled into its see-through pixels."""
    x0, y0, x1, y1 = box
    x0, y0 = max(0, x0 - pad), max(0, y0 - pad)
    x1, y1 = min(alpha.shape[1], x1 + pad), min(alpha.shape[0], y1 + pad)
    a = alpha[y0:y1, x0:x1]
    c = bleed(rgb[y0:y1, x0:x1], a > 24)
    out = np.dstack([np.clip(c, 0, 255), np.clip(a, 0, 255)]).astype(np.uint8)
    return Image.fromarray(out, "RGBA")


def upright(img):
    """Turns a leaf or blade so its long axis is vertical, the tip up (the end
    with less material is the tip), and trims it."""
    a = np.asarray(img)[..., 3].astype(np.float32) / 255.0
    ys, xs = np.nonzero(a > 0.5)
    if len(xs) < 5:
        return None
    pts = np.stack([xs - xs.mean(), ys - ys.mean()])
    w, v = np.linalg.eigh(np.cov(pts))
    major = v[:, 1]
    # Angle that takes the major axis to vertical.
    ang = math.degrees(math.atan2(major[0], -major[1]))
    rot = img.rotate(ang, resample=Image.BICUBIC, expand=True)
    rot = trim(rot)
    if rot is None:
        return None
    a = np.asarray(rot)[..., 3].astype(np.float32)
    h = a.shape[0]
    top = a[: h // 4].sum()
    bottom = a[3 * h // 4 :].sum()
    if top > bottom * 1.15:
        rot = rot.rotate(180, expand=True)
    return rot


def trim(img, margin=1):
    a = np.asarray(img)[..., 3]
    ys, xs = np.nonzero(a > 40)
    if len(xs) == 0:
        return None
    box = (
        max(0, xs.min() - margin),
        max(0, ys.min() - margin),
        min(img.width, xs.max() + 1 + margin),
        min(img.height, ys.max() + 1 + margin),
    )
    return img.crop(box)


def grade(img, target, spread=1.0, gain=1.0):
    """Recolours a leaf towards `target` (sRGB) keeping its own light and dark
    (veins, shading): colour = target * (luma / mean luma) ** spread."""
    arr = np.asarray(img).astype(np.float32)
    rgb, a = arr[..., :3], arr[..., 3]
    luma = rgb @ np.array([0.299, 0.587, 0.114], dtype=np.float32)
    mean = (luma * (a > 128)).sum() / max((a > 128).sum(), 1)
    f = np.clip(luma / max(mean, 1.0), 0.15, 2.5) ** spread
    out = np.clip(np.array(target, dtype=np.float32)[None, None, :] * f[..., None] * gain, 0, 255)
    return Image.fromarray(np.dstack([out, a]).astype(np.uint8), "RGBA")


def pivot_x(img):
    """x of the base: where the opaque pixels of the bottom rows are."""
    a = np.asarray(img)[..., 3] > 128
    h = a.shape[0]
    for frac in (0.04, 0.1, 0.25):
        rows = a[int(h * (1 - frac)) :]
        xs = np.nonzero(rows.any(axis=0))[0]
        if len(xs):
            return float(xs.mean())
    return img.width / 2


def paste_leaf(canvas, leaf, base, angle_deg, length, flip=False):
    """Sets `leaf` (upright, tip up) on `canvas` with its base at `base` (x, y),
    turned `angle_deg` clockwise from straight up, scaled to `length` px."""
    if flip:
        leaf = leaf.transpose(Image.FLIP_LEFT_RIGHT)
    s = length / leaf.height
    im = leaf.resize((max(2, int(leaf.width * s)), max(2, int(length))), Image.LANCZOS)
    px = pivot_x(im)
    # Pad so the base is the centre of rotation.
    side = 2 * max(im.width, im.height) + 4
    pad = Image.new("RGBA", (side, side), (0, 0, 0, 0))
    pad.paste(im, (int(side // 2 - px), side // 2 - im.height))
    rot = pad.rotate(-angle_deg, resample=Image.BICUBIC)
    canvas.alpha_composite(rot, (int(base[0] - side // 2), int(base[1] - side // 2)))


def line(canvas, pts, width0, width1, rgb):
    """A tapered stem along `pts`, as little round-ended segments (supersampled
    by the caller's resolution)."""
    d = ImageDraw.Draw(canvas)
    n = len(pts) - 1
    for i in range(n):
        w = width0 + (width1 - width0) * i / max(n - 1, 1)
        d.line([pts[i], pts[i + 1]], fill=tuple(rgb) + (255,), width=max(1, int(round(w))))
        r = w / 2
        d.ellipse([pts[i + 1][0] - r, pts[i + 1][1] - r, pts[i + 1][0] + r, pts[i + 1][1] + r], fill=tuple(rgb) + (255,))


def berry(canvas, c, r, rng):
    """A dark blue bilberry with its dusty bloom, a highlight and the little
    crown ring at the bottom."""
    s = 4
    size = int(2 * r * s + 8 * s)
    im = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    m = size / 2
    rr = r * s
    d.ellipse([m - rr, m - rr, m + rr, m + rr], fill=(26, 28, 58, 255))
    # Bloom: a paler bluish-grey haze on the lit side.
    d.ellipse([m - rr * 0.78, m - rr * 0.86, m + rr * 0.35, m + rr * 0.2], fill=(52, 58, 98, 255))
    d.ellipse([m - rr * 0.6, m - rr * 0.7, m - rr * 0.05, m - rr * 0.1], fill=(92, 102, 140, 255))
    d.ellipse([m - rr * 0.5, m - rr * 0.6, m - rr * 0.2, m - rr * 0.3], fill=(150, 160, 190, 255))
    # Crown: a darker ring.
    d.ellipse([m - rr * 0.22, m + rr * 0.5, m + rr * 0.22, m + rr * 0.9], fill=(14, 14, 28, 255))
    im = im.filter(ImageFilter.GaussianBlur(s * 0.5)).resize((size // s, size // s), Image.LANCZOS)
    canvas.alpha_composite(im, (int(c[0] - im.width / 2), int(c[1] - im.height / 2)))


# --- sprigs ----------------------------------------------------------------


def sprig(leaves, rng, size, *, height, shoots, leaf_len, leaf_gap, stem_rgb, berries=0,
          spread=34, curve=0.12, flowers=None, flower_len=0):
    """A drawn sprig: a main stem from the bottom middle of a `size` card, side
    shoots along it, scanned leaves at the nodes. Returns RGBA."""
    w, h = size
    ss = 2
    canvas = Image.new("RGBA", (w * ss, h * ss), (0, 0, 0, 0))
    base = (w * ss / 2 + rng.uniform(-0.04, 0.04) * w * ss, h * ss - 2 * ss)
    top_y = h * ss * (1 - height)
    lean = rng.uniform(-1, 1) * curve * w * ss

    def stem_point(t):
        return (base[0] + lean * t * t, base[1] + (top_y - base[1]) * t)

    n = 18
    pts = [stem_point(i / n) for i in range(n + 1)]
    line(canvas, pts, 2.8 * ss, 1.3 * ss, stem_rgb)
    ll = leaf_len * ss
    nodes = []

    def shoot(origin, ang, length):
        """A side shoot from `origin` leaning `ang` degrees from vertical."""
        m = 8
        sp = []
        for i in range(m + 1):
            t = i / m
            a = math.radians(ang + 14 * t * (1 if ang > 0 else -1))
            sp.append((origin[0] + math.sin(a) * length * t, origin[1] - math.cos(a) * length * t * 0.85 + length * 0.1 * t * t))
        line(canvas, sp, 1.7 * ss, 0.8 * ss, stem_rgb)
        k = max(2, int(length / (leaf_gap * ss)))
        for j in range(1, k + 1):
            t = j / k
            p = sp[min(m, int(t * m))]
            side = 1 if (j % 2) else -1
            la = ang + side * rng.uniform(spread * 0.7, spread * 1.5)
            paste_leaf(canvas, rng.choice(leaves), p, la, ll * rng.uniform(0.75, 1.1) * (1 - 0.25 * t), flip=rng.random() < 0.5)
        paste_leaf(canvas, rng.choice(leaves), sp[-1], ang + rng.uniform(-14, 14), ll * 0.8)
        return sp

    for i in range(shoots):
        t = 0.04 + 0.86 * (i + rng.uniform(0, 0.6)) / shoots
        p = stem_point(min(t, 0.97))
        side = 1 if i % 2 == 0 else -1
        ang = side * rng.uniform(28, 62)
        length = (h * ss * height) * rng.uniform(0.2, 0.36) * (1.15 - 0.6 * t)
        sp = shoot(p, ang, length)
        nodes.append((p, sp, side))
    tip = pts[-1]
    paste_leaf(canvas, rng.choice(leaves), tip, rng.uniform(-10, 10), ll)
    paste_leaf(canvas, rng.choice(leaves), tip, rng.uniform(25, 45), ll * 0.8)
    paste_leaf(canvas, rng.choice(leaves), tip, -rng.uniform(25, 45), ll * 0.8)
    if flowers:
        for _, sp, side in nodes[-3:]:
            paste_leaf(canvas, rng.choice(flowers), sp[-1], 0, flower_len * ss * rng.uniform(0.8, 1.1))
    placed = 0
    order = list(range(len(nodes)))
    rng.shuffle(order)
    for idx in order:
        if placed >= berries:
            break
        _, sp, _ = nodes[idx]
        q = sp[len(sp) // 2 + rng.randint(-1, 1)]
        stalk = (q[0] + rng.uniform(-4, 4) * ss, q[1] + rng.uniform(9, 14) * ss)
        line(canvas, [q, stalk], 1.0 * ss, 0.8 * ss, stem_rgb)
        berry(canvas, (stalk[0], stalk[1] + 5 * ss), rng.uniform(7.0, 9.0) * ss, rng)
        placed += 1
    return canvas.resize((w, h), Image.LANCZOS)


def tuft(blades, rng, size, count, length, tilt=36):
    """Scanned blades fanned out from the bottom middle of the card."""
    w, h = size
    ss = 2
    canvas = Image.new("RGBA", (w * ss, h * ss), (0, 0, 0, 0))
    for k in range(count):
        a = rng.uniform(-tilt, tilt)
        base = (w * ss / 2 + rng.uniform(-22, 22) * ss, h * ss - 2 * ss)
        paste_leaf(canvas, rng.choice(blades), base, a, length * ss * rng.uniform(0.6, 1.0), flip=rng.random() < 0.5)
    return canvas.resize((w, h), Image.LANCZOS)


def fern_cell(frond, size):
    """One scanned frond, as tall as fits, its base at the bottom middle."""
    w, h = size
    s = min((h - 6) / frond.height, (w - 6) / frond.width)
    im = frond.resize((max(2, int(frond.width * s)), max(2, int(frond.height * s))), Image.LANCZOS)
    canvas = Image.new("RGBA", size, (0, 0, 0, 0))
    px = pivot_x(im)
    canvas.alpha_composite(im, (int(w / 2 - px), h - 3 - im.height))
    return canvas


def finish(img):
    """Bleeds colour into the transparent pixels (so mips don't go grey), and
    gives pixels far from any plant the mean colour of the rest."""
    arr = np.asarray(img).astype(np.float32)
    rgb, a = arr[..., :3], arr[..., 3]
    known = a > 24
    if not known.any():
        return img
    mean = rgb[known].mean(axis=0)
    rgb = np.where(known[..., None], rgb, mean[None, None, :])
    rgb = bleed(rgb, known, 20)
    return Image.fromarray(np.dstack([np.clip(rgb, 0, 255), a]).astype(np.uint8), "RGBA")


# --- the atlas -------------------------------------------------------------

# (name, x, y, width, height) in pixels. The same table is `CELLS` in
# contour-world's plants.rs.
CELLS = [
    ("shrub0", 0, 0, 512, 512),
    ("shrub1", 512, 0, 512, 512),
    ("shrub2", 1024, 0, 512, 512),
    ("shrub3", 1536, 0, 512, 512),
    ("sapling0", 0, 512, 512, 512),
    ("sapling1", 512, 512, 512, 512),
    ("garden0", 1024, 512, 512, 512),
    ("garden1", 1536, 512, 512, 512),
    ("tuft0", 0, 1024, 512, 512),
    ("tuft1", 512, 1024, 512, 512),
    ("tuft2", 1024, 1024, 512, 512),
    ("tuft3", 1536, 1024, 512, 512),
    ("fern0", 0, 1536, 192, 512),
    ("fern1", 192, 1536, 192, 512),
    ("fern2", 384, 1536, 192, 512),
    ("fern3", 576, 1536, 192, 512),
    ("fern4", 768, 1536, 192, 512),
    ("white", 960, 1536, 128, 512),
    ("dry0", 1088, 1536, 512, 512),
    ("dry1", 1600, 1536, 448, 512),
]

# Hand-picked blobs (indices in the contact sheets from --debug).
PERIWINKLE_LEAVES = [1, 3, 5, 7, 9, 12, 16, 17, 18]
PERIWINKLE_FLOWERS = [11, 15]
SHRUB04_LEAVES = [1, 2, 7, 8, 9]
SAPLING_LEAVES = [1, 4]
FERNS = [0, 1, 2, 3, 4]
GREEN_BLADES = [0, 2, 3, 4, 5, 8]
DRY_BLADES = [1, 6, 7, 5]


def build(src, out_dir, debug=None):
    sheets = {
        "periwinkle_plant": ("Diffuse", "opacity", 4),
        "shrub_01": ("Diffuse", "Alpha", 8),
        "shrub_04": ("Diffuse", "Alpha", 8),
        "fern_02": ("Diffuse", "Alpha", 8),
        "grass_medium_02": ("Diffuse", "Alpha", 4),
    }
    cut = {}
    for asset, (c, a, scale) in sheets.items():
        rgb, alpha = load(src, asset, c, a)
        boxes = blobs(alpha, scale)
        cut[asset] = [(b, crop_rgba(rgb, alpha, b)) for b in boxes]
        if asset == "grass_medium_02":
            dry, _ = load(src, asset, "dry_diff", a)
            cut["grass_dry"] = [(b, crop_rgba(dry, alpha, b)) for b in boxes]
    if debug:
        os.makedirs(debug, exist_ok=True)
        for asset, items in cut.items():
            cell = 160
            cols = 10
            rows = (len(items) + cols - 1) // cols
            sheet = Image.new("RGB", (cols * cell, rows * cell), (70, 60, 50))
            d = ImageDraw.Draw(sheet)
            for i, (b, im) in enumerate(items):
                t = im.copy()
                t.thumbnail((cell - 8, cell - 20))
                sheet.paste(t, ((i % cols) * cell + 4, (i // cols) * cell + 16), t)
                d.text(((i % cols) * cell + 4, (i // cols) * cell + 2), f"{i} {b[2]-b[0]}x{b[3]-b[1]}", fill=(255, 255, 255))
            sheet.save(os.path.join(debug, f"cut_{asset}.png"))

    def pick(asset, idx):
        out = []
        for i in idx:
            im = upright(cut[asset][i][1])
            if im is not None:
                out.append(im)
        return out

    rng = random.Random(20261016)
    # Bilberry: glossy oval leaves, graded to a fresh mid green in three
    # slightly different lights.
    raw = pick("periwinkle_plant", PERIWINKLE_LEAVES) + pick("shrub_04", SHRUB04_LEAVES)
    bil_leaves = []
    for im in raw:
        for target, gain in [((98, 146, 48), 1.0), ((84, 130, 40), 0.92), ((112, 156, 58), 1.05)]:
            bil_leaves.append(grade(im, target, 0.75, gain))
    sap_raw = pick("shrub_01", SAPLING_LEAVES)
    sap_leaves = []
    for im in sap_raw:
        for target, gain in [((86, 134, 46), 1.0), ((98, 146, 52), 1.0), ((74, 116, 40), 0.95)]:
            sap_leaves.append(grade(im, target, 0.8, gain))
    gar_raw = pick("periwinkle_plant", [1, 3, 5, 7, 9, 12])
    gar_leaves = [grade(im, (52, 108, 40), 0.8, g) for im in gar_raw for g in (1.0, 0.85)]
    flowers = pick("periwinkle_plant", PERIWINKLE_FLOWERS)
    ferns = pick("fern_02", FERNS)
    greens = [grade(im, (82, 112, 44), 0.7, 1.0) for im in pick("grass_medium_02", GREEN_BLADES)]
    drys = pick("grass_dry", DRY_BLADES)

    stem = (78, 98, 46)
    stem_b = (92, 78, 52)
    cells = {c[0]: c for c in CELLS}
    atlas = Image.new("RGBA", (ATLAS, ATLAS), (0, 0, 0, 0))

    def put(name, img):
        _, x, y, w, h = cells[name]
        assert img.size == (w, h), (name, img.size)
        atlas.alpha_composite(finish(img), (x, y))

    for i in range(4):
        put(f"shrub{i}", sprig(bil_leaves, rng, (512, 512), height=0.80, shoots=11, leaf_len=58, leaf_gap=15,
                               stem_rgb=stem if i % 2 else stem_b, berries=(0, 8, 0, 10)[i], spread=36, curve=0.1))
    for i in range(2):
        put(f"sapling{i}", sprig(sap_leaves, rng, (512, 512), height=0.80, shoots=7, leaf_len=84, leaf_gap=44,
                                 stem_rgb=stem_b, spread=40, curve=0.08))
    for i in range(2):
        put(f"garden{i}", sprig(gar_leaves, rng, (512, 512), height=0.80, shoots=10, leaf_len=44, leaf_gap=20,
                                stem_rgb=stem, spread=42, curve=0.1, flowers=flowers if i == 0 else None, flower_len=64))
    for i in range(4):
        put(f"tuft{i}", tuft(greens, rng, (512, 512), (9, 11, 8, 12)[i], 470))
    for i, f in enumerate(ferns):
        put(f"fern{i}", fern_cell(grade(f, (58, 100, 34), 0.8, 1.05) if i % 2 else f, (192, 512)))
    put("white", Image.new("RGBA", (128, 512), (255, 255, 255, 255)))
    put("dry0", tuft(drys, rng, (512, 512), 10, 460))
    put("dry1", tuft(drys, rng, (448, 512), 8, 440))

    os.makedirs(out_dir, exist_ok=True)
    path = os.path.join(out_dir, "plants.png")
    atlas.save(path, optimize=True)
    print(path, os.path.getsize(path) // 1024, "KB")
    if debug:
        bg = Image.new("RGB", atlas.size, (96, 76, 56))
        bg.paste(atlas, mask=atlas.split()[3])
        bg.save(os.path.join(debug, "atlas_preview.png"))
    print("CELLS (x, y, w, h):")
    for name, x, y, w, h in CELLS:
        print(f"    ({x}, {y}, {w}, {h}), // {name}")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--fetch", metavar="DIR")
    ap.add_argument("--debug", metavar="DIR")
    ap.add_argument("src", nargs="?")
    ap.add_argument("out", nargs="?")
    args = ap.parse_args()
    if args.fetch:
        fetch(args.fetch)
        return
    if not args.src or not args.out:
        ap.error("need a source and an output directory")
    build(args.src, args.out, args.debug)


if __name__ == "__main__":
    main()

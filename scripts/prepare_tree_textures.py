#!/usr/bin/env python3
"""Builds the tree textures in crates/contour-game/assets/textures/.

Every source is CC0 (see the README next to the textures). The sources are
not kept in the repository: run with --fetch to download them into a fresh
directory first, then build from it:

    mkdir /tmp/tree-sources
    python3 -I scripts/prepare_tree_textures.py --fetch /tmp/tree-sources
    python3 -I scripts/prepare_tree_textures.py /tmp/tree-sources crates/contour-game/assets/textures

Needs Pillow and numpy. The script prints the numbers `contour-world`'s
`tree_atlas.rs` needs (cell rectangles, mean colours); paste them in when
the layout changes.

What it makes:

* bark_spruce.png, bark_pine.png, bark_oak.png, bark_birch.png: 512 px
  seamless tiles, each 1.2 m of bark. The birch one is made here: a pale
  bark tile with black horizontal marks drawn on it.
* foliage_conifer.png: sprays of spruce or fir needles and of pine needles,
  cut out (alpha), packed in rows. One spray per branch card.
* foliage_broadleaf.png: clusters of real leaf scans (oak, birch, beech,
  hazel), each cluster a card of about 80 leaves with gaps between them.

Colour is bled into the transparent pixels, so that mip levels and the
edges of cut-out leaves don't turn grey or blue.
"""

import argparse
import io
import os
import random
import sys
import urllib.request
import zipfile
from collections import deque

import numpy as np
from PIL import Image, ImageDraw, ImageFilter

AMBIENT = "https://ambientcg.com/get?file={id}_1K-JPG.zip"
POLY_MODEL = "https://dl.polyhaven.org/file/ph-assets/Models/jpg/2k/{a}/{a}_{k}_2k.jpg"
POLY_TEXTURE_API = "https://api.polyhaven.com/files/{a}"

AMBIENT_IDS = ["Bark014", "LeafSet016", "LeafSet014", "LeafSet024", "LeafSet009"]
# Boulder rock, fetched at 2K (the others are 1K).
AMBIENT_2K = ["Rock022"]
POLY_TEXTURES = ["pine_bark", "bark_brown_01", "tree_bark_03"]


def get(url):
    req = urllib.request.Request(url, headers={"User-Agent": "contour-texture-prep/1.0"})
    return urllib.request.urlopen(req)


def fetch(out):
    """Downloads the sources into the empty directory `out`."""
    import json

    os.makedirs(out, exist_ok=True)
    for i in AMBIENT_IDS:
        data = get(AMBIENT.format(id=i)).read()
        with zipfile.ZipFile(io.BytesIO(data)) as z:
            for n in z.namelist():
                if n.endswith(("_Color.jpg", "_Opacity.jpg", "_NormalGL.jpg")):
                    with open(os.path.join(out, os.path.basename(n)), "wb") as f:
                        f.write(z.read(n))
    for i in AMBIENT_2K:
        data = get(AMBIENT.format(id=i).replace("1K", "2K")).read()
        with zipfile.ZipFile(io.BytesIO(data)) as z:
            for n in z.namelist():
                if n.endswith(("_Color.jpg", "_NormalGL.jpg")):
                    with open(os.path.join(out, os.path.basename(n)), "wb") as f:
                        f.write(z.read(n))
    for a in ["fir_tree_01", "pine_tree_01"]:
        for k in ["twig_diff", "twig_alpha"]:
            data = get(POLY_MODEL.format(a=a, k=k)).read()
            with open(os.path.join(out, f"{a}_{k}_2k.jpg"), "wb") as f:
                f.write(data)
    for t in POLY_TEXTURES:
        meta = json.load(get(POLY_TEXTURE_API.format(a=t)))
        for key, suffix in [("Diffuse", ""), ("nor_gl", "_nor")]:
            url = meta[key]["1k"]["jpg"]["url"]
            with open(os.path.join(out, f"{t}{suffix}_1k.jpg"), "wb") as f:
                f.write(get(url).read())


# --- small image helpers ---------------------------------------------------


def srgb_to_linear(c):
    c = np.asarray(c, dtype=np.float64)
    return np.where(c <= 0.04045, c / 12.92, ((c + 0.055) / 1.055) ** 2.4)


def linear_to_srgb(c):
    c = np.asarray(c, dtype=np.float64)
    return np.where(c <= 0.0031308, c * 12.92, 1.055 * np.power(np.maximum(c, 0), 1 / 2.4) - 0.055)


def bleed(rgb, known, iters=20):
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


def rgba_from(color_img, alpha_img):
    c = np.asarray(color_img.convert("RGB"), dtype=np.float32)
    a = np.asarray(alpha_img.convert("L"), dtype=np.float32)
    return c, a


def make_rgba(rgb, alpha):
    """rgb float 0..255 (H,W,3), alpha float 0..255 (H,W) -> RGBA image with the
    colour bled into the see-through pixels."""
    rgb = bleed(rgb, alpha > 24)
    out = np.dstack([np.clip(rgb, 0, 255), np.clip(alpha, 0, 255)]).astype(np.uint8)
    return Image.fromarray(out, "RGBA")


def components(alpha, scale=8, grow=3, threshold=128):
    """Bounding boxes (x0, y0, x1, y1, area) of blobs of opaque pixels, merging
    pixels that are close. alpha is a 2D uint8 array."""
    h, w = alpha.shape
    small = Image.fromarray((alpha > threshold).astype(np.uint8) * 255).resize(
        (w // scale, h // scale), Image.BOX
    )
    m = np.array(small) > 20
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
                out.append((min(xs) * scale, min(ys) * scale, (max(xs) + 1) * scale, (max(ys) + 1) * scale, len(xs)))
    return out


def keep_interior(alpha):
    """Mask of the opaque blobs of a crop that don't touch its border: what
    belongs to the crop's own spray, not to a neighbour cut in half."""
    h, w = alpha.shape
    scale = 2
    m = np.array(Image.fromarray((alpha > 128).astype(np.uint8) * 255).resize((w // scale, h // scale), Image.BOX)) > 20
    m = np.array(Image.fromarray((m * 255).astype(np.uint8)).filter(ImageFilter.MaxFilter(5))) > 0
    lab = np.zeros(m.shape, np.int32)
    n = 0
    keep = np.zeros(m.shape, bool)
    for y in range(m.shape[0]):
        for x in range(m.shape[1]):
            if m[y, x] and lab[y, x] == 0:
                n += 1
                q = deque([(y, x)])
                lab[y, x] = n
                cells = []
                touches = False
                while q:
                    cy, cx = q.popleft()
                    cells.append((cy, cx))
                    if cy == 0 or cx == 0 or cy == m.shape[0] - 1 or cx == m.shape[1] - 1:
                        touches = True
                    for dy in (-1, 0, 1):
                        for dx in (-1, 0, 1):
                            ny, nx = cy + dy, cx + dx
                            if 0 <= ny < m.shape[0] and 0 <= nx < m.shape[1] and m[ny, nx] and lab[ny, nx] == 0:
                                lab[ny, nx] = n
                                q.append((ny, nx))
                if not touches and len(cells) > 40:
                    for cy, cx in cells:
                        keep[cy, cx] = True
    full = np.array(Image.fromarray(keep.astype(np.uint8) * 255).resize((w, h), Image.NEAREST)) > 0
    return full


def cut(color_rgb, alpha, box, pad=12):
    """Crops a part of a colour+alpha pair (float arrays) into an RGBA image,
    keeping only the spray inside the box."""
    x0, y0, x1, y1 = box
    x0, y0 = max(0, x0 - pad), max(0, y0 - pad)
    x1, y1 = min(alpha.shape[1], x1 + pad), min(alpha.shape[0], y1 + pad)
    a = alpha[y0:y1, x0:x1].copy()
    a[~keep_interior(a)] = 0
    return make_rgba(color_rgb[y0:y1, x0:x1], a)


def trim(img, margin=2):
    a = np.asarray(img)[..., 3]
    ys, xs = np.nonzero(a > 40)
    if len(xs) == 0:
        return None
    box = (max(0, xs.min() - margin), max(0, ys.min() - margin), min(img.width, xs.max() + 1 + margin), min(img.height, ys.max() + 1 + margin))
    return img.crop(box)


def stem_x(img):
    """x of the stem: where the opaque pixels of the bottom rows are."""
    a = np.asarray(img)[..., 3] > 128
    h = a.shape[0]
    rows = a[int(h * 0.94):]
    xs = np.nonzero(rows.any(axis=0))[0]
    return float(xs.mean()) if len(xs) else img.width / 2


def center_on_stem(img):
    """Pads the image so the stem is in the middle column."""
    sx = stem_x(img)
    left, right = sx, img.width - sx
    half = max(left, right)
    new = Image.new("RGBA", (int(round(2 * half)), img.height), (0, 0, 0, 0))
    new.paste(img, (int(round(half - left)), 0))
    return new


# --- bark ------------------------------------------------------------------


def seamless_mean(img):
    arr = srgb_to_linear(np.asarray(img.convert("RGB"), dtype=np.float64) / 255)
    return arr.reshape(-1, 3).mean(axis=0)


def normal_tile(path, size=1024):
    """A tangent-space normal map (OpenGL, +Y up) resized, as plain RGB."""
    img = Image.open(path).convert("RGB")
    return img if img.size == (size, size) else img.resize((size, size), Image.LANCZOS)


def rock_colour(path, size=2048):
    """The boulder colour map, as a 256-colour palette PNG to halve the file."""
    img = Image.open(path).convert("RGB").resize((size, size), Image.LANCZOS)
    return img.quantize(256, method=Image.MEDIANCUT)


def bark_tile(path, size=1024, gain=1.0):
    img = Image.open(path).convert("RGB").resize((size, size), Image.LANCZOS)
    if gain != 1.0:
        arr = np.asarray(img, dtype=np.float32) * gain
        img = Image.fromarray(np.clip(arr, 0, 255).astype(np.uint8))
    return img


def birch_tile(path, size=1024, seed=7):
    """Pale bark with black horizontal marks (lenticels), seamless."""
    rng = random.Random(seed)
    k = size / 512  # the marks below were drawn for a 512 px tile
    base = Image.open(path).convert("RGB").resize((size, size), Image.LANCZOS)
    arr = np.asarray(base, dtype=np.float32) / 255.0
    lum = arr @ np.array([0.299, 0.587, 0.114], dtype=np.float32)
    detail = (lum - lum.mean()) / (lum.std() + 1e-6)
    # White-ish bark, a little warm, with the source's cracks as texture.
    tone = 0.80 + 0.07 * detail
    out = np.dstack([tone * 1.0, tone * 0.97, tone * 0.92])
    img = Image.fromarray(np.clip(out * 255, 0, 255).astype(np.uint8))
    marks = Image.new("L", (size, size), 0)
    d = ImageDraw.Draw(marks)
    for _ in range(46):
        x, y = rng.uniform(0, size), rng.uniform(0, size)
        w, h = rng.uniform(26, 110) * k, rng.uniform(3, 9) * k
        for ox in (-size, 0, size):
            for oy in (-size, 0, size):
                d.ellipse([x + ox - w / 2, y + oy - h / 2, x + ox + w / 2, y + oy + h / 2], fill=rng.randint(150, 255))
    # A few long dark bands, as on old trunks.
    for _ in range(5):
        x, y = rng.uniform(0, size), rng.uniform(0, size)
        w, h = rng.uniform(120, 220) * k, rng.uniform(6, 14) * k
        for ox in (-size, 0, size):
            for oy in (-size, 0, size):
                d.ellipse([x + ox - w / 2, y + oy - h / 2, x + ox + w / 2, y + oy + h / 2], fill=rng.randint(90, 160))
    marks = marks.filter(ImageFilter.GaussianBlur(1.1 * k))
    m = np.asarray(marks, dtype=np.float32)[..., None] / 255.0
    dark = np.array([0.07, 0.065, 0.06], dtype=np.float32)
    res = np.asarray(img, dtype=np.float32) / 255.0
    res = res * (1 - 0.92 * m) + dark * 0.92 * m
    return Image.fromarray(np.clip(res * 255, 0, 255).astype(np.uint8))


# --- conifer sprays --------------------------------------------------------


def branch_card(sprays, rng, size, n=9, tilt=(22, 62)):
    """A fuller branch: a main spray with others set along it at angles, all
    with their stems on the branch's axis. The stem is at the bottom middle."""
    w, h = size
    canvas = Image.new("RGBA", size, (0, 0, 0, 0))
    big = sorted(sprays, key=lambda im: -im.height)[: max(2, len(sprays) // 2)]
    placed = []
    for k in range(n):
        im = center_on_stem(rng.choice(big if k < 3 else sprays))
        scale = rng.uniform(0.55, 0.8) * (0.5 if k else 0.55)
        if k == 0:
            scale = 0.5
        im = im.resize((max(8, int(im.width * scale)), max(8, int(im.height * scale))), Image.LANCZOS)
        # Put the stem at the centre of a square pad and turn about it.
        side = 2 * max(im.width, im.height) + 4
        pad = Image.new("RGBA", (side, side), (0, 0, 0, 0))
        pad.paste(im, (side // 2 - im.width // 2, side // 2 - im.height))
        if k == 0:
            ang, t = 0.0, 0.0
        else:
            ang = rng.uniform(*tilt) * (1 if k % 2 else -1)
            t = 0.12 + 0.62 * (k - 1) / max(1, n - 2)
        pad = pad.rotate(ang, resample=Image.BICUBIC)
        ay = h * (0.93 - 0.62 * t)
        placed.append((pad, int(w / 2 - side / 2), int(ay - side / 2)))
    # The side sprays first, the main one on top.
    for pad, x, y in reversed(placed):
        canvas.alpha_composite(pad, (x, y)) if x >= 0 and y >= 0 else canvas.paste(pad, (x, y), pad)
    arr = np.asarray(canvas, dtype=np.float32)
    return trim(make_rgba(arr[..., :3], arr[..., 3]))


def conifer_atlas(src, scale=0.5, width=1600, height=2400):
    """Cuts the sprays out of Poly Haven's fir and pine twig atlases and packs
    them on shelves. Returns the atlas and a list of cells (x, y, w, h, stem_x)."""
    sprays = []  # (name, image)
    # Fir: seven sprays in the top-left of the sheet.
    col = np.asarray(Image.open(os.path.join(src, "fir_tree_01_twig_diff_2k.jpg")).convert("RGB"), dtype=np.float32)
    alp = np.asarray(Image.open(os.path.join(src, "fir_tree_01_twig_alpha_2k.jpg")).convert("L"), dtype=np.float32)
    crop_x0, crop_y1 = 350, 1700
    sub_a = alp[:crop_y1, crop_x0:]
    blobs = [
        b
        for b in components(sub_a.astype(np.uint8), scale=8, grow=2)
        if b[4] > 400 and (b[2] - b[0]) > 120 and b[1] < 1400
    ]
    blobs.sort(key=lambda b: -(b[2] - b[0]) * (b[3] - b[1]))
    for b in blobs:
        box = (b[0] + crop_x0, b[1], b[2] + crop_x0, b[3])
        sprays.append(("fir", trim(cut(col, alp, box)), scale))
    # Pine: the upright spray and the diagonal one.
    col = np.asarray(Image.open(os.path.join(src, "pine_tree_01_twig_diff_2k.jpg")).convert("RGB"), dtype=np.float32)
    alp = np.asarray(Image.open(os.path.join(src, "pine_tree_01_twig_alpha_2k.jpg")).convert("L"), dtype=np.float32)
    up = trim(cut(col, alp, (40, 60, 520, 940)))
    sprays.append(("pine", up, scale))
    diag = trim(cut(col, alp, (1300, 660, 1960, 1090)))
    diag = trim(diag.rotate(71, expand=True, resample=Image.BICUBIC))
    sprays.append(("pine", diag, scale))

    rng = random.Random(5)
    fir = [im for name, im, _ in sprays if name == "fir"]
    for k in range(2):
        sprays.append(("fir", branch_card(fir, rng, (700, 780)), 1.0))
    sprays.append(("pine", branch_card([im for name, im, _ in sprays if name == "pine"], rng, (640, 620), n=6, tilt=(15, 50)), 1.0))

    atlas = Image.new("RGBA", (width, height), (0, 0, 0, 0))
    cells = []
    x = y = row_h = 0
    pad = 10
    for name, img, s in sprays:
        img = center_on_stem(img)
        img = img.resize((max(8, int(img.width * s)), max(8, int(img.height * s))), Image.LANCZOS)
        img = make_rgba(np.asarray(img, dtype=np.float32)[..., :3], np.asarray(img, dtype=np.float32)[..., 3])
        if x + img.width + pad > width:
            x, y = 0, y + row_h + pad
            row_h = 0
        if y + img.height + pad > height:
            raise SystemExit("conifer atlas too small")
        atlas.paste(img, (x + pad // 2, y + pad // 2))
        cells.append((name, x + pad // 2, y + pad // 2, img.width, img.height, img.width / 2.0))
        x += img.width + pad
        row_h = max(row_h, img.height)
    atlas = atlas.crop((0, 0, width, ((y + row_h + pad + 3) // 4) * 4))
    return atlas, cells


# --- broadleaf clusters ----------------------------------------------------


def leaves_from_set(src, set_id, max_leaves=9):
    col = Image.open(os.path.join(src, f"{set_id}_1K-JPG_Color.jpg")).convert("RGB")
    opa = Image.open(os.path.join(src, f"{set_id}_1K-JPG_Opacity.jpg")).convert("L")
    c, a = rgba_from(col, opa)
    blobs = [b for b in components(a.astype(np.uint8), scale=4, grow=1) if b[4] > 300]
    leaves = []
    for b in blobs[:max_leaves]:
        leaf = trim(cut(c, a, (b[0], b[1], b[2], b[3])))
        if leaf is not None:
            leaves.append(leaf)
    return leaves


def cluster(leaves, rng, size=512, count=88, leaf_px=44, spread=0.78, lean=0.0):
    """A card of leaves: random positions in a ragged disc, any rotation,
    darker underneath and near the middle. Returns an RGBA image."""
    canvas = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    # A few thin twigs under the leaves.
    twig = ImageDraw.Draw(canvas)
    cx = cy = size / 2
    for _ in range(7):
        a = rng.uniform(0, 6.283)
        r = rng.uniform(0.3, 0.8) * size / 2 * spread
        twig.line([(cx, cy), (cx + np.cos(a) * r, cy + np.sin(a) * r)], fill=(70, 52, 38, 255), width=3)
    items = []
    for i in range(count):
        # Denser in the middle, ragged at the rim.
        r = (rng.random() ** 0.62) * size / 2 * spread
        a = rng.uniform(0, 6.283)
        x = cx + np.cos(a) * r * 1.0
        y = cy + np.sin(a) * r * 0.95
        items.append((r, x, y))
    items.sort(key=lambda t: -t[0])  # the rim first, the middle on top
    for k, (r, x, y) in enumerate(items):
        leaf = rng.choice(leaves)
        s = leaf_px * rng.uniform(0.8, 1.2) / max(leaf.width, leaf.height)
        im = leaf.resize((max(2, int(leaf.width * s)), max(2, int(leaf.height * s))), Image.LANCZOS)
        # Leaves point away from the middle, with a lot of scatter.
        ang = np.degrees(np.arctan2(-(y - cy), x - cx)) - 90 + rng.uniform(-70, 70)
        im = im.rotate(ang, expand=True, resample=Image.BICUBIC)
        arr = np.asarray(im, dtype=np.float32)
        shade = (0.62 + 0.38 * (r / (size / 2 * spread))) * rng.uniform(0.85, 1.12)
        arr[..., :3] *= shade
        im = Image.fromarray(np.clip(arr, 0, 255).astype(np.uint8), "RGBA")
        canvas.alpha_composite(im, (int(x - im.width / 2), int(y - im.height / 2)))
    arr = np.asarray(canvas, dtype=np.float32)
    return make_rgba(arr[..., :3], arr[..., 3])


FAMILIES = [
    # name, source leaf set, leaf size in a 512 cell (px), leaves per card
    ("oak", "LeafSet016", 58, 70),
    ("birch", "LeafSet014", 44, 90),
    ("beech", "LeafSet024", 50, 80),
    ("hazel", "LeafSet009", 56, 70),
]


def broadleaf_atlas(src, per_family=2, cell=512):
    rng = random.Random(11)
    atlas = Image.new("RGBA", (cell * 4, cell * 2), (0, 0, 0, 0))
    cells = []
    for f, (name, set_id, leaf_px, count) in enumerate(FAMILIES):
        leaves = leaves_from_set(src, set_id)
        for v in range(per_family):
            if v == 0:
                img = cluster(leaves, rng, size=cell - 8, count=count, leaf_px=leaf_px)
            else:
                # The dense card, for trees far away: smaller leaves, more of them.
                img = cluster(leaves, rng, size=cell - 8, count=int(count * 2.4), leaf_px=int(leaf_px * 0.62), spread=0.88)
            n = f * per_family + v
            x, y = (n % 4) * cell, (n // 4) * cell
            atlas.paste(img, (x + 4, y + 4))
            cells.append((name, x, y, cell, cell))
    return atlas, cells


def opaque_mean_linear(img):
    arr = np.asarray(img, dtype=np.float64) / 255.0
    m = arr[..., 3] > 0.5
    lin = srgb_to_linear(arr[..., :3][m])
    return lin.mean(axis=0), float(m.mean())


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--fetch", action="store_true", help="download the sources into the directory")
    ap.add_argument("sources")
    ap.add_argument("out", nargs="?")
    args = ap.parse_args()
    if args.fetch:
        fetch(args.sources)
        return
    src, out = args.sources, args.out
    os.makedirs(out, exist_ok=True)

    def save(img, name, **kw):
        path = os.path.join(out, name)
        img.save(path, optimize=True, **kw)
        print(f"{name}: {os.path.getsize(path) / 1024:.0f} KiB")

    bark_normals = {
        "bark_spruce": "Bark014_1K-JPG_NormalGL.jpg",
        "bark_pine": "pine_bark_nor_1k.jpg",
        "bark_oak": "bark_brown_01_nor_1k.jpg",
        "bark_birch": "tree_bark_03_nor_1k.jpg",
    }
    for name, f in bark_normals.items():
        save(normal_tile(os.path.join(src, f)), name + "_normal.png")
    save(rock_colour(os.path.join(src, "Rock022_2K-JPG_Color.jpg")), "rock_boulder.png")
    save(normal_tile(os.path.join(src, "Rock022_2K-JPG_NormalGL.jpg"), 1024), "rock_boulder_normal.png")
    barks = {
        "bark_spruce": bark_tile(os.path.join(src, "Bark014_1K-JPG_Color.jpg")),
        "bark_pine": bark_tile(os.path.join(src, "pine_bark_1k.jpg")),
        "bark_oak": bark_tile(os.path.join(src, "bark_brown_01_1k.jpg")),
        "bark_birch": birch_tile(os.path.join(src, "tree_bark_03_1k.jpg")),
    }
    for name, img in barks.items():
        save(img, name + ".png")
        print("  mean linear", np.round(seamless_mean(img), 4).tolist())

    atlas, cells = conifer_atlas(src)
    save(atlas, "foliage_conifer.png")
    mean, cover = opaque_mean_linear(atlas)
    print("conifer atlas", atlas.size, "mean linear", np.round(mean, 4).tolist(), "coverage", round(cover, 3))
    for c in cells:
        print("  cell", c)

    atlas, cells = broadleaf_atlas(src)
    save(atlas, "foliage_broadleaf.png")
    mean, cover = opaque_mean_linear(atlas)
    print("broadleaf atlas", atlas.size, "mean linear", np.round(mean, 4).tolist(), "coverage", round(cover, 3))
    for c in cells:
        print("  cell", c)


if __name__ == "__main__":
    sys.exit(main())

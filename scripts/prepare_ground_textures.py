#!/usr/bin/env python3
"""Builds the ground textures in crates/contour-game/assets/textures/ground/.

Every source is CC0 (see the README next to the textures). The sources are
not kept in the repository: run with --fetch to download them into a fresh
directory first, then build from it:

    mkdir /tmp/ground-sources
    uv run --with pillow --with numpy python -I scripts/prepare_ground_textures.py --fetch /tmp/ground-sources
    uv run --with pillow --with numpy python -I scripts/prepare_ground_textures.py /tmp/ground-sources crates/contour-game/assets/textures/ground

For each layer it writes three files:

* `<layer>_color.png`: the colour map, 2048 px, as a palette PNG (256
  colours, dithered; the photo grain hides it and it halves the file).
* `<layer>_normal.png`: the OpenGL (green up) normal map, 1024 px, x in
  the grey channel and y in alpha (z is worked out in the shader).
* `<layer>_rah.png`: 512 px, R roughness, G ambient occlusion, B height
  (the displacement map stretched to the full 0 to 255 range, so the shader
  can compare heights of two surfaces at a border).

It prints each colour map's mean colour (linear RGB), which goes in
`contour-world` `ground_layers.rs`.
"""

import argparse
import io
import json
import os
import sys
import urllib.request
import zipfile

import numpy as np
from PIL import Image

POLY_API = "https://api.polyhaven.com/files/{a}"
AMBIENT = "https://ambientcg.com/get?file={a}_2K-JPG.zip"

# layer: (source, asset id)
LAYERS = {
    "grass": ("ambientcg", "Grass004"),
    "rough_grass": ("polyhaven", "grass_ground"),
    "forest_floor": ("polyhaven", "dry_decay_leaves"),
    "undergrowth": ("polyhaven", "forest_leaves_02"),
    "marsh": ("polyhaven", "mud_forest"),
    "sand": ("polyhaven", "coast_sand_03"),
    "rock": ("polyhaven", "mossy_rock"),
    "path": ("polyhaven", "rocky_trail_02"),
    "paving": ("ambientcg", "Asphalt031"),
}

# Poly Haven map name -> our name.
POLY_MAPS = {"Diffuse": "color", "nor_gl": "normal", "arm": "arm", "Displacement": "height"}

COLOUR_PX = 2048
NORMAL_PX = 1024
DETAIL_PX = 512


def get(url):
    req = urllib.request.Request(url, headers={"User-Agent": "contour-texture-prep/1.0"})
    return urllib.request.urlopen(req, timeout=120)


def fetch(out):
    """Downloads the 2K JPG sources into `out/<asset>/`."""
    os.makedirs(out, exist_ok=True)
    for source, asset in LAYERS.values():
        d = os.path.join(out, asset)
        os.makedirs(d, exist_ok=True)
        if source == "polyhaven":
            files = json.load(get(POLY_API.format(a=asset)))
            for key, name in POLY_MAPS.items():
                url = files[key]["2k"]["jpg"]["url"]
                print("fetching", url)
                with open(os.path.join(d, name + ".jpg"), "wb") as f:
                    f.write(get(url).read())
        else:
            url = AMBIENT.format(a=asset)
            print("fetching", url)
            data = get(url).read()
            with zipfile.ZipFile(io.BytesIO(data)) as z:
                for member in z.namelist():
                    low = member.lower()
                    for tag, name in [
                        ("_color.", "color"),
                        ("_normalgl.", "normal"),
                        ("_roughness.", "rough"),
                        ("_ambientocclusion.", "ao"),
                        ("_displacement.", "height"),
                    ]:
                        if tag in low:
                            with open(os.path.join(d, name + ".jpg"), "wb") as f:
                                f.write(z.read(member))


def load(path, mode, size):
    im = Image.open(path).convert(mode)
    if im.size != (size, size):
        im = im.resize((size, size), Image.LANCZOS)
    return im


def srgb_to_linear(v):
    return np.where(v <= 0.04045, v / 12.92, ((v + 0.055) / 1.055) ** 2.4)


def linear_to_srgb(v):
    return np.where(v <= 0.0031308, v * 12.92, 1.055 * np.power(v, 1 / 2.4) - 0.055)


def periodic_blur(a, sigma):
    """Gaussian blur of a tiling image (wraps round at the edges)."""
    fy = np.fft.fftfreq(a.shape[0])[:, None]
    fx = np.fft.fftfreq(a.shape[1])[None, :]
    kernel = np.exp(-2.0 * np.pi**2 * sigma**2 * (fx**2 + fy**2))
    return np.real(np.fft.ifft2(np.fft.fft2(a) * kernel))


def flatten(rgb):
    """Takes most of the broad light and dark patches out of a tile (about
    an eighth of the tile and bigger), which are what make a repeat stand
    out; the game puts its own broad variation back in the vertex colours.
    Works in linear light and keeps the mean."""
    lin = srgb_to_linear(rgb)
    lum = lin @ np.array([0.2126, 0.7152, 0.0722])
    broad = periodic_blur(lum, rgb.shape[0] / 16)
    gain = np.clip((lum.mean() / np.maximum(broad, 1e-4)) ** FLATTEN, 0.6, 1.7)
    lin = np.clip(lin * gain[:, :, None], 0.0, 1.0)
    return linear_to_srgb(lin)


# How much of the broad patches `flatten` takes out (1 all of them).
FLATTEN = 0.8


def build(src, out):
    os.makedirs(out, exist_ok=True)
    for layer, (source, asset) in LAYERS.items():
        d = os.path.join(src, asset)
        colour = load(os.path.join(d, "color.jpg"), "RGB", COLOUR_PX)
        rgb = flatten(np.asarray(colour, dtype=np.float64) / 255.0)
        colour = Image.fromarray((rgb * 255.0).round().astype(np.uint8), "RGB")
        mean = srgb_to_linear(rgb).reshape(-1, 3).mean(axis=0)
        # Palette PNG, dithered: the grain of a ground photo hides the
        # palette and the file is about half the size.
        colour.quantize(colors=256, method=Image.Quantize.MEDIANCUT, dither=Image.Dither.FLOYDSTEINBERG).save(
            os.path.join(out, f"{layer}_color.png"), optimize=True
        )
        # Only x and y of the normal are kept (grey and alpha of the PNG);
        # the shader works out z.
        n = np.asarray(load(os.path.join(d, "normal.jpg"), "RGB", NORMAL_PX))
        Image.fromarray(np.ascontiguousarray(n[:, :, :2]), "LA").save(
            os.path.join(out, f"{layer}_normal.png"), optimize=True
        )

        if os.path.exists(os.path.join(d, "arm.jpg")):
            arm = np.asarray(load(os.path.join(d, "arm.jpg"), "RGB", DETAIL_PX))
            ao, rough = arm[:, :, 0], arm[:, :, 1]
        else:
            rough = np.asarray(load(os.path.join(d, "rough.jpg"), "L", DETAIL_PX))
            ao_path = os.path.join(d, "ao.jpg")
            if os.path.exists(ao_path):
                ao = np.asarray(load(ao_path, "L", DETAIL_PX))
            else:
                ao = np.full_like(rough, 255)
        # The occlusion's broad patches go too, like the colour's.
        ao = ao.astype(np.float64)
        ao_broad = periodic_blur(ao, ao.shape[0] / 16)
        ao = np.clip(ao * (ao.mean() / np.maximum(ao_broad, 1.0)) ** FLATTEN, 0, 255).round().astype(np.uint8)
        h = np.asarray(load(os.path.join(d, "height.jpg"), "L", DETAIL_PX), dtype=np.float64)
        # Stretch to the full range, ignoring the extreme 0.5 percent.
        lo, hi = np.percentile(h, [0.5, 99.5])
        h = np.clip((h - lo) / max(hi - lo, 1.0), 0.0, 1.0) * 255.0
        rah = np.stack([rough, ao, h.round().astype(np.uint8)], axis=2).astype(np.uint8)
        Image.fromarray(rah, "RGB").save(os.path.join(out, f"{layer}_rah.png"), optimize=True)
        sizes = [os.path.getsize(os.path.join(out, f"{layer}_{k}.png")) for k in ("color", "normal", "rah")]
        print(
            f"{layer:13} {asset:18} mean_linear [{mean[0]:.4f}, {mean[1]:.4f}, {mean[2]:.4f}]"
            f"  rough {rough.mean() / 255:.2f}  ao {ao.mean() / 255:.2f}"
            f"  sizes {' '.join(f'{s / 1e6:.2f}' for s in sizes)} MB"
        )


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--fetch", metavar="DIR")
    p.add_argument("src", nargs="?")
    p.add_argument("out", nargs="?")
    a = p.parse_args()
    if a.fetch:
        fetch(a.fetch)
    elif a.src and a.out:
        build(a.src, a.out)
    else:
        p.print_help()
        sys.exit(2)


if __name__ == "__main__":
    main()

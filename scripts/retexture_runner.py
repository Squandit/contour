#!/usr/bin/env python3
"""Repaints the runner's textures from the finished runner.glb.

For when only the painting changed (skin, kit colours): it reads the mesh,
skeleton and skin weights back out of `runner.glb` instead of rebuilding
the model from MakeHuman, and runs the same `paint()` as
`prepare_runner_model.py`, so the result is what a full run would write.
The glb itself is not touched (its UVs stay as they are).

    uv run --with numpy --with pillow python -I scripts/retexture_runner.py \
        crates/contour-game/assets/models
"""

import json
import os
import struct
import sys

import numpy as np

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import prepare_runner_model as prm  # noqa: E402

CT = {5121: np.uint8, 5123: np.uint16, 5125: np.uint32, 5126: np.float32}
NC = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4, "MAT4": 16}


def read_glb(path):
    data = open(path, "rb").read()
    jl, _ = struct.unpack_from("<II", data, 12)
    js = json.loads(data[20:20 + jl])
    bin_off = 20 + jl + 8

    def acc(i):
        a = js["accessors"][i]
        v = js["bufferViews"][a["bufferView"]]
        n = NC[a["type"]]
        arr = np.frombuffer(data, CT[a["componentType"]], a["count"] * n, bin_off + v["byteOffset"])
        return arr.reshape(a["count"], n)

    return js, acc


def main():
    out = sys.argv[1]
    js, acc = read_glb(os.path.join(out, "runner.glb"))
    nodes = js["nodes"]
    joints = js["skins"][0]["joints"]
    names = [nodes[j]["name"] for j in joints]
    parent = {}
    for i, n in enumerate(nodes):
        for c in n.get("children", []):
            parent[c] = i
    heads = np.zeros((len(names), 3))
    for k, j in enumerate(joints):
        p, t = j, np.zeros(3)
        while True:
            t = t + np.array(nodes[p]["translation"])
            if p not in parent:
                break
            p = parent[p]
        heads[k] = t
    prims = js["meshes"][0]["primitives"]
    at = prims[0]["attributes"]
    m = {
        "P": acc(at["POSITION"]).astype(np.float64),
        "N": acc(at["NORMAL"]).astype(np.float64),
        "UV": acc(at["TEXCOORD_0"]).astype(np.float64),
        "J": acc(at["JOINTS_0"]).astype(np.int64),
        "W": acc(at["WEIGHTS_0"]).astype(np.float64),
        "I": np.vstack([acc(p["indices"]).reshape(-1, 3) for p in prims]).astype(np.int64),
    }
    jx = {n: i for i, n in enumerate(names)}
    ground = heads[jx["foot_l"]][1] - prm.ANKLE_M
    # The head cut: the neck hole's cap shares one UV, at the tail.
    tail = m["UV"][-1]
    cap = np.where((m["UV"] == tail).all(1))[0]
    m["cut"] = prm.EYE_ABOVE_HIPS_M - prm.NECK_CUT_BELOW_EYE_M
    painted = prm.paint(names, jx, heads, m, ground, cap_uv=tail)
    for name, img in painted.items():
        img.save(os.path.join(out, name), optimize=True)
    print("wrote", ", ".join(painted), f"(cap verts {len(cap)})")


if __name__ == "__main__":
    main()

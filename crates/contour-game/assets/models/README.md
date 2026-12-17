# Models

## The runner (`runner.glb`, `runner_base.png`, `runner_normal.png`, `runner_mr.png`)

The runner's own body: legs, torso and arms, seen when looking down and with
the map up (`src/runner_body.rs`, `src/runner_arms.rs`; posed by
`contour-world` `rig.rs`).

| | |
|---|---|
| Source | **MakeHuman** 1.x system assets: the base mesh (`data/3dobjs/base.obj`), its targets (`data/targets/`), the default skeleton and its weights (`data/rigs/default.mhskel`, `default_weights.mhw`) |
| Author | The MakeHuman team (Data Collection AB, Joel Palmius, Jonas Hauquier) |
| Licence | **CC0 1.0**. The repository's `license.txt`, section C: "The assets are defined as any data contributing to the graphical output of MakeHuman. This includes: the base mesh and proxies, targets and modifiers, ..., These assets have been released under CC0 1.0 Universal." Section D says output made from them is not claimed either. The skeleton and weight files say `"license": "CC0"` themselves. Only the program code is AGPL, and none of it is used. |
| Page | https://github.com/makehumancommunity/makehuman (`makehuman/data/`), http://www.makehumancommunity.org |
| Downloaded | 1 November 2026, the `master` branch as a tarball |

`scripts/prepare_runner_model.py` builds all four files from MakeHuman's
`data` folder (the command is at the top of the script). It does what
MakeHuman would, in its own words (no MakeHuman code):

- The base mesh's body (helper geometry, eyes and the rest dropped) with
  targets added: a young man, the three ethnic mixes equally, average
  muscle and low weight (macro sliders 0.5 and 0.15), then narrower
  shoulders, a flatter chest, less V-shape and slimmer upper arms
  (`BODY_TARGETS` in the script).
- The 163-bone default skeleton folded into the 65 joints `contour-world`
  poses (Unreal-style names: `thigh_l`, `upperarm_l`, `index_01_l`, ...;
  twist bones and face bones merged into their neighbours), weights summed
  to match and cut to four per vertex.
- Turned to face -Z, metres, the origin between the hip joints, scaled so
  the eyes are 0.77 m above them (the gait's numbers).
- The head cut off 11.5 cm under the eyes (the jaw and chin too), the hole
  closed.
- Bones stretched to the lengths `contour-world` uses (thigh and shin
  0.44 m, upper arm 0.29, forearm 0.27, ankle 0.072 m above the sole);
  MakeHuman's own arms were already within a centimetre. Forearms 0.92 as
  thick, so they fit under the description holder.
- Shoes built over the bare feet: the foot grown 7 mm (the sole 6 mm
  more), then every vertex up to 5 cm pushed out onto a smooth shoe shape,
  so the toes disappear into a toe box.
- Split into two primitives: the body (legs and torso) and the arms.
- The kit painted by where each texel is on the body in 3D (so stripes go
  round the body): a pinkish-red O-top with thin light stripes, a darker
  collar, cuffs and hem and "CONTOUR" in a block font on the chest (small)
  and across the shoulder blades; charcoal knee tights with a chevron print
  down the outer thigh; white ankle socks; orange O shoes with a dark toe,
  heel and studded sole and white laces. Skin is one tone with a gentle
  large-scale variation, a touch warmer on the fingers, and creases
  (between the fingers, armpits, behind the knees) a little darker. The
  colours, the stripe size and the text are constants at the top of the
  script.

`runner_base.png` is sRGB, `runner_normal.png` is linear (OpenGL, green
up; flat for now: the shape is in the mesh), `runner_mr.png` holds roughness
in green (glTF's metallic-roughness layout, no metal).

The first version (31 October 2026) used Quaternius' "Superhero Male"
(CC0); the owner found it far too muscular, so it was replaced.

`scripts/retexture_runner.py` repaints `runner_base.png`, `runner_normal.png` and `runner_mr.png` from `runner.glb` alone, when only the painting changes.

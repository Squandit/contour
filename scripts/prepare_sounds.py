#!/usr/bin/env python3
"""Cuts the game's recorded sounds out of the CC0 downloads.

The recordings are not in git as downloaded (some are 80 MB): this script
shows exactly how each shipped file in `crates/contour-game/assets/sounds/`
was made from them, so a better take can be swapped in later. Sources and
licences are in that folder's README.md.

Needs python3 with numpy, and ffmpeg. Usage:

    python3 scripts/prepare_sounds.py DOWNLOAD_DIR [OUT_DIR]

DOWNLOAD_DIR holds one folder per download, each with its files unpacked
under `x/` (the folder names are the ones in the SRC table below).

What it does to every sound: mono (stereo for the ambience beds), a gentle
high-pass so no footstep has a bass thud, silence trimmed off the front so a
step lands on time, a short fade at the end, and a level matched to the
others so the game can set loudness with plain numbers.
"""

import os
import subprocess
import sys

import numpy as np

SR = 44100


def run_ffmpeg_load(path, af, ss, t, ch):
    cmd = ["ffmpeg", "-v", "error"]
    if ss is not None:
        cmd += ["-ss", str(ss)]
    if t is not None:
        cmd += ["-t", str(t)]
    cmd += ["-i", path, "-ac", str(ch), "-ar", str(SR)]
    if af:
        cmd += ["-af", af]
    cmd += ["-f", "f32le", "-"]
    raw = subprocess.run(cmd, capture_output=True, check=True).stdout
    a = np.frombuffer(raw, dtype=np.float32).reshape(-1, ch).copy()
    return a


def load(path, hp=None, lp=None, ss=None, t=None, ch=1):
    filters = []
    if hp:
        filters.append(f"highpass=f={hp}:poles=2")
    if lp:
        filters.append(f"lowpass=f={lp}:poles=2")
    return run_ffmpeg_load(path, ",".join(filters), ss, t, ch)


def envelope(a, ms=5):
    n = max(1, int(SR * ms / 1000))
    mono = np.abs(a).max(axis=1)
    k = len(mono) // n
    return np.sqrt((mono[: k * n].reshape(k, n) ** 2).mean(axis=1)), n


def trim_start(a, thresh=0.12, lead_ms=4):
    """Drops the silence before the first sound above `thresh` of the peak."""
    env, n = envelope(a)
    idx = np.nonzero(env > env.max() * thresh)[0]
    start = max(0, (idx[0] * n) - int(SR * lead_ms / 1000)) if len(idx) else 0
    return a[start:]


def fade(a, in_ms=2, out_ms=40):
    a = a.copy()
    fi, fo = int(SR * in_ms / 1000), int(SR * out_ms / 1000)
    if fi:
        a[:fi] *= np.linspace(0, 1, fi)[:, None]
    if fo and len(a) > fo:
        a[-fo:] *= np.linspace(1, 0, fo)[:, None]
    return a


def level(a, rms_db=-20.0, peak_db=-1.5):
    """Matches the RMS of the loud part, without going past the peak limit."""
    mono = a.mean(axis=1)
    loud = np.abs(mono) > np.abs(mono).max() * 0.1
    rms = np.sqrt(np.mean(mono[loud] ** 2)) if loud.any() else 1e-6
    gain = 10 ** (rms_db / 20) / max(rms, 1e-9)
    peak = np.abs(a).max() * gain
    limit = 10 ** (peak_db / 20)
    if peak > limit:
        gain *= limit / peak
    return a * gain


def loop(a, xfade_s):
    """A seamless loop: the end is faded into the start, equal power."""
    n = int(SR * xfade_s)
    out = a[: len(a) - n].copy()
    w = np.linspace(0, np.pi / 2, n)[:, None]
    out[:n] = a[:n] * np.sin(w) + a[len(a) - n :] * np.cos(w)
    return out


def save(a, out_dir, rel, q=3):
    path = os.path.join(out_dir, rel)
    os.makedirs(os.path.dirname(path), exist_ok=True)
    a = np.clip(a, -1, 1).astype(np.float32)
    cmd = [
        "ffmpeg", "-v", "error", "-y", "-f", "f32le", "-ar", str(SR),
        "-ac", str(a.shape[1]), "-i", "-", "-c:a", "libvorbis", "-q:a", str(q),
        "-map_metadata", "-1", path,
    ]
    subprocess.run(cmd, input=a.tobytes(), check=True)
    print(f"{rel}: {len(a) / SR:.2f}s {os.path.getsize(path) / 1024:.0f} KB")


def step(a, ms=300, rms_db=-20.0):
    a = trim_start(a)
    a = a[: int(SR * ms / 1000)]
    return level(fade(a), rms_db)


def peak_window(a, ms):
    """The `ms` long stretch that starts just before the loudest moment."""
    env, n = envelope(a)
    at = int(env.argmax()) * n
    start = max(0, at - int(SR * 0.03))
    return a[start : start + int(SR * ms / 1000)]


def breath_events(a, thresh_db=-52.0):
    """Finds each out-breath in a close recording: (start_s, end_s, peak_db).

    The envelope is taken over 20 ms and smoothed over 100 ms; a stretch
    above `thresh_db` that lasts at least 160 ms is a breath. The faint
    in-breaths sit below the threshold, so they come along as lead-in.
    """
    n = int(SR * 0.02)
    mono = a[:, 0]
    k = len(mono) // n
    rms = np.sqrt((mono[: k * n].reshape(k, n) ** 2).mean(axis=1))
    db = 20 * np.log10(rms + 1e-9)
    sm = np.convolve(db, np.ones(5) / 5, mode="same")
    on = sm > thresh_db
    events = []
    i = 0
    while i < k:
        if not on[i]:
            i += 1
            continue
        j = i
        while j < k and on[j]:
            j += 1
        if j - i >= 8:
            events.append((i * 0.02, j * 0.02, float(db[i:j].max())))
        i = j
    return events


def breaths(src_file, out_dir):
    """The runner's breathing: one file per breath, calmest first.

    Owlish Media's `breath-male.wav` is 20 s of a man getting his breath
    back: quick, hard breaths at the start (a breath every 0.8 s) that slow
    to calm ones (every 2 s). Each breath is cut out whole, a faint in-breath
    then the out-breath, and the files are numbered by how hard they are, so
    the game can pick by effort and set the rate itself. Keeps the natural
    difference in loudness between hard and calm, at half strength.
    """
    a = load(src_file, hp=90)
    clips = []
    for s, e, peak in breath_events(a):
        # Skip the first one (it starts the file) and the odd merged or
        # faint events at the start; keep single, clear out-breaths.
        if s < 0.5 or not (0.2 <= e - s <= 0.55) or peak < -45:
            continue
        seg = a[int(max(0, s - 0.45) * SR) : int((e + 0.12) * SR)]
        loud = np.abs(seg) > np.abs(seg).max() * 0.1
        rms_db = 20 * np.log10(np.sqrt(np.mean(seg[loud] ** 2)) + 1e-9)
        clips.append((rms_db, seg))
    clips.sort(key=lambda c: c[0])
    top = clips[-1][0]
    for i, (rms_db, seg) in enumerate(clips):
        target = -18.0 - 0.5 * (top - rms_db)
        save(level(fade(seg, 25, 70), target, -3), out_dir, f"breath/breath_{i + 1:02d}.ogg", q=3)


def main():
    src, out = sys.argv[1], sys.argv[2] if len(sys.argv) > 2 else "crates/contour-game/assets/sounds"

    def p(*parts):
        return os.path.join(src, parts[0], "x", *parts[1:])

    # Footsteps. Every one is high-passed so there is no deep thud.
    HP = 150

    # Paving: Kenney's five concrete steps.
    for i in range(5):
        a = load(p("kenney_impact", "Audio", f"footstep_concrete_{i:03d}.ogg"), hp=HP)
        save(step(a, 140, -19), out, f"steps/paving_{i + 1}.ogg")

    # Path: the gravel crunch, and two pebbly Fantozzi stone steps with the
    # top end rolled off so they read as packed path.
    save(step(load(p("qubodup_steps", "gravel.ogg"), hp=HP), 450, -21), out, "steps/path_1.ogg")
    for i, name in enumerate(["StoneL1", "StoneR2"]):
        f = p("fantozzi", "Fantozzi-footsteps", "ogg", f"Fantozzi-{name}.ogg")
        save(step(load(f, hp=HP, lp=5500), 300, -21), out, f"steps/path_{i + 2}.ogg")

    # Rock: the rest of the Fantozzi stone steps.
    for i, name in enumerate(["StoneL2", "StoneL3", "StoneR1", "StoneR3"]):
        f = p("fantozzi", "Fantozzi-footsteps", "ogg", f"Fantozzi-{name}.ogg")
        save(step(load(f, hp=HP), 300, -19), out, f"steps/rock_{i + 1}.ogg")
    save(step(load(p("qubodup_steps", "stone01.ogg"), hp=HP), 250, -19), out, "steps/rock_5.ogg")

    # Grass: Kenney's five grass steps (tails cut) and two Fantozzi "sand"
    # steps, which the pack says sound like grass.
    for i in range(5):
        a = load(p("kenney_impact", "Audio", f"footstep_grass_{i:03d}.ogg"), hp=HP)
        save(step(a, 350, -21), out, f"steps/grass_{i + 1}.ogg")
    for i, name in enumerate(["SandL2", "SandR1"]):
        f = p("fantozzi", "Fantozzi-footsteps", "ogg", f"Fantozzi-{name}.ogg")
        save(step(load(f, hp=HP), 320, -21), out, f"steps/grass_{i + 6}.ogg")

    # Sand: beach steps cut from Peludo's recording, plus three Fantozzi
    # sand steps.
    beach = load(p("sandsteps", "sand_footsteps_0.mp3"), hp=HP)
    starts = [2.03, 2.65, 3.25, 3.85, 4.44, 5.08, 6.23, 6.80]
    for i, s in enumerate(starts[:5]):
        seg = beach[int((s - 0.02) * SR) : int((s + 0.40) * SR)]
        save(step(seg, 380, -21), out, f"steps/sand_{i + 1}.ogg")
    for i, name in enumerate(["SandL1", "SandR2", "SandR3"]):
        f = p("fantozzi", "Fantozzi-footsteps", "ogg", f"Fantozzi-{name}.ogg")
        save(step(load(f, hp=HP), 320, -21), out, f"steps/sand_{i + 6}.ogg")

    # Forest floor: two leaf steps, and the sharpest crunches out of the
    # dry leaf rustles.
    for i, name in enumerate(["leaves01", "leaves02"]):
        save(step(load(p("qubodup_steps", f"{name}.ogg"), hp=HP), 380, -22), out, f"steps/forest_{i + 1}.ogg")
    for i, n in enumerate([10, 15, 17, 2]):
        a = load(p("rustle", "rustle", f"rustle{n:02d}.flac"), hp=HP)
        save(step(peak_window(a, 380), 380, -22), out, f"steps/forest_{i + 3}.ogg")

    # Undergrowth: longer brushing rustles, the whole stretch of a few.
    for i, n in enumerate([2, 5, 9, 12, 16]):
        a = load(p("rustle", "rustle", f"rustle{n:02d}.flac"), hp=300, lp=9000)
        save(fade(level(trim_start(a)[: int(SR * 0.7)], -21), 2, 160), out, f"steps/undergrowth_{i + 1}.ogg")

    # Marsh: a mud squelch with a small splash under it.
    splash_small = [("splashes", "ezwa-water_splash", "water_splash-05.flac"),
                    ("splash40", "splash_09.ogg"), ("splash40", "splash_10.ogg"),
                    ("splashes", "ezwa-water_splash", "water_splash-02.flac")]
    for i, (mud, sp) in enumerate(zip([2, 8, 13, 22], splash_small)):
        m = step(load(p("mud25", f"mud_{mud:02d}.ogg"), hp=200), 450, -22)
        s = step(load(p(*sp), hp=300), 350, -24)
        mix = np.zeros((max(len(m), len(s)), 1), dtype=np.float32)
        mix[: len(m)] += m
        mix[: len(s)] += s
        save(level(fade(mix, 2, 60), -20), out, f"steps/marsh_{i + 1}.ogg")

    # Water: splashes, trimmed to a step's length.
    water = [("splash40", "splash_06.ogg"), ("splash40", "splash_09.ogg"),
             ("splashes", "ezwa-water_splash", "water_splash-02.flac"),
             ("splash40", "splash_08.ogg")]
    for i, sp in enumerate(water):
        a = load(p(*sp), hp=250)
        save(fade(level(trim_start(a)[: int(SR * 0.5)], -19), 2, 120), out, f"steps/water_{i + 1}.ogg")

    # The landing layer for a jump: a short, hard-edged landing with the
    # low end rolled well off.
    save(step(load(p("jumpland", "jumpland.wav"), hp=260), 250, -19), out, "steps/land.ogg")

    # The map coming up and going down (Spring Spring), the quiet tail cut.
    up = load(p("mapuse", "snd_use_map.wav"), hp=200)
    save(fade(level(trim_start(up)[: int(SR * 0.95)], -22), 2, 150), out, "map/map_up.ogg")
    down = load(p("mapclose", "snd_close_map.wav"), hp=200)
    save(fade(level(trim_start(down, 0.05)[: int(SR * 1.1)], -24), 2, 150), out, "map/map_down.ogg")

    # Wind: forty seconds of the Adelaide park recording in open ground,
    # with the microphone rumble taken off, looped.
    wind = load(p("parkwind", "park_ambience_wind.wav"), hp=70, lp=5000, ss=20, t=42, ch=2)
    wind = level(loop(wind, 2.0), -28, -3)
    save(wind, out, "ambience/wind.ogg", q=2)

    # Distant traffic: twenty-three quiet seconds of a road, with the top
    # end taken off so it reads as far away, looped.
    road = load(p("traffic", "gatve%20Varniu_2.ogg"), hp=90, lp=3500, ss=36, t=23)
    save(level(loop(road, 2.0), -30, -3), out, "ambience/traffic.ogg", q=2)

    # Birds: phrases cut from the gaps in isaiah658's recording.
    phrases = [(0.60, 4.90), (4.95, 9.80), (10.24, 14.00), (14.80, 17.50),
               (19.00, 20.40), (21.45, 22.10), (24.70, 27.95), (28.60, 29.45)]
    birds = load(p("birds2", "birds-isaiah658_0.ogg"), hp=1200, ch=1)
    for i, (s, e) in enumerate(phrases):
        seg = birds[int(s * SR) : int(e * SR)]
        save(fade(level(seg, -24, -3), 60, 120), out, f"ambience/birds_{i + 1}.ogg", q=3)

    # Breathing: the runner's own, cut breath by breath (see `breaths`).
    breaths(p("owlish", "Human", "breath-male.wav"), out)


if __name__ == "__main__":
    main()

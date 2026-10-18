#!/usr/bin/env python3
"""Runs the spine2d-bevy benchmark scenes and the picture check.

    bench/bevy-bench/run.py [bench] [--runs 3] [--frames 600] [--filter TEXT] [--no-build]
    bench/bevy-bench/run.py pictures [--godot-app PATH] [--tolerance 16] [--max-fraction 0.002]

`bench` (the default) builds the release binary, runs every scene in its own process, one at a time,
and prints one table per pass plus a conclusion table with the median and the range over the passes.
A run is rejected and repeated when the game is not a release build or its window was not focused.

`pictures` renders each example skeleton at a fixed 1/60 s timestep, renders the same scene with the
official spine-godot runtime (from godot-bench) as a reference, compares the bone poses as numbers
and the screenshots with a tolerance, and writes the difference images to bench/bevy-bench/pictures/.
The reference is used for image quality only; it never appears in a timing table.

Run `bench/setup-assets.sh` first, and close other applications: the numbers depend on machine load.
"""
import argparse
import re
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
BINARY = HERE / "target" / "release" / "bevy-bench"
COMPARE = HERE / "target" / "release" / "compare"
PICTURES = HERE / "pictures"
ASSETS = HERE.parent / "assets"
GODOT_APP = (HERE.parent / "godot-bench" / "build" / "official" / "bench.app" / "Contents"
             / "MacOS" / "spine-bench-official")

# name, skeleton, atlas, animation, skeleton count, sprite scale, level of detail
SPINEBOY = ("spineboy", "spineboy-pro.skel", "spineboy.atlas", "run")
CASES = [
    (*SPINEBOY, 0, 0.08, False),  # empty scene: the fixed cost of presenting a frame
    (*SPINEBOY, 100, 0.08, False),
    (*SPINEBOY, 500, 0.04, False),
    (*SPINEBOY, 1000, 0.03, False),
    (*SPINEBOY, 1000, 0.03, True),
    (*SPINEBOY, 5000, 0.012, False),
    (*SPINEBOY, 5000, 0.012, True),
    (*SPINEBOY, 10000, 0.008, False),
    (*SPINEBOY, 10000, 0.008, True),
    ("coin", "coin-pro.skel", "coin.atlas", "animation", 200, 0.08, False),
    ("alien", "alien-pro.skel", "alien.atlas", "run", 200, 0.08, False),
    ("raptor", "raptor-pro.skel", "raptor.atlas", "walk", 200, 0.06, False),
    ("tank", "tank-pro.skel", "tank.atlas", "drive", 100, 0.04, False),
]
# The five example skeletons for the picture check: 6 of each at a scale that fills the window.
PICTURE_CASES = [
    ("spineboy", "spineboy-pro.skel", "spineboy.atlas", "run"),
    ("coin", "coin-pro.skel", "coin.atlas", "animation"),
    ("alien", "alien-pro.skel", "alien.atlas", "run"),
    ("raptor", "raptor-pro.skel", "raptor.atlas", "walk"),
    ("tank", "tank-pro.skel", "tank.atlas", "drive"),
]
PICTURE_COUNT = 6
PICTURE_SCALE = 0.12
PICTURE_WARMUP = 40
ATTEMPTS = 4
PROBE_TOLERANCE = 0.05
RESULT = re.compile(r"RESULT (.*)")
PROBE = re.compile(r"PROBE (\S+) x=(\S+) y=(\S+) rot=(\S+)")


def label(case: tuple) -> str:
    name, count, lod = case[0], case[4], case[6]
    if count == 0:
        return "empty scene"
    return f"{name} x{count}" + (" (LOD)" if lod else "")


def build() -> None:
    subprocess.run(["cargo", "build", "--release", "--bins"], cwd=HERE, check=True)


def run_once(case: tuple, frames: int) -> dict | None:
    """Runs one scene and returns its result, or None if the run has to be repeated."""
    name, skeleton, atlas, animation, count, scale, lod = case
    command = [str(BINARY), name, skeleton, atlas, animation, str(count), str(frames), str(scale),
               "--assets", str(ASSETS)] + (["--lod"] if lod else [])
    try:
        output = subprocess.run(command, capture_output=True, text=True, timeout=300).stdout
    except subprocess.TimeoutExpired:
        print(f"{label(case)}: timed out", file=sys.stderr)
        return None
    match = RESULT.search(output)
    if not match:
        print(f"{label(case)}: no result\n{output[-400:]}", file=sys.stderr)
        return None
    values = dict(pair.split("=", 1) for pair in match[1].split())
    if values["build"] != "release" or values["focused"] != "true":
        print(f"{label(case)}: rejected (build={values['build']}, focused={values['focused']})",
              file=sys.stderr)
        return None
    return {key: float(value) if re.fullmatch(r"-?[\d.]+", value) else value
            for key, value in values.items()}


def run_table(args: argparse.Namespace) -> dict:
    """Runs every selected scene once and prints one table; returns the results per scene."""
    print("| Scene | Wall ms | Main-world CPU ms | p99 wall ms | FPS | Draw calls | Triangles |")
    print("|---|---|---|---|---|---|---|")
    results = {}
    for case in CASES:
        if args.filter and args.filter not in label(case):
            continue
        result = next((r for r in (run_once(case, args.frames) for _ in range(ATTEMPTS)) if r), None)
        if result is None:
            print(f"| {label(case)} | failed | | | | | |", flush=True)
            continue
        results[label(case)] = result
        print(f"| {label(case)} | {result['mean_ms']:.2f} | {result['cpu_ms']:.2f} "
              f"| {result['p99_ms']:.2f} | {result['fps']:.0f} | {result['draw_calls']:.0f} "
              f"| {result['primitives']:.0f} |", flush=True)
    return results


def median_range(values: list) -> str:
    ordered = sorted(values)
    return f"{ordered[len(ordered) // 2]:.2f} ({ordered[0]:.2f}-{ordered[-1]:.2f})"


def conclusion(tables: list) -> None:
    """Prints the median and the range of the wall and CPU frame times over all passes."""
    print("| Scene | Wall ms (median, min-max) | Main-world CPU ms (median, min-max) |")
    print("|---|---|---|")
    for name in tables[0]:
        runs = [table[name] for table in tables if name in table]
        print(f"| {name} | {median_range([r['mean_ms'] for r in runs])} "
              f"| {median_range([r['cpu_ms'] for r in runs])} |")


def bench(args: argparse.Namespace) -> None:
    if not args.no_build:
        build()
    tables = []
    for number in range(args.runs):
        print(f"\nPass {number + 1} of {args.runs}\n", flush=True)
        tables.append(run_table(args))
    print("\nConclusion\n")
    conclusion(tables)


def probes(output: str) -> dict:
    return {m[1]: (float(m[2]), float(m[3]), float(m[4])) for m in PROBE.finditer(output)}


def angle_difference(a: float, b: float) -> float:
    return abs((a - b + 180.0) % 360.0 - 180.0)


def compare_probes(reference: dict, ours: dict) -> bool:
    """The official Godot plugin is y-down, so its y and rotation are the mirror of ours."""
    ok = True
    for bone, (x, y, rotation) in reference.items():
        if bone not in ours:
            continue
        ours_x, ours_y, ours_rotation = ours[bone]
        if (abs(x - ours_x) > PROBE_TOLERANCE or abs(-y - ours_y) > PROBE_TOLERANCE
                or angle_difference(-rotation, ours_rotation) > PROBE_TOLERANCE):
            print(f"  probe {bone}: reference ({x:.3f}, {-y:.3f}, {-rotation:.3f}) "
                  f"ours ({ours_x:.3f}, {ours_y:.3f}, {ours_rotation:.3f})")
            ok = False
    return ok


def pictures(args: argparse.Namespace) -> None:
    if not args.no_build:
        build()
    PICTURES.mkdir(exist_ok=True)
    godot = Path(args.godot_app)
    failed = False
    for name, skeleton, atlas, animation in PICTURE_CASES:
        scene = [name, skeleton, atlas, animation, str(PICTURE_COUNT), "5", str(PICTURE_SCALE)]
        # Godot only writes to an absolute path.
        reference = subprocess.run(
            [str(godot), "--fixed-fps", "60", "--", *scene, str(PICTURES / f"ref-{name}"),
             str(PICTURE_WARMUP)], capture_output=True, text=True, timeout=300).stdout
        ours = subprocess.run(
            [str(BINARY), *scene, "--assets", str(ASSETS), "--shots",
             str(PICTURES / f"ours-{name}"), "--warmup", str(PICTURE_WARMUP)],
            capture_output=True, text=True, timeout=300).stdout
        poses_match = compare_probes(probes(reference), probes(ours))
        print(f"{name}: poses {'match' if poses_match else 'DIFFER'}")
        failed |= not poses_match
        for shot in ("a", "b"):
            result = subprocess.run(
                [str(COMPARE), str(PICTURES / f"ref-{name}-{shot}.png"),
                 str(PICTURES / f"ours-{name}-{shot}.png"),
                 str(PICTURES / f"diff-{name}-{shot}.png"), str(args.tolerance),
                 str(args.max_fraction)], capture_output=True, text=True)
            print(f"  {shot}: {result.stdout.strip() or result.stderr.strip()}")
            failed |= result.returncode != 0
    print("\nLook at the diff-*.png files: red pixels are above the tolerance. Thin outlines on "
          "edges are expected (filtering, blending space); missing or misplaced parts are bugs.")
    sys.exit(1 if failed else 0)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("mode", nargs="?", choices=["bench", "pictures"], default="bench")
    parser.add_argument("--runs", type=int, default=3, help="number of full passes, one table each")
    parser.add_argument("--frames", type=int, default=600)
    parser.add_argument("--filter", help="only run scenes whose name contains this text")
    parser.add_argument("--no-build", action="store_true", help="skip cargo build")
    parser.add_argument("--godot-app", default=str(GODOT_APP),
                        help="the official spine-godot benchmark executable (pictures mode)")
    parser.add_argument("--tolerance", type=int, default=16)
    parser.add_argument("--max-fraction", type=float, default=0.05)
    args = parser.parse_args()
    (pictures if args.mode == "pictures" else bench)(args)


if __name__ == "__main__":
    main()

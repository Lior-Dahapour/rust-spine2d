# bevy-bench

A frame-time benchmark and a picture check for `spine2d-bevy`. It measures spine2d-bevy by itself:
there is no other runtime in the timing tables, so the tables are meant to be compared against
earlier runs of the same benchmark, for example before and after a change.

```
bevy-bench/
  src/main.rs         one scene per process: times frames, or takes two screenshots
  src/scene.rs        the command line and the grid layout (the one godot-bench uses)
  src/compare.rs      pixel comparison of two screenshots
  src/bin/compare.rs  command line wrapper of compare.rs
  run.py              builds, runs every scene, prints the tables; also runs the picture check
```

The project has its own Cargo workspace and lock file and depends on `crates/spine2d-bevy` by
path. The Spine example art, `target/` and the generated pictures are git-ignored. The art must
never be committed.

## What a run does

For each scene `bevy-bench` spawns N identical animated skeletons in a grid on a 900x700 window
(vsync off, `PresentMode::AutoNoVsync`), waits until every skeleton has its pose, skips 120 frames,
then records the next 600. The layout, window size, scales and animations are the ones of
`bench/godot-bench/shared/bench.gd`, converted to Bevy's y-up world. It prints one line:

| Field | Meaning |
|---|---|
| `mean_ms`, `median_ms`, `p99_ms`, `fps` | wall-clock frame time (the time between frames) |
| `cpu_ms` | mean CPU time of the main-world schedule (`First` to `Last`): this plugin's systems and the rest of the app, but not the GPU or the render world |
| `draw_calls`, `primitives` | draws and triangles the plugin built for the last frame |
| `build`, `focused`, `window`, `scale` | what the run actually was |

`run.py` rejects a run that is not a release build or whose window was not focused, and repeats the
scene up to four times. A pass runs every scene once, in its own process, one after the other; the
pass is repeated `--runs` times (3 by default) and the last table gives the median and range.

The scenes are spineboy at 0 (the empty scene), 100, 500, 1000, 5000 and 10000 skeletons, with the
level of detail (`SpineLod`) off and on for 1000 and up, plus coin, alien, raptor and tank.

### Reading the numbers

- **Read `cpu_ms` for anything that is fast.** The wall-clock time includes presentation, and the
  display or the compositor often paces it: light scenes read about 10 ms whatever they do, and
  sometimes more than the empty scene. The empty-scene row is the floor of the wall-clock column.
- Wall time and CPU time only agree when the scene is heavy (about 5000 skeletons and up).
- One run on a busy machine is unreliable. Close other applications, use several passes and look
  at the range.
- Bevy is built without `multi_threaded` (`bevy` default features are off), the same as the
  `crowd` example, and spine2d-bevy runs everything on one thread.
- `draw_calls` is 1 for most scenes. Skeletons that have the same depth draw one after another, so
  a skeleton that alternates blend modes (coin, tank) cannot merge with its neighbour: two or
  three draws per skeleton.
- Not measured: GPU time, memory, loading time.

## Requirements

- Rust (stable) and a GPU Bevy can use (Metal on macOS, Vulkan on Linux, DX12 on Windows).
- Python 3.10 or newer for `run.py`.
- A checkout of `spine-runtimes` on the `4.3` branch. Its `examples/<name>/export` folders supply
  the art (spineboy, coin, alien, raptor, tank).
- For the picture check only: the official spine-godot benchmark executable from `godot-bench`
  (see `bench/godot-bench/README.md` for how to build and export it).

## Steps

```sh
bench/setup-assets.sh <spine-runtimes>        # copies the art into bench/assets, shared by all benchmarks
python3 bench/bevy-bench/run.py                 # --runs 3 --frames 600 by default
python3 bench/bevy-bench/run.py --filter tank   # only scenes whose name contains "tank"
python3 bench/bevy-bench/run.py --no-build      # skip cargo build
```

One scene by hand (`--lod`, `--assets <dir>` are optional):

```sh
bench/bevy-bench/target/release/bevy-bench spineboy spineboy-pro.skel spineboy.atlas run 1000 600 0.03 \
    --assets bench/assets
```

## Checking that the picture is right

A faster frame only means something if the picture is right. `run.py pictures` renders each of the
five example skeletons (6 copies, scale 0.12) with a fixed 1/60 s step, once with spine2d-bevy and
once with the official spine-godot runtime, then:

- compares the world position and rotation of a few bones (the official plugin is y-down, so y and
  rotation are mirrored; only the tank has bones with the probed names),
- compares the screenshots pixel by pixel and prints how many pixels differ by more than the
  tolerance (16 of 255 on the largest color channel),
- writes `pictures/diff-<name>-<a|b>.png`: red pixels are above the tolerance, the rest is gray.

```sh
python3 bench/bevy-bench/run.py pictures --godot-app <path to spine-bench-official>
```

Expect a few percent of the pixels to differ along the edges: Bevy blends in linear space, the
texture filtering and anti-aliasing differ, Screen blend is real here and a subtraction in the
official Godot plugin. Open the difference images. Thin outlines are fine; a missing or misplaced
part is a bug. This check found a real one: every draw of a frame used the same render-phase key, so
only the last draw survived and the tank lost most of its parts. Results at the time (share of
pixels above the tolerance): spineboy 1.1%, coin 0.1% to 0.5%, alien 0.5%, raptor 3.1% to 3.6% (edge
outlines only), tank 2.6% to 3.1%.

Do not time anything with the picture check: it runs a fixed time step.

## Limits

- Verified on one machine only: macOS, Apple M3 Pro, Metal. The Linux and Windows steps are written
  but not run. `run.py` assumes a Unix-like path for the binary (`target/release/bevy-bench`) and
  needs a `.exe` suffix on Windows; that is not handled yet.
- The reference pictures come from the Godot export in `godot-bench`, which only exists on macOS
  arm64 in this repository.
- Culling stays on (the grid fits the window, so nothing is culled).
- Level of detail is the plugin's own opt-in `SpineLod` with its default settings.

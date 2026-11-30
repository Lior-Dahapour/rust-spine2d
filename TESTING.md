# Testing

```sh
cargo test --release --workspace
```

This works on every system and runs the unit and integration tests of every crate. The golden
tests and the Godot suites need more setup, described below and in the crate READMEs.

| Crate | Tests |
|---|---|
| `spine2d-core` | unit and integration tests, and the golden tests below |
| `spine2d-render` | unit tests, and the golden tests below |
| `spine2d-ecs` | unit tests |
| `spine2d-godot` | unit tests, and GDScript suites that run inside Godot: see [Building and testing](crates/spine2d-godot/README.md#building-and-testing) |
| `spine2d-bevy` | unit tests that run a headless Bevy app |

## Golden tests

The golden tests compare this port with the official C++ runtime frame by frame. They are skipped
unless you provide the C++ reference. They need a clone of
[spine-runtimes](https://github.com/EsotericSoftware/spine-runtimes) (branch `4.3`) and a C++
compiler, and the helper scripts need a POSIX shell: a macOS or Linux terminal, or Git Bash or WSL
on Windows.

**macOS and Linux**

```sh
crates/spine2d-core/tests/cpp/build.sh   <spine-runtimes checkout> <out dir>
crates/spine2d-render/tests/cpp/build.sh <spine-runtimes checkout> <out dir>
SPINE_RUNTIMES_DIR=<checkout> \
SPINE_CPP_HEADLESS=<out dir>/headless SPINE_CPP_DRIVER=<out dir>/driver \
SPINE_CPP_RENDER_DRIVER=<out dir>/render_driver \
GOLDEN_ALL=1 cargo test --release --workspace
```

**Windows (Git Bash)** is the same as above. In PowerShell, run the two `build.sh` scripts from Git
Bash first, then set the variables before `cargo test`:

```powershell
$env:SPINE_RUNTIMES_DIR = "C:\path\to\spine-runtimes"
$env:SPINE_CPP_HEADLESS = "C:\path\to\out\headless"
$env:SPINE_CPP_DRIVER = "C:\path\to\out\driver"
$env:SPINE_CPP_RENDER_DRIVER = "C:\path\to\out\render_driver"
$env:GOLDEN_ALL = "1"
cargo test --release --workspace
```

Use the file names your compiler actually produced; on Windows they usually end in `.exe`. The
build scripts use `clang++` unless the `CXX` environment variable names another compiler. Without
`GOLDEN_ALL` only a few skeletons are compared. Run them with `--release`; a debug build skips them.

The golden tests have only been run on macOS arm64 with Apple's clang. The comparison is bit for bit,
so on another system or compiler the results can differ in the last bit of a float because the C
math library (`sin`, `cos`, `atan2`) is different. If they fail on Linux or Windows for that reason,
the port is not necessarily wrong; please report it with the first mismatch.

What they cover:

- Every example skeleton in spine-runtimes (43 exports, JSON and binary, every animation): bone
  poses, world transforms, slot attachments, sequence indices and colors, each frame.
- Render output: draw commands, bounds with and without clipping, bounding box hit tests.
- Hand-written fixtures for constraint options and for clipping (convex, inverse, concave, restarted).

What they do not cover: `AnimationState` mix frames, event payloads and deform timelines are only
checked by Rust unit tests.

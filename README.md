# rust-spine2d

An unofficial Rust port of the [Spine](https://esotericsoftware.com) 4.3 runtime, with a render
library and a Godot 4 extension.

This is not an official Spine runtime and is not affiliated with Esoteric Software. "Spine" and
Esoteric Software are registered trademarks of Esoteric Software LLC.

## License

The code is derived from the Spine Runtimes and is distributed under the
[Spine Runtimes License Agreement](http://esotericsoftware.com/spine-runtimes-license), included
unmodified as [`LICENSE-SPINE`](LICENSE-SPINE). In short: integrating this runtime into your
product requires a Spine license, or the users of your product must have a Spine license, and
copies of this code must include the license text and its copyright notice. The notice is also at
the top of every ported file. This summary does not replace the license; read it.

The port is a translation of the official `spine-cpp`, made with the help of an AI assistant
(Claude), and is tested against that runtime, see [Testing](#testing). It is not a clean-room
rewrite.

No Spine editor files, example skeletons or artwork are included. The tests read the official
examples from your own checkout of
[spine-runtimes](https://github.com/EsotericSoftware/spine-runtimes).

## Crates

| Crate | Contents |
|---|---|
| [`spine2d-core`](crates/spine2d-core) | The runtime: skeletons, skins, attachments, all timelines, `AnimationState`, atlas parser, JSON and binary loaders, and the IK, transform, path, physics and slider constraints. No engine dependency. |
| [`spine2d-render`](crates/spine2d-render) | Turns a posed skeleton into batched draw data, with clipping, blend modes, two-color tint and bounding boxes. |
| [`spine2d-ecs`](crates/spine2d-ecs) | Engine-independent systems on `bevy_ecs`: components and the generic systems that animate, pose and drive skeletons, over a `SpineResource` trait that says where the skeleton data lives. The Godot extension and the Bevy plugin run on it. |
| [`spine2d-godot`](crates/spine2d-godot) | Godot 4.5+ extension with a `SpineSprite` node. See its [README](crates/spine2d-godot/README.md). |
| [`spine2d-bevy`](crates/spine2d-bevy) | Bevy 0.20 plugin: spawn a `SpineSprite` and it is animated and drawn. See its [README](crates/spine2d-bevy/README.md). |

## Versions

| Tag | Bevy | Godot | Spine |
|---|---|---|---|
| `v0.2.1` | 0.20 | 4.5 or newer | 4.3 |
| `v0.2.0` | 0.20 | 4.5 or newer | 4.3 |
| `v0.1.0` | 0.19 | 4.5 or newer | 4.3 |

The crates are not on crates.io. Use them as a git dependency and pin a tag:

```toml
spine2d-bevy = { git = "https://github.com/Lior-Dahapour/rust-spine2d", tag = "v0.2.1" }
```

The Bevy `showcase` example needs your own copy of the spine-runtimes examples, see the
[Bevy README](crates/spine2d-bevy/README.md).

## Requirements and build

You need a recent stable Rust toolchain ([rustup](https://rustup.rs)) and Git on every system.
Everything was developed and tested on macOS arm64; the GitHub workflow builds the Godot addon for
Linux and Windows too, but nobody has tested it there yet. If something does not work, please open
an issue.

| System | Also needed |
|---|---|
| macOS | Xcode Command Line Tools: `xcode-select --install` |
| Linux | A C compiler and linker, for example `build-essential` on Debian and Ubuntu or `gcc` on Fedora |
| Windows | The MSVC toolchain: the Visual Studio Build Tools with "Desktop development with C++", and rustup's default `x86_64-pc-windows-msvc` target. Git for Windows (it includes Git Bash) if you want to run the `.sh` scripts |

The same commands work in a macOS or Linux terminal, in PowerShell and in `cmd`:

```sh
git clone https://github.com/Lior-Dahapour/rust-spine2d.git
cd rust-spine2d
cargo build --release --workspace
cargo test --release --workspace
```

`cargo test` needs nothing else: the tests that compare against the official C++ runtime skip
themselves when their environment variables are not set (see [Testing](#testing)). To build the
Godot addon, see the [Godot README](crates/spine2d-godot/README.md#install).

## Usage

```rust
use spine2d_core::{
    AnimationState, AnimationStateData, Atlas, AtlasAttachmentLoader, Physics, Skeleton, SkeletonJson,
};
use spine2d_render::SkeletonRenderer;
use std::sync::Arc;

// `PageHandles` is your `TextureLoader`: it loads each atlas page image and keeps a handle.
let atlas = Atlas::from_file("hero.atlas", Some(&mut PageHandles))?;
let attachments = AtlasAttachmentLoader::new(&atlas);
let data = Arc::new(SkeletonJson::new(&attachments).read_skeleton_data_file("hero.json")?);

let mut skeleton = Skeleton::new(data.clone());
let mut state = AnimationState::new(Arc::new(AnimationStateData::new(data)));
state.set_animation_by_name(0, "run", true)?;

let mut renderer = SkeletonRenderer::new();
loop {
    skeleton.update_time(delta);
    state.update(delta);
    state.apply(&mut skeleton.borrow());
    skeleton.update_world_transform(Physics::Update);

    for command in renderer.render(&skeleton.borrow_ref()) {
        // One draw call: positions, uvs, colors, indices, blend_mode, texture.
    }
}
```

A complete example is
[`quickstart.rs`](crates/spine2d-render/examples/quickstart.rs):

```sh
cargo run --release -p spine2d-render --example quickstart -- hero.json hero.atlas run
```

A `Skeleton` owns an `Arc` of its data. `skeleton.borrow()` (exclusive) and `skeleton.borrow_ref()`
(shared) give the views the renderer and the animation state work on, and `Skeleton` keeps the
usual methods (`find_bone`, `update_world_transform`, `set_skin`, ...) as shortcuts to them.

With the `external-data` feature of `spine2d-core` (and `spine2d-render`), the data does not have
to live inside the skeleton: `Skeleton::detached(&data)` builds one that holds none, and
`as_borrow(&data)` / `as_borrow_ref(&data)` take it from wherever you keep it, for example a slot
map shared by many skeletons in an ECS world. `AnimationState::detached()` and
`as_borrow(&mix_table, &data)` do the same for the state. Using a detached skeleton or state
through `borrow()` or its own methods panics with a message that points to `as_borrow`; always
pass the data the skeleton was made from.

Bones, slots and track entries are identified by handles (`BoneId`, `SlotId`, `EntryId`) instead of
references. The world is y-down, as in Spine 4.3; call `spine2d_core::set_y_down(false)` for y-up.
All values are `f32`, as in the reference. Names are stored as `SmolStr`.

## Testing

```sh
cargo test --release --workspace
```

This works on every system and runs the unit and integration tests. The golden tests, which compare
this port with the official C++ runtime frame by frame, are skipped unless you provide the C++
reference. They need a clone of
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
`GOLDEN_ALL` only a few skeletons are compared.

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

Run them with `--release`; a debug build skips them.

## Performance

Per frame the port is level with the official C++ runtime, and the Godot extension is 2.3x to 8.7x
faster than the official plugin on scenes with 100 or more skeletons. Numbers and method are in
[`bench/BENCH.md`](bench/BENCH.md).

## Credits

Thanks to [Esoteric Software](https://esotericsoftware.com) for Spine and the official runtimes,
and to the authors of [glam](https://crates.io/crates/glam),
[smallvec](https://crates.io/crates/smallvec), [smol_str](https://crates.io/crates/smol_str),
[slotmap](https://crates.io/crates/slotmap), [rustc-hash](https://crates.io/crates/rustc-hash),
[serde_json](https://crates.io/crates/serde_json), [bytemuck](https://crates.io/crates/bytemuck),
[crossbeam-channel](https://crates.io/crates/crossbeam-channel),
[tracing](https://crates.io/crates/tracing), [thiserror](https://crates.io/crates/thiserror),
[Bevy](https://bevyengine.org) (`bevy_ecs`, `bevy_time` and `bevy_derive`, which the ECS layer is
built on) and [godot-rust](https://github.com/godot-rust/gdext).

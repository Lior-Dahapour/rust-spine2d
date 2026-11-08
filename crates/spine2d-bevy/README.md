# spine2d-bevy

A Bevy 0.20 plugin for the spine2d Spine 4.3 runtime. It loads `.skel` and `.spine-json`
skeletons, animates them, reports their events and draws them with its own render pipeline: one
vertex buffer and as few draw calls as the draw order allows. Without the `render` feature it only
animates, which is enough for servers and tests. Bevy 0.20 needs Rust 1.97.1 or newer.

This is an unofficial port of the Spine runtime, and every user needs their own Spine Editor
license. See `LICENSE-SPINE`.

## Use

```rust
use bevy::prelude::*;
use spine2d_bevy::{Spine2dPlugin, SpineInitial, SpineSprite};

app.add_plugins((DefaultPlugins, Spine2dPlugin));

fn setup(mut commands: Commands, assets: Res<AssetServer>) {
    commands.spawn(Camera2d);
    commands.spawn((
        SpineSprite(assets.load("hero.skel")),
        SpineInitial { animation: Some("walk".into()), looping: true, ..default() },
        Transform::from_xyz(0.0, -250.0, 0.0).with_scale(Vec3::splat(0.5)),
    ));
}
```

The atlas is read from next to the skeleton file (`hero.atlas`). If it has another name, as in the
Spine example files, name it with `SkeletonSettings`: load with
`assets.load_builder().with_settings(|s: &mut SkeletonSettings| s.atlas = Some("hero-pma.atlas".into())).load("hero.skel")`.
The skeleton is created in the frame after the asset has loaded. `Spine` reaches only skeletons that
have been created; to learn when an asset loaded, listen to Bevy's `AssetEvent<SkeletonAsset>`.

## Working with a skeleton

`Spine<F>` is the system parameter; `F` is any query filter, so `Spine<With<Hero>>` reaches only the
heroes. Each skeleton comes as a `SkeletonMut`: the animation state, the bones, slots,
constraints and skins by name, and everything the core offers through `Deref`.

```rust
fn jump(keys: Res<ButtonInput<KeyCode>>, mut spine: Spine<With<Hero>>) {
    if !keys.just_pressed(KeyCode::Space) { return; }
    for mut skeleton in spine.iter_mut() {
        skeleton.animation().set_animation_by_name(0, "jump", false).ok();
        if let Some(bone) = skeleton.bones_mut().get_mut("head") {
            bone.pose.local.rotation += 5.0;
        }
    }
}
```

- **Shared data.** Every skeleton of an asset reads its setup data and mixes from
  `Assets<SkeletonAsset>`, so `assets.get_mut(id)` and then `data_mut()` or `set_mix(..)` changes
  all of them. After a change they rebuild their update order by themselves.
- **Events.** Observe `SpineEventFired` (start, interrupt, end, dispose, complete, and the events
  keyed in the editor), for all skeletons or for one entity.
- **Followers and drivers.** A child entity with `SpineFollow::bone("hand")` or
  `SpineFollow::slot("gun")` takes the bone's transform; `SpineDrive::bone("aim")` does the opposite.
- **When it moves.** `SpineUpdateMode::Frame` (default) advances in `PostUpdate`;
  `SpineUpdateMode::Fixed` advances in `FixedPostUpdate`, the same moment as most physics engines.
- **Level of detail.** Add `SpineLod` to let small skeletons update less often. It measures the
  skeleton against the first orthographic camera.
- **Bounds.** Add `SpineBounds` to keep the drawn area of a skeleton up to date.
- **Ordering.** The stages are `SpineSystems`; order your systems against them, for example
  `.before(SpineSystems::Update)`.

## Limits

- Skeletons made from an asset must keep its structure: values can change, bones, slots and
  constraints cannot be added or removed, and a reload of the file that changes them is not handled.
- `RenderLayers` choose which cameras draw a skeleton (no component means layer 0, as in Bevy),
  but there is no culling per camera: a skeleton that any camera sees is sent to every camera
  whose layers match, and the GPU clips what is off screen.
- `SpineLod` needs an orthographic camera and measures against the first one it finds, whatever
  its `RenderLayers`. Skeletons are updated every frame without one.
- Colors are blended in linear space, as Bevy does, so they can differ slightly from the Spine
  editor.
- Stepping a skeleton by hand is not exposed yet.

## Examples and benchmark

The Spine example art is not part of this repository. Copy it from a checkout of the `4.3` branch
of spine-runtimes once, then run the examples:

```sh
bench/setup-assets.sh <spine-runtimes>
SPINE_ASSETS_DIR=bench/assets cargo run -p spine2d-bevy --example showcase
SPINE_ASSETS_DIR=<spine-runtimes>/examples/spineboy/export cargo run -p spine2d-bevy --example basic
SPINE_ASSETS_DIR=<spine-runtimes>/examples/spineboy/export SPINE_COUNT=5000 \
    cargo run --release -p spine2d-bevy --example crowd
```

`showcase` shows the animations of the example skeletons one at a time: click a name at the top, then
an animation at the bottom. Spineboy aims at the mouse.

`bench/bevy-bench` times the plugin by itself and checks its pictures against the official
spine-godot runtime; see its README. The Spine example art is never committed.

The crate is a member of the repository workspace: `cargo test -p spine2d-bevy`, `cargo clippy -p
spine2d-bevy --all-targets`, and `cargo test -p spine2d-bevy --no-default-features` for the headless
build.

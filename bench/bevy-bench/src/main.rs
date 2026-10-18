//! Frame-time benchmark for spine2d-bevy, one scene per process. Run it through `run.py`.
//!
//! Usage: `bevy-bench <asset dir> <skeleton> <atlas> <animation> <count> <frames> <scale>
//! [--lod] [--assets <root>] [--shots <prefix> [--warmup <frames>]]`
//!
//! The same arguments as `godot-bench/shared/bench.gd`. After the warm-up it times `frames`
//! frames and prints one `RESULT` line. With `--shots` it instead steps a fixed 1/60 s per frame
//! and saves two screenshots 20 frames apart, for the picture check.

use std::time::{Duration, Instant};

use bevy::asset::AssetPlugin;
use bevy::prelude::*;
use bevy::render::view::screenshot::{save_to_disk, Screenshot};
use bevy::time::TimeUpdateStrategy;
use bevy::window::{PresentMode, PrimaryWindow, WindowResolution};
use bevy_bench::scene::{Scene, WINDOW_HEIGHT, WINDOW_WIDTH};
use spine2d_bevy::{
    SkeletonMut, SkeletonSettings, Spine, Spine2dPlugin, SpineGeometry, SpineInitial, SpineLod,
    SpineSprite,
};

/// Frames between the two screenshots.
const SHOT_GAP_FRAMES: u32 = 20;
/// Frames to keep running after the last screenshot was requested, so it can be written.
const SHOT_FLUSH_FRAMES: u32 = 30;
/// Bones printed next to the screenshots, so the poses can be compared as numbers.
const PROBE_BONES: [&str; 7] = [
    "tank-root",
    "wheel-mid-center",
    "tread",
    "tread2",
    "tread10",
    "tread20",
    "tread30",
];

/// The scene being run.
#[derive(Resource)]
struct Run(Scene);

/// The entity whose pose is probed.
#[derive(Resource)]
struct FirstSkeleton(Option<Entity>);

/// Where the run is: waiting for the skeletons to load, warming up, or recording.
#[derive(Resource, Default)]
struct Progress {
    phase: Phase,
    /// Frames spent in the current phase.
    frames: u32,
    /// Wall-clock duration of every measured frame, in milliseconds.
    frame_ms: Vec<f32>,
    /// Main-world CPU time of every measured frame, in milliseconds.
    cpu_ms: Vec<f32>,
    /// Start of the current frame's main-world schedule.
    frame_started: Option<Instant>,
}

#[derive(Default, PartialEq, Eq, Clone, Copy)]
enum Phase {
    #[default]
    Loading,
    Warmup,
    Recording,
}

fn main() -> anyhow::Result<()> {
    let scene = Scene::parse(std::env::args().skip(1))?;
    let assets = std::fs::canonicalize(&scene.assets)?;
    let mut app = App::new();
    app.insert_resource(ClearColor(Color::srgb(0.3, 0.3, 0.3)))
        .insert_resource(FirstSkeleton(None))
        .insert_resource(Progress::default())
        .add_plugins((
            DefaultPlugins
                .set(AssetPlugin {
                    file_path: assets.to_string_lossy().into_owned(),
                    ..default()
                })
                .set(WindowPlugin {
                    primary_window: Some(Window {
                        title: "spine2d-bevy bench".into(),
                        resolution: WindowResolution::new(WINDOW_WIDTH, WINDOW_HEIGHT)
                            .with_scale_factor_override(1.0),
                        present_mode: PresentMode::AutoNoVsync,
                        resizable: false,
                        ..default()
                    }),
                    ..default()
                }),
            Spine2dPlugin,
        ))
        .add_systems(Startup, setup)
        .add_systems(First, start_frame_clock)
        .add_systems(Update, advance)
        .add_systems(Last, stop_frame_clock);
    if scene.shots.is_some() {
        // Frozen until every skeleton has a pose, so the animation starts on a known frame.
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
    }
    app.insert_resource(Run(scene)).run();
    Ok(())
}

fn setup(
    mut commands: Commands,
    assets: Res<AssetServer>,
    run: Res<Run>,
    mut first: ResMut<FirstSkeleton>,
) {
    let scene = &run.0;
    commands.spawn(Camera2d);
    let atlas = scene.atlas_path();
    let skeleton = assets
        .load_builder()
        .with_settings(move |settings: &mut SkeletonSettings| settings.atlas = Some(atlas.clone()))
        .load(scene.skeleton_path());
    for index in 0..scene.count {
        let position = scene.position(index);
        let mut entity = commands.spawn((
            SpineSprite(skeleton.clone()),
            SpineInitial {
                animation: Some(scene.animation.as_str().into()),
                looping: true,
                ..default()
            },
            Transform::from_translation(position.extend(0.0)).with_scale(Vec3::splat(scene.scale)),
        ));
        if scene.lod {
            entity.insert(SpineLod::default());
        }
        if index == 0 {
            first.0 = Some(entity.id());
        }
    }
}

fn start_frame_clock(mut progress: ResMut<Progress>) {
    progress.frame_started = Some(Instant::now());
}

fn stop_frame_clock(mut progress: ResMut<Progress>) {
    if progress.phase != Phase::Recording {
        return;
    }
    let started = progress.frame_started.expect("set in First");
    progress
        .cpu_ms
        .push(started.elapsed().as_secs_f32() * 1000.0);
}

/// Moves through the phases and, in each, does that phase's work once per frame.
#[allow(clippy::too_many_arguments)] // Bevy systems take their inputs as parameters.
fn advance(
    mut commands: Commands,
    run: Res<Run>,
    time: Res<Time<Real>>,
    first: Res<FirstSkeleton>,
    mut spine: Spine,
    geometry: Res<SpineGeometry>,
    window: Single<&Window, With<PrimaryWindow>>,
    mut progress: ResMut<Progress>,
    mut exit: MessageWriter<AppExit>,
) {
    let scene = &run.0;
    match progress.phase {
        Phase::Loading => {
            if spine.iter_mut().count() == scene.count {
                progress.phase = Phase::Warmup;
                progress.frames = 0;
                if scene.shots.is_some() {
                    commands.insert_resource(TimeUpdateStrategy::ManualDuration(
                        Duration::from_secs_f64(1.0 / 60.0),
                    ));
                }
            }
        }
        Phase::Warmup => {
            progress.frames += 1;
            if progress.frames == scene.warmup {
                progress.phase = Phase::Recording;
                progress.frames = 0;
            }
        }
        Phase::Recording => match &scene.shots {
            Some(prefix) => take_shots(
                &mut commands,
                prefix,
                first.0,
                &mut spine,
                &mut progress,
                &mut exit,
            ),
            None => record(scene, &time, &geometry, &window, &mut progress, &mut exit),
        },
    }
}

/// Saves the two screenshots, prints the probes, and exits once both had time to be written.
fn take_shots(
    commands: &mut Commands,
    prefix: &str,
    first: Option<Entity>,
    spine: &mut Spine,
    progress: &mut Progress,
    exit: &mut MessageWriter<AppExit>,
) {
    let frame = progress.frames;
    progress.frames += 1;
    if frame == 0 {
        if let Some(mut skeleton) = first.and_then(|entity| spine.get_mut(entity)) {
            print_probes(&mut skeleton);
        }
    }
    if frame == 0 || frame == SHOT_GAP_FRAMES {
        let suffix = if frame == 0 { "a" } else { "b" };
        commands
            .spawn(Screenshot::primary_window())
            .observe(save_to_disk(format!("{prefix}-{suffix}.png")));
    }
    if frame == SHOT_GAP_FRAMES + SHOT_FLUSH_FRAMES {
        exit.write(AppExit::Success);
    }
}

/// Prints the world position and rotation of a few bones, in the format `bench.gd` uses.
fn print_probes(skeleton: &mut SkeletonMut) {
    let bones = skeleton.bones_mut();
    for name in PROBE_BONES {
        match bones.get(name) {
            None => println!("PROBE {name} none"),
            Some(bone) => {
                let bone = bone.applied_pose();
                let position = bone.world_position();
                println!(
                    "PROBE {name} x={:.4} y={:.4} rot={:.4}",
                    position.x,
                    position.y,
                    bone.world_rotation_x()
                );
            }
        }
    }
}

/// Stores this frame's wall time and, after the last frame, prints the result.
fn record(
    scene: &Scene,
    time: &Time<Real>,
    geometry: &SpineGeometry,
    window: &Window,
    progress: &mut Progress,
    exit: &mut MessageWriter<AppExit>,
) {
    progress.frame_ms.push(time.delta_secs() * 1000.0);
    if progress.frame_ms.len() < scene.frames as usize {
        return;
    }
    let mut sorted = progress.frame_ms.clone();
    sorted.sort_by(f32::total_cmp);
    let frames = progress.frame_ms.len() as f32;
    let mean_ms = progress.frame_ms.iter().sum::<f32>() / frames;
    let cpu_ms = progress.cpu_ms.iter().sum::<f32>() / progress.cpu_ms.len().max(1) as f32;
    println!(
        "RESULT plugin=ours scene={} count={} lod={} frames={} mean_ms={:.3} median_ms={:.3} \
         p99_ms={:.3} cpu_ms={:.3} fps={:.1} draw_calls={} primitives={} build={} focused={} window={}x{} scale={} os_scale={}",
        scene.asset_dir,
        scene.count,
        u8::from(scene.lod),
        progress.frame_ms.len(),
        mean_ms,
        sorted[sorted.len() / 2],
        sorted[(sorted.len() as f32 * 0.99) as usize],
        cpu_ms,
        1000.0 / mean_ms,
        geometry.draw_calls(),
        geometry.triangles(),
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        },
        window.focused,
        window.resolution.physical_width(),
        window.resolution.physical_height(),
        window.resolution.scale_factor(),
        window.resolution.base_scale_factor(),
    );
    exit.write(AppExit::Success);
}

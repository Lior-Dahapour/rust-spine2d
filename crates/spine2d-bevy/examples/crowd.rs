//! Many animated skeletons, for measuring frame time. Run it with `--release`.
//!
//! `SPINE_ASSETS_DIR` is the same folder as in `basic`; `SPINE_COUNT` is the number of
//! skeletons (default 500). Set `SPINE_LOD=1` to let small skeletons update less often. After a
//! warm-up it prints the mean wall-clock frame time and the mean
//! CPU time of the main-world schedule (everything from `First` to `Last`, which includes this
//! plugin's systems but not the GPU or the render world), then exits. The wall-clock time is
//! capped by the display on some platforms, so compare the CPU time. The window shows the
//! frame rate while it runs.

use bevy::asset::AssetPlugin;
use bevy::diagnostic::{DiagnosticsStore, FrameTimeDiagnosticsPlugin};
use bevy::prelude::*;
use bevy::window::PresentMode;
use spine2d_bevy::{SkeletonSettings, Spine2dPlugin, SpineInitial, SpineLod, SpineSprite};
use std::time::Instant;

const WARMUP_FRAMES: u32 = 120;
const MEASURED_FRAMES: u32 = 600;
/// The window the skeletons are fitted into, in world units.
const VIEW_WIDTH: f32 = 1280.0;
const VIEW_HEIGHT: f32 = 720.0;
/// Height of the skeleton at scale 1, a little generous so neighbours do not overlap.
const SKELETON_HEIGHT: f32 = 700.0;

#[derive(Resource)]
struct Count(usize);

/// When the current frame's main-world schedule started, and the sum over measured frames.
#[derive(Resource)]
struct MainWorldTime {
    started: Instant,
    total_secs: f32,
    frames: u32,
}

fn main() {
    let assets = std::env::var("SPINE_ASSETS_DIR").expect("set SPINE_ASSETS_DIR");
    let count = std::env::var("SPINE_COUNT")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(500);
    App::new()
        .insert_resource(Count(count))
        .insert_resource(MainWorldTime {
            started: Instant::now(),
            total_secs: 0.0,
            frames: 0,
        })
        .add_plugins((
            DefaultPlugins
                .set(AssetPlugin {
                    file_path: assets,
                    ..default()
                })
                .set(WindowPlugin {
                    primary_window: Some(Window {
                        present_mode: PresentMode::AutoNoVsync,
                        ..default()
                    }),
                    ..default()
                }),
            Spine2dPlugin,
            FrameTimeDiagnosticsPlugin::default(),
        ))
        .add_systems(Startup, setup)
        .add_systems(First, start_frame_clock)
        .add_systems(Update, (measure, show_fps))
        .add_systems(Last, stop_frame_clock)
        .run();
}

/// The text in the corner of the window that shows the frame rate.
#[derive(Component)]
struct FpsText;

fn setup(mut commands: Commands, assets: Res<AssetServer>, count: Res<Count>) {
    commands.spawn(Camera2d);
    commands.spawn((
        FpsText,
        Text::new(""),
        BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.7)),
        Node {
            position_type: PositionType::Absolute,
            top: Val::Px(8.0),
            left: Val::Px(8.0),
            padding: UiRect::all(Val::Px(6.0)),
            ..default()
        },
    ));
    let skeleton = assets
        .load_builder()
        .with_settings(|s: &mut SkeletonSettings| {
            s.atlas = Some("spineboy-pma.atlas".into());
        })
        .load("spineboy-pro.skel");
    // Fit the grid to the window so every skeleton is on screen, whatever the count.
    let columns = (count.0 as f32 * VIEW_WIDTH / VIEW_HEIGHT).sqrt().ceil() as usize;
    let rows = count.0.div_ceil(columns);
    let (cell_width, cell_height) = (VIEW_WIDTH / columns as f32, VIEW_HEIGHT / rows as f32);
    let scale = cell_height.min(cell_width * 2.0) / SKELETON_HEIGHT;
    for index in 0..count.0 {
        let (column, row) = (index % columns, index / columns);
        let mut skeleton_entity = commands.spawn((
            SpineSprite(skeleton.clone()),
            SpineInitial {
                animation: Some("run".into()),
                looping: true,
                ..default()
            },
            Transform::from_xyz(
                (column as f32 + 0.5) * cell_width - VIEW_WIDTH / 2.0,
                VIEW_HEIGHT / 2.0 - (row as f32 + 0.5) * cell_height - cell_height * 0.4,
                0.0,
            )
            .with_scale(Vec3::splat(scale)),
        ));
        if std::env::var_os("SPINE_LOD").is_some() {
            skeleton_entity.insert(SpineLod::default());
        }
    }
}

fn start_frame_clock(mut clock: ResMut<MainWorldTime>) {
    clock.started = Instant::now();
}

fn stop_frame_clock(mut clock: ResMut<MainWorldTime>, frame: Res<bevy::diagnostic::FrameCount>) {
    if frame.0 > WARMUP_FRAMES {
        clock.total_secs += clock.started.elapsed().as_secs_f32();
        clock.frames += 1;
    }
}

fn measure(
    time: Res<Time<Real>>,
    count: Res<Count>,
    clock: Res<MainWorldTime>,
    mut frame: Local<u32>,
    mut total: Local<f32>,
    mut exit: MessageWriter<AppExit>,
) {
    *frame += 1;
    if *frame <= WARMUP_FRAMES {
        return;
    }
    *total += time.delta_secs();
    if *frame == WARMUP_FRAMES + MEASURED_FRAMES {
        println!(
            "{} skeletons: {:.3} ms wall, {:.3} ms main-world CPU per frame",
            count.0,
            *total / MEASURED_FRAMES as f32 * 1000.0,
            clock.total_secs / clock.frames.max(1) as f32 * 1000.0
        );
        exit.write(AppExit::Success);
    }
}

/// Refreshes the frame rate text a few times a second.
fn show_fps(
    time: Res<Time<Real>>,
    count: Res<Count>,
    diagnostics: Res<DiagnosticsStore>,
    lod_states: Query<&SpineLod>,
    mut since_update: Local<f32>,
    mut text: Single<&mut Text, With<FpsText>>,
) {
    *since_update += time.delta_secs();
    if *since_update < 0.25 {
        return;
    }
    *since_update = 0.0;
    let value = |path| {
        diagnostics
            .get(path)
            .and_then(|diagnostic| diagnostic.smoothed())
            .unwrap_or(0.0)
    };
    let (total, states) = lod_states.iter().fold((0, 0), |(total, states), lod| {
        (total + lod.interval(), states + 1)
    });
    let lod = if states == 0 {
        "off".to_owned()
    } else {
        format!(
            "on, updates every {:.1} frames on average",
            total as f32 / states as f32
        )
    };
    text.0 = format!(
        "{} skeletons   LOD {lod}\n{:.1} fps   {:.1} ms",
        count.0,
        value(&FrameTimeDiagnosticsPlugin::FPS),
        value(&FrameTimeDiagnosticsPlugin::FRAME_TIME),
    );
}

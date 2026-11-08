//! Shows the animations of the Spine example skeletons, one skeleton at a time.
//!
//! `SPINE_ASSETS_DIR` is a folder with one sub-folder per example of spine-runtimes (`spineboy`,
//! `raptor`, `alien`, `tank`, `coin`, `mix-and-match`), each holding its `export` files;
//! `bench/setup-assets.sh` makes `bench/assets` that way.
//!
//! Click a name at the top (or press 1 to 6) to show another skeleton, and click an animation at
//! the bottom to play it. The list of animations is read from the loaded asset.
//!
//! Spineboy aims at the mouse: a child entity with `SpineDrive` moves the `crosshair` bone, and the
//! skeleton's own IK constraints turn the arm to it (choose the `aim` animation).

use bevy::asset::AssetPlugin;
use bevy::picking::events::PointerPress;
use bevy::picking::hover::Hovered;
use bevy::picking::pointer::PointerButton;
use bevy::prelude::*;
use bevy::ui::Pressed;
use bevy::ui_widgets::Button;
use bevy::window::{PrimaryWindow, WindowResolution};
use spine2d_bevy::{
    SkeletonAsset, SkeletonSettings, Spine, Spine2dPlugin, SpineDrive, SpineInitial, SpineSprite,
};

const VIEW_WIDTH: f32 = 1280.0;
const VIEW_HEIGHT: f32 = 720.0;

/// One skeleton of the viewer: how to load it and where to put it in the window.
struct Example {
    name: &'static str,
    /// The animation that plays first.
    start: &'static str,
    /// The skin to show, for a skeleton whose default skin is empty.
    skin: Option<&'static str>,
    scale: f32,
    /// Where the origin of the skeleton goes, in world units.
    origin: Vec2,
    handle: Handle<SkeletonAsset>,
}

#[derive(Resource)]
struct Library(Vec<Example>);

/// Which example is on screen and which animation it plays.
#[derive(Resource, Default)]
struct Shown {
    index: usize,
    animation: String,
}

/// The skeleton that is on screen.
#[derive(Component)]
struct OnScreen;

/// The skeleton aims at the mouse.
#[derive(Component)]
struct Aims;

/// The entity that places the `crosshair` bone.
#[derive(Component)]
struct Crosshair;

/// What a button chooses.
#[derive(Component)]
enum Choice {
    Example(usize),
    Animation(String),
}

/// The row that holds the animation buttons.
#[derive(Component)]
struct AnimationBar;

fn main() {
    // Bevy looks for a relative asset folder next to the crate, so make it absolute.
    let assets =
        std::path::absolute(std::env::var("SPINE_ASSETS_DIR").expect("set SPINE_ASSETS_DIR"))
            .expect("the current folder is known");
    App::new()
        .insert_resource(ClearColor(Color::srgb(0.12, 0.14, 0.19)))
        .init_resource::<Shown>()
        .add_plugins((
            DefaultPlugins
                .set(AssetPlugin {
                    file_path: assets.to_string_lossy().into_owned(),
                    ..default()
                })
                .set(WindowPlugin {
                    primary_window: Some(Window {
                        title: "spine2d-bevy showcase".into(),
                        resolution: WindowResolution::new(VIEW_WIDTH as u32, VIEW_HEIGHT as u32),
                        ..default()
                    }),
                    ..default()
                }),
            Spine2dPlugin,
        ))
        .add_systems(Startup, setup)
        .add_observer(press_button)
        .add_systems(
            Update,
            (
                press_keys,
                show_animation_buttons,
                paint_buttons,
                aim_at_mouse,
            ),
        )
        .run();
}

fn load(
    assets: &AssetServer,
    name: &'static str,
    start: &'static str,
    skin: Option<&'static str>,
    scale: f32,
    origin: Vec2,
) -> Example {
    let atlas = format!("{name}/{name}-pma.atlas");
    let handle = assets
        .load_builder()
        .with_settings(move |settings: &mut SkeletonSettings| {
            settings.atlas = Some(atlas.clone());
            settings.default_mix = 0.15;
        })
        .load(format!("{name}/{name}-pro.skel"));
    Example {
        name,
        start,
        skin,
        scale,
        origin,
        handle,
    }
}

fn setup(mut commands: Commands, assets: Res<AssetServer>) {
    commands.spawn(Camera2d);
    let library = Library(vec![
        load(
            &assets,
            "spineboy",
            "idle",
            None,
            0.62,
            Vec2::new(0.0, -300.0),
        ),
        load(
            &assets,
            "raptor",
            "walk",
            None,
            0.38,
            Vec2::new(60.0, -280.0),
        ),
        load(&assets, "alien", "run", None, 0.85, Vec2::new(0.0, -230.0)),
        load(&assets, "tank", "shoot", None, 0.22, Vec2::new(5.0, -190.0)),
        load(
            &assets,
            "coin",
            "animation",
            None,
            1.2,
            Vec2::new(0.0, -10.0),
        ),
        load(
            &assets,
            "mix-and-match",
            "idle",
            Some("full-skins/boy"),
            0.55,
            Vec2::new(0.0, -300.0),
        ),
    ]);

    commands
        .spawn(Node {
            position_type: PositionType::Absolute,
            top: Val::Px(12.0),
            width: Val::Percent(100.0),
            justify_content: JustifyContent::Center,
            column_gap: Val::Px(8.0),
            ..default()
        })
        .with_children(|bar| {
            for (index, example) in library.0.iter().enumerate() {
                button(bar, example.name, Choice::Example(index));
            }
        });
    commands.spawn((
        AnimationBar,
        Node {
            position_type: PositionType::Absolute,
            bottom: Val::Px(14.0),
            width: Val::Percent(100.0),
            justify_content: JustifyContent::Center,
            flex_wrap: FlexWrap::Wrap,
            column_gap: Val::Px(8.0),
            row_gap: Val::Px(8.0),
            ..default()
        },
    ));

    show(&mut commands, &library.0[0]);
    commands.insert_resource(Shown {
        index: 0,
        animation: library.0[0].start.into(),
    });
    commands.insert_resource(library);
}

/// A button that carries what it chooses. The widget keeps its pressed state for the colors;
/// `press_button` acts on it.
fn button(parent: &mut ChildSpawnerCommands, label: &str, choice: Choice) {
    parent
        .spawn((
            Button,
            Hovered::default(),
            choice,
            Node {
                padding: UiRect::axes(Val::Px(14.0), Val::Px(7.0)),
                ..default()
            },
            BackgroundColor(Color::srgb(0.2, 0.23, 0.31)),
        ))
        .with_child((
            Text::new(label),
            TextFont {
                font_size: bevy::text::FontSize::Px(17.0),
                ..default()
            },
        ));
}

/// Puts the skeleton of `example` on screen.
fn show(commands: &mut Commands, example: &Example) {
    let mut skeleton = commands.spawn((
        OnScreen,
        SpineSprite(example.handle.clone()),
        SpineInitial {
            skin: example.skin.map(Into::into),
            animation: Some(example.start.into()),
            looping: true,
        },
        Transform::from_translation(example.origin.extend(0.0))
            .with_scale(Vec3::splat(example.scale)),
    ));
    if example.name == "spineboy" {
        skeleton.insert(Aims).with_children(|child| {
            child.spawn((
                Crosshair,
                SpineDrive::bone("crosshair"),
                Transform::default(),
            ));
        });
    }
}

/// Takes the skeleton on screen away and shows example `index`.
fn switch(
    commands: &mut Commands,
    library: &Library,
    shown: &mut Shown,
    old: &Query<Entity, With<OnScreen>>,
    index: usize,
) {
    for entity in old {
        commands.entity(entity).despawn();
    }
    show(commands, &library.0[index]);
    shown.index = index;
    shown.animation = library.0[index].start.into();
}

/// A left press (or a touch) on a name switches the skeleton, on an animation plays it. The
/// widget's own `Activate` fires for any mouse button, so the press is read here instead.
fn press_button(
    press: On<PointerPress>,
    mut commands: Commands,
    library: Res<Library>,
    mut shown: ResMut<Shown>,
    old: Query<Entity, With<OnScreen>>,
    choices: Query<&Choice>,
    mut spine: Spine<With<OnScreen>>,
) {
    if press.button != PointerButton::Primary {
        return;
    }
    let Ok(choice) = choices.get(press.entity) else {
        return;
    };
    match choice {
        Choice::Example(index) => switch(&mut commands, &library, &mut shown, &old, *index),
        Choice::Animation(name) => {
            for mut skeleton in spine.iter_mut() {
                if let Err(error) = skeleton.animation().set_animation_by_name(0, name, true) {
                    warn!("{error}");
                }
            }
            shown.animation = name.clone();
        }
    }
}

/// The keys 1 to 6 switch the skeleton.
fn press_keys(
    mut commands: Commands,
    keys: Res<ButtonInput<KeyCode>>,
    library: Res<Library>,
    mut shown: ResMut<Shown>,
    old: Query<Entity, With<OnScreen>>,
) {
    let digits = [
        KeyCode::Digit1,
        KeyCode::Digit2,
        KeyCode::Digit3,
        KeyCode::Digit4,
        KeyCode::Digit5,
        KeyCode::Digit6,
    ];
    if let Some(index) = digits
        .iter()
        .position(|key| keys.just_pressed(*key))
        .filter(|index| *index < library.0.len())
    {
        switch(&mut commands, &library, &mut shown, &old, index);
    }
}

/// Lists the animations of the skeleton on screen as buttons, once its asset has loaded.
fn show_animation_buttons(
    mut commands: Commands,
    library: Res<Library>,
    shown: Res<Shown>,
    assets: Res<Assets<SkeletonAsset>>,
    bar: Single<Entity, With<AnimationBar>>,
    existing: Query<(Entity, &Choice)>,
    mut listed: Local<Option<usize>>,
) {
    if *listed == Some(shown.index) {
        return;
    }
    let Some(asset) = assets.get(&library.0[shown.index].handle) else {
        return;
    };
    for (entity, choice) in &existing {
        if matches!(choice, Choice::Animation(_)) {
            commands.entity(entity).despawn();
        }
    }
    commands.entity(*bar).with_children(|bar| {
        for animation in &asset.data().animations {
            button(
                bar,
                animation.name(),
                Choice::Animation(animation.name().to_owned()),
            );
        }
    });
    *listed = Some(shown.index);
}

/// Colors the buttons: the ones that are chosen now, and the ones under the pointer.
fn paint_buttons(
    shown: Res<Shown>,
    // `Has<Pressed>` is a plain `bool`: whether the button has the `Pressed` component.
    mut buttons: Query<(&Hovered, Has<Pressed>, &Choice, &mut BackgroundColor), With<Button>>,
) {
    for (hovered, pressed, choice, mut color) in &mut buttons {
        let chosen = match choice {
            Choice::Example(index) => *index == shown.index,
            Choice::Animation(name) => *name == shown.animation,
        };
        color.0 = match (pressed, hovered.get(), chosen) {
            (true, _, _) => Color::srgb(0.5, 0.6, 0.9),
            (false, true, _) => Color::srgb(0.3, 0.35, 0.5),
            (false, false, true) => Color::srgb(0.25, 0.45, 0.7),
            (false, false, false) => Color::srgb(0.2, 0.23, 0.31),
        };
    }
}

/// Puts the crosshair where the mouse is, in the skeleton's own space, so the skeleton aims at it
/// whichever way it is placed.
fn aim_at_mouse(
    window: Single<&Window, With<PrimaryWindow>>,
    camera: Single<(&Camera, &GlobalTransform), With<Camera2d>>,
    skeleton: Query<&Transform, (With<Aims>, Without<Crosshair>)>,
    mut crosshair: Query<&mut Transform, With<Crosshair>>,
) {
    let (camera, camera_transform) = *camera;
    let (Ok(skeleton), Ok(mut crosshair)) = (skeleton.single(), crosshair.single_mut()) else {
        return;
    };
    let Some(world) = window
        .cursor_position()
        .and_then(|cursor| camera.viewport_to_world_2d(camera_transform, cursor).ok())
    else {
        return;
    };
    let local = skeleton
        .compute_affine()
        .inverse()
        .transform_point3(world.extend(0.0));
    crosshair.translation = Vec3::new(local.x, local.y, 0.0);
}

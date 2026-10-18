//! One animated skeleton; press space to jump. Set `SPINE_ASSETS_DIR` to a folder with
//! `spineboy-pro.skel` and `spineboy-pma.atlas` (the `examples/spineboy/export` folder of
//! spine-runtimes).

use bevy::asset::AssetPlugin;
use bevy::prelude::*;
use spine2d_bevy::{SkeletonSettings, Spine, Spine2dPlugin, SpineInitial, SpineSprite};

fn main() {
    let assets = std::env::var("SPINE_ASSETS_DIR").expect("set SPINE_ASSETS_DIR");
    App::new()
        .add_plugins((
            DefaultPlugins.set(AssetPlugin {
                file_path: assets,
                ..default()
            }),
            Spine2dPlugin,
        ))
        .add_systems(Startup, setup)
        .add_systems(Update, jump_on_space)
        .run();
}

fn setup(mut commands: Commands, assets: Res<AssetServer>) {
    commands.spawn(Camera2d);
    let skeleton = assets
        .load_builder()
        .with_settings(|s: &mut SkeletonSettings| {
            s.atlas = Some("spineboy-pma.atlas".into());
            s.default_mix = 0.2;
        })
        .load("spineboy-pro.skel");
    commands.spawn((
        SpineSprite(skeleton),
        SpineInitial {
            animation: Some("walk".into()),
            looping: true,
            ..default()
        },
        Transform::from_xyz(0.0, -250.0, 0.0).with_scale(Vec3::splat(0.5)),
    ));
}

fn jump_on_space(keys: Res<ButtonInput<KeyCode>>, mut spine: Spine) {
    if !keys.just_pressed(KeyCode::Space) {
        return;
    }
    for mut skeleton in spine.iter_mut() {
        let animation = skeleton.animation();
        if let Err(error) = animation.set_animation_by_name(0, "jump", false) {
            warn!("{error}");
        }
        if let Err(error) = animation.add_animation_by_name(0, "walk", true, 0.0) {
            warn!("{error}");
        }
    }
}

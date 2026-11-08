// Spine Runtimes License Agreement
// Last updated April 5, 2025. Replaces all prior versions.
//
// Copyright (c) 2013-2025, Esoteric Software LLC
//
// Integration of the Spine Runtimes into software or otherwise creating
// derivative works of the Spine Runtimes is permitted under the terms and
// conditions of Section 2 of the Spine Editor License Agreement:
// http://esotericsoftware.com/spine-editor-license
//
// Otherwise, it is permitted to integrate the Spine Runtimes into software
// or otherwise create derivative works of the Spine Runtimes (collectively,
// "Products"), provided that each user of the Products must obtain their own
// Spine Editor license and redistribution of the Products in any form must
// include this license and copyright notice.
//
// THE SPINE RUNTIMES ARE PROVIDED BY ESOTERIC SOFTWARE LLC "AS IS" AND ANY
// EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED
// WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
// DISCLAIMED. IN NO EVENT SHALL ESOTERIC SOFTWARE LLC BE LIABLE FOR ANY
// DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES
// (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES,
// BUSINESS INTERRUPTION, OR LOSS OF USE, DATA, OR PROFITS) HOWEVER CAUSED AND
// ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
// (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF
// THE SPINE RUNTIMES, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
//
// Unofficial Rust port of the Spine 4.3 runtime (spine-cpp). Not an official Spine runtime.

//! The systems of this plugin that sit around the shared ones of `spine2d-ecs`: they create
//! skeletons once their asset has loaded and keep the markers the shared systems read in step with
//! the components you set.

use bevy::asset::{AssetEvent, AssetId, Assets};
use bevy::ecs::change_detection::DetectChangesMut;
use bevy::ecs::component::Component;
use bevy::ecs::entity::Entity;
use bevy::ecs::hierarchy::Children;
use bevy::ecs::message::MessageReader;
use bevy::ecs::query::{Changed, With, Without};
use bevy::ecs::system::{Commands, EntityCommands, Local, Query, Res};
use bevy::time::Time;
use spine2d_core::{AnimationState, AnimationStateData, Physics, Skeleton, SkeletonData};
use spine2d_ecs::systems::{
    advance_skeleton, pose_skeleton, set_bone_world_transform, transform_skeleton,
};
use spine2d_ecs::{
    SpineAnimation, SpineCacheStale, SpineData, SpineDriver, SpineEventChannel, SpineLod,
    SpinePhysics, SpineProcess, SpineSkeleton, SpineStep,
};
use tracing::warn;

use crate::assets::SkeletonAsset;
use crate::components::{SpineInitial, SpineSprite, SpineUpdateMode};

/// Builds the pose and the animation state of a skeleton made from `data`, with the initial skin
/// and animation applied. Both hold no data of their own: the systems find `data` and `mixes`
/// through the asset id the entity keeps. Unknown skin or animation names are logged and skipped.
fn build_skeleton(
    data: &SkeletonData,
    mixes: &AnimationStateData,
    initial: &SpineInitial,
) -> (Skeleton, AnimationState) {
    let mut pose = Skeleton::detached(data);
    let mut state = AnimationState::detached();
    if let Some(skin) = &initial.skin {
        if !pose.as_borrow(data).set_skin_by_name(skin) {
            warn!("skin {skin} not found");
        }
    }
    if let Some(animation) = &initial.animation {
        if let Err(error) =
            state
                .as_borrow(mixes, data)
                .set_animation_by_name(0, animation, initial.looping)
        {
            warn!("{error}");
        }
    }
    let mut bpose = pose.as_borrow(data);
    bpose.setup_pose();
    state.apply(&mut bpose);
    bpose.update_world_transform(Physics::Reset);
    drop(bpose);
    (pose, state)
}

/// Gives `entity` the marker the shared systems use to move it in `mode`.
fn set_update_mode(entity: &mut EntityCommands, mode: SpineUpdateMode) {
    entity.remove::<(SpineProcess, SpinePhysics)>();
    match mode {
        SpineUpdateMode::Frame => entity.insert(SpineProcess),
        SpineUpdateMode::Fixed => entity.insert(SpinePhysics),
    };
}

/// What `init_sprites` reads of a sprite that has no skeleton yet.
type Waiting = (
    Entity,
    &'static SpineSprite,
    &'static SpineUpdateMode,
    Option<&'static SpineInitial>,
);

/// Creates the skeleton of every [`SpineSprite`] whose asset has finished loading. Sprites whose
/// asset is not ready yet are simply tried again next frame.
pub(crate) fn init_sprites(
    mut commands: Commands,
    assets: Res<Assets<SkeletonAsset>>,
    channel: Res<SpineEventChannel>,
    sprites: Query<Waiting, Without<SpineSkeleton>>,
) {
    let no_initial = SpineInitial::default();
    for (entity, sprite, mode, initial) in &sprites {
        let Some(asset) = assets.get(&sprite.0) else {
            continue;
        };
        let (pose, mut state) =
            build_skeleton(asset.data(), asset.mixes(), initial.unwrap_or(&no_initial));
        channel.listen(&mut state, entity);
        let mut entity = commands.entity(entity);
        entity.insert((
            SpineSkeleton::new(pose),
            SpineAnimation::new(state),
            SpineData(sprite.0.id()),
            SpineCacheStale,
        ));
        set_update_mode(&mut entity, *mode);
    }
}

/// What `advance_pose_and_transform` needs of a skeleton.
type Moving = (
    Entity,
    &'static SpineData<AssetId<SkeletonAsset>>,
    &'static mut SpineSkeleton,
    &'static mut SpineAnimation,
    Option<&'static mut SpineLod>,
    Option<&'static SpineStep>,
    Option<&'static Children>,
);

/// Advances the skeletons marked `M` by the frame time, poses them from their animations and works
/// out their world transforms, one skeleton after the other. A skeleton with a [`SpineLod`] that
/// skips this frame is left alone.
///
/// The shared systems do this in three passes: `update_state`, `apply_state` and
/// `update_transforms`. With thousands of skeletons a pass reads more memory than the processor
/// caches hold, so each later pass reads the bones of every skeleton from memory again. Doing all
/// of it for a skeleton before the next one uses its bones while they are still cached. The work
/// is the shared functions' own; only the loop is joined. The bones that [`SpineDriver`]s place
/// are set between posing and the world transforms.
pub fn advance_pose_and_transform<M: Component>(
    time: Res<Time>,
    assets: Res<Assets<SkeletonAsset>>,
    mut frame: Local<u32>,
    mut warned: Local<bool>,
    drivers: Query<&SpineDriver>,
    mut skeletons: Query<Moving, With<M>>,
) {
    *frame = frame.wrapping_add(1);
    for (entity, key, mut skeleton, mut animation, mut lod, step, children) in &mut skeletons {
        let Some(asset) = assets.get(key.0) else {
            if !std::mem::replace(&mut *warned, true) {
                warn!("a skeleton's asset is gone; it is not moved");
            }
            continue;
        };
        let elapsed = match step {
            Some(step) if step.is_manual() => step.delta(),
            Some(step) => time.delta_secs() + step.delta(),
            None => time.delta_secs(),
        };
        let delta = match lod.as_mut() {
            None => elapsed,
            Some(lod) => match lod.tick(elapsed, *frame, entity) {
                Some(delta) => delta,
                None => continue,
            },
        };
        let data = asset.data();
        advance_skeleton(&mut skeleton, &mut animation, delta);
        pose_skeleton(&mut skeleton, &mut animation, data);
        if let Some(children) = children {
            let mut view = skeleton.as_borrow(data);
            for driver in drivers.iter_many(children.iter()).matched() {
                set_bone_world_transform(&mut view, driver.bone(), driver.transform);
            }
        }
        transform_skeleton(&mut skeleton, data);
    }
}

/// The skeletons whose [`SpineUpdateMode`] was just set.
type ModeChanged = (With<SpineSkeleton>, Changed<SpineUpdateMode>);

/// Moves skeletons to the schedule of their [`SpineUpdateMode`] when it changes.
pub(crate) fn sync_update_mode(
    mut commands: Commands,
    skeletons: Query<(Entity, &SpineUpdateMode), ModeChanged>,
) {
    for (entity, mode) in &skeletons {
        set_update_mode(&mut commands.entity(entity), *mode);
    }
}

/// Flags the skeletons of every asset that was changed, so they rebuild their update order in
/// the next frame. Any change counts, not only the ones that touch constraints: the rebuild is
/// cheap and only happens when someone edits an asset.
pub(crate) fn flag_modified_assets(
    mut events: MessageReader<AssetEvent<SkeletonAsset>>,
    mut modified: Local<Vec<AssetId<SkeletonAsset>>>,
    mut skeletons: Query<(&SpineData<AssetId<SkeletonAsset>>, &mut SpineCacheStale)>,
) {
    modified.extend(events.read().filter_map(|event| match event {
        AssetEvent::Modified { id } => Some(*id),
        AssetEvent::Added { .. }
        | AssetEvent::Removed { .. }
        | AssetEvent::Unused { .. }
        | AssetEvent::LoadedWithDependencies { .. } => None,
    }));
    if modified.is_empty() {
        return;
    }
    for (key, mut stale) in &mut skeletons {
        if modified.contains(&key.0) {
            stale.set_changed();
        }
    }
    modified.clear();
}

#[cfg(test)]
mod tests {
    use bevy::app::{App, PostUpdate, TaskPoolPlugin};
    use bevy::asset::{AssetApp, AssetPlugin, Handle};
    use bevy::ecs::resource::Resource;
    use bevy::ecs::schedule::IntoScheduleConfigs;
    use bevy::ecs::system::ResMut;
    use spine2d_ecs::init_spine_resources;

    use super::*;
    use crate::assets::test_support::two_animation_data;

    /// An app that runs the systems of this module in `PostUpdate`, unordered against the asset
    /// messages, so the tests must not depend on the frame an asset change arrives in.
    fn app() -> App {
        spine2d_core::set_y_down(false);
        let mut app = App::new();
        init_spine_resources(app.world_mut());
        app.add_plugins((TaskPoolPlugin::default(), AssetPlugin::default()))
            .init_asset::<SkeletonAsset>()
            .add_systems(
                PostUpdate,
                (init_sprites, sync_update_mode, flag_modified_assets),
            );
        app
    }

    fn assets(app: &mut App) -> bevy::ecs::world::Mut<'_, Assets<SkeletonAsset>> {
        app.world_mut().resource_mut::<Assets<SkeletonAsset>>()
    }

    /// Adds an asset and returns its handle.
    fn add_asset(app: &mut App) -> Handle<SkeletonAsset> {
        assets(app).add(SkeletonAsset::for_tests(two_animation_data()))
    }

    #[test]
    fn a_sprite_waits_for_its_asset_and_is_created_once_it_exists() {
        let mut app = app();
        let handle = assets(&mut app).reserve_handle();
        let sprite = app.world_mut().spawn(SpineSprite(handle.clone())).id();

        app.update();
        assert!(app.world().get::<SpineSkeleton>(sprite).is_none());

        assets(&mut app)
            .insert(handle.id(), SkeletonAsset::for_tests(two_animation_data()))
            .expect("a reserved id accepts its asset");
        app.update();

        let entity = app.world().entity(sprite);
        assert!(entity.contains::<SpineSkeleton>());
        assert!(entity.contains::<SpineAnimation>());
        assert_eq!(
            entity
                .get::<SpineData<AssetId<SkeletonAsset>>>()
                .map(|key| key.0),
            Some(handle.id())
        );
    }

    #[test]
    fn the_initial_animation_starts_on_track_zero() {
        let mut app = app();
        let handle = add_asset(&mut app);
        let sprite = app
            .world_mut()
            .spawn((
                SpineSprite(handle),
                SpineInitial {
                    animation: Some("walk".into()),
                    looping: true,
                    ..Default::default()
                },
            ))
            .id();

        app.update();

        let state = app
            .world()
            .get::<SpineAnimation>(sprite)
            .expect("the skeleton was created");
        let playing = state
            .track(0)
            .and_then(|entry| state.entry(entry))
            .map(|entry| entry.animation().name().to_owned());
        assert_eq!(playing.as_deref(), Some("walk"));
    }

    #[test]
    fn unknown_initial_names_are_skipped_and_the_skeleton_is_still_created() {
        let mut app = app();
        let handle = add_asset(&mut app);
        let sprite = app
            .world_mut()
            .spawn((
                SpineSprite(handle),
                SpineInitial {
                    skin: Some("missing".into()),
                    animation: Some("missing".into()),
                    looping: false,
                },
            ))
            .id();

        app.update();

        let entity = app.world().entity(sprite);
        assert!(entity.contains::<SpineSkeleton>());
        let state = entity.get::<SpineAnimation>().expect("created");
        assert!(state.track(0).is_none());
    }

    #[test]
    fn frame_is_the_default_mode() {
        let mut app = app();
        let handle = add_asset(&mut app);
        let sprite = app.world_mut().spawn(SpineSprite(handle)).id();

        app.update();

        let entity = app.world().entity(sprite);
        assert!(entity.contains::<SpineProcess>());
        assert!(!entity.contains::<SpinePhysics>());
    }

    #[test]
    fn a_fixed_sprite_starts_in_the_physics_mode() {
        let mut app = app();
        let handle = add_asset(&mut app);
        let sprite = app
            .world_mut()
            .spawn((SpineSprite(handle), SpineUpdateMode::Fixed))
            .id();

        app.update();

        let entity = app.world().entity(sprite);
        assert!(entity.contains::<SpinePhysics>());
        assert!(!entity.contains::<SpineProcess>());
    }

    #[test]
    fn changing_the_mode_swaps_the_marker() {
        let mut app = app();
        let handle = add_asset(&mut app);
        let sprite = app.world_mut().spawn(SpineSprite(handle)).id();
        app.update();
        app.update();

        *app.world_mut()
            .get_mut::<SpineUpdateMode>(sprite)
            .expect("required by the sprite") = SpineUpdateMode::Fixed;
        app.update();

        let entity = app.world().entity(sprite);
        assert!(entity.contains::<SpinePhysics>());
        assert!(!entity.contains::<SpineProcess>());
    }

    #[derive(Resource, Default)]
    struct Flagged(Vec<Entity>);

    fn collect_flagged(
        mut flagged: ResMut<Flagged>,
        stale: Query<Entity, Changed<SpineCacheStale>>,
    ) {
        flagged.0.extend(stale.iter());
    }

    #[test]
    fn changing_an_asset_flags_only_the_skeletons_that_use_it() {
        let mut app = app();
        app.init_resource::<Flagged>()
            .add_systems(PostUpdate, collect_flagged.after(flag_modified_assets));
        let first = add_asset(&mut app);
        let second = add_asset(&mut app);
        let on_first = app.world_mut().spawn(SpineSprite(first.clone())).id();
        let on_second = app.world_mut().spawn(SpineSprite(second)).id();
        // The first frame creates the skeletons, which flags each once; the second sees that.
        for _ in 0..3 {
            app.update();
        }
        app.world_mut().resource_mut::<Flagged>().0.clear();
        app.update();
        assert!(app.world().resource::<Flagged>().0.is_empty());

        assets(&mut app)
            .get_mut(&first)
            .expect("the asset is stored")
            .set_mix("idle", "walk", 0.5);
        // The change reaches `flag_modified_assets` in this frame or the next, depending on
        // where the schedule puts it relative to the asset messages.
        app.update();
        app.update();

        let flagged = &app.world().resource::<Flagged>().0;
        assert!(flagged.contains(&on_first));
        assert!(!flagged.contains(&on_second));
    }
}

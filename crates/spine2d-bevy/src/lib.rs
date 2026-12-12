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

//! Bevy plugin for the spine2d Spine 4.3 runtime.
//!
//! Add [`Spine2dPlugin`], load a skeleton file and spawn an entity with [`SpineSprite`]. The
//! plugin creates the rest once the asset has loaded, animates the skeleton every frame and, with
//! the `render` feature, draws it.
//!
//! - React to what a skeleton does by observing [`SpineEventFired`].
//! - Choose when a skeleton advances with [`SpineUpdateMode`], and let small ones update less
//!   often with [`SpineLod`].
//! - Track the drawn area with [`SpineBounds`].
//!
//! The systems run in `PostUpdate` (and for [`SpineUpdateMode::Fixed`] skeletons in
//! `FixedPostUpdate`), in the order of [`SpineSystems`], before Bevy propagates transforms. Order
//! your own systems against those sets, for example `.before(SpineSystems::Update)`. The
//! [`SpineSystems::Transforms`] set advances the skeletons, poses them from their animations and
//! works out their world transforms in one pass (the pass is joined because thousands of skeletons
//! do not fit in the processor caches), and their events are triggered right after it.
//!
//! Change a skeleton through [`Spine`], and the data every skeleton of an asset shares through
//! `Assets<SkeletonAsset>`: a change to the asset is seen by all of them.

pub mod access;
pub mod assets;
#[cfg(feature = "render")]
mod blend;
pub mod components;
pub mod events;
mod follow;
#[cfg(feature = "render")]
pub mod lod;
mod resource;
mod systems;

#[cfg(feature = "render")]
mod geometry;
#[cfg(feature = "render")]
mod pipeline;

use bevy::app::{App, FixedPostUpdate, Plugin, PostUpdate};
use bevy::asset::{AssetApp, AssetEventSystems};
#[cfg(feature = "render")]
use bevy::camera::visibility::VisibilitySystems;
use bevy::ecs::schedule::{IntoScheduleConfigs, SystemSet};
use bevy::transform::TransformSystems;
use spine2d_ecs::systems::{clear_steps, rebuild_stale_caches, update_bounds};
use spine2d_ecs::{init_spine_resources, SpinePhysics, SpineProcess};

use crate::resource::BevySource;

pub use access::{Bones, Constraints, SkeletonMut, Skins, Slots, Spine, SpineMut};
pub use assets::{SkeletonAsset, SkeletonLoadError, SkeletonLoader, SkeletonSettings};
pub use components::{SpineDrive, SpineFollow, SpineInitial, SpineSprite, SpineUpdateMode};
pub use events::SpineEventFired;
#[cfg(feature = "render")]
pub use geometry::SpineGeometry;
pub use spine2d_ecs::{CustomEvent, SpineBounds, SpineEvent, SpineEventKind, SpineLod};

/// The stages a skeleton goes through each frame, in order. Order your systems against them.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, SystemSet)]
pub enum SpineSystems {
    /// Rebuilds the update order of skeletons whose constraints or asset were edited.
    Update,
    /// Advances the skeletons, poses them from their animations and works out their world
    /// transforms. Events are triggered right after it.
    Transforms,
    /// Places the children that follow bones ([`SpineFollow`]).
    Follow,
    /// Updates [`SpineBounds`].
    Bounds,
    /// Ends what only lasts one frame.
    Cleanup,
}

/// The sets of this plugin that sit around the stages of [`SpineSystems`].
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, SystemSet)]
pub enum SpineBevySystems {
    /// Creates the skeletons whose asset has loaded, and applies changes to
    /// [`SpineUpdateMode`] and to assets. Runs before [`SpineSystems::Update`].
    Init,
    /// Measures the size of skeletons on screen for [`SpineLod`]. Runs before
    /// [`SpineSystems::Update`].
    Lod,
    /// Builds the geometry to draw, from the skeletons that are visible. Runs after Bevy has
    /// propagated transforms and decided what is visible.
    Geometry,
}

/// Adds Spine skeleton loading, animation and events to an app.
#[derive(Clone, Copy, Debug, Default)]
pub struct Spine2dPlugin;

impl Plugin for Spine2dPlugin {
    fn build(&self, app: &mut App) {
        // Bevy's world is y-up; the core defaults to y-down. This is a process-wide switch.
        spine2d_core::set_y_down(false);
        init_spine_resources(app.world_mut());
        app.init_asset::<SkeletonAsset>()
            .init_asset_loader::<SkeletonLoader>();
        register_types(app);
        add_frame_systems(app);
        add_fixed_systems(app);
        #[cfg(feature = "render")]
        add_render_systems(app);
    }
}

/// Registers the reflected components, so inspectors and scenes can use them without Bevy's
/// automatic registration.
fn register_types(app: &mut App) {
    app.register_type::<SpineSprite>()
        .register_type::<SpineInitial>()
        .register_type::<SpineUpdateMode>()
        .register_type::<SpineFollow>()
        .register_type::<SpineDrive>()
        .register_type::<SpineLod>()
        .register_type::<SpineBounds>();
}

/// The systems of skeletons that advance with the frame, in `PostUpdate`. Only the orderings that
/// matter are set, so independent systems may run side by side.
fn add_frame_systems(app: &mut App) {
    app.configure_sets(
        PostUpdate,
        (
            // Before `AssetEventSystems`, not after: with `bevy_ui_widgets` (in Bevy's default
            // plugins) the asset events run after transform propagation, so a set between the
            // two cannot be scheduled. `init_sprites` reads the assets directly; an asset change
            // reaches `flag_modified_assets` one frame later.
            SpineBevySystems::Init
                .before(AssetEventSystems)
                .before(SpineSystems::Update),
            (SpineSystems::Update, SpineSystems::Transforms)
                .chain()
                .before(TransformSystems::Propagate),
            SpineSystems::Follow
                .after(SpineSystems::Transforms)
                .before(TransformSystems::Propagate),
            SpineSystems::Bounds.after(SpineSystems::Transforms),
            SpineSystems::Cleanup.after(SpineSystems::Transforms),
        ),
    )
    .add_systems(
        PostUpdate,
        (
            (
                systems::init_sprites,
                systems::sync_update_mode,
                systems::flag_modified_assets,
            )
                .in_set(SpineBevySystems::Init),
            (follow::create_followers, follow::create_drivers)
                .after(systems::init_sprites)
                .in_set(SpineBevySystems::Init),
            rebuild_stale_caches::<BevySource<'static>>.in_set(SpineSystems::Update),
            systems::advance_pose_and_transform::<SpineProcess>.in_set(SpineSystems::Transforms),
            follow::follow_bones.in_set(SpineSystems::Follow),
            follow::sync_drivers.before(SpineSystems::Transforms),
            events::forward_events.after(SpineSystems::Transforms),
            update_bounds.in_set(SpineSystems::Bounds),
            clear_steps::<SpineProcess>.in_set(SpineSystems::Cleanup),
        ),
    );
}

/// The systems of skeletons that advance with the fixed timestep, in `FixedPostUpdate`: the
/// stages that move a skeleton. Bounds and followers are handled in `PostUpdate` for all of them.
fn add_fixed_systems(app: &mut App) {
    app.configure_sets(
        FixedPostUpdate,
        (
            (SpineSystems::Update, SpineSystems::Transforms).chain(),
            SpineSystems::Cleanup.after(SpineSystems::Transforms),
        ),
    )
    .add_systems(
        FixedPostUpdate,
        (
            rebuild_stale_caches::<BevySource<'static>>.in_set(SpineSystems::Update),
            systems::advance_pose_and_transform::<SpinePhysics>.in_set(SpineSystems::Transforms),
            follow::sync_drivers.before(SpineSystems::Transforms),
            clear_steps::<SpinePhysics>.in_set(SpineSystems::Cleanup),
        ),
    );
}

/// The systems that measure skeletons for [`SpineLod`] and draw them.
#[cfg(feature = "render")]
fn add_render_systems(app: &mut App) {
    app.init_resource::<geometry::SpineGeometry>()
        .configure_sets(
            PostUpdate,
            (
                SpineBevySystems::Lod.before(SpineSystems::Update),
                SpineBevySystems::Geometry
                    .after(TransformSystems::Propagate)
                    .after(VisibilitySystems::CheckVisibility),
            ),
        )
        .add_systems(
            PostUpdate,
            (
                lod::update_lod.in_set(SpineBevySystems::Lod),
                geometry::init_culling
                    .after(systems::init_sprites)
                    .in_set(SpineBevySystems::Init),
                geometry::build_geometry.in_set(SpineBevySystems::Geometry),
            ),
        )
        .add_plugins(pipeline::SpineRenderPlugin);
}

/// An app and helpers for the tests of this crate.
#[cfg(test)]
pub(crate) mod test_support {
    use std::time::Duration;

    use bevy::app::{App, TaskPoolPlugin};
    use bevy::asset::{AssetApp, AssetPlugin, Assets};
    use bevy::ecs::bundle::Bundle;
    use bevy::ecs::entity::Entity;
    use bevy::time::Time;
    use spine2d_ecs::{init_spine_resources, SpineSkeleton};

    use super::*;
    use crate::assets::test_support::rig_data;

    /// An app with the systems of the frame and the fixed schedules and a manual clock.
    pub(crate) fn app() -> App {
        spine2d_core::set_y_down(false);
        let mut app = App::new();
        init_spine_resources(app.world_mut());
        app.add_plugins((TaskPoolPlugin::default(), AssetPlugin::default()))
            .init_asset::<SkeletonAsset>();
        add_frame_systems(&mut app);
        add_fixed_systems(&mut app);
        app
    }

    /// Spawns a sprite of the test rig with `extra` components and creates its skeleton.
    pub(crate) fn spawn_rig(app: &mut App, extra: impl Bundle) -> Entity {
        let handle = app
            .world_mut()
            .resource_mut::<Assets<SkeletonAsset>>()
            .add(SkeletonAsset::for_tests(rig_data()));
        let sprite = app.world_mut().spawn((SpineSprite(handle), extra)).id();
        app.update();
        sprite
    }

    /// Moves the clock forward without running a frame.
    pub(crate) fn advance_clock(app: &mut App, seconds: f32) {
        app.world_mut()
            .resource_mut::<Time>()
            .advance_by(Duration::from_secs_f32(seconds));
    }

    /// The world rotation of the root bone of a skeleton.
    pub(crate) fn root_rotation(app: &App, sprite: Entity) -> f32 {
        let skeleton = app
            .world()
            .get::<SpineSkeleton>(sprite)
            .expect("the skeleton was created");
        skeleton.bones()[0].applied_pose().world_rotation_x()
    }
}

#[cfg(test)]
mod tests {
    use bevy::app::FixedPostUpdate;

    use super::test_support::{advance_clock, app, root_rotation, spawn_rig};
    use super::*;

    fn turning(app: &mut App, mode: SpineUpdateMode) -> bevy::ecs::entity::Entity {
        spawn_rig(
            app,
            (
                mode,
                SpineInitial {
                    animation: Some("turn".into()),
                    ..Default::default()
                },
            ),
        )
    }

    #[test]
    fn a_frame_skeleton_follows_the_frame_time() {
        let mut app = app();
        let sprite = turning(&mut app, SpineUpdateMode::Frame);
        let start = root_rotation(&app, sprite);

        advance_clock(&mut app, 0.5);
        app.update();

        assert!((root_rotation(&app, sprite) - start - 45.0).abs() < 0.01);
    }

    #[test]
    fn a_fixed_skeleton_ignores_frames_and_moves_in_the_fixed_schedule() {
        let mut app = app();
        let sprite = turning(&mut app, SpineUpdateMode::Fixed);
        let start = root_rotation(&app, sprite);

        advance_clock(&mut app, 0.5);
        app.update();
        assert_eq!(root_rotation(&app, sprite), start);

        app.world_mut().run_schedule(FixedPostUpdate);

        assert!((root_rotation(&app, sprite) - start - 45.0).abs() < 0.01);
    }

    #[test]
    fn a_skeleton_with_lod_skips_frames_and_keeps_its_time() {
        let mut app = app();
        let mut lod = SpineLod::default();
        lod.set_interval(3);
        let sprite = spawn_rig(
            &mut app,
            (
                lod,
                SpineInitial {
                    animation: Some("turn".into()),
                    ..Default::default()
                },
            ),
        );
        let mut rotations = vec![root_rotation(&app, sprite)];

        for _ in 0..9 {
            advance_clock(&mut app, 0.1);
            app.update();
            rotations.push(root_rotation(&app, sprite));
        }

        let skipped = rotations
            .windows(2)
            .filter(|pair| pair[0] == pair[1])
            .count();
        let last = *rotations.last().expect("recorded");
        assert!(skipped >= 4, "only {skipped} frames were skipped");
        assert!(
            last <= 81.0 + 0.01,
            "the skeleton ran ahead of the clock: {last}"
        );
        assert!(last >= 54.0, "the skipped time was lost: {last}");
    }

    #[test]
    fn registers_reflected_components() {
        use std::any::TypeId;

        use bevy::ecs::reflect::{AppTypeRegistry, ReflectComponent};

        let mut app = App::new();
        register_types(&mut app);

        let registry = app.world().resource::<AppTypeRegistry>().read();
        for (name, type_id) in [
            ("SpineSprite", TypeId::of::<SpineSprite>()),
            ("SpineInitial", TypeId::of::<SpineInitial>()),
            ("SpineUpdateMode", TypeId::of::<SpineUpdateMode>()),
            ("SpineFollow", TypeId::of::<SpineFollow>()),
            ("SpineDrive", TypeId::of::<SpineDrive>()),
            ("SpineLod", TypeId::of::<SpineLod>()),
            ("SpineBounds", TypeId::of::<SpineBounds>()),
        ] {
            assert!(
                registry
                    .get_type_data::<ReflectComponent>(type_id)
                    .is_some(),
                "{name} is not registered as a reflected component"
            );
        }
    }
}

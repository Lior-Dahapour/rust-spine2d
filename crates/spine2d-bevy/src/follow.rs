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

//! Children of a skeleton that follow a bone ([`SpineFollow`]) or place one ([`SpineDrive`]).
//!
//! The requests only name a bone, and the shared systems need the bone resolved against the
//! skeleton, so a system turns each request into the working component once the skeleton exists.

use bevy::asset::{AssetId, Assets};
use bevy::ecs::entity::Entity;
use bevy::ecs::hierarchy::ChildOf;
use bevy::ecs::query::{Changed, With, Without};
use bevy::ecs::system::{Commands, Query, Res};
use bevy::math::{Affine2, Mat4, Vec4};
use bevy::transform::components::Transform;
use spine2d_ecs::{SpineData, SpineDriver, SpineFollower, SpineSkeleton};
use tracing::warn;

use crate::assets::SkeletonAsset;
use crate::components::{SpineDrive, SpineFollow};

/// What the systems read of a skeleton to resolve a bone name.
type Rig = (
    &'static SpineSkeleton,
    &'static SpineData<AssetId<SkeletonAsset>>,
);

/// A follow request that has not been resolved yet.
type Waiting = (
    Entity,
    &'static SpineFollow,
    &'static ChildOf,
    &'static Transform,
);

/// A drive request that has not been resolved yet.
type Driving = (
    Entity,
    &'static SpineDrive,
    &'static ChildOf,
    &'static Transform,
);

/// `transform` with its placement replaced by `placement`, a world transform in skeleton space
/// (the columns are the x axis, the y axis and the origin). The `z` stays what it was.
fn placed(transform: &Transform, placement: Affine2) -> Transform {
    let axes = placement.matrix2;
    let origin = placement.translation;
    Transform::from_matrix(Mat4::from_cols(
        Vec4::new(axes.x_axis.x, axes.x_axis.y, 0.0, 0.0),
        Vec4::new(axes.y_axis.x, axes.y_axis.y, 0.0, 0.0),
        Vec4::Z,
        Vec4::new(origin.x, origin.y, transform.translation.z, 1.0),
    ))
}

/// The 2D placement `transform` stands for, as the shared systems take it.
fn placement_of(transform: &Transform) -> Affine2 {
    let affine = transform.compute_affine();
    Affine2::from_cols(
        affine.matrix3.x_axis.truncate(),
        affine.matrix3.y_axis.truncate(),
        affine.translation.truncate(),
    )
}

/// Turns each [`SpineFollow`] into a working follower once its parent skeleton exists, and places
/// the child on the bone right away.
pub(crate) fn create_followers(
    mut commands: Commands,
    assets: Res<Assets<SkeletonAsset>>,
    skeletons: Query<Rig>,
    requests: Query<Waiting, Without<SpineFollower>>,
) {
    for (entity, request, parent, transform) in &requests {
        // `|` in a `let` pattern binds `name` from whichever variant matches.
        let (SpineFollow::Bone(name) | SpineFollow::Slot(name)) = request;
        if name.is_empty() {
            continue;
        }
        let Ok((skeleton, key)) = skeletons.get(parent.parent()) else {
            continue;
        };
        let Some(asset) = assets.get(key.0) else {
            continue;
        };
        let follower = match request {
            SpineFollow::Bone(name) => SpineFollower::for_bone(skeleton, asset.data(), name),
            SpineFollow::Slot(name) => SpineFollower::for_slot(skeleton, asset.data(), name),
        };
        let mut entity = commands.entity(entity);
        match follower {
            Some(follower) => {
                let at = placed(transform, follower.transform());
                entity.insert((follower, at));
            }
            None => {
                warn!("cannot follow {request:?}: the skeleton has no such bone or slot");
                entity.remove::<SpineFollow>();
            }
        }
    }
}

/// Moves every follower onto its bone. A child is only touched when the bone moved.
pub(crate) fn follow_bones(
    skeletons: Query<&SpineSkeleton>,
    mut followers: Query<(&mut SpineFollower, &ChildOf, &mut Transform)>,
) {
    for (mut follower, parent, mut transform) in &mut followers {
        let Ok(skeleton) = skeletons.get(parent.parent()) else {
            continue;
        };
        if follower.follow(skeleton) {
            *transform = placed(&transform, follower.transform());
        }
    }
}

/// Turns each [`SpineDrive`] into a working driver once its parent skeleton exists.
pub(crate) fn create_drivers(
    mut commands: Commands,
    assets: Res<Assets<SkeletonAsset>>,
    skeletons: Query<&SpineData<AssetId<SkeletonAsset>>, With<SpineSkeleton>>,
    requests: Query<Driving, Without<SpineDriver>>,
) {
    for (entity, request, parent, transform) in &requests {
        if request.bone.is_empty() {
            continue;
        }
        let Some(asset) = skeletons
            .get(parent.parent())
            .ok()
            .and_then(|key| assets.get(key.0))
        else {
            continue;
        };
        let mut entity = commands.entity(entity);
        match SpineDriver::for_bone(asset.data(), &request.bone, placement_of(transform)) {
            Some(driver) => {
                entity.insert(driver);
            }
            None => {
                warn!(
                    "cannot drive {}: the skeleton has no such bone",
                    request.bone
                );
                entity.remove::<SpineDrive>();
            }
        }
    }
}

/// Hands the transform of every child that was moved to its driver, which the next `Transforms`
/// stage places the bone with.
pub(crate) fn sync_drivers(mut drivers: Query<(&mut SpineDriver, &Transform), Changed<Transform>>) {
    for (mut driver, transform) in &mut drivers {
        driver.transform = placement_of(transform);
    }
}

#[cfg(test)]
mod tests {
    use bevy::app::App;
    use bevy::ecs::system::RunSystemOnce;
    use bevy::math::Vec2;

    use super::*;
    use crate::components::SpineSprite;
    use crate::test_support::{app, spawn_rig};

    /// Spawns a child of `skeleton` with `request` at `transform`.
    fn child(
        app: &mut App,
        skeleton: Entity,
        request: impl bevy::ecs::bundle::Bundle,
        transform: Transform,
    ) -> Entity {
        app.world_mut()
            .spawn((request, transform, ChildOf(skeleton)))
            .id()
    }

    fn translation(app: &App, entity: Entity) -> Vec2 {
        let at = app
            .world()
            .get::<Transform>(entity)
            .expect("has a transform")
            .translation;
        Vec2::new(at.x, at.y)
    }

    #[test]
    fn a_follower_takes_the_world_position_of_its_slots_bone_and_keeps_its_z() {
        let mut app = app();
        let skeleton = spawn_rig(&mut app, ());
        let follower = child(
            &mut app,
            skeleton,
            SpineFollow::slot("hand"),
            Transform::from_xyz(0.0, 0.0, 3.0),
        );

        app.update();

        assert_eq!(translation(&app, follower), Vec2::new(10.0, 0.0));
        let z = app
            .world()
            .get::<Transform>(follower)
            .map(|t| t.translation.z);
        assert_eq!(z, Some(3.0));
    }

    #[test]
    fn a_follower_of_a_bone_by_name_is_placed() {
        let mut app = app();
        let skeleton = spawn_rig(&mut app, ());
        let follower = child(
            &mut app,
            skeleton,
            SpineFollow::bone("target"),
            Transform::default(),
        );

        app.update();

        assert_eq!(translation(&app, follower), Vec2::new(20.0, 0.0));
    }

    #[test]
    fn an_unknown_name_removes_the_request() {
        let mut app = app();
        let skeleton = spawn_rig(&mut app, ());
        let follower = child(
            &mut app,
            skeleton,
            SpineFollow::bone("missing"),
            Transform::default(),
        );

        app.update();

        let entity = app.world().entity(follower);
        assert!(!entity.contains::<SpineFollow>());
        assert!(!entity.contains::<SpineFollower>());
    }

    #[test]
    fn empty_names_wait_until_a_name_is_set() {
        let mut app = app();
        let skeleton = spawn_rig(&mut app, ());
        let follower = child(
            &mut app,
            skeleton,
            SpineFollow::default(),
            Transform::default(),
        );
        let driver = child(
            &mut app,
            skeleton,
            SpineDrive::default(),
            Transform::default(),
        );
        app.update();
        assert!(app.world().entity(follower).contains::<SpineFollow>());
        assert!(app.world().entity(driver).contains::<SpineDrive>());

        app.world_mut()
            .entity_mut(follower)
            .insert(SpineFollow::slot("hand"));
        app.world_mut()
            .entity_mut(driver)
            .insert(SpineDrive::bone("target"));
        app.update();

        assert_eq!(translation(&app, follower), Vec2::new(10.0, 0.0));
        assert!(app.world().entity(driver).contains::<SpineDriver>());
    }

    #[test]
    fn a_follower_waits_for_its_skeleton_to_be_created() {
        let mut app = app();
        let handle = app
            .world_mut()
            .resource_mut::<Assets<SkeletonAsset>>()
            .reserve_handle();
        let skeleton = app.world_mut().spawn(SpineSprite(handle.clone())).id();
        let follower = child(
            &mut app,
            skeleton,
            SpineFollow::bone("arm"),
            Transform::default(),
        );
        app.update();
        assert!(app.world().get::<SpineFollower>(follower).is_none());

        app.world_mut()
            .resource_mut::<Assets<SkeletonAsset>>()
            .insert(
                handle.id(),
                SkeletonAsset::for_tests(crate::assets::test_support::rig_data()),
            )
            .expect("a reserved id accepts its asset");
        app.update();
        app.update();

        assert_eq!(translation(&app, follower), Vec2::new(10.0, 0.0));
    }

    #[test]
    fn a_driver_places_its_bone_where_the_child_is() {
        let mut app = app();
        let skeleton = spawn_rig(&mut app, ());
        let driver = child(
            &mut app,
            skeleton,
            SpineDrive::bone("target"),
            Transform::from_xyz(5.0, 7.0, 0.0),
        );
        app.update();

        app.world_mut()
            .get_mut::<Transform>(driver)
            .expect("has a transform")
            .translation = bevy::math::Vec3::new(30.0, -4.0, 0.0);
        app.update();

        let at = app
            .world_mut()
            .run_system_once(move |skeletons: Query<&SpineSkeleton>| {
                let skeleton = skeletons.get(skeleton).expect("created");
                skeleton.bones()[2].applied_pose().world_position()
            })
            .expect("the system could run");
        assert!((at.x - 30.0).abs() < 0.01 && (at.y + 4.0).abs() < 0.01);
    }

    #[test]
    fn an_unknown_bone_removes_the_drive_request() {
        let mut app = app();
        let skeleton = spawn_rig(&mut app, ());
        let driver = child(
            &mut app,
            skeleton,
            SpineDrive::bone("missing"),
            Transform::default(),
        );

        app.update();

        let entity = app.world().entity(driver);
        assert!(!entity.contains::<SpineDrive>());
        assert!(!entity.contains::<SpineDriver>());
    }

    #[test]
    fn a_placement_round_trips_through_a_transform() {
        let transform = Transform::from_xyz(3.0, 4.0, 9.0)
            .with_rotation(bevy::math::Quat::from_rotation_z(0.5));

        let back = placed(
            &Transform::from_xyz(0.0, 0.0, 9.0),
            placement_of(&transform),
        );

        assert!(back.translation.abs_diff_eq(transform.translation, 1e-5));
        assert!(back.rotation.abs_diff_eq(transform.rotation, 1e-5));
    }
}

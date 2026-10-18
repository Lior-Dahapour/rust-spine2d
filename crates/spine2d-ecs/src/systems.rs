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

//! The functions and systems that act on a skeleton, which every engine integration shares. How
//! they are put in a loop, and in what order, is up to each engine.
//!
//! Everything shares data only through components and resources. The only clock is the [`bevy_time::Time`]
//! resource, which the engine integration advances once per update.

use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::query::{Changed, With};
use bevy_ecs::system::{Commands, Local, Query, StaticSystemParam, SystemParamItem};
use glam::Affine2;
use spine2d_core::skeleton::BorrowedSkeleton;
use spine2d_core::{AnimationState, BoneId, Physics, Skeleton, SkeletonData};
use spine2d_render::compute_bounds;
use tracing::warn;

use crate::components::{SpineBounds, SpineCacheStale, SpineData, SpineSkeleton, SpineStep};
use crate::resource::SpineResource;

/// The data stored under `key`. A key with no data (removed from the store) makes the system skip
/// that skeleton; `warned` makes the first one in a system's lifetime log, so a skeleton whose
/// data is gone does not log every frame.
pub fn data_or_warn<'a, R: SpineResource>(
    source: &'a SystemParamItem<R>,
    key: R::Key,
    warned: &mut bool,
) -> Option<&'a SkeletonData> {
    let data = R::skeleton_data(source, key);
    if data.is_none() && !*warned {
        *warned = true;
        warn!("a skeleton's data is not in the store; skipping the skeleton");
    }
    data
}

/// Rebuilds the update order of the skeletons whose constraints were edited since this system last
/// ran. It matches on [`SpineCacheStale`] alone, with no mode filter, so a skeleton that is paused,
/// manual or skipped by LOD at the time of the edit is still found.
pub fn rebuild_stale_caches<R: SpineResource>(
    source: StaticSystemParam<R>,
    mut warned: Local<bool>,
    mut stale: Query<(&SpineData<R::Key>, &mut SpineSkeleton), Changed<SpineCacheStale>>,
) {
    for (key, mut skeleton) in &mut stale {
        if let Some(data) = data_or_warn::<R>(&source, key.0, &mut warned) {
            skeleton.as_borrow(data).update_cache();
        }
    }
}

/// Removes the [`SpineStep`] of the skeletons marked `M` once the frame has moved them, and the
/// marker that only the step added.
pub fn clear_steps<M: Component>(
    mut commands: Commands,
    steps: Query<(Entity, &SpineStep), With<M>>,
) {
    for (entity, step) in &steps {
        let mut entity = commands.entity(entity);
        entity.remove::<SpineStep>();
        if step.is_manual() {
            entity.remove::<M>();
        }
    }
}

/// Advances one skeleton's clock and its animation state by `delta` seconds.
///
/// The animation state scales its own delta; the skeleton's clock (physics) must run at the same
/// speed, so it is scaled here.
pub fn advance_skeleton(pose: &mut Skeleton, state: &mut AnimationState, delta: f32) {
    pose.update_time(delta * state.time_scale);
    state.update(delta);
}

/// Poses one skeleton from its animation tracks.
pub fn pose_skeleton(pose: &mut Skeleton, state: &mut AnimationState, data: &SkeletonData) {
    state.apply(&mut pose.as_borrow(data));
}

/// Computes the world transforms of one skeleton.
pub fn transform_skeleton(pose: &mut Skeleton, data: &SkeletonData) {
    pose.as_borrow(data).update_world_transform(Physics::Update);
}

/// Places `bone` at `transform`, a world transform in skeleton space (the columns are the bone's x
/// axis, y axis and origin), and works out the local pose that makes the next world transform
/// computation give the same placement. The bone's parent is taken as it is now, so a parent that
/// moves in the same frame moves the bone with it.
pub fn set_bone_world_transform(skeleton: &mut BorrowedSkeleton, bone: BoneId, transform: Affine2) {
    let pose = skeleton.bone_mut(bone).applied_pose_mut();
    pose.a = transform.matrix2.x_axis.x;
    pose.c = transform.matrix2.x_axis.y;
    pose.b = transform.matrix2.y_axis.x;
    pose.d = transform.matrix2.y_axis.y;
    pose.world_x = transform.translation.x;
    pose.world_y = transform.translation.y;
    skeleton.update_bone_local_transform(bone);
    let local = skeleton.bone(bone).applied_pose().local;
    skeleton.bone_mut(bone).pose.local = local;
}

/// Keeps [`SpineBounds`] equal to the drawn area of its skeleton.
pub fn update_bounds(
    mut scratch: Local<Vec<f32>>,
    mut skeletons: Query<(&SpineSkeleton, &mut SpineBounds)>,
) {
    for (pose, mut bounds) in &mut skeletons {
        **bounds = compute_bounds(pose, &mut scratch, None);
    }
}

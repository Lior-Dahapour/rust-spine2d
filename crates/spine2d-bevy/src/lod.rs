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

//! Measures how big skeletons are on screen for [`SpineLod`], which lets small ones update less
//! often.
//!
//! Add [`SpineLod`] to a skeleton to opt in. Each frame the skeleton's height on screen is
//! measured and the skeleton is told: the smaller it is, the fewer frames it is animated on. Time
//! is accumulated across the skipped frames, so animations keep their speed. The skeletons that
//! update on a given frame are spread out by entity, so the work stays even.

use bevy::asset::{AssetId, Assets};
use bevy::camera::{Camera, Projection};
use bevy::ecs::system::{Query, Res};
use bevy::transform::components::GlobalTransform;
use spine2d_ecs::{SpineData, SpineLod};

use crate::assets::SkeletonAsset;

/// Pixels per world unit of the first camera that has a viewport and an orthographic view.
fn pixels_per_unit(cameras: &Query<(&Camera, &Projection)>) -> Option<f32> {
    cameras.iter().find_map(|(camera, projection)| {
        let Projection::Orthographic(ortho) = projection else {
            return None;
        };
        Some(camera.logical_viewport_size()?.y / ortho.area.height())
    })
}

/// How tall a skeleton of `data_height` setup units is on screen, in pixels.
fn on_screen_height(data_height: f32, scale_y: f32, pixels_per_unit: f32) -> f32 {
    data_height * scale_y.abs() * pixels_per_unit
}

/// Sets how often each skeleton with a [`SpineLod`] updates, from its size on screen. Skeletons
/// are always updated every frame when there is no orthographic camera to measure with.
pub fn update_lod(
    cameras: Query<(&Camera, &Projection)>,
    assets: Res<Assets<SkeletonAsset>>,
    mut skeletons: Query<(
        &mut SpineLod,
        &SpineData<AssetId<SkeletonAsset>>,
        &GlobalTransform,
    )>,
) {
    let scale = pixels_per_unit(&cameras);
    for (mut lod, key, transform) in &mut skeletons {
        let height = scale
            .zip(assets.get(key.0))
            .map(|(pixels_per_unit, asset)| {
                on_screen_height(asset.data().height, transform.scale().y, pixels_per_unit)
            });
        match height {
            Some(height) => lod.fit_height(height),
            None => lod.set_interval(1),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn height_grows_with_scale_and_zoom() {
        assert_eq!(on_screen_height(100.0, 1.0, 1.0), 100.0);
        assert_eq!(on_screen_height(100.0, 2.0, 1.5), 300.0);
    }

    #[test]
    fn a_flipped_skeleton_has_the_same_height() {
        assert_eq!(on_screen_height(100.0, -2.0, 1.0), 200.0);
    }
}

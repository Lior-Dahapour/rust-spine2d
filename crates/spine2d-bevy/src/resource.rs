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

//! How the shared systems find the data of a skeleton: in the [`SkeletonAsset`] its entity points
//! at.

use bevy::asset::{AssetId, Assets};
use bevy::ecs::system::{Res, SystemParam, SystemParamItem};
use spine2d_core::{AnimationStateData, SkeletonData};
use spine2d_ecs::SpineResource;

use crate::assets::SkeletonAsset;

/// The skeleton assets, as the systems of `spine2d-ecs` read them. A skeleton entity holds the id
/// of its asset, and each frame the systems look the data and the mix settings up through it, so
/// nothing is copied or shared by reference count.
#[derive(SystemParam)]
pub(crate) struct BevySource<'w> {
    assets: Res<'w, Assets<SkeletonAsset>>,
}

impl SpineResource for BevySource<'static> {
    type Key = AssetId<SkeletonAsset>;

    fn skeleton_data<'a>(
        resource: &'a SystemParamItem<Self>,
        key: Self::Key,
    ) -> Option<&'a SkeletonData> {
        resource.assets.get(key).map(SkeletonAsset::data)
    }

    fn mix_table<'a>(
        resource: &'a SystemParamItem<Self>,
        key: Self::Key,
    ) -> Option<&'a AnimationStateData> {
        resource.assets.get(key).map(SkeletonAsset::mixes)
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::SystemState;
    use bevy::ecs::world::World;

    use super::*;
    use crate::assets::test_support::two_animation_data;

    fn world_with_asset() -> (World, AssetId<SkeletonAsset>) {
        let mut world = World::new();
        world.insert_resource(Assets::<SkeletonAsset>::default());
        let mut asset = SkeletonAsset::for_tests(two_animation_data());
        asset.set_mix("idle", "walk", 0.5);
        let id = world
            .resource_mut::<Assets<SkeletonAsset>>()
            .add(asset)
            .id();
        (world, id)
    }

    #[test]
    fn reads_data_and_mixes_through_the_asset_id() {
        let (mut world, id) = world_with_asset();
        let mut state = SystemState::<BevySource>::new(&mut world);

        let source = state.get(&world).expect("the assets resource exists");

        let data = BevySource::skeleton_data(&source, id).expect("the asset is stored");
        let mixes = BevySource::mix_table(&source, id).expect("the asset is stored");
        assert!(data.find_animation("walk").is_some());
        assert_eq!(mixes.mix("idle", "walk"), 0.5);
    }

    #[test]
    fn a_changed_asset_is_seen_on_the_next_read() {
        let (mut world, id) = world_with_asset();
        let mut state = SystemState::<BevySource>::new(&mut world);
        world
            .resource_mut::<Assets<SkeletonAsset>>()
            .get_mut(id)
            .expect("the asset is stored")
            .set_mix("idle", "walk", 0.9);

        let source = state.get(&world).expect("the assets resource exists");

        let mixes = BevySource::mix_table(&source, id).expect("the asset is stored");
        assert_eq!(mixes.mix("idle", "walk"), 0.9);
    }

    #[test]
    fn an_unknown_id_has_no_data() {
        let (mut world, _) = world_with_asset();
        // The id of an asset that was stored and removed again is certain to name nothing.
        let missing = {
            let mut assets = world.resource_mut::<Assets<SkeletonAsset>>();
            let id = assets
                .add(SkeletonAsset::for_tests(two_animation_data()))
                .id();
            assets.remove(id);
            id
        };
        let mut state = SystemState::<BevySource>::new(&mut world);

        let source = state.get(&world).expect("the assets resource exists");

        assert!(BevySource::skeleton_data(&source, missing).is_none());
    }
}

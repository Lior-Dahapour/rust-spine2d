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

//! Reading and changing skeletons from your systems.
//!
//! A skeleton is made of a pose (bones, slots, constraints) and an animation state, and both need
//! the skeleton data of their asset to look things up by name. [`SkeletonMut`] pairs them with it,
//! and is what you work with:
//!
//! ```ignore
//! fn aim(mut spine: Spine<With<Hero>>) {
//!     for mut skeleton in spine.iter_mut() {
//!         skeleton.animation().set_animation_by_name(0, "aim", true).ok();
//!         if let Some(bone) = skeleton.bones_mut().get_mut("head") {
//!             bone.pose.local.rotation += 5.0;
//!         }
//!     }
//! }
//! ```
//!
//! [`Spine`] is the system parameter for it; its type parameter is any query filter, so
//! `Spine<(With<Hero>, Without<Ground>)>` reaches only those. To use your own `Query`, ask for
//! [`SpineMut`] and join the result with the assets by hand using [`SkeletonMut::new`].

use bevy::asset::{AssetId, Assets};
use bevy::ecs::change_detection::{DetectChangesMut, Mut};
use bevy::ecs::entity::Entity;
use bevy::ecs::query::{QueryData, QueryFilter};
use bevy::ecs::system::{Query, Res, SystemParam};
use spine2d_core::animation_state::BorrowedAnimationState;
use spine2d_core::skeleton::BorrowedSkeleton;
use spine2d_core::{Bone, Constraint, Skeleton, SkeletonData, Slot};
use spine2d_ecs::{SpineAnimation, SpineCacheStale, SpineData, SpineSkeleton};
use std::ops::{Deref, DerefMut};

use crate::assets::SkeletonAsset;

/// What a query needs of a skeleton to give it out as a [`SkeletonMut`].
#[derive(QueryData)]
#[query_data(mutable)]
pub struct SpineMut {
    entity: Entity,
    skeleton: &'static mut SpineSkeleton,
    animation: &'static mut SpineAnimation,
    stale: &'static mut SpineCacheStale,
    key: &'static SpineData<AssetId<SkeletonAsset>>,
}

/// A skeleton paired with its data, to read and change. Get it from [`Spine`].
///
/// It dereferences to the skeleton, so everything the core offers is there: `find_bone`,
/// `set_skin_by_name`, `setup_pose`, `update_world_transform`, and so on. The animation state is
/// [`SkeletonMut::animation`], and bones, slots, constraints and skins can be reached by name
/// through the groups [`SkeletonMut::bones_mut`], [`SkeletonMut::slots_mut`],
/// [`SkeletonMut::constraints_mut`] and [`SkeletonMut::skins_mut`].
pub struct SkeletonMut<'a> {
    entity: Entity,
    data: &'a SkeletonData,
    skeleton: BorrowedSkeleton<'a>,
    animation: BorrowedAnimationState<'a>,
    stale: Mut<'a, SpineCacheStale>,
}

impl<'a> SkeletonMut<'a> {
    /// Pairs what a [`SpineMut`] query gives with the data in `assets`. Returns `None` if the
    /// asset of the skeleton is gone.
    pub fn new(item: SpineMutItem<'a, '_>, assets: &'a Assets<SkeletonAsset>) -> Option<Self> {
        let asset = assets.get(item.key.0)?;
        let data = asset.data();
        let skeleton: &'a mut Skeleton = item.skeleton.into_inner();
        let animation = item.animation.into_inner();
        Some(SkeletonMut {
            entity: item.entity,
            data,
            skeleton: skeleton.as_borrow(data),
            animation: animation.as_borrow(asset.mixes(), data),
            stale: item.stale,
        })
    }

    /// The entity of the skeleton.
    pub fn entity(&self) -> Entity {
        self.entity
    }

    /// The setup data the skeleton was made from.
    pub fn data(&self) -> &'a SkeletonData {
        self.data
    }

    /// The animation state: tracks, queued animations and mixing. Starting an animation is
    /// `skeleton.animation().set_animation_by_name(0, "walk", true)`.
    pub fn animation(&mut self) -> &mut BorrowedAnimationState<'a> {
        &mut self.animation
    }

    /// The bones, by name.
    pub fn bones_mut(&mut self) -> Bones<'_> {
        Bones {
            data: self.data,
            skeleton: &mut self.skeleton,
        }
    }

    /// The slots, by name.
    pub fn slots_mut(&mut self) -> Slots<'_> {
        Slots {
            data: self.data,
            skeleton: &mut self.skeleton,
        }
    }

    /// The constraints, by name.
    ///
    /// Changing a value of a constraint (a mix, a softness) takes effect at once. Changing what it
    /// refers to (its target, source, slot or bone) changes the order the skeleton is updated in,
    /// so call [`SkeletonMut::rebuild_update_order`] afterwards.
    pub fn constraints_mut(&mut self) -> Constraints<'_> {
        Constraints {
            data: self.data,
            skeleton: &mut self.skeleton,
        }
    }

    /// The skins, by name.
    pub fn skins_mut(&mut self) -> Skins<'_> {
        Skins {
            data: self.data,
            skeleton: &mut self.skeleton,
        }
    }

    /// Has the skeleton work out the order it updates its bones and constraints in again, once, at
    /// the start of its next update. Call it after changing what a constraint refers to.
    pub fn rebuild_update_order(&mut self) {
        self.stale.set_changed();
    }
}

impl<'a> Deref for SkeletonMut<'a> {
    type Target = BorrowedSkeleton<'a>;

    fn deref(&self) -> &BorrowedSkeleton<'a> {
        &self.skeleton
    }
}

impl DerefMut for SkeletonMut<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.skeleton
    }
}

/// The bones of a skeleton, by name. Get it from [`SkeletonMut::bones_mut`].
pub struct Bones<'s> {
    data: &'s SkeletonData,
    skeleton: &'s mut Skeleton,
}

impl Bones<'_> {
    /// How many bones there are.
    pub fn len(&self) -> usize {
        self.data.bones.len()
    }

    /// Whether there are no bones.
    pub fn is_empty(&self) -> bool {
        self.data.bones.is_empty()
    }

    /// The bone called `name`.
    pub fn get(&self, name: &str) -> Option<&Bone> {
        let index = self.data.find_bone(name)?.index;
        self.skeleton.bones().get(index)
    }

    /// The bone called `name`, to change.
    pub fn get_mut(&mut self, name: &str) -> Option<&mut Bone> {
        let index = self.data.find_bone(name)?.index;
        self.skeleton.bones_mut().get_mut(index)
    }

    /// Every bone with its name, parents before children.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Bone)> {
        self.data
            .bones
            .iter()
            .map(|data| data.name.as_str())
            .zip(self.skeleton.bones())
    }

    /// Every bone with its name, to change, parents before children.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = (&str, &mut Bone)> {
        self.data
            .bones
            .iter()
            .map(|data| data.name.as_str())
            .zip(self.skeleton.bones_mut())
    }
}

/// The slots of a skeleton, by name. Get it from [`SkeletonMut::slots_mut`].
pub struct Slots<'s> {
    data: &'s SkeletonData,
    skeleton: &'s mut Skeleton,
}

impl Slots<'_> {
    /// How many slots there are.
    pub fn len(&self) -> usize {
        self.data.slots.len()
    }

    /// Whether there are no slots.
    pub fn is_empty(&self) -> bool {
        self.data.slots.is_empty()
    }

    /// The slot called `name`.
    pub fn get(&self, name: &str) -> Option<&Slot> {
        let index = self.data.find_slot(name)?.index;
        self.skeleton.slots().get(index)
    }

    /// The slot called `name`, to change.
    pub fn get_mut(&mut self, name: &str) -> Option<&mut Slot> {
        let index = self.data.find_slot(name)?.index;
        self.skeleton.slots_mut().get_mut(index)
    }

    /// Every slot with its name, in setup order (not draw order).
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Slot)> {
        self.data
            .slots
            .iter()
            .map(|data| data.name.as_str())
            .zip(self.skeleton.slots())
    }

    /// Every slot with its name, to change, in setup order (not draw order).
    pub fn iter_mut(&mut self) -> impl Iterator<Item = (&str, &mut Slot)> {
        self.data
            .slots
            .iter()
            .map(|data| data.name.as_str())
            .zip(self.skeleton.slots_mut())
    }
}

/// The constraints of a skeleton, by name. Get it from [`SkeletonMut::constraints_mut`].
pub struct Constraints<'s> {
    data: &'s SkeletonData,
    skeleton: &'s mut Skeleton,
}

impl Constraints<'_> {
    /// How many constraints there are.
    pub fn len(&self) -> usize {
        self.data.constraints.len()
    }

    /// Whether there are no constraints.
    pub fn is_empty(&self) -> bool {
        self.data.constraints.is_empty()
    }

    /// The constraint called `name`.
    pub fn get(&self, name: &str) -> Option<&Constraint> {
        let index = self.data.find_constraint(name)?;
        self.skeleton.constraints().get(index)
    }

    /// The constraint called `name`, to change. See [`SkeletonMut::constraints_mut`] for what
    /// changes need [`SkeletonMut::rebuild_update_order`].
    pub fn get_mut(&mut self, name: &str) -> Option<&mut Constraint> {
        let index = self.data.find_constraint(name)?;
        Some(self.skeleton.constraint_mut(index))
    }

    /// Every constraint with its name, in the order they were authored.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Constraint)> {
        self.data
            .constraints
            .iter()
            .map(|data| data.name())
            .zip(self.skeleton.constraints())
    }
}

/// The skins of a skeleton, by name. Get it from [`SkeletonMut::skins_mut`].
pub struct Skins<'s> {
    data: &'s SkeletonData,
    skeleton: &'s mut Skeleton,
}

impl Skins<'_> {
    /// The names of the skins the skeleton data has.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.data.skins.iter().map(|skin| skin.name())
    }

    /// The name of the skin that is shown, or `None` if only the default skin is.
    pub fn active(&self) -> Option<&str> {
        self.skeleton.skin().map(|skin| skin.name())
    }
}

/// Reaches the skeletons that match the filter `F`, each as a [`SkeletonMut`].
///
/// `Spine` needs exclusive access to the skeleton components, so a system that asks for it cannot
/// run at the same time as another that also does.
#[derive(SystemParam)]
pub struct Spine<'w, 's, F: QueryFilter + 'static = ()> {
    skeletons: Query<'w, 's, SpineMut, F>,
    assets: Res<'w, Assets<SkeletonAsset>>,
}

impl<F: QueryFilter + 'static> Spine<'_, '_, F> {
    /// The skeleton of `entity`, or `None` if it is not one that matches `F` and has been created.
    pub fn get_mut(&mut self, entity: Entity) -> Option<SkeletonMut<'_>> {
        let item = self.skeletons.get_mut(entity).ok()?;
        SkeletonMut::new(item, &self.assets)
    }

    /// The skeletons of `entities`, or `None` if any of them is not one that matches `F` and has
    /// been created, or if the same entity is listed twice.
    pub fn get_many_mut<const N: usize>(
        &mut self,
        entities: [Entity; N],
    ) -> Option<[SkeletonMut<'_>; N]> {
        let items = self.skeletons.get_many_mut(entities).ok()?;
        let assets: &Assets<SkeletonAsset> = &self.assets;
        let skeletons: Option<Vec<_>> = items
            .into_iter()
            .map(|item| SkeletonMut::new(item, assets))
            .collect();
        skeletons?.try_into().ok()
    }

    /// Every skeleton that matches `F` and has been created.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = SkeletonMut<'_>> {
        let assets: &Assets<SkeletonAsset> = &self.assets;
        self.skeletons
            .iter_mut()
            .filter_map(|item| SkeletonMut::new(item, assets))
    }
}

#[cfg(test)]
mod tests {
    use bevy::app::App;
    use bevy::ecs::component::Component;
    use bevy::ecs::query::With;
    use bevy::ecs::system::RunSystemOnce;
    use spine2d_core::Physics;

    use super::*;
    use crate::test_support::{advance_clock, app, root_rotation, spawn_rig};

    #[derive(Component)]
    struct Hero;

    fn run<T: 'static, M>(
        app: &mut App,
        system: impl bevy::ecs::system::IntoSystem<(), T, M>,
    ) -> T {
        app.world_mut()
            .run_system_once(system)
            .expect("the system could run")
    }

    #[test]
    fn bones_are_found_by_name() {
        let mut app = app();
        let sprite = spawn_rig(&mut app, ());

        let found = run(&mut app, move |mut spine: Spine| {
            let mut skeleton = spine.get_mut(sprite).expect("created");
            let bones = skeleton.bones_mut();
            (
                bones.len(),
                bones.get("arm").is_some(),
                bones.get("missing").is_some(),
                bones
                    .iter()
                    .map(|(name, _)| name.to_owned())
                    .collect::<Vec<_>>(),
            )
        });

        assert_eq!(found.0, 3);
        assert!(found.1);
        assert!(!found.2);
        assert_eq!(found.3, ["root", "arm", "target"]);
    }

    #[test]
    fn a_changed_bone_shows_after_the_world_transform_is_updated() {
        let mut app = app();
        let sprite = spawn_rig(&mut app, ());

        run(&mut app, move |mut spine: Spine| {
            let mut skeleton = spine.get_mut(sprite).expect("created");
            skeleton
                .bones_mut()
                .get_mut("root")
                .expect("the rig has a root")
                .pose
                .local
                .rotation = 30.0;
            skeleton.update_world_transform(Physics::Update);
        });

        assert!((root_rotation(&app, sprite) - 30.0).abs() < 0.01);
    }

    #[test]
    fn an_animation_started_through_the_accessor_plays() {
        let mut app = app();
        let sprite = spawn_rig(&mut app, ());
        run(&mut app, move |mut spine: Spine| {
            let mut skeleton = spine.get_mut(sprite).expect("created");
            skeleton
                .animation()
                .set_animation_by_name(0, "turn", false)
                .expect("the rig has a turn animation");
        });
        app.update();
        let start = root_rotation(&app, sprite);

        advance_clock(&mut app, 0.5);
        app.update();

        assert!((root_rotation(&app, sprite) - start - 45.0).abs() < 0.01);
    }

    #[test]
    fn slots_constraints_and_skins_are_found_by_name() {
        let mut app = app();
        let sprite = spawn_rig(&mut app, ());

        let found = run(&mut app, move |mut spine: Spine| {
            let mut skeleton = spine.get_mut(sprite).expect("created");
            let slot = skeleton.slots_mut().get("hand").is_some();
            let constraint = skeleton.constraints_mut().get("aim").is_some();
            let missing = skeleton.constraints_mut().get_mut("missing").is_some();
            let before = skeleton.skins_mut().active().map(str::to_owned);
            assert!(skeleton.set_skin_by_name("alt"));
            let after = skeleton.skins_mut().active().map(str::to_owned);
            let names: Vec<_> = skeleton.skins_mut().names().map(str::to_owned).collect();
            (slot, constraint, missing, before, after, names)
        });

        assert!(found.0);
        assert!(found.1);
        assert!(!found.2);
        assert_eq!(found.3, None);
        assert_eq!(found.4.as_deref(), Some("alt"));
        assert!(found.5.iter().any(|name| name == "alt"));
    }

    #[test]
    fn the_filter_picks_which_skeletons_are_reached() {
        let mut app = app();
        let hero = spawn_rig(&mut app, Hero);
        spawn_rig(&mut app, ());

        let everyone = run(&mut app, |mut spine: Spine| spine.iter_mut().count());
        let only_heroes = run(&mut app, |mut spine: Spine<With<Hero>>| {
            spine
                .iter_mut()
                .map(|skeleton| skeleton.entity())
                .collect::<Vec<_>>()
        });

        assert_eq!(everyone, 2);
        assert_eq!(only_heroes, [hero]);
    }

    #[test]
    fn several_skeletons_can_be_held_at_once() {
        let mut app = app();
        let first = spawn_rig(&mut app, ());
        let second = spawn_rig(&mut app, ());

        let (two, repeated) = run(&mut app, move |mut spine: Spine| {
            let two = spine.get_many_mut([first, second]).is_some();
            let repeated = spine.get_many_mut([first, first]).is_some();
            (two, repeated)
        });

        assert!(two);
        assert!(!repeated);
    }

    #[test]
    fn an_entity_that_is_not_a_skeleton_is_not_reached() {
        let mut app = app();
        let other = app.world_mut().spawn_empty().id();

        let reached = run(&mut app, move |mut spine: Spine| {
            spine.get_mut(other).is_some()
        });

        assert!(!reached);
    }

    #[test]
    fn a_skeleton_whose_asset_is_gone_is_not_reached() {
        let mut app = app();
        let sprite = spawn_rig(&mut app, ());
        let id = app
            .world()
            .get::<SpineData<AssetId<SkeletonAsset>>>(sprite)
            .expect("created")
            .0;
        app.world_mut()
            .resource_mut::<Assets<SkeletonAsset>>()
            .remove(id);

        let reached = run(&mut app, move |mut spine: Spine| {
            spine.get_mut(sprite).is_some()
        });

        assert!(!reached);
    }

    #[test]
    fn rebuilding_the_update_order_flags_the_skeleton() {
        let mut app = app();
        let sprite = spawn_rig(&mut app, ());
        let flagged_at = |app: &App| {
            app.world()
                .entity(sprite)
                .get_change_ticks::<SpineCacheStale>()
                .expect("created")
                .changed
        };
        let before = flagged_at(&app);

        run(&mut app, move |mut spine: Spine| {
            spine
                .get_mut(sprite)
                .expect("created")
                .rebuild_update_order();
        });

        assert_ne!(flagged_at(&app), before);
    }
}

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

//! The stages a skeleton goes through each frame, and the systems that move a skeleton in them.
//!
//! The extension runs the stages one at a time, because it has to call back into scripts between
//! some of them. The functions the systems call, and the other systems both engine crates share,
//! are in [`spine2d_ecs::systems`].

use spine2d_ecs::bevy_ecs::component::Component;
use spine2d_ecs::bevy_ecs::entity::Entity;
use spine2d_ecs::bevy_ecs::hierarchy::ChildOf;
use spine2d_ecs::bevy_ecs::query::{QueryData, With};
use spine2d_ecs::bevy_ecs::schedule::{IntoScheduleConfigs, Schedule, SystemSet};
use spine2d_ecs::bevy_ecs::system::{Local, Query, Res, StaticSystemParam};
use spine2d_ecs::bevy_time::Time;
use spine2d_ecs::systems::{
    advance_skeleton, clear_steps, data_or_warn, pose_skeleton, rebuild_stale_caches,
    set_bone_world_transform, transform_skeleton, update_bounds,
};
use spine2d_ecs::{
    SpineAnimation, SpineData, SpineDriver, SpineLod, SpineResource, SpineSkeleton, SpineStep,
};

/// The stages a skeleton goes through each frame, in order.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, SystemSet)]
pub enum SpineSystems {
    /// Applies the steps that nodes and scripts queued.
    Commands,
    /// Rebuilds the update order of skeletons whose constraints were edited, advances the time of
    /// animations, and decides which skeletons this frame processes.
    Update,
    /// Poses skeletons from their animations.
    Apply,
    /// Computes world transforms.
    Transforms,
    /// Places the nodes that follow bones. [`add_spine_stage`] adds nothing here; the extension adds
    /// the system that moves the nodes.
    Follow,
    /// Updates [`SpineBounds`].
    Bounds,
    /// Ends what only lasts one frame: the [`SpineStep`]s.
    Cleanup,
}

impl SpineSystems {
    /// Every stage, in the order they run.
    pub const ALL: [SpineSystems; 7] = [
        SpineSystems::Commands,
        SpineSystems::Update,
        SpineSystems::Apply,
        SpineSystems::Transforms,
        SpineSystems::Follow,
        SpineSystems::Bounds,
        SpineSystems::Cleanup,
    ];
}

/// Adds the systems of one stage to `schedule`.
///
/// `R` is how the engine stores skeleton data (see [`SpineResource`]), and `M` is the marker that
/// picks which skeletons the `Update`, `Apply` and `Transforms` stages move: [`SpineProcess`] or
/// [`SpinePhysics`]. The other stages ignore it.
///
/// Stages that run in separate schedules need the world to apply deferred changes in between,
/// which running a schedule does.
pub fn add_spine_stage<R: SpineResource, M: Component>(
    schedule: &mut Schedule,
    stage: SpineSystems,
) {
    match stage {
        // The extension adds the system that applies the steps nodes and scripts queued.
        SpineSystems::Commands => schedule,
        SpineSystems::Update => schedule.add_systems(
            (rebuild_stale_caches::<R>, update_state::<M>)
                .chain()
                .in_set(stage),
        ),
        SpineSystems::Apply => schedule.add_systems(apply_state::<R, M>.in_set(stage)),
        SpineSystems::Transforms => schedule.add_systems(
            (drive_bones::<R, M>, update_transforms::<R, M>)
                .chain()
                .in_set(stage),
        ),
        // The extension adds the system that moves the nodes.
        SpineSystems::Follow => schedule,
        SpineSystems::Bounds => schedule.add_systems(update_bounds.in_set(stage)),
        SpineSystems::Cleanup => schedule.add_systems(clear_steps::<M>.in_set(stage)),
    };
}

/// What `update_state` needs of a skeleton.
#[derive(QueryData)]
#[query_data(mutable)]
pub struct Advancing {
    entity: Entity,
    pose: &'static mut SpineSkeleton,
    animation: &'static mut SpineAnimation,
    lod: Option<&'static mut SpineLod>,
    step: Option<&'static SpineStep>,
}

/// Advances the skeletons marked `M` ([`SpineProcess`] or [`SpinePhysics`]) by the frame time.
/// Skeletons with a [`SpineLod`] that skips this frame are left alone, and the later stages leave
/// them alone too.
///
/// [`SpineProcess`]: spine2d_ecs::SpineProcess
/// [`SpinePhysics`]: spine2d_ecs::SpinePhysics
pub fn update_state<M: Component>(
    time: Res<Time>,
    mut frame: Local<u32>,
    mut skeletons: Query<Advancing, With<M>>,
) {
    *frame = frame.wrapping_add(1);
    for mut skeleton in &mut skeletons {
        let elapsed = match skeleton.step {
            Some(step) if step.is_manual() => step.delta(),
            Some(step) => time.delta_secs() + step.delta(),
            None => time.delta_secs(),
        };
        let delta = match skeleton.lod.as_mut() {
            None => Some(elapsed),
            Some(lod) => lod.tick(elapsed, *frame, skeleton.entity),
        };
        if let Some(delta) = delta {
            advance_skeleton(&mut skeleton.pose, &mut skeleton.animation, delta);
        }
    }
}

/// Places the bones that [`SpineDriver`]s drive on the transforms the drivers hold. It runs after
/// the animations posed the bones and before the world transforms are computed, for the skeletons
/// marked `M` that [`update_state`] advanced.
pub fn drive_bones<R: SpineResource, M: Component>(
    source: StaticSystemParam<R>,
    mut warned: Local<bool>,
    mut skeletons: Query<Transformed<R::Key>, With<M>>,
    drivers: Query<(&SpineDriver, &ChildOf)>,
) {
    for (driver, parent) in &drivers {
        let Ok((key, mut pose, lod)) = skeletons.get_mut(parent.parent()) else {
            continue;
        };
        if !was_updated(lod) {
            continue;
        }
        if let Some(data) = data_or_warn::<R>(&source, key.0, &mut warned) {
            set_bone_world_transform(&mut pose.as_borrow(data), driver.bone(), driver.transform);
        }
    }
}

/// What `apply_state` needs of a skeleton.
type Posed<K> = (
    &'static SpineData<K>,
    &'static mut SpineSkeleton,
    &'static mut SpineAnimation,
    Option<&'static SpineLod>,
);

/// What `update_transforms` needs of a skeleton.
type Transformed<K> = (
    &'static SpineData<K>,
    &'static mut SpineSkeleton,
    Option<&'static SpineLod>,
);

/// Whether the update stage advanced this skeleton this frame.
fn was_updated(lod: Option<&SpineLod>) -> bool {
    lod.is_none_or(SpineLod::is_due)
}

/// Poses the skeletons marked `M` that were advanced by [`update_state`] from their animation
/// tracks.
pub fn apply_state<R: SpineResource, M: Component>(
    source: StaticSystemParam<R>,
    mut warned: Local<bool>,
    mut skeletons: Query<Posed<R::Key>, With<M>>,
) {
    for (key, mut pose, mut animation, lod) in &mut skeletons {
        if !was_updated(lod) {
            continue;
        }
        if let Some(data) = data_or_warn::<R>(&source, key.0, &mut warned) {
            pose_skeleton(&mut pose, &mut animation, data);
        }
    }
}

/// Computes the world transforms of the skeletons marked `M` that were advanced by
/// [`update_state`].
pub fn update_transforms<R: SpineResource, M: Component>(
    source: StaticSystemParam<R>,
    mut warned: Local<bool>,
    mut skeletons: Query<Transformed<R::Key>, With<M>>,
) {
    for (key, mut pose, lod) in &mut skeletons {
        if !was_updated(lod) {
            continue;
        }
        if let Some(data) = data_or_warn::<R>(&source, key.0, &mut warned) {
            transform_skeleton(&mut pose, data);
        }
    }
}

#[cfg(test)]
use spine2d_ecs::bevy_ecs::schedule::ScheduleLabel;
#[cfg(test)]
use spine2d_ecs::{SpinePhysics, SpineProcess};
#[cfg(test)]
use tracing::warn;

// What follows exists for the tests: a schedule label, the whole frame in one schedule, the commands
// the tests start animations with, and a store with the data of one skeleton.

#[cfg(test)]
/// Label for a schedule that runs only the Spine systems, for integrations that own their own
/// world instead of living inside an engine's schedules.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, ScheduleLabel)]
pub struct SpineSchedule;

#[cfg(test)]
/// Adds every stage to `schedule`, chained in order, moving the skeletons marked `M`. The world
/// needs the resources from [`init_spine_resources`].
pub fn add_spine_systems<R: SpineResource, M: Component>(schedule: &mut Schedule) {
    for stage in SpineSystems::ALL {
        add_spine_stage::<R, M>(schedule, stage);
    }
    schedule.configure_sets(
        (
            SpineSystems::Commands,
            SpineSystems::Update,
            SpineSystems::Apply,
            SpineSystems::Transforms,
            SpineSystems::Follow,
            SpineSystems::Bounds,
            SpineSystems::Cleanup,
        )
            .chain(),
    );
}

/// A [`SpineResource`] over one skeleton.
#[cfg(test)]
mod test_support {
    use spine2d_core::{AnimationStateData, SkeletonData};
    use spine2d_ecs::bevy_ecs::resource::Resource;
    use spine2d_ecs::bevy_ecs::system::{Res, SystemParam};
    use spine2d_ecs::bevy_ecs::world::World;

    use spine2d_ecs::SpineResource;

    /// The data of the one skeleton a test world has.
    #[derive(Resource)]
    pub(super) struct TestStore {
        pub(super) data: SkeletonData,
        pub(super) table: AnimationStateData,
    }

    impl TestStore {
        /// Puts `data` and an empty mix table into `world`.
        pub(super) fn insert(world: &mut World, data: SkeletonData) {
            world.insert_resource(TestStore {
                data,
                table: AnimationStateData::detached(),
            });
        }
    }

    #[derive(SystemParam)]
    pub(super) struct TestSource<'w> {
        store: Res<'w, TestStore>,
    }

    impl SpineResource for TestSource<'static> {
        type Key = ();

        fn skeleton_data<'a>(
            resource: &'a spine2d_ecs::bevy_ecs::system::SystemParamItem<Self>,
            _key: (),
        ) -> Option<&'a SkeletonData> {
            Some(&resource.store.data)
        }

        fn mix_table<'a>(
            resource: &'a spine2d_ecs::bevy_ecs::system::SystemParamItem<Self>,
            _key: (),
        ) -> Option<&'a AnimationStateData> {
            Some(&resource.store.table)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use spine2d_core::{Atlas, AtlasAttachmentLoader, SkeletonData, SkeletonJson};
    use spine2d_ecs::bevy_ecs::schedule::Schedule;
    use spine2d_ecs::bevy_ecs::world::World;

    use super::test_support::{TestSource, TestStore};
    use super::*;
    use crate::systems::spawn::spawn_skeleton;
    use crate::systems::steps::begin_step;
    use spine2d_ecs::bevy_ecs::system::Commands;
    use spine2d_ecs::glam::Affine2;
    use spine2d_ecs::{
        init_spine_resources, SpineEvent, SpineEventChannel, SpineEventKind, SpineFollower,
        SpineInitial,
    };

    const SKELETON: &str = r#"{
        "skeleton": { "spine": "4.3.0" },
        "bones": [ { "name": "root" }, { "name": "arm", "parent": "root", "x": 10 } ],
        "slots": [ { "name": "hand", "bone": "arm" } ],
        "events": { "step": { "int": 3, "float": 1.5, "string": "boot", "audio": "step.wav", "volume": 0.5 } },
        "animations": {
            "turn": { "bones": { "root": { "rotate": [ { "value": 0 }, { "time": 1, "value": 90 } ] } } },
            "walk": { "events": [ { "time": 0.5, "name": "step" } ] },
            "idle": {}
        }
    }"#;

    fn skeleton_data() -> SkeletonData {
        let atlas = Atlas::parse("", "", None);
        let attachments = AtlasAttachmentLoader::new(&atlas);
        let mut loader = SkeletonJson::new(&attachments);
        loader
            .read_skeleton_data(SKELETON)
            .expect("the test skeleton is valid")
    }

    /// Spawns a skeleton entity with `initial` applied, putting the test data into the world if it
    /// has none yet.
    fn spawn_with(world: &mut World, initial: &SpineInitial) -> Entity {
        if !world.contains_resource::<TestStore>() {
            TestStore::insert(world, skeleton_data());
        }
        spawn_skeleton::<TestSource>(world, (), initial).expect("the store has the data")
    }

    /// Gives `entity` a step the way an engine integration does.
    fn step(world: &mut World, entity: Entity, delta: f32) {
        let (has_mode, earlier) = {
            let entity = world.entity(entity);
            (
                entity.contains::<SpineProcess>() || entity.contains::<SpinePhysics>(),
                entity.get::<SpineStep>().copied(),
            )
        };
        let mut queue = spine2d_ecs::bevy_ecs::world::CommandQueue::default();
        begin_step(
            &mut Commands::new(&mut queue, world),
            entity,
            delta,
            has_mode,
            earlier.as_ref(),
        );
        queue.apply(world);
    }

    /// A world with every stage in one schedule, like an engine that runs the whole frame at once.
    struct Fixture {
        world: World,
        schedule: Schedule,
    }

    impl Fixture {
        fn new() -> Self {
            spine2d_core::set_y_down(false);
            let mut world = World::new();
            let mut schedule = Schedule::new(SpineSchedule);
            init_spine_resources(&mut world);
            add_spine_systems::<TestSource, SpineProcess>(&mut schedule);
            Fixture { world, schedule }
        }

        /// Spawns a skeleton that moves with the process schedule.
        fn spawn(&mut self) -> Entity {
            let entity = spawn_with(&mut self.world, &SpineInitial::default());
            self.world.entity_mut(entity).insert(SpineProcess);
            entity
        }

        fn advance(&mut self, seconds: f32) {
            self.world
                .resource_mut::<Time>()
                .advance_by(Duration::from_secs_f32(seconds));
            self.schedule.run(&mut self.world);
        }

        /// Starts `name` on track 0 of `entity`.
        fn play(&mut self, entity: Entity, name: &str, looping: bool) {
            let store = self
                .world
                .remove_resource::<TestStore>()
                .expect("a skeleton was spawned");
            {
                let mut entity = self.world.entity_mut(entity);
                let mut animation = entity.get_mut::<SpineAnimation>().expect("has a state");
                let started = animation
                    .as_borrow(&store.table, &store.data)
                    .set_animation_by_name(0, name, looping);
                if let Err(error) = started {
                    warn!("{error}");
                }
            }
            self.world.insert_resource(store);
        }

        fn root_rotation(&self, entity: Entity) -> f32 {
            let pose = self.world.get::<SpineSkeleton>(entity).expect("has a pose");
            pose.bones()[0].applied_pose().world_rotation_x()
        }

        /// Takes the events reported since the last call.
        fn events(&self) -> Vec<(Entity, SpineEvent)> {
            let mut events = Vec::new();
            self.world
                .resource::<SpineEventChannel>()
                .drain_into(&mut events);
            events
        }

        fn kinds(&self) -> Vec<SpineEventKind> {
            self.events()
                .into_iter()
                .map(|(_, event)| event.kind)
                .collect()
        }
    }

    #[test]
    fn spawned_skeletons_have_a_pose_and_their_initial_animation() {
        let mut fixture = Fixture::new();
        let entity = spawn_with(
            &mut fixture.world,
            &SpineInitial {
                animation: Some("turn".into()),
                looping: true,
                ..Default::default()
            },
        );

        let world = &fixture.world;
        assert!(world.get::<SpineSkeleton>(entity).is_some());
        let state = &world.get::<SpineAnimation>(entity).expect("has state");
        let current = state
            .track(0)
            .and_then(|id| state.entry(id))
            .expect("track 0 is playing");
        assert_eq!(current.animation().name(), "turn");
    }

    #[test]
    fn a_frame_moves_the_pose_with_the_frame_time() {
        let mut fixture = Fixture::new();
        let entity = fixture.spawn();
        fixture.play(entity, "turn", false);

        fixture.advance(0.0);
        let start = fixture.root_rotation(entity);
        fixture.advance(0.5);

        assert!((fixture.root_rotation(entity) - start - 45.0).abs() < 0.01);
    }

    #[test]
    fn the_time_scale_slows_the_animation_and_the_skeleton_clock_alike() {
        let mut fixture = Fixture::new();
        let entity = fixture.spawn();
        fixture.play(entity, "turn", false);
        fixture
            .world
            .get_mut::<SpineAnimation>(entity)
            .expect("has state")
            .time_scale = 0.5;
        fixture.advance(0.0);

        fixture.advance(0.5);

        let pose = &fixture
            .world
            .get::<SpineSkeleton>(entity)
            .expect("has pose");
        assert!((pose.time - 0.25).abs() < 1e-6);
        assert!((fixture.root_rotation(entity) - 22.5).abs() < 0.01);
    }

    #[test]
    fn skipped_frames_lose_no_animation_time() {
        let mut fixture = Fixture::new();
        let entity = fixture.spawn();
        let mut lod = SpineLod::default();
        lod.set_interval(3);
        fixture.world.entity_mut(entity).insert(lod);
        fixture.play(entity, "turn", false);

        for _ in 0..5 {
            fixture.advance(0.1);
        }

        let world = &fixture.world;
        let state = &world.get::<SpineAnimation>(entity).expect("has state");
        let played = state
            .track(0)
            .and_then(|id| state.entry(id))
            .expect("playing")
            .track_time;
        // Five frames of 0.1 s with an update every third frame: at most two frames of time are
        // still waiting, and none of it is lost.
        assert!(
            played <= 0.5 + 1e-5,
            "the skeleton ran ahead of the clock: {played}"
        );
        assert!(played >= 0.3 - 1e-5, "skipped time was lost: {played}");
    }

    #[test]
    fn a_skipped_skeleton_is_not_posed_either() {
        let mut fixture = Fixture::new();
        let entity = fixture.spawn();
        let mut lod = SpineLod::new(200.0, 1000);
        lod.set_interval(1000);
        fixture.world.entity_mut(entity).insert(lod);
        fixture.play(entity, "turn", false);
        fixture.advance(0.0);
        let before = fixture.root_rotation(entity);

        fixture.advance(0.5);

        let lod = fixture.world.get::<SpineLod>(entity).expect("has lod");
        assert!(!lod.is_due());
        assert_eq!(fixture.root_rotation(entity), before);
    }

    #[test]
    fn starting_an_animation_reports_a_start_event_with_its_entry() {
        let mut fixture = Fixture::new();
        let entity = fixture.spawn();
        fixture.play(entity, "turn", false);

        fixture.advance(0.0);

        let log = fixture.events();
        let (from, event) = log.first().expect("an event was reported");
        assert_eq!(*from, entity);
        assert_eq!(event.kind, SpineEventKind::Start);
        assert_eq!((event.track, event.animation.as_str()), (0, "turn"));
        let state = &fixture
            .world
            .get::<SpineAnimation>(entity)
            .expect("has state");
        assert!(state.entry(event.entry).is_some());
    }

    #[test]
    fn finishing_an_animation_reports_complete() {
        let mut fixture = Fixture::new();
        let entity = fixture.spawn();
        fixture.play(entity, "turn", false);
        fixture.advance(0.0);

        fixture.advance(1.2);

        assert!(fixture.kinds().contains(&SpineEventKind::Complete));
    }

    #[test]
    fn replacing_an_animation_reports_interrupt() {
        let mut fixture = Fixture::new();
        let entity = fixture.spawn();
        fixture.play(entity, "turn", true);
        fixture.advance(0.1);

        fixture.play(entity, "idle", true);
        fixture.advance(0.0);

        let kinds = fixture.kinds();
        assert!(kinds.contains(&SpineEventKind::Interrupt));
        assert!(kinds.contains(&SpineEventKind::Start));
    }

    #[test]
    fn a_keyed_event_arrives_with_its_payload() {
        let mut fixture = Fixture::new();
        let entity = fixture.spawn();
        fixture.play(entity, "walk", false);
        fixture.advance(0.0);

        fixture.advance(0.6);

        let custom = fixture
            .kinds()
            .into_iter()
            .find_map(|kind| match kind {
                SpineEventKind::Custom(custom) => Some(custom),
                _ => None,
            })
            .expect("the step event fired");
        assert_eq!(custom.name.as_str(), "step");
        assert_eq!(custom.int_value, 3);
        assert_eq!(custom.float_value, 1.5);
        assert_eq!(custom.string_value.as_str(), "boot");
        assert_eq!(custom.volume, 0.5);
        assert!((custom.time - 0.5).abs() < 1e-5);
    }

    #[test]
    fn drained_events_are_not_reported_again() {
        let mut fixture = Fixture::new();
        let entity = fixture.spawn();
        fixture.play(entity, "turn", true);
        fixture.advance(0.0);
        assert!(!fixture.kinds().is_empty());

        fixture.advance(0.1);

        assert!(fixture.kinds().is_empty());
    }

    #[test]
    fn events_are_attributed_to_their_own_skeleton() {
        let mut fixture = Fixture::new();
        let first = fixture.spawn();
        let second = fixture.spawn();
        fixture.play(second, "turn", true);

        fixture.advance(0.0);

        let log = fixture.events();
        assert!(!log.is_empty());
        assert!(log.iter().all(|(from, _)| *from == second));
        assert_ne!(first, second);
    }

    #[test]
    fn stages_can_be_run_one_at_a_time() {
        use super::{add_spine_stage, SpineSystems};
        spine2d_core::set_y_down(false);
        let mut world = World::new();
        init_spine_resources(&mut world);
        let run = |stage: SpineSystems, world: &mut World| {
            let mut schedule = Schedule::default();
            add_spine_stage::<TestSource, SpineProcess>(&mut schedule, stage);
            schedule.run(world);
        };
        let entity = spawn_turning(&mut world, Some(SpineProcess));
        world
            .resource_mut::<Time>()
            .advance_by(Duration::from_secs_f32(0.5));
        let rotation = |world: &World| {
            let pose = world.get::<SpineSkeleton>(entity).expect("has a pose");
            pose.bones()[0].applied_pose().world_rotation_x()
        };
        let start = rotation(&world);

        run(SpineSystems::Update, &mut world);
        run(SpineSystems::Apply, &mut world);
        assert_eq!(rotation(&world), start);
        run(SpineSystems::Transforms, &mut world);

        assert!((rotation(&world) - start - 45.0).abs() < 0.01);
    }

    /// Spawns a skeleton turning for a second, with an optional mode marker.
    fn spawn_turning<M: Component>(world: &mut World, marker: Option<M>) -> Entity {
        let entity = spawn_with(
            world,
            &SpineInitial {
                animation: Some("turn".into()),
                ..Default::default()
            },
        );
        if let Some(marker) = marker {
            world.entity_mut(entity).insert(marker);
        }
        entity
    }

    fn rotation_of(world: &World, entity: Entity) -> f32 {
        let pose = world.get::<SpineSkeleton>(entity).expect("has a pose");
        pose.bones()[0].applied_pose().world_rotation_x()
    }

    #[test]
    fn each_schedule_moves_only_the_skeletons_of_its_mode() {
        spine2d_core::set_y_down(false);
        let mut world = World::new();
        init_spine_resources(&mut world);
        let mut process = Schedule::default();
        add_spine_systems::<TestSource, SpineProcess>(&mut process);
        let mut physics = Schedule::default();
        add_spine_systems::<TestSource, SpinePhysics>(&mut physics);
        let in_process = spawn_turning(&mut world, Some(SpineProcess));
        let in_physics = spawn_turning(&mut world, Some(SpinePhysics));
        let manual = spawn_turning::<SpineProcess>(&mut world, None);
        process.run(&mut world);
        let start = rotation_of(&world, in_process);
        world
            .resource_mut::<Time>()
            .advance_by(Duration::from_secs_f32(0.5));

        process.run(&mut world);

        assert!((rotation_of(&world, in_process) - start - 45.0).abs() < 0.01);
        assert_eq!(rotation_of(&world, in_physics), start);
        assert_eq!(rotation_of(&world, manual), start);

        physics.run(&mut world);

        assert!((rotation_of(&world, in_physics) - start - 45.0).abs() < 0.01);
        assert_eq!(rotation_of(&world, manual), start);
    }

    #[test]
    fn nothing_is_spawned_when_the_store_has_no_data() {
        let mut world = World::new();
        init_spine_resources(&mut world);
        let before = world.entities().len();

        let entity = spawn_skeleton::<TestSource>(&mut world, (), &SpineInitial::default());

        assert!(entity.is_none());
        assert_eq!(world.entities().len(), before);
    }

    #[test]
    fn a_driver_places_its_bone_and_leaves_the_others_alone() {
        let mut fixture = Fixture::new();
        let skeleton = fixture.spawn();
        let placement = Affine2::from_translation(spine2d_ecs::glam::Vec2::new(50.0, 60.0));
        let driver = SpineDriver::for_bone(
            &fixture.world.resource::<TestStore>().data,
            "arm",
            placement,
        )
        .expect("the bone exists");
        fixture
            .world
            .spawn((driver, spine2d_ecs::bevy_ecs::hierarchy::ChildOf(skeleton)));

        fixture.advance(0.016);

        let pose = fixture.world.get::<SpineSkeleton>(skeleton).expect("pose");
        let arm = pose.bones()[1].applied_pose();
        let root = pose.bones()[0].applied_pose();
        assert!((arm.world_x - 50.0).abs() < 0.001 && (arm.world_y - 60.0).abs() < 0.001);
        assert!(root.world_x.abs() < 0.001 && root.world_y.abs() < 0.001);
    }

    #[test]
    fn a_manual_skeleton_is_advanced_through_the_per_skeleton_functions() {
        spine2d_core::set_y_down(false);
        let mut world = World::new();
        init_spine_resources(&mut world);
        let manual = spawn_turning::<SpineProcess>(&mut world, None);
        let start = rotation_of(&world, manual);

        let store = world
            .remove_resource::<TestStore>()
            .expect("a skeleton was spawned");
        let mut entity = world.entity_mut(manual);
        let (mut pose, mut animation) = entity
            .get_components_mut::<(&mut SpineSkeleton, &mut SpineAnimation)>()
            .expect("has a pose and a state");
        advance_skeleton(&mut pose, &mut animation, 0.5);
        pose_skeleton(&mut pose, &mut animation, &store.data);
        transform_skeleton(&mut pose, &store.data);
        world.insert_resource(store);

        assert!((rotation_of(&world, manual) - start - 45.0).abs() < 0.01);
    }

    #[test]
    fn a_follower_reports_a_change_only_when_its_bone_moved() {
        let mut fixture = Fixture::new();
        let skeleton = spawn_with(
            &mut fixture.world,
            &SpineInitial {
                animation: Some("turn".into()),
                ..Default::default()
            },
        );
        fixture.world.entity_mut(skeleton).insert(SpineProcess);
        let pose = fixture.world.get::<SpineSkeleton>(skeleton).expect("pose");
        let mut follower =
            SpineFollower::for_bone(pose, &fixture.world.resource::<TestStore>().data, "arm")
                .expect("the bone exists");
        assert!(follower
            .transform()
            .translation
            .abs_diff_eq(spine2d_ecs::glam::Vec2::new(10.0, 0.0), 0.01));
        assert!(!follower.follow(pose));

        fixture.advance(1.0);

        let pose = fixture.world.get::<SpineSkeleton>(skeleton).expect("pose");
        assert!(follower.follow(pose));
        assert!(follower
            .transform()
            .translation
            .abs_diff_eq(spine2d_ecs::glam::Vec2::new(0.0, 10.0), 0.01));
        assert_eq!(follower.name(), "arm");
        assert!(!follower.follow(pose));
    }

    #[test]
    fn a_follower_of_a_slot_follows_the_slots_bone_and_missing_names_have_none() {
        let mut fixture = Fixture::new();
        let skeleton = fixture.spawn();
        let pose = fixture
            .world
            .get::<SpineSkeleton>(skeleton)
            .expect("has a pose");
        let data = &fixture.world.resource::<TestStore>().data;

        let by_slot = SpineFollower::for_slot(pose, data, "hand").expect("the slot exists");

        assert_eq!(by_slot.transform().translation.x, 10.0);
        assert!(SpineFollower::for_slot(pose, data, "arm").is_none());
        assert!(SpineFollower::for_bone(pose, data, "hand").is_none());
    }

    #[test]
    fn steps_move_a_skeleton_no_frame_moves_once_and_summed_and_leave_it_manual() {
        let mut fixture = Fixture::new();
        let manual = spawn_turning::<SpineProcess>(&mut fixture.world, None);
        fixture.advance(0.0);
        let start = rotation_of(&fixture.world, manual);
        step(&mut fixture.world, manual, 0.25);
        step(&mut fixture.world, manual, 0.25);

        fixture.advance(1.0);

        assert!((rotation_of(&fixture.world, manual) - start - 45.0).abs() < 0.01);
        let entity = fixture.world.entity(manual);
        assert!(!entity.contains::<SpineStep>());
        assert!(!entity.contains::<SpineProcess>());
        fixture.advance(1.0);
        assert!((rotation_of(&fixture.world, manual) - start - 45.0).abs() < 0.01);
    }

    #[test]
    fn a_step_adds_to_the_frame_time_of_a_skeleton_that_has_a_mode() {
        let mut fixture = Fixture::new();
        let moving = spawn_turning(&mut fixture.world, Some(SpineProcess));
        fixture.advance(0.0);
        let start = rotation_of(&fixture.world, moving);
        step(&mut fixture.world, moving, 0.25);

        fixture.advance(0.25);

        assert!((rotation_of(&fixture.world, moving) - start - 45.0).abs() < 0.01);
        let entity = fixture.world.entity(moving);
        assert!(!entity.contains::<SpineStep>());
        assert!(entity.contains::<SpineProcess>());
    }
}

#[cfg(test)]
mod frame_tests {
    use std::time::Duration;

    use spine2d_core::{Atlas, AtlasAttachmentLoader, SkeletonJson};
    use spine2d_ecs::bevy_ecs::change_detection::DetectChangesMut;
    use spine2d_ecs::bevy_ecs::entity::Entity;
    use spine2d_ecs::bevy_ecs::world::World;
    use spine2d_ecs::bevy_time::Time;

    use super::test_support::{TestSource, TestStore};
    use super::*;
    use crate::systems::spawn::spawn_skeleton;
    use spine2d_ecs::{init_spine_resources, SpineBounds, SpineCacheStale, SpineInitial};

    #[test]
    fn a_plain_world_and_schedule_animate_a_spawned_skeleton() {
        spine2d_core::set_y_down(false);
        let atlas = Atlas::parse("", "", None);
        let attachments = AtlasAttachmentLoader::new(&atlas);
        let data = SkeletonJson::new(&attachments)
            .read_skeleton_data(
                r#"{ "skeleton": { "spine": "4.3.0" }, "bones": [ { "name": "root" } ] }"#,
            )
            .expect("the test skeleton is valid");
        let mut world = World::new();
        init_spine_resources(&mut world);
        TestStore::insert(&mut world, data);
        let mut schedule = Schedule::new(SpineSchedule);
        add_spine_systems::<TestSource, SpineProcess>(&mut schedule);
        let entity = spawn_skeleton::<TestSource>(&mut world, (), &SpineInitial::default())
            .expect("the store has the data");
        world.entity_mut(entity).insert(SpineProcess);

        world
            .resource_mut::<Time>()
            .advance_by(Duration::from_millis(16));
        schedule.run(&mut world);

        let time = world
            .get::<SpineSkeleton>(entity)
            .expect("spawned with a pose")
            .time;
        assert!(time > 0.0);
        assert!(world.get::<SpineBounds>(entity).is_none());
    }

    const CONSTRAINT_JSON: &str = r#"{
        "skeleton": { "spine": "4.3.0" },
        "bones": [
            { "name": "root" },
            { "name": "upper", "parent": "root", "length": 100 },
            { "name": "fore", "parent": "upper", "x": 100, "length": 100 },
            { "name": "target", "parent": "root", "x": 120, "y": 80 }
        ],
        "constraints": [
            { "type": "ik", "name": "ik", "bones": ["upper", "fore"], "target": "target" }
        ]
    }"#;

    /// A world with one process-mode skeleton that has an IK constraint, before its first frame.
    fn constrained_skeleton() -> (World, Schedule, Entity) {
        spine2d_core::set_y_down(false);
        let atlas = Atlas::parse("", "", None);
        let attachments = AtlasAttachmentLoader::new(&atlas);
        let data = SkeletonJson::new(&attachments)
            .read_skeleton_data(CONSTRAINT_JSON)
            .expect("the test skeleton is valid");
        let mut world = World::new();
        init_spine_resources(&mut world);
        TestStore::insert(&mut world, data);
        let mut schedule = Schedule::new(SpineSchedule);
        add_spine_systems::<TestSource, SpineProcess>(&mut schedule);
        let entity = spawn_skeleton::<TestSource>(&mut world, (), &SpineInitial::default())
            .expect("the store has the data");
        world.entity_mut(entity).insert(SpineProcess);
        (world, schedule, entity)
    }

    fn run_frame(world: &mut World, schedule: &mut Schedule) {
        world
            .resource_mut::<Time>()
            .advance_by(Duration::from_millis(16));
        schedule.run(world);
    }

    /// Turns the constraint off. Only `update_cache` turns it back on, so it shows a rebuild.
    fn deactivate_constraint(world: &mut World, entity: Entity) {
        world
            .get_mut::<SpineSkeleton>(entity)
            .expect("spawned with a pose")
            .constraint_mut(0)
            .set_active(false);
    }

    fn constraint_is_active(world: &World, entity: Entity) -> bool {
        world
            .get::<SpineSkeleton>(entity)
            .expect("spawned with a pose")
            .constraint(0)
            .is_active()
    }

    #[test]
    fn a_spawned_skeleton_carries_the_cache_marker() {
        let (world, _, entity) = constrained_skeleton();

        assert!(world.get::<SpineCacheStale>(entity).is_some());
    }

    #[test]
    fn a_new_skeleton_rebuilds_its_cache_on_its_first_frame() {
        let (mut world, mut schedule, entity) = constrained_skeleton();
        deactivate_constraint(&mut world, entity);

        run_frame(&mut world, &mut schedule);

        assert!(constraint_is_active(&world, entity));
    }

    #[test]
    fn an_unflagged_marker_causes_no_rebuild() {
        let (mut world, mut schedule, entity) = constrained_skeleton();
        run_frame(&mut world, &mut schedule);
        deactivate_constraint(&mut world, entity);

        run_frame(&mut world, &mut schedule);

        assert!(!constraint_is_active(&world, entity));
    }

    #[test]
    fn a_flagged_marker_rebuilds_the_cache_once() {
        let (mut world, mut schedule, entity) = constrained_skeleton();
        run_frame(&mut world, &mut schedule);
        deactivate_constraint(&mut world, entity);
        world
            .get_mut::<SpineCacheStale>(entity)
            .expect("spawned with the marker")
            .set_changed();

        run_frame(&mut world, &mut schedule);
        assert!(constraint_is_active(&world, entity));

        deactivate_constraint(&mut world, entity);
        run_frame(&mut world, &mut schedule);
        assert!(!constraint_is_active(&world, entity));
    }
}

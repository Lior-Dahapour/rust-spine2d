//! Applies the steps that nodes and scripts queued. It is the first thing a frame does, so a step
//! is what makes a manual skeleton move in that same frame.

use spine2d_ecs::bevy_ecs::entity::Entity;
use spine2d_ecs::bevy_ecs::query::Has;
use spine2d_ecs::bevy_ecs::system::{Commands, Query, ResMut};
use spine2d_ecs::{SpinePhysics, SpineProcess, SpineStep};

use crate::resources::steps::GodotSteps;

/// Drains [`GodotSteps`]. Returns at once when nothing is queued, which is nearly every frame,
/// without touching a single skeleton.
pub fn apply_godot_steps(
    mut commands: Commands,
    mut queue: ResMut<GodotSteps>,
    modes: Query<(Has<SpineProcess>, Has<SpinePhysics>, Option<&SpineStep>)>,
) {
    if queue.is_empty() {
        return;
    }
    for (entity, delta) in queue.drain() {
        if let Ok((process, physics, earlier)) = modes.get(entity) {
            begin_step(&mut commands, entity, delta, process || physics, earlier);
        }
    }
}

/// Gives the skeleton `entity` a [`SpineStep`] of `delta` seconds for the coming frame.
///
/// A skeleton with no mode (`has_mode` false) is made a [`SpineProcess`] skeleton until
/// [`clear_steps`] runs, so the stages of that frame move it, and only by the step. A step from an
/// earlier call that no frame has consumed yet (`earlier`) is added to, so steps add up into one,
/// and it stays manual even though the marker its first call added now looks like a mode.
pub fn begin_step(
    commands: &mut Commands,
    entity: Entity,
    delta: f32,
    has_mode: bool,
    earlier: Option<&SpineStep>,
) {
    let delta = delta + earlier.map_or(0.0, SpineStep::delta);
    let manual = earlier.map_or(!has_mode, SpineStep::is_manual);
    let mut entity = commands.entity(entity);
    if manual {
        entity.insert(SpineProcess);
    }
    entity.insert(SpineStep::new(delta, manual));
}

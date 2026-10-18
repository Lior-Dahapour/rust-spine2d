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

//! Animation events as Bevy events.
//!
//! Every skeleton reports what its animations do (a start, a completed loop, an event keyed in
//! the editor) through one channel. Once per frame [`forward_events`] turns what is in it into
//! [`SpineEventFired`] events aimed at the skeleton entity, which you observe.

use bevy::ecs::entity::Entity;
use bevy::ecs::event::EntityEvent;
use bevy::ecs::system::{Commands, Local, Res};
use spine2d_ecs::{SpineEvent, SpineEventChannel};

/// Something happened to an animation of the skeleton `entity`.
///
/// Observe it for every skeleton with `app.add_observer(|event: On<SpineEventFired>| { .. })`, or
/// for one skeleton with `commands.entity(entity).observe(..)`. The events of a frame arrive in
/// the order they happened, after the skeletons were advanced.
#[derive(EntityEvent, Clone, Debug, PartialEq)]
pub struct SpineEventFired {
    /// The skeleton the animation belongs to.
    pub entity: Entity,
    /// What happened.
    pub event: SpineEvent,
}

/// Triggers a [`SpineEventFired`] for every event the skeletons reported since the last call.
pub fn forward_events(
    mut commands: Commands,
    channel: Res<SpineEventChannel>,
    mut reported: Local<Vec<(Entity, SpineEvent)>>,
) {
    channel.drain_into(&mut reported);
    for (entity, event) in reported.drain(..) {
        commands.trigger(SpineEventFired { entity, event });
    }
}

#[cfg(test)]
mod tests {
    use bevy::app::{App, Update};
    use bevy::ecs::observer::On;
    use bevy::ecs::resource::Resource;
    use bevy::ecs::system::ResMut;
    use spine2d_core::{AnimationState, AnimationStateData};
    use spine2d_ecs::{init_spine_resources, SpineEventKind};

    use super::*;
    use crate::assets::test_support::two_animation_data;

    #[derive(Resource, Default)]
    struct Log(Vec<(Entity, SpineEventKind)>);

    fn app() -> App {
        let mut app = App::new();
        init_spine_resources(app.world_mut());
        app.init_resource::<Log>()
            .add_observer(|fired: On<SpineEventFired>, mut log: ResMut<Log>| {
                log.0.push((fired.entity, fired.event.kind.clone()));
            })
            .add_systems(Update, forward_events);
        app
    }

    /// Starts `walk` on a state that reports to `entity`.
    fn start_walking(app: &App, entity: Entity) {
        let data = two_animation_data();
        let mixes = AnimationStateData::detached();
        let mut state = AnimationState::detached();
        app.world()
            .resource::<SpineEventChannel>()
            .listen(&mut state, entity);
        state
            .as_borrow(&mixes, &data)
            .set_animation_by_name(0, "walk", false)
            .expect("the test skeleton has a walk animation");
        state.update(0.0);
    }

    #[test]
    fn what_a_state_reports_is_triggered_on_its_entity() {
        let mut app = app();
        let entity = app.world_mut().spawn_empty().id();
        start_walking(&app, entity);

        app.update();

        let log = &app.world().resource::<Log>().0;
        assert_eq!(log, &[(entity, SpineEventKind::Start)]);
    }

    #[test]
    fn an_event_is_triggered_once() {
        let mut app = app();
        let entity = app.world_mut().spawn_empty().id();
        start_walking(&app, entity);
        app.update();

        app.update();

        assert_eq!(app.world().resource::<Log>().0.len(), 1);
    }

    #[test]
    fn nothing_is_triggered_when_nothing_happened() {
        let mut app = app();

        app.update();

        assert!(app.world().resource::<Log>().0.is_empty());
    }
}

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

//! Engine-independent ECS side of the spine2d Spine 4.3 runtime.
//!
//! What every engine integration shares: the components of a skeleton ([`components`]), the way its
//! data is found ([`SpineResource`]), the level of detail ([`SpineLod`]), the events it reports
//! ([`SpineEventChannel`]) and the functions and systems that act on skeletons ([`systems`]). Each
//! integration decides how it creates skeletons and in what loop it advances them, so nothing here
//! spawns an entity or builds a schedule. Nothing here knows about meshes, transforms or textures
//! either; each engine draws the poses its own way.
//!
//! The `bevy_ecs` and `bevy_time` crates are re-exported, so an integration uses exactly the
//! versions this crate was built with.

pub mod components;
pub mod lod;
pub mod queues;
pub mod resource;
pub mod systems;

pub use bevy_ecs;
pub use bevy_time;
pub use glam;

use bevy_ecs::world::World;
use bevy_time::Time;

pub use components::{
    SpineAnimation, SpineBounds, SpineCacheStale, SpineData, SpineDriver, SpineFollower,
    SpineInitial, SpinePhysics, SpineProcess, SpineSkeleton, SpineStep,
};
pub use lod::SpineLod;
pub use queues::{CustomEvent, SpineEvent, SpineEventChannel, SpineEventKind};
pub use resource::SpineResource;

/// Inserts the resources the systems need: the clock and the event channel.
/// Existing ones are kept.
pub fn init_spine_resources(world: &mut World) {
    world.init_resource::<Time>();
    world.init_resource::<SpineEventChannel>();
}

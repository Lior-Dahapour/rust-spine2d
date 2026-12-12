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

//! The components you put on a skeleton entity.
//!
//! Spawn an entity with [`SpineSprite`] and the plugin adds the rest once the skeleton asset has
//! loaded. The rest is private: change a skeleton through [`crate::Spine`], not through its
//! components. Components only hold data; the systems of the plugin do the work.

use std::borrow::Cow;

use bevy::asset::Handle;
use bevy::ecs::component::Component;
use bevy::ecs::reflect::ReflectComponent;
use bevy::reflect::std_traits::ReflectDefault;
use bevy::reflect::Reflect;
use bevy::transform::components::Transform;

use crate::assets::SkeletonAsset;

/// Marks an entity as a Spine skeleton and names the asset it uses. A skeleton is placed with its
/// `Transform`, and hidden or shown with its `Visibility`.
///
/// The skeleton is created in the frame after the asset has loaded; until then the entity exists
/// but draws nothing. To learn when the asset has loaded, listen to Bevy's
/// `AssetEvent<SkeletonAsset>`.
#[derive(Component, Reflect, Clone, Debug, Default)]
#[reflect(Component, Default, Clone, Debug)]
#[require(Transform, SpineUpdateMode)]
#[cfg_attr(
    feature = "render",
    require(
        bevy::camera::visibility::Visibility,
        bevy::camera::visibility::VisibilityClass
    ),
    component(on_add = bevy::camera::visibility::add_visibility_class::<SpineSprite>)
)]
pub struct SpineSprite(pub Handle<SkeletonAsset>);

/// What a skeleton does when it first appears. Read once, when the skeleton is created.
///
/// The names are a `Cow`, so a string literal is stored without allocating: `"walk".into()`.
#[derive(Component, Reflect, Clone, Debug, Default, PartialEq)]
#[reflect(Component, Default, Clone, Debug, PartialEq)]
pub struct SpineInitial {
    /// Name of the skin to show. The default skin is used when `None`.
    pub skin: Option<Cow<'static, str>>,
    /// Name of an animation to start on track 0.
    pub animation: Option<Cow<'static, str>>,
    /// Whether that animation loops.
    pub looping: bool,
}

/// When a skeleton advances. It can be changed at any time; the skeleton picks the new mode up in
/// the next frame.
#[derive(Component, Reflect, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[reflect(Component, Default, Clone, Debug, PartialEq)]
pub enum SpineUpdateMode {
    /// Every rendered frame, by the frame time, in `PostUpdate`.
    #[default]
    Frame,
    /// Every fixed timestep, by the fixed time, in `FixedPostUpdate`: the same moment as most
    /// physics engines step. Put it on skeletons that must stay in step with physics bodies. With a
    /// fixed rate below the frame rate the skeleton moves in steps.
    Fixed,
}

/// Makes an entity follow a bone or the bone of a slot of its parent skeleton.
///
/// Spawn it as a child of a skeleton (`ChildOf`). Each frame the child's local `Transform` is set
/// to the bone's world transform in skeleton space, keeping the child's own `z`, so a weapon or an
/// effect under it moves with the animation. A name the skeleton does not have is logged and the
/// component is removed. An empty name, which is the default, waits until a name is set.
#[derive(Component, Reflect, Clone, Debug, PartialEq, Eq)]
#[reflect(Component, Default, Clone, Debug, PartialEq)]
pub enum SpineFollow {
    /// The bone called this.
    Bone(Cow<'static, str>),
    /// The bone that the slot called this is attached to.
    Slot(Cow<'static, str>),
}

impl Default for SpineFollow {
    /// A bone with no name yet.
    fn default() -> Self {
        SpineFollow::Bone(Cow::Borrowed(""))
    }
}

impl SpineFollow {
    /// Follows the bone called `name`.
    pub fn bone(name: impl Into<Cow<'static, str>>) -> Self {
        SpineFollow::Bone(name.into())
    }

    /// Follows the bone that the slot called `name` is attached to.
    pub fn slot(name: impl Into<Cow<'static, str>>) -> Self {
        SpineFollow::Slot(name.into())
    }
}

/// Makes a bone of the parent skeleton follow this entity: the opposite of [`SpineFollow`].
///
/// Spawn it as a child of a skeleton (`ChildOf`) and move the child's local `Transform`, which is
/// the bone's world transform in skeleton space. The animation's own pose of that bone is replaced
/// while the component is there. A name the skeleton does not have is logged and the component is
/// removed. An empty name, which is the default, waits until a name is set.
#[derive(Component, Reflect, Clone, Debug, Default, PartialEq, Eq)]
#[reflect(Component, Default, Clone, Debug, PartialEq)]
pub struct SpineDrive {
    /// The name of the bone to place.
    pub bone: Cow<'static, str>,
}

impl SpineDrive {
    /// Drives the bone called `bone`.
    pub fn bone(bone: impl Into<Cow<'static, str>>) -> Self {
        SpineDrive { bone: bone.into() }
    }
}

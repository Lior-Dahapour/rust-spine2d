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

//! The geometry of every visible skeleton, in one set of buffers.
//!
//! Skeletons are laid out in depth order, in world space, so the whole scene can be uploaded as
//! one vertex buffer and one index buffer and drawn with as few draw calls as the draw order
//! allows: neighbouring pieces that use the same atlas page and blend mode are one draw.

use std::ops::Range;

use bevy::asset::{AssetId, Assets};
use bevy::camera::primitives::Aabb;
use bevy::camera::visibility::{NoFrustumCulling, RenderLayers, ViewVisibility};
use bevy::ecs::entity::Entity;
use bevy::ecs::query::Added;
use bevy::ecs::resource::Resource;
use bevy::ecs::system::{Commands, Local, Query, Res, ResMut};
use bevy::image::Image;
use bevy::math::Vec3A;
use bevy::transform::components::GlobalTransform;
use bytemuck::{Pod, Zeroable};
use spine2d_ecs::{SpineData, SpineSkeleton};
use spine2d_render::{RenderCommand, SkeletonRenderer};

use crate::assets::SkeletonAsset;
use crate::blend::BlendKey;

/// How much larger than the exported bounds the culling box is, because animations can reach
/// beyond the setup pose the editor measured.
const CULLING_MARGIN: f32 = 2.0;

/// One vertex as the GPU reads it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub(crate) struct SpineVertex {
    /// World position.
    pub(crate) position: [f32; 3],
    pub(crate) uv: [f32; 2],
    /// Light color as `[r, g, b, a]` bytes.
    pub(crate) light: [u8; 4],
    /// Dark color as `[r, g, b, a]` bytes.
    pub(crate) dark: [u8; 4],
}

/// One draw call: a run of indices that share a page, a blend mode, a depth and render layers.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SpineDraw {
    pub(crate) depth: f32,
    pub(crate) page: AssetId<Image>,
    pub(crate) blend: BlendKey,
    /// The render layers of its skeleton: only cameras that share one draw it. A skeleton
    /// without [`RenderLayers`] is on layer 0, as in Bevy.
    pub(crate) layers: RenderLayers,
    pub(crate) indices: Range<u32>,
}

/// Everything to draw this frame. Rebuilt every frame; the buffers keep their capacity.
#[derive(Resource, Debug, Default)]
pub struct SpineGeometry {
    pub(crate) vertices: Vec<SpineVertex>,
    pub(crate) indices: Vec<u32>,
    pub(crate) draws: Vec<SpineDraw>,
}

impl SpineGeometry {
    /// How many draw calls the skeletons of the last frame take.
    pub fn draw_calls(&self) -> usize {
        self.draws.len()
    }

    /// How many triangles the skeletons of the last frame have.
    pub fn triangles(&self) -> usize {
        self.indices.len() / 3
    }

    fn clear(&mut self) {
        self.vertices.clear();
        self.indices.clear();
        self.draws.clear();
    }

    /// Records that `indices` are drawn with `page` and `blend` at `depth` on `layers`, joining
    /// the previous draw when it is the same and ends where this one starts.
    fn record(
        &mut self,
        depth: f32,
        page: AssetId<Image>,
        blend: BlendKey,
        layers: &RenderLayers,
        indices: Range<u32>,
    ) {
        if let Some(last) = self.draws.last_mut() {
            if last.depth == depth
                && last.page == page
                && last.blend == blend
                && last.layers == *layers
            {
                last.indices.end = indices.end;
                return;
            }
        }
        self.draws.push(SpineDraw {
            depth,
            page,
            blend,
            layers: layers.clone(),
            indices,
        });
    }
}

/// `0xAARRGGBB` as the `[r, g, b, a]` bytes of a vertex color.
fn unpack_color(color: u32) -> [u8; 4] {
    let [a, r, g, b] = color.to_be_bytes();
    [r, g, b, a]
}

/// The 2D part of a transform: `x' = a x + b y + tx`, `y' = c x + d y + ty`, and a depth.
#[derive(Clone, Copy, Debug)]
struct Placement {
    a: f32,
    b: f32,
    c: f32,
    d: f32,
    tx: f32,
    ty: f32,
    depth: f32,
}

impl Placement {
    fn of(transform: &GlobalTransform) -> Self {
        let affine = transform.affine();
        Placement {
            a: affine.matrix3.x_axis.x,
            b: affine.matrix3.y_axis.x,
            c: affine.matrix3.x_axis.y,
            d: affine.matrix3.y_axis.y,
            tx: affine.translation.x,
            ty: affine.translation.y,
            depth: affine.translation.z,
        }
    }
}

/// Appends the vertices and indices of `command`, placed in the world.
fn write_command(geometry: &mut SpineGeometry, command: &RenderCommand, placement: &Placement) {
    let base = geometry.vertices.len() as u32;
    let vertices = command
        .positions
        .as_chunks::<2>()
        .0
        .iter()
        .zip(command.uvs.as_chunks::<2>().0)
        .zip(command.colors.iter().zip(&command.dark_colors))
        .map(|((p, uv), (&light, &dark))| SpineVertex {
            position: [
                placement.a * p[0] + placement.b * p[1] + placement.tx,
                placement.c * p[0] + placement.d * p[1] + placement.ty,
                placement.depth,
            ],
            uv: [uv[0], uv[1]],
            light: unpack_color(light),
            dark: unpack_color(dark),
        });
    geometry.vertices.extend(vertices);
    geometry
        .indices
        .extend(command.indices.iter().map(|&index| base + u32::from(index)));
}

/// Gives skeletons that were just created a culling box from the bounds the editor exported.
/// Skeletons without exported bounds are never culled.
pub(crate) fn init_culling(
    mut commands: Commands,
    assets: Res<Assets<SkeletonAsset>>,
    skeletons: Query<(Entity, &SpineData<AssetId<SkeletonAsset>>), Added<SpineSkeleton>>,
) {
    for (entity, key) in &skeletons {
        let Some(asset) = assets.get(key.0) else {
            continue;
        };
        let data = asset.data();
        if data.width <= 0.0 || data.height <= 0.0 {
            commands.entity(entity).insert(NoFrustumCulling);
            continue;
        }
        let center = Vec3A::new(data.x + data.width / 2.0, data.y + data.height / 2.0, 0.0);
        let half = Vec3A::new(data.width, data.height, 0.0) * (CULLING_MARGIN / 2.0);
        commands.entity(entity).insert(Aabb::from_min_max(
            (center - half).into(),
            (center + half).into(),
        ));
    }
}

/// What `build_geometry` reads of a skeleton.
type Drawn = (
    Entity,
    &'static SpineData<AssetId<SkeletonAsset>>,
    &'static SpineSkeleton,
    &'static GlobalTransform,
    &'static ViewVisibility,
    Option<&'static RenderLayers>,
);

/// Rebuilds [`SpineGeometry`] from the skeletons that are visible, in depth order. Skeletons at
/// the same depth keep the order of the query, so a frame is stable as long as the entities are.
pub(crate) fn build_geometry(
    mut renderer: Local<SkeletonRenderer>,
    mut order: Local<Vec<(f32, Entity)>>,
    assets: Res<Assets<SkeletonAsset>>,
    mut geometry: ResMut<SpineGeometry>,
    skeletons: Query<Drawn>,
) {
    geometry.clear();
    order.clear();
    order.extend(
        skeletons
            .iter()
            .filter_map(|(entity, _, _, transform, visibility, _)| {
                visibility
                    .get()
                    .then_some((transform.translation().z, entity))
            }),
    );
    order.sort_by(|a, b| a.0.total_cmp(&b.0));

    for &(_, entity) in order.iter() {
        let Ok((_, key, skeleton, transform, _, layers)) = skeletons.get(entity) else {
            continue;
        };
        let Some(asset) = assets.get(key.0) else {
            continue;
        };
        let layers = layers.unwrap_or_default();
        let placement = Placement::of(transform);
        let view = skeleton.as_borrow_ref(asset.data());
        for command in renderer.render_batches(&view).commands {
            let Some(page) = command.texture.checked_sub(1) else {
                continue;
            };
            let Some(image) = asset.page_image(page) else {
                continue;
            };
            let start = geometry.indices.len() as u32;
            write_command(&mut geometry, command, &placement);
            let end = geometry.indices.len() as u32;
            let blend = BlendKey::new(command.blend_mode, asset.is_premultiplied(page));
            geometry.record(placement.depth, image.id(), blend, layers, start..end);
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::asset::uuid::Uuid;
    use bevy::transform::components::Transform;
    use spine2d_core::BlendMode;

    use super::*;

    fn page(id: u128) -> AssetId<Image> {
        AssetId::Uuid {
            uuid: Uuid::from_u128(id),
        }
    }

    fn normal() -> BlendKey {
        BlendKey::new(BlendMode::Normal, true)
    }

    #[test]
    fn colors_unpack_from_argb_to_rgba_bytes() {
        assert_eq!(unpack_color(0x80FF4020), [0xFF, 0x40, 0x20, 0x80]);
    }

    #[test]
    fn a_draw_that_continues_the_last_one_joins_it() {
        let mut geometry = SpineGeometry::default();

        let layers = RenderLayers::default();

        geometry.record(0.0, page(1), normal(), &layers, 0..6);
        geometry.record(0.0, page(1), normal(), &layers, 6..12);

        assert_eq!(geometry.draw_calls(), 1);
        assert_eq!(geometry.draws[0].indices, 0..12);
    }

    #[test]
    fn a_different_page_blend_depth_or_layers_starts_a_new_draw() {
        let mut geometry = SpineGeometry::default();
        let layers = RenderLayers::default();
        let additive = BlendKey::new(BlendMode::Additive, true);

        geometry.record(0.0, page(1), normal(), &layers, 0..6);
        geometry.record(0.0, page(2), normal(), &layers, 6..12);
        geometry.record(0.0, page(2), additive, &layers, 12..18);
        geometry.record(1.0, page(2), additive, &layers, 18..24);
        geometry.record(1.0, page(2), additive, &RenderLayers::layer(1), 24..30);

        assert_eq!(geometry.draw_calls(), 5);
    }

    #[test]
    fn the_triangle_count_is_a_third_of_the_indices() {
        let geometry = SpineGeometry {
            indices: vec![0, 1, 2, 2, 1, 3],
            ..Default::default()
        };

        assert_eq!(geometry.triangles(), 2);
    }

    fn quad() -> RenderCommand {
        RenderCommand {
            positions: vec![0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0],
            uvs: vec![0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0],
            colors: vec![0xFFFFFFFF; 4],
            dark_colors: vec![0xFF000000; 4],
            indices: vec![0, 1, 2, 2, 3, 0],
            blend_mode: BlendMode::Normal,
            texture: 1,
        }
    }

    #[test]
    fn a_command_is_written_placed_in_the_world() {
        let mut geometry = SpineGeometry::default();
        let transform = GlobalTransform::from(Transform::from_xyz(10.0, 20.0, 3.0));

        write_command(&mut geometry, &quad(), &Placement::of(&transform));

        assert_eq!(geometry.vertices.len(), 4);
        assert_eq!(geometry.vertices[2].position, [11.0, 21.0, 3.0]);
        assert_eq!(geometry.vertices[2].light, [0xFF; 4]);
        assert_eq!(geometry.vertices[2].dark, [0, 0, 0, 0xFF]);
    }

    #[test]
    fn a_second_command_continues_the_indices_after_the_first() {
        let mut geometry = SpineGeometry::default();
        let placement = Placement::of(&GlobalTransform::default());

        write_command(&mut geometry, &quad(), &placement);
        write_command(&mut geometry, &quad(), &placement);

        assert_eq!(geometry.indices.len(), 12);
        assert_eq!(&geometry.indices[6..9], &[4, 5, 6]);
    }

    #[test]
    fn a_rotated_transform_turns_the_vertices() {
        let mut geometry = SpineGeometry::default();
        let turned = Transform::from_rotation(bevy::math::Quat::from_rotation_z(
            std::f32::consts::FRAC_PI_2,
        ));

        write_command(
            &mut geometry,
            &quad(),
            &Placement::of(&GlobalTransform::from(turned)),
        );

        let [x, y, _] = geometry.vertices[1].position;
        assert!(x.abs() < 1e-5 && (y - 1.0).abs() < 1e-5);
    }
}

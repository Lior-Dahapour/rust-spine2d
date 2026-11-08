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

//! Draws [`SpineGeometry`] with its own render pipeline.
//!
//! Each frame the geometry is uploaded once into two persistent GPU buffers, and every
//! [`SpineDraw`] becomes one item in the 2D transparent phase, so skeletons are still sorted by
//! depth together with sprites and meshes. The design follows Bevy's sprite renderer: extract,
//! queue into the phase, prepare bind groups, draw.

use bevy::app::{App, Plugin};
use bevy::asset::AssetEvent;
use bevy::asset::{embedded_asset, load_embedded_asset, AssetId, AssetServer, Handle};
use bevy::camera::visibility::RenderLayers;
use bevy::core_pipeline::core_2d::{Transparent2d, CORE_2D_DEPTH_FORMAT};
use bevy::core_pipeline::tonemapping::{
    get_lut_bind_group_layout_entries, DebandDither, Tonemapping,
};
use bevy::ecs::entity::Entity;
use bevy::ecs::query::ROQueryItem;
use bevy::ecs::resource::Resource;
use bevy::ecs::schedule::IntoScheduleConfigs;
use bevy::ecs::system::lifetimeless::SRes;
use bevy::ecs::system::{Commands, Query, Res, ResMut, SystemParamItem};
use bevy::image::Image;
use bevy::math::FloatOrd;
use bevy::mesh::VertexBufferLayout;
use bevy::platform::collections::HashMap;
use bevy::render::camera::ExtractedCamera;
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_phase::{
    AddRenderCommand, DrawFunctions, PhaseItemExtraIndex, RenderCommand, RenderCommandResult,
    SetItemPipeline, TrackedRenderPass, ViewSortedRenderPhases,
};
use bevy::render::render_resource::binding_types::{sampler, texture_2d, uniform_buffer};
use bevy::render::render_resource::{
    BindGroup, BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, Buffer,
    BufferDescriptor, BufferUsages, CachedRenderPipelineId, ColorTargetState, ColorWrites,
    CompareFunction, DepthBiasState, DepthStencilState, FragmentState, IndexFormat,
    MultisampleState, PipelineCache, RenderPipelineDescriptor, SamplerBindingType, ShaderStages,
    SpecializedRenderPipeline, SpecializedRenderPipelines, StencilFaceState, StencilState,
    TextureSampleType, VertexAttribute, VertexFormat, VertexState, VertexStepMode,
};
use bevy::render::renderer::{RenderDevice, RenderQueue};
use bevy::render::sync_world::MainEntity;
use bevy::render::texture::GpuImage;
use bevy::render::view::{ExtractedView, Msaa, ResolvedCompositingSpace, ViewUniform};
use bevy::render::{
    Extract, ExtractSchedule, GpuResourceAppExt, Render, RenderApp, RenderStartup, RenderSystems,
};
use bevy::shader::{Shader, ShaderDefVal};
use bevy::sprite_render::{SetSpriteViewBindGroup, SpriteAssetEvents, SpritePipelineKey};

use crate::blend::BlendKey;
use crate::geometry::{SpineDraw, SpineGeometry, SpineVertex};

/// Size of a [`SpineVertex`] in bytes, and where its fields start.
const VERTEX_STRIDE: u64 = std::mem::size_of::<SpineVertex>() as u64;

/// The shader and the bind group layouts of the Spine pipeline.
#[derive(Resource)]
pub(crate) struct SpinePipeline {
    view_layout: BindGroupLayoutDescriptor,
    page_layout: BindGroupLayoutDescriptor,
    shader: Handle<Shader>,
}

/// Creates the pipeline resource. The view layout must match the one Bevy's sprite renderer
/// binds, because that renderer prepares the view bind group this pipeline uses.
pub(crate) fn init_spine_pipeline(mut commands: Commands, asset_server: Res<AssetServer>) {
    let tonemapping_lut_entries = get_lut_bind_group_layout_entries();
    let view_layout = BindGroupLayoutDescriptor::new(
        "sprite_view_layout",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::VERTEX_FRAGMENT,
            (
                uniform_buffer::<ViewUniform>(true),
                tonemapping_lut_entries[0].visibility(ShaderStages::FRAGMENT),
                tonemapping_lut_entries[1].visibility(ShaderStages::FRAGMENT),
            ),
        ),
    );
    let page_layout = BindGroupLayoutDescriptor::new(
        "spine_page_layout",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                texture_2d(TextureSampleType::Float { filterable: true }),
                sampler(SamplerBindingType::Filtering),
            ),
        ),
    );
    commands.insert_resource(SpinePipeline {
        view_layout,
        page_layout,
        shader: load_embedded_asset!(asset_server.as_ref(), "spine.wesl"),
    });
}

/// What the pipeline is specialized on: the view it draws into and the batch's blending.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct SpinePipelineKey {
    view: SpritePipelineKey,
    blend: BlendKey,
}

/// The tonemapping methods and the shader definition each one turns on.
const TONEMAP_METHODS: [(SpritePipelineKey, &str); 9] = [
    (
        SpritePipelineKey::TONEMAP_METHOD_LINEAR,
        "TONEMAP_METHOD_LINEAR",
    ),
    (
        SpritePipelineKey::TONEMAP_METHOD_REINHARD,
        "TONEMAP_METHOD_REINHARD",
    ),
    (
        SpritePipelineKey::TONEMAP_METHOD_REINHARD_LUMINANCE,
        "TONEMAP_METHOD_REINHARD_LUMINANCE",
    ),
    (
        SpritePipelineKey::TONEMAP_METHOD_ACES_FITTED,
        "TONEMAP_METHOD_ACES_FITTED",
    ),
    (SpritePipelineKey::TONEMAP_METHOD_AGX, "TONEMAP_METHOD_AGX"),
    (
        SpritePipelineKey::TONEMAP_METHOD_SOMEWHAT_BORING_DISPLAY_TRANSFORM,
        "TONEMAP_METHOD_SOMEWHAT_BORING_DISPLAY_TRANSFORM",
    ),
    (
        SpritePipelineKey::TONEMAP_METHOD_TONY_MC_MAPFACE,
        "TONEMAP_METHOD_TONY_MC_MAPFACE",
    ),
    (
        SpritePipelineKey::TONEMAP_METHOD_BLENDER_FILMIC,
        "TONEMAP_METHOD_BLENDER_FILMIC",
    ),
    (
        SpritePipelineKey::TONEMAP_METHOD_PBR_NEUTRAL,
        "TONEMAP_METHOD_PBR_NEUTRAL",
    ),
];

impl SpecializedRenderPipeline for SpinePipeline {
    type Key = SpinePipelineKey;

    fn specialize(&self, key: Self::Key) -> RenderPipelineDescriptor {
        let view = key.view;
        let mut shader_defs: Vec<ShaderDefVal> = Vec::new();
        if key.blend.premultiplied {
            shader_defs.push("PREMULTIPLIED".into());
        }
        if view.contains(SpritePipelineKey::TONEMAP_IN_SHADER) {
            shader_defs.push("TONEMAP_IN_SHADER".into());
            shader_defs.push(ShaderDefVal::UInt(
                "TONEMAPPING_LUT_TEXTURE_BINDING_INDEX".into(),
                1,
            ));
            shader_defs.push(ShaderDefVal::UInt(
                "TONEMAPPING_LUT_SAMPLER_BINDING_INDEX".into(),
                2,
            ));
            let method = view.intersection(SpritePipelineKey::TONEMAP_METHOD_RESERVED_BITS);
            if let Some((_, name)) = TONEMAP_METHODS.iter().find(|(flag, _)| *flag == method) {
                shader_defs.push((*name).into());
            }
            if view.contains(SpritePipelineKey::DEBAND_DITHER) {
                shader_defs.push("DEBAND_DITHER".into());
            }
        }
        if view.contains(SpritePipelineKey::SRGB_COMPOSITING) {
            shader_defs.push("SRGB_OUTPUT".into());
        }
        if view.contains(SpritePipelineKey::OKLAB_COMPOSITING) {
            shader_defs.push("OKLAB_OUTPUT".into());
        }

        let vertex_layout = VertexBufferLayout {
            array_stride: VERTEX_STRIDE,
            step_mode: VertexStepMode::Vertex,
            attributes: vec![
                VertexAttribute {
                    format: VertexFormat::Float32x3,
                    offset: 0,
                    shader_location: 0,
                },
                VertexAttribute {
                    format: VertexFormat::Float32x2,
                    offset: 12,
                    shader_location: 1,
                },
                VertexAttribute {
                    format: VertexFormat::Unorm8x4,
                    offset: 20,
                    shader_location: 2,
                },
                VertexAttribute {
                    format: VertexFormat::Unorm8x4,
                    offset: 24,
                    shader_location: 3,
                },
            ],
        };

        RenderPipelineDescriptor {
            vertex: VertexState {
                shader: self.shader.clone(),
                shader_defs: shader_defs.clone(),
                buffers: vec![vertex_layout],
                ..Default::default()
            },
            fragment: Some(FragmentState {
                shader: self.shader.clone(),
                shader_defs,
                targets: vec![Some(ColorTargetState {
                    format: view.target_format(),
                    blend: Some(key.blend.blend_state()),
                    write_mask: ColorWrites::ALL,
                })],
                ..Default::default()
            }),
            layout: vec![self.view_layout.clone(), self.page_layout.clone()],
            // Like sprites: never write depth, only read it in case an opaque mesh wrote some.
            depth_stencil: Some(DepthStencilState {
                format: CORE_2D_DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(CompareFunction::GreaterEqual),
                stencil: StencilState {
                    front: StencilFaceState::IGNORE,
                    back: StencilFaceState::IGNORE,
                    read_mask: 0,
                    write_mask: 0,
                },
                bias: DepthBiasState {
                    constant: 0,
                    slope_scale: 0.0,
                    clamp: 0.0,
                },
            }),
            multisample: MultisampleState {
                count: view.msaa_samples(),
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            label: Some("spine_pipeline".into()),
            ..Default::default()
        }
    }
}

/// A GPU buffer that is rewritten every frame and only reallocated when it has to grow.
#[derive(Debug, Default)]
struct StreamBuffer {
    buffer: Option<Buffer>,
    capacity: u64,
}

impl StreamBuffer {
    /// Writes `bytes` at the start of the buffer, growing it (to a power of two) if needed.
    fn upload(
        &mut self,
        device: &RenderDevice,
        queue: &RenderQueue,
        label: &'static str,
        usage: BufferUsages,
        bytes: &[u8],
    ) {
        if bytes.is_empty() {
            return;
        }
        let needed = bytes.len() as u64;
        if self.capacity < needed || self.buffer.is_none() {
            self.capacity = needed.next_power_of_two();
            self.buffer = Some(device.create_buffer(&BufferDescriptor {
                label: Some(label),
                size: self.capacity,
                usage: usage | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        if let Some(buffer) = &self.buffer {
            queue.write_buffer(buffer, 0, bytes);
        }
    }
}

/// The render-world side of [`SpineGeometry`]: the uploaded buffers and the draws to issue.
#[derive(Resource, Debug, Default)]
pub(crate) struct RenderGeometry {
    vertices: StreamBuffer,
    indices: StreamBuffer,
    draws: Vec<SpineDraw>,
}

/// Uploads this frame's geometry straight from the main world's buffers, so it is copied once.
pub(crate) fn extract_geometry(
    geometry: Extract<Res<SpineGeometry>>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    mut render: ResMut<RenderGeometry>,
) {
    render.vertices.upload(
        &device,
        &queue,
        "spine_vertices",
        BufferUsages::VERTEX,
        bytemuck::cast_slice(&geometry.vertices),
    );
    render.indices.upload(
        &device,
        &queue,
        "spine_indices",
        BufferUsages::INDEX,
        bytemuck::cast_slice(&geometry.indices),
    );
    render.draws.clone_from(&geometry.draws);
}

/// The tonemapping method of a camera as a pipeline key bit.
fn tonemapping_key(tonemapping: &Tonemapping) -> SpritePipelineKey {
    match tonemapping {
        Tonemapping::None | Tonemapping::Linear => SpritePipelineKey::TONEMAP_METHOD_LINEAR,
        Tonemapping::Reinhard => SpritePipelineKey::TONEMAP_METHOD_REINHARD,
        Tonemapping::ReinhardLuminance => SpritePipelineKey::TONEMAP_METHOD_REINHARD_LUMINANCE,
        Tonemapping::AcesFitted => SpritePipelineKey::TONEMAP_METHOD_ACES_FITTED,
        Tonemapping::AgX => SpritePipelineKey::TONEMAP_METHOD_AGX,
        Tonemapping::SomewhatBoringDisplayTransform => {
            SpritePipelineKey::TONEMAP_METHOD_SOMEWHAT_BORING_DISPLAY_TRANSFORM
        }
        Tonemapping::TonyMcMapface => SpritePipelineKey::TONEMAP_METHOD_TONY_MC_MAPFACE,
        Tonemapping::BlenderFilmic => SpritePipelineKey::TONEMAP_METHOD_BLENDER_FILMIC,
        Tonemapping::KhronosPbrNeutral => SpritePipelineKey::TONEMAP_METHOD_PBR_NEUTRAL,
    }
}

/// The part of the pipeline key that comes from the camera, worked out as Bevy's sprite renderer
/// does: tonemapping (and with it debanding) only runs in the shader when the camera is not HDR
/// and its tonemapping is not `None`.
fn view_key(
    (camera, view, msaa, tonemapping, dither, compositing_space, _): CameraViewItem,
) -> SpritePipelineKey {
    let mut key = SpritePipelineKey::from_target_format(view.target_format)
        | SpritePipelineKey::from_msaa_samples(msaa.samples())
        | SpritePipelineKey::from_compositing_space(ResolvedCompositingSpace::space(
            compositing_space,
        ));
    if let Some(tonemapping) =
        tonemapping.filter(|tonemapping| !camera.hdr && tonemapping.is_enabled())
    {
        key |= SpritePipelineKey::TONEMAP_IN_SHADER | tonemapping_key(tonemapping);
        if let Some(DebandDither::Enabled) = dither {
            key |= SpritePipelineKey::DEBAND_DITHER;
        }
    }
    key
}

/// What a camera contributes to the pipeline key, and the render layers it draws.
type CameraView = (
    &'static ExtractedCamera,
    &'static ExtractedView,
    &'static Msaa,
    Option<&'static Tonemapping>,
    Option<&'static DebandDither>,
    Option<&'static ResolvedCompositingSpace>,
    Option<&'static RenderLayers>,
);

/// One camera as the query yields it.
type CameraViewItem<'a> = ROQueryItem<'a, 'a, CameraView>;

/// The key under which the phase stores draw number `index`.
///
/// Draws are not entities, but a phase keeps its items in a map keyed by entity, and an item
/// whose key is already there replaces the old one. Each draw therefore needs a key of its own.
/// The keys count down from just below the placeholder entity, whose index is the largest one.
fn phase_key(index: usize) -> (Entity, MainEntity) {
    let raw = u32::MAX
        - 2
        - u32::try_from(index)
            .unwrap_or(u32::MAX - 2)
            .min(u32::MAX - 2);
    let entity = Entity::from_raw_u32(raw).expect("an index below the placeholder is valid");
    (entity, MainEntity::from(entity))
}

/// The draws, with their indices, that share a render layer with `view_layers`.
fn draws_on_layers<'a>(
    draws: &'a [SpineDraw],
    view_layers: &'a RenderLayers,
) -> impl Iterator<Item = (usize, &'a SpineDraw)> + 'a {
    draws
        .iter()
        .enumerate()
        .filter(move |(_, draw)| view_layers.intersects(&draw.layers))
}

/// Adds a phase item for every draw that shares a render layer with the view, to be sorted by
/// depth with the rest of the transparent 2D items.
///
/// Layers follow Bevy's rule: an entity without [`RenderLayers`] is on layer 0. Per-camera
/// frustum culling is not applied: a skeleton that any camera sees is sent to every camera whose
/// layers match, and the GPU clips what is off screen. Draws of neighbouring skeletons are merged
/// into one, so they cannot be culled one by one per camera.
pub(crate) fn queue_spine(
    draw_functions: Res<DrawFunctions<Transparent2d>>,
    pipeline: Res<SpinePipeline>,
    mut pipelines: ResMut<SpecializedRenderPipelines<SpinePipeline>>,
    pipeline_cache: Res<PipelineCache>,
    geometry: Res<RenderGeometry>,
    mut phases: ResMut<ViewSortedRenderPhases<Transparent2d>>,
    cameras: Query<CameraView>,
) {
    let draw_function = draw_functions.read().id::<DrawSpine>();
    for camera in &cameras {
        // The query item is a tuple of references, so it is `Copy`: taking it apart here still
        // leaves `camera` whole for `view_key`.
        let (_, view, _, _, _, _, layers) = camera;
        let Some(phase) = phases.get_mut(&view.retained_view_entity) else {
            continue;
        };
        let view_layers = layers.unwrap_or_default();
        let view_key = view_key(camera);
        phase.items.reserve(geometry.draws.len());
        let mut last: Option<(BlendKey, CachedRenderPipelineId)> = None;
        for (index, draw) in draws_on_layers(&geometry.draws, view_layers) {
            let pipeline_id = match last {
                Some((blend, id)) if blend == draw.blend => id,
                _ => {
                    let key = SpinePipelineKey {
                        view: view_key,
                        blend: draw.blend,
                    };
                    let id = pipelines.specialize(&pipeline_cache, &pipeline, key);
                    last = Some((draw.blend, id));
                    id
                }
            };
            phase.add_transient(Transparent2d {
                sort_key: FloatOrd(draw.depth),
                entity: phase_key(index),
                pipeline: pipeline_id,
                draw_function,
                // Each item is drawn on its own: a range of one.
                batch_range: 0..1,
                extra_index: PhaseItemExtraIndex::None,
                extracted_index: index,
                indexed: true,
            });
        }
    }
}

/// The bind group of each atlas page that has been uploaded to the GPU.
#[derive(Resource, Debug, Default)]
pub(crate) struct PageBindGroups(HashMap<AssetId<Image>, BindGroup>);

/// Creates the bind group of every page that is drawn and does not have one yet, and drops those
/// of images that changed.
pub(crate) fn prepare_page_bind_groups(
    device: Res<RenderDevice>,
    pipeline_cache: Res<PipelineCache>,
    pipeline: Res<SpinePipeline>,
    gpu_images: Res<RenderAssets<GpuImage>>,
    geometry: Res<RenderGeometry>,
    events: Res<SpriteAssetEvents>,
    mut bind_groups: ResMut<PageBindGroups>,
) {
    for event in &events.images {
        if let AssetEvent::Unused { id }
        | AssetEvent::Modified { id }
        | AssetEvent::Removed { id } = event
        {
            bind_groups.0.remove(id);
        }
    }
    let mut previous = None;
    for draw in &geometry.draws {
        if previous == Some(draw.page) {
            continue;
        }
        previous = Some(draw.page);
        if bind_groups.0.contains_key(&draw.page) {
            continue;
        }
        let Some(gpu_image) = gpu_images.get(draw.page) else {
            continue;
        };
        bind_groups.0.insert(
            draw.page,
            device.create_bind_group(
                "spine_page_bind_group",
                &pipeline_cache.get_bind_group_layout(&pipeline.page_layout),
                &BindGroupEntries::sequential((&gpu_image.texture_view, &gpu_image.sampler)),
            ),
        );
    }
}

/// How a draw is issued: pipeline, view, the draw's page, then the indices.
pub(crate) type DrawSpine = (
    SetItemPipeline,
    SetSpriteViewBindGroup<0>,
    SetSpinePageBindGroup<1>,
    DrawSpineIndices,
);

/// Binds the atlas page of the draw.
pub(crate) struct SetSpinePageBindGroup<const I: usize>;

impl<const I: usize> RenderCommand<Transparent2d> for SetSpinePageBindGroup<I> {
    type Param = (SRes<PageBindGroups>, SRes<RenderGeometry>);
    type ViewQuery = ();
    type ItemQuery = ();

    fn render<'w>(
        item: &Transparent2d,
        _view: ROQueryItem<'w, '_, Self::ViewQuery>,
        _entity: Option<ROQueryItem<'w, '_, Self::ItemQuery>>,
        (bind_groups, geometry): SystemParamItem<'w, '_, Self::Param>,
        pass: &mut TrackedRenderPass<'w>,
    ) -> RenderCommandResult {
        let Some(draw) = geometry.into_inner().draws.get(item.extracted_index) else {
            return RenderCommandResult::Skip;
        };
        let Some(bind_group) = bind_groups.into_inner().0.get(&draw.page) else {
            return RenderCommandResult::Skip;
        };
        pass.set_bind_group(I, bind_group, &[]);
        RenderCommandResult::Success
    }
}

/// Draws the indices of the draw from the shared buffers.
pub(crate) struct DrawSpineIndices;

impl RenderCommand<Transparent2d> for DrawSpineIndices {
    type Param = SRes<RenderGeometry>;
    type ViewQuery = ();
    type ItemQuery = ();

    fn render<'w>(
        item: &Transparent2d,
        _view: ROQueryItem<'w, '_, Self::ViewQuery>,
        _entity: Option<ROQueryItem<'w, '_, Self::ItemQuery>>,
        geometry: SystemParamItem<'w, '_, Self::Param>,
        pass: &mut TrackedRenderPass<'w>,
    ) -> RenderCommandResult {
        let geometry = geometry.into_inner();
        let (Some(draw), Some(vertices), Some(indices)) = (
            geometry.draws.get(item.extracted_index),
            geometry.vertices.buffer.as_ref(),
            geometry.indices.buffer.as_ref(),
        ) else {
            return RenderCommandResult::Skip;
        };
        pass.set_index_buffer(indices.slice(..), IndexFormat::Uint32);
        pass.set_vertex_buffer(0, vertices.slice(..));
        pass.draw_indexed(draw.indices.clone(), 0, 0..1);
        RenderCommandResult::Success
    }
}

/// Registers the Spine render pipeline in the render world.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct SpineRenderPlugin;

impl Plugin for SpineRenderPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "spine.wesl");
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .init_resource::<RenderGeometry>()
            .init_resource::<PageBindGroups>()
            .init_gpu_resource::<SpecializedRenderPipelines<SpinePipeline>>()
            .add_render_command::<Transparent2d, DrawSpine>()
            .add_systems(RenderStartup, init_spine_pipeline)
            .add_systems(ExtractSchedule, extract_geometry)
            .add_systems(
                Render,
                (
                    queue_spine.in_set(RenderSystems::Queue),
                    prepare_page_bind_groups.in_set(RenderSystems::PrepareBindGroups),
                ),
            );
    }
}

#[cfg(test)]
mod tests {
    use spine2d_core::BlendMode;

    use super::*;

    fn draw_on(layers: RenderLayers) -> SpineDraw {
        SpineDraw {
            depth: 0.0,
            page: AssetId::default(),
            blend: BlendKey::new(BlendMode::Normal, true),
            layers,
            indices: 0..6,
        }
    }

    fn drawn_by(draws: &[SpineDraw], view_layers: &RenderLayers) -> Vec<usize> {
        draws_on_layers(draws, view_layers)
            .map(|(index, _)| index)
            .collect()
    }

    #[test]
    fn each_camera_gets_only_the_draws_on_its_layers() {
        let draws = [
            draw_on(RenderLayers::layer(0)),
            draw_on(RenderLayers::layer(1)),
            draw_on(RenderLayers::from_layers(&[0, 1])),
        ];

        let first_camera = drawn_by(&draws, &RenderLayers::layer(0));
        let second_camera = drawn_by(&draws, &RenderLayers::layer(1));

        assert_eq!(first_camera, [0, 2]);
        assert_eq!(second_camera, [1, 2]);
    }

    #[test]
    fn a_camera_and_skeletons_without_layers_share_layer_zero() {
        // What `unwrap_or_default` gives a camera or a skeleton without `RenderLayers`.
        let no_layers: &RenderLayers = Default::default();
        let draws = [draw_on(no_layers.clone()), draw_on(RenderLayers::layer(1))];

        let drawn = drawn_by(&draws, no_layers);

        assert_eq!(drawn, [0]);
    }

    #[test]
    fn every_draw_gets_its_own_phase_key() {
        let keys: Vec<_> = (0..64).map(phase_key).collect();

        for (index, key) in keys.iter().enumerate() {
            assert_ne!(key.0, Entity::PLACEHOLDER);
            assert!(keys[..index].iter().all(|earlier| earlier != key));
        }
    }

    #[test]
    fn phase_key_survives_a_huge_draw_index() {
        assert_ne!(phase_key(usize::MAX).0, Entity::PLACEHOLDER);
    }
}

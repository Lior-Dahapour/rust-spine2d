#import bevy_sprite::sprite_view_bindings::view

#ifdef TONEMAP_IN_SHADER
#import bevy_core_pipeline::tonemapping
#endif
#ifdef SRGB_OUTPUT
#import bevy_render::color_operations::linear_to_srgb
#endif
#ifdef OKLAB_OUTPUT
#import bevy_render::color_operations::linear_rgb_to_oklab
#endif

@group(1) @binding(0) var page: texture_2d<f32>;
@group(1) @binding(1) var page_sampler: sampler;

struct Vertex {
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) light: vec4<f32>,
    @location(3) dark: vec4<f32>,
};

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) light: vec4<f32>,
    @location(2) dark: vec3<f32>,
};

@vertex
fn vertex(vertex: Vertex) -> VertexOutput {
    var out: VertexOutput;
    out.position = view.clip_from_world * vec4<f32>(vertex.position, 1.0);
    out.uv = vertex.uv;
#ifdef PREMULTIPLIED
    out.light = vec4<f32>(vertex.light.rgb * vertex.light.a, vertex.light.a);
    out.dark = vertex.dark.rgb * vertex.light.a;
#else
    out.light = vertex.light;
    out.dark = vertex.dark.rgb;
#endif
    return out;
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let texel = textureSample(page, page_sampler, in.uv);
#ifdef PREMULTIPLIED
    var color = vec4<f32>(
        (texel.a - texel.rgb) * in.dark + texel.rgb * in.light.rgb,
        texel.a * in.light.a
    );
#else
    var color = vec4<f32>(
        texel.rgb * in.light.rgb + (vec3<f32>(1.0) - texel.rgb) * in.dark,
        texel.a * in.light.a
    );
#endif

#ifdef TONEMAP_IN_SHADER
    color = tonemapping::tone_mapping(color, view.color_grading);
#endif
#ifdef SRGB_OUTPUT
    color = vec4(linear_to_srgb(color.rgb), color.a);
#endif
#ifdef OKLAB_OUTPUT
    color = vec4(linear_rgb_to_oklab(color.rgb), color.a);
#endif
    return color;
}

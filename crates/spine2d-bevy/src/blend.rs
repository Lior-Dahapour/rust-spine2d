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

//! How a batch is blended with what is already on screen.

use bevy::render::render_resource::{BlendComponent, BlendFactor, BlendOperation, BlendState};
use spine2d_core::BlendMode;

/// The blend mode of a batch and whether its atlas page has premultiplied alpha. Together they
/// pick the GPU blend state and the shader variant.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct BlendKey {
    blend_mode: u8,
    /// Whether the page's color channels are already multiplied by its alpha.
    pub premultiplied: bool,
}

impl BlendKey {
    /// The key for a blend mode and an atlas page's alpha mode.
    pub(crate) fn new(blend_mode: BlendMode, premultiplied: bool) -> Self {
        BlendKey {
            blend_mode: blend_mode as u8,
            premultiplied,
        }
    }

    fn blend_mode(self) -> BlendMode {
        match self.blend_mode {
            1 => BlendMode::Additive,
            2 => BlendMode::Multiply,
            3 => BlendMode::Screen,
            _ => BlendMode::Normal,
        }
    }

    /// The GPU blend state that implements the blend mode.
    pub(crate) fn blend_state(self) -> BlendState {
        let source = if self.premultiplied {
            BlendFactor::One
        } else {
            BlendFactor::SrcAlpha
        };
        let (color_src, color_dst, alpha_dst) = match self.blend_mode() {
            BlendMode::Normal => (
                source,
                BlendFactor::OneMinusSrcAlpha,
                BlendFactor::OneMinusSrcAlpha,
            ),
            BlendMode::Additive => (source, BlendFactor::One, BlendFactor::One),
            BlendMode::Multiply => (
                BlendFactor::Dst,
                BlendFactor::OneMinusSrcAlpha,
                BlendFactor::OneMinusSrcAlpha,
            ),
            BlendMode::Screen => (
                BlendFactor::One,
                BlendFactor::OneMinusSrc,
                BlendFactor::OneMinusSrcAlpha,
            ),
        };
        BlendState {
            color: BlendComponent {
                src_factor: color_src,
                dst_factor: color_dst,
                operation: BlendOperation::Add,
            },
            alpha: BlendComponent {
                src_factor: BlendFactor::One,
                dst_factor: alpha_dst,
                operation: BlendOperation::Add,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn premultiplied_normal_blending_adds_the_source_as_is() {
        let state = BlendKey::new(BlendMode::Normal, true).blend_state();
        assert_eq!(state.color.src_factor, BlendFactor::One);
        assert_eq!(state.color.dst_factor, BlendFactor::OneMinusSrcAlpha);
    }

    #[test]
    fn straight_alpha_normal_blending_scales_the_source_by_its_alpha() {
        let state = BlendKey::new(BlendMode::Normal, false).blend_state();
        assert_eq!(state.color.src_factor, BlendFactor::SrcAlpha);
    }

    #[test]
    fn screen_blending_uses_the_inverse_source_color() {
        let state = BlendKey::new(BlendMode::Screen, true).blend_state();
        assert_eq!(state.color.dst_factor, BlendFactor::OneMinusSrc);
    }

    #[test]
    fn the_key_round_trips_every_blend_mode() {
        for mode in [
            BlendMode::Normal,
            BlendMode::Additive,
            BlendMode::Multiply,
            BlendMode::Screen,
        ] {
            assert_eq!(BlendKey::new(mode, false).blend_mode(), mode);
        }
    }
}

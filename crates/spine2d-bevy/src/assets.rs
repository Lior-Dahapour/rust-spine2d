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

//! The skeleton asset and its loader.
//!
//! One file is enough to load a skeleton: the loader reads the atlas that sits next to it (or the
//! one named in the settings), builds the [`SkeletonData`] and, with the `render` feature, starts
//! loading the atlas page images.

use bevy::asset::io::Reader;
use bevy::asset::{Asset, AssetLoader, LoadContext};
use bevy::reflect::TypePath;
use serde::{Deserialize, Serialize};
use spine2d_core::{
    AnimationStateData, Atlas, AtlasAttachmentLoader, AtlasPage, LoadError, SkeletonBinary,
    SkeletonData, SkeletonJson, TextureLoader,
};
use thiserror::Error;

#[cfg(feature = "render")]
use bevy::{asset::Handle, image::Image};

/// A loaded skeleton: the setup data and the mix settings that every skeleton entity using this
/// asset shares, and the atlas page images.
///
/// Entities find it through the asset id they hold, and read it every frame, so a change made
/// through `Assets::get_mut` (a bone's length, a mix) is seen by all of them at once. Changing it
/// also flags those entities so they rebuild their update order on the next frame.
#[derive(Asset, TypePath)]
pub struct SkeletonAsset {
    data: SkeletonData,
    mixes: AnimationStateData,
    /// Whether each atlas page has premultiplied alpha, indexed by page.
    premultiplied: Vec<bool>,
    #[cfg(feature = "render")]
    pages: Vec<Handle<Image>>,
}

impl SkeletonAsset {
    /// The setup data.
    pub fn data(&self) -> &SkeletonData {
        &self.data
    }

    /// The setup data, to change. Every entity using this asset sees the change.
    ///
    /// Values can be changed freely: lengths, colors, setup poses, constraint settings. Adding or
    /// removing bones, slots or constraints is not supported, because live skeletons are sized
    /// for the data they were made from.
    pub fn data_mut(&mut self) -> &mut SkeletonData {
        &mut self.data
    }

    /// The crossfade durations between animations.
    pub fn mixes(&self) -> &AnimationStateData {
        &self.mixes
    }

    /// The crossfade durations between animations, to change. Every entity using this asset sees
    /// the change the next time one of its animations starts or mixes.
    pub fn mixes_mut(&mut self) -> &mut AnimationStateData {
        &mut self.mixes
    }

    /// Sets the crossfade duration from animation `from` to animation `to`, in seconds. Returns
    /// false, and sets nothing, if the skeleton has no animation of either name.
    pub fn set_mix(&mut self, from: &str, to: &str, duration: f32) -> bool {
        self.mixes.set_mix_with(&self.data, from, to, duration)
    }

    /// Whether the atlas page with the given index has premultiplied alpha.
    pub fn is_premultiplied(&self, page: usize) -> bool {
        self.premultiplied.get(page).copied().unwrap_or(false)
    }

    /// The image of the atlas page with the given index.
    #[cfg(feature = "render")]
    pub fn page_image(&self, page: usize) -> Option<&Handle<Image>> {
        self.pages.get(page)
    }

    /// An asset around `data` with no mixes and no atlas pages, for tests.
    #[cfg(test)]
    pub(crate) fn for_tests(data: SkeletonData) -> Self {
        SkeletonAsset {
            data,
            mixes: AnimationStateData::detached(),
            premultiplied: Vec::new(),
            #[cfg(feature = "render")]
            pages: Vec::new(),
        }
    }
}

/// Options for loading a skeleton file, set through the asset meta file or
/// `AssetServer::load_with_settings`.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SkeletonSettings {
    /// Path of the atlas, relative to the asset root. Defaults to the skeleton file's path with
    /// the extension replaced by `.atlas`.
    pub atlas: Option<String>,
    /// Scale applied to bone lengths and translations while loading.
    pub scale: f32,
    /// Crossfade duration between animations that have no explicit mix, in seconds.
    pub default_mix: f32,
}

impl Default for SkeletonSettings {
    fn default() -> Self {
        SkeletonSettings {
            atlas: None,
            scale: 1.0,
            default_mix: 0.0,
        }
    }
}

/// Why a skeleton file could not be loaded.
#[derive(Debug, Error)]
pub enum SkeletonLoadError {
    /// Reading the skeleton or atlas file failed.
    #[error("could not read {path}: {source}")]
    Io {
        /// The file that could not be read.
        path: String,
        /// What went wrong.
        #[source]
        source: std::io::Error,
    },
    /// The atlas file is not valid UTF-8.
    #[error("atlas {0} is not valid UTF-8")]
    AtlasEncoding(String),
    /// The skeleton data is malformed.
    #[error("invalid skeleton data in {path}: {source}")]
    Skeleton {
        /// The skeleton file.
        path: String,
        /// What is wrong with it.
        #[source]
        source: LoadError,
    },
    /// The file extension is neither `skel` nor `spine-json`.
    #[error("unsupported skeleton file {0}: expected .skel or .spine-json")]
    Extension(String),
}

/// Loads `.skel` (binary) and `.spine-json` skeleton files.
#[derive(Default, TypePath)]
pub struct SkeletonLoader;

/// Gives every atlas page the handle `index + 1` (0 means "no texture"), which the render
/// commands carry back so a page can be found from a batch.
struct PageIndexLoader;

impl TextureLoader for PageIndexLoader {
    fn load(&mut self, page: &mut AtlasPage, _path: &str) {
        page.texture = page.index + 1;
    }

    fn unload(&mut self, _texture: usize) {}
}

/// `path` with its extension replaced by `extension`.
fn with_extension(path: &str, extension: &str) -> String {
    let stem = path.rfind('.').map_or(path, |dot| &path[..dot]);
    format!("{stem}.{extension}")
}

/// The directory part of a `/`-separated asset path.
fn parent_dir(path: &str) -> &str {
    path.rfind('/').map_or("", |slash| &path[..slash])
}

impl AssetLoader for SkeletonLoader {
    type Asset = SkeletonAsset;
    type Settings = SkeletonSettings;
    type Error = SkeletonLoadError;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        settings: &SkeletonSettings,
        load_context: &mut LoadContext<'_>,
    ) -> Result<SkeletonAsset, SkeletonLoadError> {
        let path = load_context
            .path()
            .path()
            .to_string_lossy()
            .replace('\\', "/");
        let io_error = |path: &str| {
            let path = path.to_owned();
            move |source| SkeletonLoadError::Io { path, source }
        };
        let mut skeleton_bytes = Vec::new();
        reader
            .read_to_end(&mut skeleton_bytes)
            .await
            .map_err(io_error(&path))?;

        let atlas_path = settings
            .atlas
            .clone()
            .unwrap_or_else(|| with_extension(&path, "atlas"));
        let atlas_bytes = load_context
            .read_asset_bytes(atlas_path.clone())
            .await
            .map_err(|source| SkeletonLoadError::Io {
                path: atlas_path.clone(),
                source: std::io::Error::other(source),
            })?;
        let atlas_text = std::str::from_utf8(&atlas_bytes)
            .map_err(|_| SkeletonLoadError::AtlasEncoding(atlas_path.clone()))?;
        let atlas = Atlas::parse(
            atlas_text,
            parent_dir(&atlas_path),
            Some(&mut PageIndexLoader),
        );

        let attachments = AtlasAttachmentLoader::new(&atlas);
        let skeleton_error = |source| SkeletonLoadError::Skeleton {
            path: path.clone(),
            source,
        };
        let data = match path.rsplit('.').next() {
            Some("skel") => {
                let mut loader = SkeletonBinary::new(&attachments);
                loader.set_scale(settings.scale);
                loader.read_skeleton_data(&skeleton_bytes)
            }
            Some("spine-json") => {
                let text = String::from_utf8_lossy(&skeleton_bytes);
                let mut loader = SkeletonJson::new(&attachments);
                loader.set_scale(settings.scale);
                loader.read_skeleton_data(&text)
            }
            _ => return Err(SkeletonLoadError::Extension(path)),
        }
        .map_err(skeleton_error)?;

        let mut mixes = AnimationStateData::detached();
        mixes.default_mix = settings.default_mix;

        Ok(SkeletonAsset {
            data,
            mixes,
            premultiplied: atlas.pages().iter().map(|page| page.pma).collect(),
            #[cfg(feature = "render")]
            pages: atlas
                .pages()
                .iter()
                .map(|page| load_context.load(page.texture_path.to_string()))
                .collect(),
        })
    }

    fn extensions(&self) -> &[&str] {
        &["skel", "spine-json"]
    }
}

/// Skeleton data for the tests of this crate.
#[cfg(test)]
pub(crate) mod test_support {
    use spine2d_core::{Atlas, AtlasAttachmentLoader, SkeletonData, SkeletonJson};

    /// A skeleton with a root bone that turns from 0 to 90 degrees in one second in the animation
    /// `turn`, an `arm` and a `target` bone below it, a slot `hand` on the arm, an IK constraint
    /// `aim`, and a second skin `alt`; `idle` does nothing.
    pub(crate) fn rig_data() -> SkeletonData {
        let atlas = Atlas::parse("", "", None);
        let attachments = AtlasAttachmentLoader::new(&atlas);
        SkeletonJson::new(&attachments)
            .read_skeleton_data(
                r#"{ "skeleton": { "spine": "4.3.0" },
                    "bones": [ { "name": "root" },
                               { "name": "arm", "parent": "root", "x": 10, "length": 10 },
                               { "name": "target", "parent": "root", "x": 20 } ],
                    "slots": [ { "name": "hand", "bone": "arm" } ],
                    "constraints": [ { "name": "aim", "type": "ik", "bones": [ "arm" ],
                                      "target": "target" } ],
                    "skins": [ { "name": "default" }, { "name": "alt" } ],
                    "animations": {
                        "turn": { "bones": { "root": { "rotate": [
                            { "value": 0 }, { "time": 1, "value": 90 } ] } } },
                        "idle": {}
                    } }"#,
            )
            .expect("the test skeleton is valid")
    }

    /// A skeleton with a root bone and two animations, `idle` and `walk`.
    pub(crate) fn two_animation_data() -> SkeletonData {
        let atlas = Atlas::parse("", "", None);
        let attachments = AtlasAttachmentLoader::new(&atlas);
        SkeletonJson::new(&attachments)
            .read_skeleton_data(
                r#"{ "skeleton": { "spine": "4.3.0" }, "bones": [ { "name": "root" } ],
                    "animations": { "idle": {}, "walk": {} } }"#,
            )
            .expect("the test skeleton is valid")
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::two_animation_data;
    use super::*;

    #[test]
    fn replaces_the_extension() {
        assert_eq!(
            with_extension("spineboy/spineboy.skel", "atlas"),
            "spineboy/spineboy.atlas"
        );
        assert_eq!(with_extension("hero", "atlas"), "hero.atlas");
    }

    #[test]
    fn finds_the_parent_directory() {
        assert_eq!(parent_dir("a/b/hero.atlas"), "a/b");
        assert_eq!(parent_dir("hero.atlas"), "");
    }

    #[test]
    fn page_loader_never_returns_the_empty_handle() {
        let mut page = AtlasPage {
            index: 0,
            ..AtlasPage::default()
        };
        PageIndexLoader.load(&mut page, "hero.png");
        assert_eq!(page.texture, 1);
    }

    #[test]
    fn set_mix_stores_the_duration_for_known_animations() {
        let mut asset = SkeletonAsset::for_tests(two_animation_data());

        assert!(asset.set_mix("idle", "walk", 0.25));

        assert_eq!(asset.mixes().mix("idle", "walk"), 0.25);
        assert_eq!(asset.mixes().mix("walk", "idle"), 0.0);
    }

    #[test]
    fn set_mix_rejects_unknown_animations() {
        let mut asset = SkeletonAsset::for_tests(two_animation_data());

        assert!(!asset.set_mix("idle", "missing", 1.0));

        assert_eq!(asset.mixes().mix("idle", "missing"), 0.0);
    }

    #[test]
    fn data_mut_changes_what_data_reads() {
        let mut asset = SkeletonAsset::for_tests(two_animation_data());

        asset.data_mut().bones[0].length = 42.0;

        assert_eq!(asset.data().bones[0].length, 42.0);
    }
}

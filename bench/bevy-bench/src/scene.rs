//! What one benchmark process draws: the command line, and where each skeleton is placed.
//!
//! The layout is the one `godot-bench/shared/bench.gd` uses, converted from Godot's y-down pixels
//! to Bevy's y-up world, so the same arguments produce the same picture in both engines.

use std::path::PathBuf;

use bevy::math::Vec2;
use thiserror::Error;

/// Width of the window in pixels.
pub const WINDOW_WIDTH: u32 = 900;
/// Height of the window in pixels.
pub const WINDOW_HEIGHT: u32 = 700;
/// Width of the area the grid of skeletons is fitted into.
const VIEW_WIDTH: f32 = 860.0;
/// Height of the area the grid of skeletons is fitted into.
const VIEW_HEIGHT: f32 = 560.0;
/// Frames skipped before measuring, when `--warmup` is not given.
pub const DEFAULT_WARMUP_FRAMES: u32 = 120;

const USAGE: &str = "usage: bevy-bench <asset dir> <skeleton> <atlas> <animation> <count> \
    <frames> <scale> [--lod] [--assets <root>] [--shots <prefix>] [--warmup <frames>]";

/// Why the command line could not be read.
#[derive(Debug, Error, PartialEq)]
pub enum SceneError {
    /// A required positional argument is missing.
    #[error("missing argument <{0}>\n{USAGE}")]
    Missing(&'static str),
    /// An argument is not a number of the expected kind.
    #[error("<{name}> must be a number, got {value:?}")]
    NotANumber { name: &'static str, value: String },
    /// A flag is unknown, or its value is missing.
    #[error("unknown or incomplete option {0:?}\n{USAGE}")]
    Option(String),
}

/// One benchmark scene: a grid of identical animated skeletons.
#[derive(Debug, Clone, PartialEq)]
pub struct Scene {
    /// Folder under the asset root that holds the skeleton, atlas and page images.
    pub asset_dir: String,
    /// Skeleton file name inside `asset_dir`.
    pub skeleton: String,
    /// Atlas file name inside `asset_dir`.
    pub atlas: String,
    /// Animation played on track 0, looping.
    pub animation: String,
    /// Number of skeletons.
    pub count: usize,
    /// Number of frames to time after the warm-up.
    pub frames: u32,
    /// Uniform scale of every skeleton.
    pub scale: f32,
    /// Whether the skeletons carry `SpineLod`.
    pub lod: bool,
    /// Asset root folder.
    pub assets: PathBuf,
    /// When set, take two screenshots named `<prefix>-a.png` and `<prefix>-b.png` at a fixed
    /// timestep instead of timing.
    pub shots: Option<String>,
    /// Frames to skip before measuring or taking the first screenshot.
    pub warmup: u32,
}

impl Scene {
    /// Reads the arguments that follow the program name.
    ///
    /// # Errors
    ///
    /// Returns a [`SceneError`] when a positional argument is missing or not a number, or when an
    /// option is unknown.
    pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Scene, SceneError> {
        let mut args = args.into_iter();
        let mut positional = |name| args.next().ok_or(SceneError::Missing(name));
        let asset_dir = positional("asset dir")?;
        let skeleton = positional("skeleton")?;
        let atlas = positional("atlas")?;
        let animation = positional("animation")?;
        let count = number(&positional("count")?, "count")?;
        let frames = number(&positional("frames")?, "frames")?;
        let scale = number(&positional("scale")?, "scale")?;
        let mut scene = Scene {
            asset_dir,
            skeleton,
            atlas,
            animation,
            count,
            frames,
            scale,
            lod: false,
            assets: PathBuf::from("assets"),
            shots: None,
            warmup: DEFAULT_WARMUP_FRAMES,
        };
        while let Some(option) = args.next() {
            let mut value = || {
                args.next()
                    .ok_or_else(|| SceneError::Option(option.clone()))
            };
            match option.as_str() {
                "--lod" => scene.lod = true,
                "--assets" => scene.assets = PathBuf::from(value()?),
                "--shots" => scene.shots = Some(value()?),
                "--warmup" => scene.warmup = number(&value()?, "warmup")?,
                _ => return Err(SceneError::Option(option)),
            }
        }
        Ok(scene)
    }

    /// Path of the skeleton file relative to the asset root.
    pub fn skeleton_path(&self) -> String {
        format!("{}/{}", self.asset_dir, self.skeleton)
    }

    /// Path of the atlas file relative to the asset root.
    pub fn atlas_path(&self) -> String {
        format!("{}/{}", self.asset_dir, self.atlas)
    }

    /// Number of columns of the grid.
    fn columns(&self) -> usize {
        (self.count as f32 * 1.5).sqrt().ceil() as usize
    }

    /// World position of skeleton `index`: the point its root bone stands on.
    pub fn position(&self, index: usize) -> Vec2 {
        let columns = self.columns();
        let rows = self.count.div_ceil(columns);
        let step_x = VIEW_WIDTH / columns as f32;
        let step_y = VIEW_HEIGHT / rows as f32;
        let x = 20.0 + (index % columns) as f32 * step_x + step_x * 0.5;
        let y = 80.0 + (index / columns) as f32 * step_y + step_y;
        Vec2::new(
            x - WINDOW_WIDTH as f32 / 2.0,
            WINDOW_HEIGHT as f32 / 2.0 - y,
        )
    }
}

/// Parses `text` as a number, naming the argument in the error.
fn number<T: std::str::FromStr>(text: &str, name: &'static str) -> Result<T, SceneError> {
    text.parse().map_err(|_| SceneError::NotANumber {
        name,
        value: text.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(text: &str) -> Vec<String> {
        text.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn parses_positional_arguments_and_defaults() {
        let scene = Scene::parse(args("tank tank-pro.skel tank.atlas drive 100 600 0.04")).unwrap();

        assert_eq!(scene.skeleton_path(), "tank/tank-pro.skel");
        assert_eq!(scene.atlas_path(), "tank/tank.atlas");
        assert_eq!((scene.count, scene.frames, scene.scale), (100, 600, 0.04));
        assert!(!scene.lod && scene.shots.is_none());
        assert_eq!(scene.warmup, DEFAULT_WARMUP_FRAMES);
    }

    #[test]
    fn parses_options() {
        let scene = Scene::parse(args(
            "a b c d 6 5 0.1 --lod --shots out/x --warmup 40 --assets /art",
        ))
        .unwrap();

        assert!(scene.lod);
        assert_eq!(scene.shots.as_deref(), Some("out/x"));
        assert_eq!(scene.warmup, 40);
        assert_eq!(scene.assets, PathBuf::from("/art"));
    }

    #[test]
    fn reports_missing_and_malformed_arguments() {
        assert_eq!(
            Scene::parse(args("a b c d 6")).unwrap_err(),
            SceneError::Missing("frames")
        );
        assert_eq!(
            Scene::parse(args("a b c d six 5 0.1")).unwrap_err(),
            SceneError::NotANumber {
                name: "count",
                value: "six".into()
            }
        );
        assert_eq!(
            Scene::parse(args("a b c d 6 5 0.1 --bogus")).unwrap_err(),
            SceneError::Option("--bogus".into())
        );
        assert_eq!(
            Scene::parse(args("a b c d 6 5 0.1 --warmup")).unwrap_err(),
            SceneError::Option("--warmup".into())
        );
    }

    #[test]
    fn single_skeleton_stands_in_the_lower_part_of_the_window() {
        let scene = Scene::parse(args("a b c d 1 5 0.1")).unwrap();

        // One skeleton still gets 2 columns (ceil(sqrt(1.5))), as in bench.gd: Godot places it at
        // x = 20 + 215, y = 80 + 560 in a 900x700 window with y down.
        assert_eq!(scene.position(0), Vec2::new(-215.0, -290.0));
    }

    #[test]
    fn grid_rows_go_down_the_window() {
        let scene = Scene::parse(args("a b c d 6 5 0.1")).unwrap();

        // 6 skeletons: 3 columns, 2 rows.
        let first = scene.position(0);
        assert_eq!(scene.position(1).y, first.y);
        assert!(scene.position(1).x > first.x);
        assert!(scene.position(3).y < first.y);
        assert_eq!(scene.position(3).x, first.x);
    }
}

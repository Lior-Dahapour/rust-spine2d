//! Compares two screenshots of the same scene.
//!
//! The two renderers are not expected to agree to the last bit (Bevy blends in linear space,
//! the sampler and anti-aliasing differ), so the result is a count of pixels whose largest
//! color channel difference exceeds a tolerance, plus a difference image to look at.

use image::{Rgba, RgbaImage};
use thiserror::Error;

/// Why two images cannot be compared.
#[derive(Debug, Error, PartialEq)]
pub enum CompareError {
    /// The images have different sizes.
    #[error("image sizes differ: reference {reference:?}, ours {ours:?}")]
    SizeMismatch {
        reference: (u32, u32),
        ours: (u32, u32),
    },
}

/// How far two images are apart.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DiffStats {
    /// Number of pixels in one image.
    pub pixels: u64,
    /// Pixels whose largest channel difference is above the tolerance.
    pub differing: u64,
    /// Largest channel difference anywhere, 0 to 255.
    pub max_diff: u8,
    /// Mean of the largest channel difference over all pixels.
    pub mean_diff: f64,
}

impl DiffStats {
    /// The share of pixels that differ above the tolerance, 0 to 1.
    pub fn fraction(&self) -> f64 {
        self.differing as f64 / self.pixels.max(1) as f64
    }
}

/// Brightness gain of the difference image, so small differences are visible.
const DIFF_GAIN: u32 = 8;

/// Compares the color channels of two images (alpha is ignored).
///
/// Returns the statistics and a difference image: pixels above `tolerance` are red, the others a
/// gray level that grows with the difference.
///
/// # Errors
///
/// Returns [`CompareError::SizeMismatch`] if the images differ in size.
pub fn compare(
    reference: &RgbaImage,
    ours: &RgbaImage,
    tolerance: u8,
) -> Result<(DiffStats, RgbaImage), CompareError> {
    if reference.dimensions() != ours.dimensions() {
        return Err(CompareError::SizeMismatch {
            reference: reference.dimensions(),
            ours: ours.dimensions(),
        });
    }
    let mut diff = RgbaImage::new(reference.width(), reference.height());
    let (mut differing, mut max_diff, mut sum) = (0u64, 0u8, 0u64);
    for ((a, b), out) in reference.pixels().zip(ours.pixels()).zip(diff.pixels_mut()) {
        let channel = (0..3)
            .map(|i| a[i].abs_diff(b[i]))
            .max()
            .expect("three channels");
        max_diff = max_diff.max(channel);
        sum += u64::from(channel);
        *out = if channel > tolerance {
            differing += 1;
            Rgba([255, 0, 0, 255])
        } else {
            let gray = (u32::from(channel) * DIFF_GAIN).min(255) as u8;
            Rgba([gray, gray, gray, 255])
        };
    }
    let pixels = u64::from(reference.width()) * u64::from(reference.height());
    let stats = DiffStats {
        pixels,
        differing,
        max_diff,
        mean_diff: sum as f64 / pixels.max(1) as f64,
    };
    Ok((stats, diff))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(width: u32, height: u32, color: [u8; 4]) -> RgbaImage {
        RgbaImage::from_pixel(width, height, Rgba(color))
    }

    #[test]
    fn identical_images_have_no_difference() {
        let image = solid(4, 3, [10, 20, 30, 255]);

        let (stats, diff) = compare(&image, &image, 0).unwrap();

        assert_eq!(
            (stats.differing, stats.max_diff, stats.mean_diff),
            (0, 0, 0.0)
        );
        assert_eq!(diff.get_pixel(0, 0), &Rgba([0, 0, 0, 255]));
    }

    #[test]
    fn counts_pixels_above_the_tolerance_using_the_largest_channel() {
        let reference = solid(2, 1, [100, 100, 100, 255]);
        let mut ours = reference.clone();
        ours.put_pixel(0, 0, Rgba([100, 100, 130, 255]));
        ours.put_pixel(1, 0, Rgba([102, 100, 100, 0]));

        let (stats, diff) = compare(&reference, &ours, 5).unwrap();

        assert_eq!(stats.differing, 1);
        assert_eq!(stats.max_diff, 30);
        assert_eq!(stats.mean_diff, 16.0);
        assert_eq!(stats.fraction(), 0.5);
        assert_eq!(diff.get_pixel(0, 0), &Rgba([255, 0, 0, 255]));
        assert_eq!(diff.get_pixel(1, 0), &Rgba([16, 16, 16, 255]));
    }

    #[test]
    fn rejects_images_of_different_sizes() {
        let error = compare(&solid(2, 2, [0; 4]), &solid(3, 2, [0; 4]), 0).unwrap_err();

        assert_eq!(
            error,
            CompareError::SizeMismatch {
                reference: (2, 2),
                ours: (3, 2)
            }
        );
    }
}

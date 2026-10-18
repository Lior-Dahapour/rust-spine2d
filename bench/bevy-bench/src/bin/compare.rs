//! `compare <reference.png> <ours.png> <diff.png> [tolerance] [max fraction]`
//!
//! Prints one `COMPARE` line, writes the difference image, and exits with an error when the share
//! of differing pixels is above the maximum fraction (default 0.002).

use anyhow::{Context, Result};
use bevy_bench::compare::compare;

const DEFAULT_TOLERANCE: u8 = 16;
const DEFAULT_MAX_FRACTION: f64 = 0.002;

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let (Some(reference), Some(ours), Some(diff)) = (args.next(), args.next(), args.next()) else {
        anyhow::bail!(
            "usage: compare <reference.png> <ours.png> <diff.png> [tolerance] [max fraction]"
        );
    };
    let tolerance = match args.next() {
        Some(text) => text.parse().context("tolerance must be 0 to 255")?,
        None => DEFAULT_TOLERANCE,
    };
    let max_fraction = match args.next() {
        Some(text) => text.parse().context("max fraction must be a number")?,
        None => DEFAULT_MAX_FRACTION,
    };
    let open = |path: &str| -> Result<_> {
        Ok(image::open(path)
            .with_context(|| format!("could not read {path}"))?
            .to_rgba8())
    };
    let (stats, image) = compare(&open(&reference)?, &open(&ours)?, tolerance)?;
    image
        .save(&diff)
        .with_context(|| format!("could not write {diff}"))?;
    println!(
        "COMPARE differing={} pixels={} fraction={:.5} max_diff={} mean_diff={:.4}",
        stats.differing,
        stats.pixels,
        stats.fraction(),
        stats.max_diff,
        stats.mean_diff
    );
    anyhow::ensure!(
        stats.fraction() <= max_fraction,
        "{:.3}% of the pixels differ by more than {tolerance}",
        stats.fraction() * 100.0
    );
    Ok(())
}

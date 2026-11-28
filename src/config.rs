//! Basic local configuration for the prototype.
//!
//! Values here are intentionally conservative and easy to tweak. No external
//! config format or dependency is used in Phase 1.

use std::path::PathBuf;

/// Unique title used to locate our own native window with `FindWindowW`.
pub const WINDOW_TITLE: &str = "Seyvra Wallpaper POC";

#[derive(Debug, Clone)]
pub struct Config {
    pub background: PathBuf,
    pub foreground: PathBuf,
    pub motion: MotionConfig,
}

#[derive(Debug, Clone, Copy)]
pub struct MotionConfig {
    /// Exponential tracking rate (higher = snappier).
    pub tracking_rate: f32,
    /// Slower exponential rate used while returning to center.
    pub return_rate: f32,
    /// Seconds without cursor movement before the scene returns to center.
    pub idle_return_secs: f32,
    /// Foreground offset as a fraction of the smaller viewport dimension.
    pub foreground_offset_ratio: f32,
    /// Background offset (opposite direction), same unit.
    pub background_offset_ratio: f32,
    /// Maximum foreground X/Y tilt in degrees.
    pub max_tilt_degrees: f32,
    /// Extra rendered area so parallax/tilt never exposes the monitor edges.
    pub overscan: f32,
    /// Below this normalized delta the scene is considered settled.
    pub settle_epsilon: f32,
}

impl Default for MotionConfig {
    fn default() -> Self {
        Self {
            tracking_rate: 8.0,
            return_rate: 3.0,
            idle_return_secs: 1.5,
            foreground_offset_ratio: 0.018,
            background_offset_ratio: 0.008,
            max_tilt_degrees: 5.0,
            overscan: 1.12,
            settle_epsilon: 0.0008,
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            background: PathBuf::from("assets/background.jpg"),
            foreground: PathBuf::from("assets/foreground.png"),
            motion: MotionConfig::default(),
        }
    }
}

impl Config {
    /// Optional CLI overrides: `seyvra [background] [foreground]`.
    pub fn from_args() -> Self {
        let mut config = Config::default();
        let mut args = std::env::args_os().skip(1);
        if let Some(path) = args.next() {
            config.background = PathBuf::from(path);
        }
        if let Some(path) = args.next() {
            config.foreground = PathBuf::from(path);
        }
        config
    }
}

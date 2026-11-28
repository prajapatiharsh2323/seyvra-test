//! Pure parallax math. No Win32, no macroquad, no allocation in `update`.

use crate::config::MotionConfig;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}

impl Vec2 {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    pub fn sub(self, rhs: Self) -> Self {
        Self::new(self.x - rhs.x, self.y - rhs.y)
    }

    pub fn add(self, rhs: Self) -> Self {
        Self::new(self.x + rhs.x, self.y + rhs.y)
    }

    pub fn scale(self, factor: f32) -> Self {
        Self::new(self.x * factor, self.y * factor)
    }

    pub fn length(self) -> f32 {
        (self.x * self.x + self.y * self.y).sqrt()
    }
}

/// Immutable per-frame input for the animation.
#[derive(Debug, Clone, Copy)]
pub struct AnimationInput {
    /// Pointer position normalized to `[-1, 1]` around the monitor center.
    pub target: Vec2,
    /// Seconds since last frame, clamped by the caller.
    pub dt: f32,
    /// True when the cursor is idle or outside the target monitor.
    pub returning: bool,
}

/// Values consumed by the renderer. All fields are plain numbers.
#[derive(Debug, Clone, Copy, Default)]
pub struct SceneState {
    pub foreground_offset: Vec2,
    pub background_offset: Vec2,
    /// X/Y tilt in radians (X = around horizontal axis, Y = around vertical).
    pub tilt: Vec2,
    /// True while the scene still needs another frame.
    pub moving: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct Parallax {
    smoothed: Vec2,
    config: MotionConfig,
}

impl Parallax {
    pub const fn new(config: MotionConfig) -> Self {
        Self {
            smoothed: Vec2::new(0.0, 0.0),
            config,
        }
    }

    pub fn update(&mut self, input: AnimationInput, viewport: Vec2) -> SceneState {
        let rate = if input.returning {
            self.config.return_rate
        } else {
            self.config.tracking_rate
        };
        // Frame-rate independent exponential smoothing.
        let alpha = 1.0 - (-rate * input.dt).exp();
        let delta = input.target.sub(self.smoothed);
        self.smoothed = self.smoothed.add(delta.scale(alpha));

        let unit = viewport.x.min(viewport.y);
        let foreground_offset = self
            .smoothed
            .scale(unit * self.config.foreground_offset_ratio);
        let background_offset = self
            .smoothed
            .scale(-unit * self.config.background_offset_ratio);

        let tilt_scale = self.config.max_tilt_degrees.to_radians();
        let tilt = Vec2::new(-self.smoothed.y * tilt_scale, self.smoothed.x * tilt_scale);

        let moving = delta.length() > self.config.settle_epsilon
            || self.smoothed.length() > self.config.settle_epsilon;

        SceneState {
            foreground_offset,
            background_offset,
            tilt,
            moving,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> MotionConfig {
        MotionConfig::default()
    }

    #[test]
    fn converges_to_center_when_returning() {
        let mut parallax = Parallax::new(config());
        let viewport = Vec2::new(1920.0, 1080.0);
        for _ in 0..600 {
            parallax.update(
                AnimationInput {
                    target: Vec2::new(0.0, 0.0),
                    dt: 1.0 / 60.0,
                    returning: true,
                },
                viewport,
            );
        }
        let state = parallax.update(
            AnimationInput {
                target: Vec2::new(0.0, 0.0),
                dt: 1.0 / 60.0,
                returning: true,
            },
            viewport,
        );
        assert!(!state.moving);
        assert!(parallax.smoothed.length() < 0.001);
    }

    #[test]
    fn foreground_and_background_move_in_opposite_directions() {
        let mut parallax = Parallax::new(config());
        let state = parallax.update(
            AnimationInput {
                target: Vec2::new(1.0, 0.0),
                dt: 1.0 / 60.0,
                returning: false,
            },
            Vec2::new(1920.0, 1080.0),
        );
        assert!(state.foreground_offset.x > 0.0);
        assert!(state.background_offset.x < 0.0);
        assert!(state.tilt.y > 0.0);
    }

    #[test]
    fn large_idle_gap_is_clamped_by_caller_contract() {
        // The animation itself assumes the caller clamps dt; verify stability
        // for a reasonable clamped value.
        let mut parallax = Parallax::new(config());
        let _state = parallax.update(
            AnimationInput {
                target: Vec2::new(1.0, 1.0),
                dt: 1.0 / 30.0,
                returning: false,
            },
            Vec2::new(1920.0, 1080.0),
        );
        assert!(parallax.smoothed.x.is_finite() && parallax.smoothed.y.is_finite());
    }
}

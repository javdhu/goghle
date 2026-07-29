//! Motion layer for Goghle — eased slides, fades, and pops.
//!
//! Views sample a [`Frame`] when they redraw. The app only schedules animation
//! ticks while something is still interpolating (never a permanent 60 Hz loop).

use std::time::Duration;

use iced::time::Instant;
use iced::Animation;
use iced::animation::Easing;

use crate::ui::grid::{SIDEBAR_WIDTH, TRAY_HEIGHT};

/// Fade-in duration for newly decoded thumbnails / viewer images.
pub const APPEAR_MS: u64 = 220;

/// Shared motion state for chrome and overlays.
#[derive(Debug, Clone)]
pub struct Motion {
    pub sidebar: Animation<bool>,
    pub tray: Animation<bool>,
    pub export: Animation<bool>,
    pub activity: Animation<bool>,
    pub help: Animation<bool>,
    pub context: Animation<bool>,
    pub chrome: Animation<bool>,
    pub viewer: Animation<bool>,
    pub boot: Animation<bool>,
}

impl Default for Motion {
    fn default() -> Self {
        let now = Instant::now();
        let mut boot = Animation::new(false)
            .easing(Easing::EaseOutCubic)
            .duration(Duration::from_millis(420));
        boot.go_mut(true, now);

        Self {
            sidebar: Animation::new(true)
                .easing(Easing::EaseOutCubic)
                .duration(Duration::from_millis(240)),
            tray: Animation::new(false)
                .easing(Easing::EaseOutCubic)
                .duration(Duration::from_millis(220)),
            export: Animation::new(false)
                .easing(Easing::EaseOutCubic)
                .duration(Duration::from_millis(200)),
            activity: Animation::new(false)
                .easing(Easing::EaseOutCubic)
                .duration(Duration::from_millis(200)),
            help: Animation::new(false)
                .easing(Easing::EaseOutBack)
                .duration(Duration::from_millis(240)),
            context: Animation::new(false)
                .easing(Easing::EaseOutBack)
                .duration(Duration::from_millis(160)),
            chrome: Animation::new(true)
                .easing(Easing::EaseInOut)
                .duration(Duration::from_millis(280)),
            viewer: Animation::new(false)
                .easing(Easing::EaseInOutCubic)
                .duration(Duration::from_millis(300)),
            boot,
        }
    }
}

impl Motion {
    pub fn go_sidebar(&mut self, open: bool, at: Instant) {
        self.sidebar.go_mut(open, at);
    }

    pub fn go_tray(&mut self, open: bool, at: Instant) {
        self.tray.go_mut(open, at);
    }

    pub fn go_export(&mut self, open: bool, at: Instant) {
        self.export.go_mut(open, at);
    }

    pub fn go_activity(&mut self, open: bool, at: Instant) {
        self.activity.go_mut(open, at);
    }

    pub fn go_help(&mut self, open: bool, at: Instant) {
        self.help.go_mut(open, at);
    }

    pub fn go_context(&mut self, open: bool, at: Instant) {
        self.context.go_mut(open, at);
    }

    pub fn go_chrome(&mut self, visible: bool, at: Instant) {
        self.chrome.go_mut(visible, at);
    }

    pub fn go_viewer(&mut self, on: bool, at: Instant) {
        self.viewer.go_mut(on, at);
    }

    /// True while any chrome/overlay interpolation is still running.
    /// Does **not** include ambient effects — those must not pin a 60 Hz loop.
    pub fn is_animating(&self, at: Instant) -> bool {
        self.sidebar.is_animating(at)
            || self.tray.is_animating(at)
            || self.export.is_animating(at)
            || self.activity.is_animating(at)
            || self.help.is_animating(at)
            || self.context.is_animating(at)
            || self.chrome.is_animating(at)
            || self.viewer.is_animating(at)
            || self.boot.is_animating(at)
    }

    pub fn frame(&self, at: Instant) -> Frame {
        let t = |anim: &Animation<bool>| anim.interpolate(0.0_f32, 1.0_f32, at);
        let sidebar_t = t(&self.sidebar);
        let tray_t = t(&self.tray);
        Frame {
            now: at,
            sidebar_t,
            sidebar_width: SIDEBAR_WIDTH * sidebar_t,
            tray_t,
            tray_height: TRAY_HEIGHT * tray_t,
            export_t: t(&self.export),
            activity_t: t(&self.activity),
            help_t: t(&self.help),
            context_t: t(&self.context),
            chrome_t: t(&self.chrome),
            viewer_t: t(&self.viewer),
            boot_t: t(&self.boot),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Frame {
    pub now: Instant,
    pub sidebar_t: f32,
    pub sidebar_width: f32,
    pub tray_t: f32,
    pub tray_height: f32,
    pub export_t: f32,
    pub activity_t: f32,
    pub help_t: f32,
    pub context_t: f32,
    pub chrome_t: f32,
    pub viewer_t: f32,
    pub boot_t: f32,
}

impl Frame {
    pub fn ease(t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }

    pub fn chrome_opacity(&self) -> f32 {
        self.chrome_t.clamp(0.0, 1.0)
    }

    pub fn pop_scale(&self, t: f32) -> f32 {
        0.94 + 0.06 * Self::ease(t)
    }

    pub fn scrim_alpha(&self, t: f32) -> f32 {
        0.55 * t.clamp(0.0, 1.0)
    }

    pub fn content_opacity(&self) -> f32 {
        self.boot_t.clamp(0.0, 1.0)
    }
}

/// Fade-in progress for a photo that appeared at `shown_at`.
pub fn appear_opacity(shown_at: Instant, now: Instant) -> f32 {
    let elapsed = now.saturating_duration_since(shown_at).as_secs_f32();
    let t = (elapsed / (APPEAR_MS as f32 / 1000.0)).clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

pub fn appear_still_fading(shown_at: Instant, now: Instant) -> bool {
    now.saturating_duration_since(shown_at) < Duration::from_millis(APPEAR_MS)
}

//! Freefall design tokens (port of `C/UI/Theme.swift`): colours light/dark,
//! typography, radii, spacing, motion and buddy constants.
//!
//! The current scheme is process-global (`set_dark`, `p()`), because every
//! window follows the same GNOME colour scheme. Painters that must stay in one
//! scheme (onboarding art is always light) take a `&Palette` explicitly.

use eframe::egui::{Color32, FontFamily, FontId};
use std::sync::atomic::{AtomicBool, Ordering};

/// sRGB hex colour with alpha 0..1 (unmultiplied, like SwiftUI's `opacity`).
pub const fn hex(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

pub fn hexa(rgb: u32, a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, (a * 255.0).round() as u8)
}

/// `color.opacity(a)`: multiplies the colour's own alpha.
pub fn op(c: Color32, a: f32) -> Color32 {
    let [r, g, b, al] = c.to_srgba_unmultiplied();
    Color32::from_rgba_unmultiplied(r, g, b, ((al as f32) * a.clamp(0.0, 1.0)).round() as u8)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub dark: bool,
    pub canopy: Color32,
    pub canopy_hi: Color32,
    pub canopy_deep: Color32,
    pub canopy_soft: Color32,
    pub sky: Color32,
    pub hold: Color32,
    pub hold_deep: Color32,
    pub cutaway: Color32,
    pub landed: Color32,
    pub ink: Color32,
    pub ink2: Color32,
    pub ink3: Color32,
    pub hairline: Color32,
    pub hairline_strong: Color32,
    pub surface: Color32,
    pub surface_sunken: Color32,
    pub material_tint: Color32,
    pub stratos: Color32,
}

impl Palette {
    pub fn light() -> Self {
        Palette {
            dark: false,
            canopy: hex(0xFF6233),
            canopy_hi: hex(0xFF8F61),
            canopy_deep: hex(0xE34A1C),
            canopy_soft: hexa(0xFF6233, 0.12),
            sky: hex(0x5E9BFF),
            hold: hex(0xF2A600),
            hold_deep: hex(0xD48A00),
            cutaway: hex(0xE3365A),
            landed: hex(0x1FA971),
            ink: hex(0x15171C),
            ink2: hex(0x5A606C),
            ink3: hex(0x8C919C),
            hairline: hexa(0x15171C, 0.10),
            hairline_strong: hexa(0x15171C, 0.16),
            surface: hex(0xFFFFFF),
            surface_sunken: hex(0xF2F3F5),
            material_tint: hexa(0xFFFFFF, 0.72),
            stratos: hex(0x0E1222),
        }
    }

    pub fn dark() -> Self {
        Palette {
            dark: true,
            canopy: hex(0xFF7246),
            canopy_hi: hex(0xFF9C73),
            canopy_deep: hex(0xF0582B),
            canopy_soft: hexa(0xFF7246, 0.16),
            sky: hex(0x7EAFFF),
            hold: hex(0xFFBB2E),
            hold_deep: hex(0xE8A010),
            cutaway: hex(0xFF5577),
            landed: hex(0x38C98B),
            ink: hex(0xF3F4F7),
            ink2: hex(0xA4A9B5),
            ink3: hex(0x6D7380),
            hairline: hexa(0xFFFFFF, 0.09),
            hairline_strong: hexa(0xFFFFFF, 0.16),
            surface: hex(0x1D1F26),
            surface_sunken: hex(0x15171C),
            material_tint: hexa(0x1E2028, 0.78),
            stratos: hex(0x0E1222),
        }
    }

    pub fn for_dark(dark: bool) -> Self {
        if dark { Self::dark() } else { Self::light() }
    }

    /// Body gradient stops (top-leading → bottom-trailing) for a buddy state.
    pub fn body_gradient(&self, s: crate::model::buddy::BuddyState) -> [Color32; 3] {
        use crate::model::buddy::BuddyState::*;
        match s {
            Waiting | Paused => [op(self.hold, 0.85), self.hold, self.hold_deep],
            Error => [op(self.cutaway, 0.85), self.cutaway, self.cutaway],
            _ => [self.canopy_hi, self.canopy, self.canopy_deep],
        }
    }

    /// `BuddyState.dot`.
    pub fn state_dot(&self, s: crate::model::buddy::BuddyState) -> Color32 {
        use crate::model::buddy::BuddyState::*;
        match s {
            Waiting | Paused => self.hold,
            Error => self.cutaway,
            Done => self.landed,
            _ => self.canopy,
        }
    }
}

/// Altitude gradient, top → bottom (onboarding art, demo stage).
pub const ALTITUDE: [Color32; 4] = [hex(0x8DB3EC), hex(0xC9D3EA), hex(0xF6C9A8), hex(0xF4A27C)];

static DARK: AtomicBool = AtomicBool::new(false);
static LIGHT_P: std::sync::OnceLock<Palette> = std::sync::OnceLock::new();
static DARK_P: std::sync::OnceLock<Palette> = std::sync::OnceLock::new();

pub fn set_dark(dark: bool) {
    DARK.store(dark, Ordering::Relaxed);
}

pub fn is_dark() -> bool {
    DARK.load(Ordering::Relaxed)
}

/// The palette of the current scheme.
pub fn p() -> &'static Palette {
    if is_dark() {
        DARK_P.get_or_init(Palette::dark)
    } else {
        LIGHT_P.get_or_init(Palette::light)
    }
}

/// Reduce Motion (env `FREEFALL_REDUCE_MOTION=1`, or GNOME's
/// `enable-animations=false`, read once at start by `appearance`).
static REDUCE_MOTION: AtomicBool = AtomicBool::new(false);
pub fn set_reduce_motion(v: bool) {
    REDUCE_MOTION.store(v, Ordering::Relaxed);
}
pub fn reduce_motion() -> bool {
    REDUCE_MOTION.load(Ordering::Relaxed)
}

/// Solid floating surfaces (env `FREEFALL_SOLID=1`).
pub fn solid_surfaces() -> bool {
    std::env::var("FREEFALL_SOLID").map(|v| v == "1").unwrap_or(false)
}

// ---------------------------------------------------------------- typography

/// Font weights registered as named families (see `fonts::install`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weight {
    Regular,
    Medium,
    Semibold,
    Bold,
    Heavy,
}

pub fn sans(size: f32, w: Weight) -> FontId {
    let name = match w {
        Weight::Regular => "sans-400",
        Weight::Medium => "sans-500",
        Weight::Semibold => "sans-600",
        Weight::Bold => "sans-700",
        Weight::Heavy => "sans-800",
    };
    FontId::new(size, FontFamily::Name(name.into()))
}

pub fn mono_w(size: f32, w: Weight) -> FontId {
    let name = match w {
        Weight::Regular | Weight::Medium => "mono-400",
        _ => "mono-600",
    };
    FontId::new(size, FontFamily::Name(name.into()))
}

/// Typography tokens (`Theme.Typography`).
pub mod t {
    use super::*;
    pub fn display() -> FontId { sans(26.0, Weight::Semibold) }
    pub fn title() -> FontId { sans(15.0, Weight::Semibold) }
    pub fn headline() -> FontId { sans(13.0, Weight::Semibold) }
    pub fn body() -> FontId { sans(13.0, Weight::Regular) }
    pub fn bubble() -> FontId { sans(13.5, Weight::Medium) }
    pub fn label() -> FontId { sans(12.0, Weight::Semibold) }
    pub fn callout() -> FontId { sans(12.0, Weight::Regular) }
    pub fn caption() -> FontId { sans(11.0, Weight::Medium) }
    pub fn mono() -> FontId { mono_w(11.0, Weight::Regular) }
    pub fn mono_strong() -> FontId { mono_w(11.0, Weight::Semibold) }
}

pub mod radius {
    pub const BUBBLE: f32 = 14.0;
    pub const POPOVER: f32 = 14.0;
    pub const WINDOW: f32 = 12.0;
    pub const CARD: f32 = 10.0;
    pub const FIELD: f32 = 8.0;
    pub const BUTTON: f32 = 7.0;
    pub const SEGMENT: f32 = 7.0;
    pub const KEYCAP: f32 = 8.0;
}

pub mod space {
    pub const S4: f32 = 4.0;
    pub const S6: f32 = 6.0;
    pub const S8: f32 = 8.0;
    pub const S12: f32 = 12.0;
    pub const S16: f32 = 16.0;
    pub const S20: f32 = 20.0;
    pub const S24: f32 = 24.0;
    pub const S32: f32 = 32.0;
    pub const POPOVER_PADDING: f32 = 14.0;
}

/// Durations in seconds.
pub mod duration {
    pub const MICRO: f32 = 0.12;
    pub const FAST: f32 = 0.18;
    pub const BASE: f32 = 0.24;
    pub const SLOW: f32 = 0.40;
}

/// Buddy constants (`Theme.Buddy`).
pub mod buddy {
    pub const SIZE: f32 = 28.0;
    pub const TIP: (f32, f32) = (3.0, 3.0);
    pub const TIP_TO_CENTER: (f32, f32) = (13.0, 13.0);
    pub const REST_OFFSET: (f32, f32) = (24.0, 20.0);
    pub const BREATH_PERIOD: f64 = 3.6;
    pub const TRAIL_SAMPLES: usize = 12;
    pub const TRAIL_STEP: f64 = 0.022;
    pub const MAX_TILT: f32 = 40.0;
    pub const PILL_GAP: f32 = 22.0;

    pub fn flight_duration(d: f32) -> f32 {
        (d / 900.0).clamp(0.55, 1.2)
    }
    pub fn arc_lift(d: f32) -> f32 {
        (0.22 * d).min(110.0)
    }
}

/// A critically damped-ish spring stepper used to animate UI values
/// (`Theme.Motion` springs: response, damping fraction).
#[derive(Clone, Copy, Debug)]
pub struct Spring {
    pub response: f32,
    pub damping: f32,
}

pub const SNAPPY: Spring = Spring { response: 0.28, damping: 0.82 };
pub const BUDDY: Spring = Spring { response: 0.42, damping: 0.72 };
pub const SOFT: Spring = Spring { response: 0.55, damping: 0.90 };
pub const POP: Spring = Spring { response: 0.32, damping: 0.60 };

impl Spring {
    /// Animation time used with egui's `animate_value_with_time`.
    pub fn time(&self) -> f32 {
        if reduce_motion() { 0.2 } else { self.response }
    }
}

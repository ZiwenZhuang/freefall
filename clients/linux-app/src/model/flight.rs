//! Quadratic Bézier flight planner for the Drop companion (port of `C/UI/Flight.swift`).

use crate::theme::buddy;
use eframe::egui::{Pos2, Vec2, pos2, vec2};
use std::f32::consts::PI;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrailDot {
    pub pos: Pos2,
    pub diameter: f32,
    pub alpha: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlightSample {
    pub pos: Pos2,
    pub tilt_deg: f32,
    pub scale: f32,
    pub done: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flight {
    pub start: Pos2,
    pub control: Pos2,
    pub target: Pos2,
    pub started: f64,
    pub duration: f64,
}

impl Flight {
    pub fn plan(start: Pos2, target: Pos2, now: f64) -> Self {
        let delta = target - start;
        let d = delta.length();
        let duration = buddy::flight_duration(d) as f64;
        let mid = pos2((start.x + target.x) * 0.5, (start.y + target.y) * 0.5);
        let normal = if d > 1e-3 {
            // Unit normals of (dx, dy) are (-dy, dx)/d and (dy, -dx)/d.
            // Pick the one pointing up the screen (negative y; when y==0, negative x).
            let n1 = vec2(-delta.y / d, delta.x / d);
            let n2 = vec2(delta.y / d, -delta.x / d);
            if n1.y < n2.y || ((n1.y - n2.y).abs() < 1e-6 && n1.x < n2.x) {
                n1
            } else {
                n2
            }
        } else {
            vec2(0.0, -1.0)
        };
        let control = mid + normal * buddy::arc_lift(d);
        Self {
            start,
            control,
            target,
            started: now,
            duration,
        }
    }

    pub fn progress(&self, t: f64) -> f32 {
        if self.duration <= 0.0 {
            return 1.0;
        }
        ((t - self.started) / self.duration).clamp(0.0, 1.0) as f32
    }

    pub fn pos_at_u(&self, u: f32) -> Pos2 {
        let e = ease_in_out_cubic(u.clamp(0.0, 1.0));
        bezier(self.start, self.control, self.target, e)
    }

    pub fn sample(&self, t: f64) -> FlightSample {
        let u = self.progress(t);
        let e = ease_in_out_cubic(u);
        let pos = bezier(self.start, self.control, self.target, e);
        let tan = bezier_tangent(self.start, self.control, self.target, e);
        let sin_u = (PI * u).sin();
        let tilt_deg = if tan.length_sq() > 1e-6 {
            let mut angle = tan.y.atan2(tan.x).to_degrees() + 135.0;
            while angle > 180.0 {
                angle -= 360.0;
            }
            while angle < -180.0 {
                angle += 360.0;
            }
            (angle * sin_u).clamp(-buddy::MAX_TILT, buddy::MAX_TILT)
        } else {
            0.0
        };
        let scale = 1.0 + 0.12 * sin_u;
        FlightSample {
            pos,
            tilt_deg,
            scale,
            done: u >= 1.0,
        }
    }

    /// 12 trail dots spaced 22 ms behind `t`, newest first.
    pub fn trail(&self, t: f64) -> Vec<TrailDot> {
        let mut out = Vec::with_capacity(buddy::TRAIL_SAMPLES);
        for i in 1..=buddy::TRAIL_SAMPLES {
            let ts = t - i as f64 * buddy::TRAIL_STEP;
            if ts < self.started {
                break;
            }
            let k = i as f32 / buddy::TRAIL_SAMPLES as f32;
            let u = self.progress(ts);
            out.push(TrailDot {
                pos: self.pos_at_u(u),
                diameter: (7.0 - 6.0 * k).max(1.0),
                alpha: 0.45 * (1.0 - k),
            });
        }
        out
    }
}

pub fn ease_in_out_cubic(u: f32) -> f32 {
    if u < 0.5 {
        4.0 * u * u * u
    } else {
        1.0 - (-2.0 * u + 2.0).powi(3) * 0.5
    }
}

fn bezier(s: Pos2, c: Pos2, t: Pos2, e: f32) -> Pos2 {
    let o = 1.0 - e;
    pos2(
        o * o * s.x + 2.0 * o * e * c.x + e * e * t.x,
        o * o * s.y + 2.0 * o * e * c.y + e * e * t.y,
    )
}

fn bezier_tangent(s: Pos2, c: Pos2, t: Pos2, e: f32) -> Vec2 {
    let o = 1.0 - e;
    vec2(
        2.0 * o * (c.x - s.x) + 2.0 * e * (t.x - c.x),
        2.0 * o * (c.y - s.y) + 2.0 * e * (t.y - c.y),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flight_arcs_up_and_lands_on_target() {
        let s = pos2(100.0, 300.0);
        let t = pos2(700.0, 300.0);
        let f = Flight::plan(s, t, 10.0);
        assert!(f.control.y < 300.0, "control should arc upward: {:?}", f.control);
        let mid = f.sample(10.0 + f.duration * 0.5);
        assert!(mid.pos.y < 300.0);
        assert!(mid.scale > 1.0);
        assert!(mid.tilt_deg.abs() <= buddy::MAX_TILT);
        let end = f.sample(10.0 + f.duration);
        assert!(end.done);
        assert!((end.pos - t).length() < 0.01);
        assert!((end.scale - 1.0).abs() < 0.01);
        assert!(!f.trail(10.0 + f.duration * 0.5).is_empty());
    }
}

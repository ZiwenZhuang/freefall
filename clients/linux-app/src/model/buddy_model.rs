//! `BuddyModel`: pure 60 Hz state machine for the on-screen Drop companion
//! (port of `C/UI/BuddyModel.swift`).

use crate::model::buddy::BuddyState;
use crate::model::flight::{Flight, TrailDot};
use crate::theme::{self, buddy};
use eframe::egui::{Pos2, Rect, Vec2, pos2, vec2};
use std::f32::consts::PI;

#[derive(Clone, Debug, PartialEq)]
pub struct BuddyPose {
    pub tip: Pos2,
    pub tilt_deg: f32,
    pub scale: f32,
    pub breath: f32,
    pub trail: Vec<TrailDot>,
    pub shake: f32,
    pub time: f64,
}

impl Default for BuddyPose {
    fn default() -> Self {
        Self {
            tip: pos2(200.0, 200.0),
            tilt_deg: 0.0,
            scale: 1.0,
            breath: 0.0,
            trail: Vec::new(),
            shake: 0.0,
            time: 0.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Bubble {
    pub text: String,
    pub is_transcript: bool,
    pub started: f64,
}

impl Bubble {
    pub fn visible_text(&self, t: f64) -> &str {
        if self.is_transcript {
            return &self.text;
        }
        let len = self.text.chars().count();
        if len == 0 {
            return "";
        }
        let per = (0.9 / len as f64).min(0.022);
        let shown = (((t - self.started).max(0.0)) / per).floor() as usize;
        if shown >= len {
            return &self.text;
        }
        match self.text.char_indices().nth(shown) {
            Some((idx, _)) => &self.text[..idx],
            None => &self.text,
        }
    }

    pub fn fade_start(&self) -> f64 {
        let len = self.text.chars().count() as f64;
        let words = self.text.split_whitespace().count() as f64;
        self.started + (0.022 * len).min(0.9) + 3.0 + 0.04 * words
    }

    pub fn alpha(&self, t: f64) -> f32 {
        if self.is_transcript {
            return 1.0;
        }
        let fs = self.fade_start();
        if t <= fs {
            1.0
        } else {
            (1.0 - (t - fs) / 0.4).clamp(0.0, 1.0) as f32
        }
    }

    pub fn y_offset(&self, t: f64) -> f32 {
        if self.is_transcript {
            return 0.0;
        }
        let fs = self.fade_start();
        if t <= fs {
            0.0
        } else {
            let p = ((t - fs) / 0.4).clamp(0.0, 1.0) as f32;
            -4.0 * p
        }
    }

    pub fn expired(&self, t: f64) -> bool {
        !self.is_transcript && t >= self.fade_start() + 0.4
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ConfirmPrompt {
    pub id: String,
    pub summary: String,
    pub total: f64,
    pub started: f64,
    pub hovered: bool,
    pub hover_started: Option<f64>,
    pub paused_for: f64,
}

impl ConfirmPrompt {
    pub fn remaining(&self, t: f64) -> f64 {
        let extra = if self.hovered {
            self.hover_started.map(|h| (t - h).max(0.0)).unwrap_or(0.0)
        } else {
            0.0
        };
        let elapsed = (t - self.started - self.paused_for - extra).max(0.0);
        (self.total - elapsed).max(0.0)
    }

    pub fn set_hover(&mut self, inside: bool, t: f64) {
        if inside == self.hovered {
            return;
        }
        if inside {
            self.hovered = true;
            self.hover_started = Some(t);
        } else {
            if let Some(h) = self.hover_started.take() {
                self.paused_for += (t - h).max(0.0);
            }
            self.hovered = false;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InkKind {
    Circle,
    Highlight,
    Arrow,
    Label,
    Text,
    Rect,
}

#[derive(Clone, Debug, PartialEq)]
pub struct InkItem {
    pub kind: InkKind,
    pub rect: Rect,
    pub from: Pos2,
    pub to: Pos2,
    pub text: String,
    pub until: f64,
    pub clip: Option<Vec<Rect>>,
}

impl InkItem {
    pub fn opacity(&self, t: f64) -> f32 {
        ((self.until - t) / 0.8).clamp(0.0, 1.0) as f32
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ripple {
    pub center: Pos2,
    pub started: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum BuddyAction {
    ConfirmAnswer { id: String, approved: bool },
    Landed(u64),
}

#[derive(Clone, Debug)]
struct PendingLanding {
    at: f64,
    token: u64,
}

#[derive(Clone, Debug)]
pub struct BuddyModel {
    pub state: BuddyState,
    pub label_text: String,
    pub pose: BuddyPose,
    pub bubble: Option<Bubble>,
    pub confirm: Option<ConfirmPrompt>,
    pub mic_level: f32,
    pub raw_mic_level: f32,
    pub ink: Vec<InkItem>,
    pub visible: bool,
    pub follow_pointer: bool,
    pub burst_start: Option<f64>,
    pub ripple: Option<Ripple>,
    pub pill_rect: Option<Rect>,

    vel: Vec2,
    flight: Option<Flight>,
    hold_until: Option<f64>,
    last_state_change: f64,
    error_start: Option<f64>,
    state_reset: Option<f64>,
    last_t: f64,
    pending_landings: Vec<PendingLanding>,
    pub outbox: Vec<BuddyAction>,
}

impl Default for BuddyModel {
    fn default() -> Self {
        Self::new(pos2(200.0, 200.0), 0.0)
    }
}

impl BuddyModel {
    pub fn new(pointer: Pos2, now: f64) -> Self {
        let tip = pointer + vec2(buddy::REST_OFFSET.0, buddy::REST_OFFSET.1);
        Self {
            state: BuddyState::Idle,
            label_text: String::new(),
            pose: BuddyPose {
                tip,
                time: now,
                ..BuddyPose::default()
            },
            bubble: None,
            confirm: None,
            mic_level: 0.0,
            raw_mic_level: 0.0,
            ink: Vec::new(),
            visible: true,
            follow_pointer: true,
            burst_start: None,
            ripple: None,
            pill_rect: None,
            vel: Vec2::ZERO,
            flight: None,
            hold_until: None,
            last_state_change: now,
            error_start: None,
            state_reset: None,
            last_t: now,
            pending_landings: Vec::new(),
            outbox: Vec::new(),
        }
    }

    pub fn drain_actions(&mut self) -> Vec<BuddyAction> {
        std::mem::take(&mut self.outbox)
    }

    pub fn set_label(&mut self, label: &str, detail: Option<&str>, now: f64) {
        let st = BuddyState::from_label(label);
        let text = match st {
            BuddyState::Working => {
                let raw = detail.filter(|d| !d.is_empty()).unwrap_or(label);
                raw.chars().take(28).collect()
            }
            BuddyState::Idle => String::new(),
            _ => label.to_string(),
        };
        self.set_state(st, Some(text), now);
    }

    pub fn set_state(&mut self, new_state: BuddyState, text: Option<String>, now: f64) {
        let leaving_waiting = self.state == BuddyState::Waiting && new_state != BuddyState::Waiting;
        if leaving_waiting && let Some(c) = self.confirm.take() {
            self.outbox.push(BuddyAction::ConfirmAnswer {
                id: c.id,
                approved: false,
            });
        }
        if new_state != self.state {
            self.last_state_change = now;
        }
        self.state = new_state;
        self.label_text = text.unwrap_or_else(|| new_state.word().to_string());
        match new_state {
            BuddyState::Error => {
                self.error_start = Some(now);
                self.state_reset = Some(now + 4.0);
            }
            BuddyState::Done => {
                self.burst_start = Some(now);
                self.state_reset = Some(now + 4.0);
            }
            _ => {
                self.state_reset = None;
            }
        }
    }

    pub fn show_error(&mut self, msg: &str, now: f64) {
        let clipped: String = msg.chars().take(40).collect();
        self.set_state(BuddyState::Error, Some(clipped), now);
    }

    pub fn say(&mut self, text: &str, now: f64) {
        self.bubble = Some(Bubble {
            text: text.to_string(),
            is_transcript: false,
            started: now,
        });
    }

    pub fn transcript(&mut self, text: &str, now: f64) {
        self.bubble = Some(Bubble {
            text: text.to_string(),
            is_transcript: true,
            started: now,
        });
    }

    pub fn request_confirm(&mut self, id: String, summary: String, countdown_s: f64, now: f64) {
        if let Some(prev) = self.confirm.take() {
            self.outbox.push(BuddyAction::ConfirmAnswer {
                id: prev.id,
                approved: false,
            });
        }
        self.confirm = Some(ConfirmPrompt {
            id,
            summary,
            total: countdown_s.clamp(1.0, 10.0),
            started: now,
            hovered: false,
            hover_started: None,
            paused_for: 0.0,
        });
        self.set_state(BuddyState::Waiting, Some("Waiting for you".into()), now);
    }

    pub fn answer_confirm(&mut self, approved: bool, now: f64) {
        if let Some(c) = self.confirm.take() {
            self.outbox.push(BuddyAction::ConfirmAnswer {
                id: c.id,
                approved,
            });
            let next = if approved {
                BuddyState::Working
            } else {
                BuddyState::Idle
            };
            self.set_state(next, None, now);
        }
    }

    pub fn hover_confirm(&mut self, inside: bool, now: f64) {
        if let Some(c) = self.confirm.as_mut() {
            c.set_hover(inside, now);
        }
    }

    pub fn draw_ink(&mut self, item: InkItem) {
        self.ink.push(item);
        if self.ink.len() > 24 {
            let excess = self.ink.len() - 24;
            self.ink.drain(0..excess);
        }
    }

    pub fn clear_ink(&mut self) {
        self.ink.clear();
        self.hold_until = None;
    }

    pub fn point(&mut self, target: Pos2, hold_s: f64, now: f64) {
        let dur = self.fly(target, None, now);
        self.hold_until = Some(now + hold_s + dur);
    }

    /// Fly the Drop tip to `target`. Returns flight duration in seconds.
    pub fn fly(&mut self, target: Pos2, token: Option<u64>, now: f64) -> f64 {
        self.hold_until = None;
        if theme::reduce_motion() {
            self.pose.tip = target;
            self.pose.trail.clear();
            self.pose.tilt_deg = 0.0;
            self.pose.scale = 1.0;
            self.flight = None;
            if let Some(tok) = token {
                self.pending_landings.push(PendingLanding {
                    at: now + 0.15,
                    token: tok,
                });
            }
            return 0.0;
        }
        let f = Flight::plan(self.pose.tip, target, now);
        let dur = f.duration;
        self.flight = Some(f);
        if let Some(tok) = token {
            self.pending_landings.push(PendingLanding {
                at: now + dur + 0.05,
                token: tok,
            });
        }
        dur
    }

    pub fn set_mic_level(&mut self, level: f32) {
        self.raw_mic_level = level.clamp(0.0, 1.0);
    }

    /// Step the companion at 60 Hz (`dt` clamped to 0.05 s).
    pub fn advance(&mut self, pointer: Pos2, t: f64) {
        let dt = (t - self.last_t).clamp(0.0, 0.05) as f32;
        self.last_t = t;
        self.pose.time = t;

        // Mic level smoothing.
        let tau = if self.raw_mic_level > self.mic_level {
            0.04
        } else {
            0.18
        };
        let alpha = 1.0 - (-dt / tau).exp();
        self.mic_level += (self.raw_mic_level - self.mic_level) * alpha;

        // Flight or spring follow.
        if let Some(f) = self.flight {
            let sample = f.sample(t);
            self.pose.tip = sample.pos;
            self.pose.tilt_deg = sample.tilt_deg;
            self.pose.scale = sample.scale;
            if sample.done {
                self.pose.trail.clear();
                self.pose.tilt_deg = 0.0;
                self.pose.scale = 1.0;
                self.ripple = Some(Ripple {
                    center: f.target,
                    started: t,
                });
                self.flight = None;
                self.vel = Vec2::ZERO;
            } else {
                self.pose.trail = f.trail(t);
            }
        } else {
            let holding = self.hold_until.map(|u| t < u).unwrap_or(false);
            if self.follow_pointer
                && !matches!(self.state, BuddyState::Working | BuddyState::Waiting)
                && !holding
            {
                let rest = pointer + vec2(buddy::REST_OFFSET.0, buddy::REST_OFFSET.1);
                let k = 120.0f32;
                let damp = 2.0 * k.sqrt() * 0.72;
                let acc = (rest - self.pose.tip) * k - self.vel * damp;
                self.vel += acc * dt;
                self.pose.tip += self.vel * dt;
            }
        }

        // Fire due landing callbacks.
        let mut i = 0;
        while i < self.pending_landings.len() {
            if t >= self.pending_landings[i].at {
                let item = self.pending_landings.remove(i);
                self.outbox.push(BuddyAction::Landed(item.token));
            } else {
                i += 1;
            }
        }

        // Breathing.
        if !theme::reduce_motion() && self.flight.is_none() && (t - self.last_state_change) > 2.0 {
            let phase = (t - self.last_state_change - 2.0) / buddy::BREATH_PERIOD;
            self.pose.breath = ((1.0 - (2.0 * std::f64::consts::PI * phase).cos()) * 0.5) as f32;
        } else {
            self.pose.breath = 0.0;
        }

        // Error shake (0.4 s).
        if let Some(e) = self.error_start {
            let el = (t - e) as f32;
            if (0.0..0.4).contains(&el) {
                let p = el / 0.4;
                self.pose.shake = 6.0 * (p * 3.0 * 2.0 * PI).sin() * (1.0 - p);
            } else {
                self.pose.shake = 0.0;
                self.error_start = None;
            }
        } else {
            self.pose.shake = 0.0;
        }

        // Expiries.
        if let Some(reset) = self.state_reset
            && t >= reset
        {
            self.state_reset = None;
            self.set_state(BuddyState::Idle, Some(String::new()), t);
        }
        if let Some(b) = &self.bubble
            && b.expired(t)
        {
            self.bubble = None;
        }
        if let Some(c) = &self.confirm
            && c.remaining(t) <= 0.0
        {
            self.answer_confirm(false, t);
        }
        self.ink.retain(|item| item.until >= t);
        if let Some(h) = self.hold_until
            && t >= h
        {
            self.hold_until = None;
            self.vel = Vec2::ZERO;
        }
        if let Some(r) = self.ripple
            && t - r.started >= 0.6
        {
            self.ripple = None;
        }
        if let Some(b) = self.burst_start
            && t - b >= 0.7
        {
            self.burst_start = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confirm_counts_down_pauses_on_hover_and_times_out_to_no() {
        let mut m = BuddyModel::new(pos2(100.0, 100.0), 0.0);
        m.request_confirm("c1".into(), "Press Search".into(), 3.0, 1.0);
        assert_eq!(m.state, BuddyState::Waiting);
        assert!((m.confirm.as_ref().unwrap().remaining(2.0) - 2.0).abs() < 1e-6);

        // Hover from t=2.0 to t=4.5 -> remaining stays 2.0.
        m.hover_confirm(true, 2.0);
        assert!((m.confirm.as_ref().unwrap().remaining(4.5) - 2.0).abs() < 1e-6);
        m.hover_confirm(false, 4.5);
        assert!((m.confirm.as_ref().unwrap().remaining(5.5) - 1.0).abs() < 1e-6);

        // Timeout at t=6.6 -> approved=false.
        m.advance(pos2(100.0, 100.0), 6.6);
        assert!(m.confirm.is_none());
        assert_eq!(
            m.drain_actions(),
            vec![BuddyAction::ConfirmAnswer {
                id: "c1".into(),
                approved: false
            }]
        );
    }

    #[test]
    fn leaving_waiting_answers_no_once() {
        let mut m = BuddyModel::new(pos2(0.0, 0.0), 0.0);
        m.request_confirm("c2".into(), "Send email".into(), 5.0, 0.0);
        m.set_state(BuddyState::Idle, None, 1.0);
        m.set_state(BuddyState::Working, None, 2.0);
        assert_eq!(
            m.drain_actions(),
            vec![BuddyAction::ConfirmAnswer {
                id: "c2".into(),
                approved: false
            }]
        );
    }

    #[test]
    fn bubble_types_on_then_fades() {
        let b = Bubble {
            text: "Found Jev. One result.".into(),
            is_transcript: false,
            started: 10.0,
        };
        assert!(b.visible_text(10.05).len() < b.text.len());
        assert_eq!(b.visible_text(11.0), b.text);
        assert!((b.alpha(11.0) - 1.0).abs() < 1e-6);
        let fs = b.fade_start();
        assert!(b.alpha(fs + 0.2) < 0.6 && b.alpha(fs + 0.2) > 0.4);
        assert!(b.expired(fs + 0.41));
    }

    #[test]
    fn companion_lands_holds_and_ink_fades() {
        let mut m = BuddyModel::new(pos2(0.0, 0.0), 0.0);
        m.point(pos2(500.0, 300.0), 6.0, 0.0);
        m.draw_ink(InkItem {
            kind: InkKind::Circle,
            rect: Rect::from_center_size(pos2(500.0, 300.0), vec2(40.0, 40.0)),
            from: pos2(500.0, 300.0),
            to: pos2(500.0, 300.0),
            text: String::new(),
            until: 2.0,
            clip: None,
        });
        assert_eq!(m.ink.len(), 1);
        m.advance(pos2(0.0, 0.0), 2.5);
        assert!(m.ink.is_empty());
    }
}

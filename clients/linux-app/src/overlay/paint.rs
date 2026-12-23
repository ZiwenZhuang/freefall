//! Drawing the Drop companion, trail, ripple, speech/transcript bubble,
//! LabelPill, ConfirmPill and Guide ink (port of `C/UI/BuddyViews.swift` & `Overlay.swift`).

use crate::components;
use crate::model::buddy::BuddyState;
use crate::model::buddy_model::{Bubble, BuddyModel, ConfirmPrompt, InkItem, InkKind};
use crate::shapes;
use crate::theme::{self, Palette, Weight, buddy as bconst, op, radius, sans, t};
use eframe::egui::{
    self, Align2, Color32, Painter, Pos2, Rect, Sense, Stroke, Ui, pos2, vec2,
};
use std::f32::consts::PI;

#[derive(Clone, Debug, Default)]
pub struct OverlayInteraction {
    pub stop_clicked: bool,
    pub confirm_answer: Option<bool>,
    pub confirm_hovered: bool,
    pub pill_rect: Option<Rect>,
}

/// Paint the Drop buddy at `box_rect` (nominal 28×28 scaled uniformly).
#[allow(clippy::too_many_arguments)]
pub fn paint_buddy(
    painter: &Painter,
    box_rect: Rect,
    state: BuddyState,
    mic_level: f32,
    time: f64,
    burst_start: Option<f64>,
    tilt_deg: f32,
    scale: f32,
    breath: f32,
    pal: &Palette,
) {
    let k = box_rect.width() / bconst::SIZE;
    let pivot = box_rect.min + vec2(16.0 * k, 16.0 * k);
    let breath_scale = 1.0 + 0.035 * breath;
    let total_scale = scale * breath_scale;
    let breath_y = -1.5 * breath * k;
    let center = pivot + vec2(0.0, breath_y);

    // 1. Listening rings.
    if state == BuddyState::Listening {
        let lv = mic_level.clamp(0.0, 1.0);
        if theme::reduce_motion() {
            let r1 = 11.0 * k * 1.3 * total_scale;
            painter.circle_stroke(
                center,
                r1,
                Stroke::new(1.6 * k, op(pal.canopy, 0.2 + lv * 0.5)),
            );
        } else {
            let r1 = 11.0 * k * (1.0 + lv * 0.9) * total_scale;
            let r2 = 11.0 * k * (1.3 + lv * 1.3) * total_scale;
            painter.circle_stroke(center, r1, Stroke::new(1.6 * k, op(pal.canopy, 0.55)));
            painter.circle_stroke(center, r2, Stroke::new(1.2 * k, op(pal.canopy, 0.22)));
        }
    }

    // 2. Done burst ring.
    if let Some(bs) = burst_start {
        let b = (time - bs) as f32;
        if (0.0..0.6).contains(&b) {
            let f = b / 0.6;
            let r = 11.0 * k * (0.6 + 1.6 * f) * total_scale;
            painter.circle_stroke(
                center,
                r,
                Stroke::new(2.0 * k, op(pal.landed, 0.5 * (1.0 - f))),
            );
        }
    }

    // 3. Drop polygon transformed about (16,16).
    let base_pts = shapes::drop_points(box_rect);
    let pts = shapes::transform(&base_pts, pivot, total_scale, tilt_deg, vec2(0.0, breath_y));

    // 4. Soft state shadow.
    let (sh_col, sh_r, sh_y) = match state {
        BuddyState::Waiting | BuddyState::Paused => (op(pal.hold, 0.45), 7.0 * k, 4.0 * k),
        BuddyState::Error => (op(pal.cutaway, 0.40), 6.0 * k, 4.0 * k),
        BuddyState::Working => (op(pal.canopy, 0.55), 10.0 * k, 6.0 * k),
        _ => (op(pal.canopy, 0.40), 6.0 * k, 4.0 * k),
    };
    shapes::soft_shadow_convex(painter, &pts, sh_col, sh_r, sh_y);

    // 5. Gradient fill.
    let stops = pal.body_gradient(state);
    let g_from = box_rect.min + vec2(3.0 * k, 3.0 * k) + vec2(0.0, breath_y);
    let g_to = box_rect.min + vec2(24.0 * k, 24.0 * k) + vec2(0.0, breath_y);
    painter.add(shapes::gradient_convex(&pts, &stops, g_from, g_to));

    // 6. Thinking shimmer band (soft sky/white glint across the drop).
    if state == BuddyState::Thinking && !theme::reduce_motion() {
        let phase = ((time % 1.1) / 1.1) as f32;
        let x_off = (-10.0 + 20.0 * phase) * k;
        let sh_c = center + vec2(x_off, 0.0);
        let shimmer = shapes::ellipse_points(sh_c, 3.5 * k * total_scale, 9.5 * k * total_scale, 25.0f32.to_radians(), 18);
        shapes::fill_convex(painter, shimmer, op(pal.sky, 0.35));
    }

    // 7. Specular highlight ellipse 9×6 rotated -45°, centred at (12.5, 12.5).
    let hl_local = box_rect.min + vec2(12.5 * k, 12.5 * k);
    let hl_pts = shapes::ellipse_points(hl_local, 4.5 * k, 3.0 * k, -PI / 4.0, 20);
    let hl_tx = shapes::transform(&hl_pts, pivot, total_scale, tilt_deg, vec2(0.0, breath_y));
    shapes::fill_convex(painter, hl_tx, op(Color32::WHITE, 0.35));

    // 8. White 95% outline stroke 1.6.
    shapes::stroke_closed(
        painter,
        pts,
        Stroke::new((1.6 * k).max(1.0), op(Color32::WHITE, 0.95)),
    );

    // 9. State glyph at (16, 16), white.
    match state {
        BuddyState::Paused | BuddyState::Waiting => {
            let bw = 2.2 * k * total_scale;
            let bh = 7.0 * k * total_scale;
            let gap = 2.2 * k * total_scale;
            let left = Rect::from_center_size(
                center + vec2(-(bw + gap) * 0.5, 0.0),
                vec2(bw, bh),
            );
            let right = Rect::from_center_size(
                center + vec2((bw + gap) * 0.5, 0.0),
                vec2(bw, bh),
            );
            shapes::rrect(painter, left, 0.8 * k, Color32::WHITE, Stroke::NONE);
            shapes::rrect(painter, right, 0.8 * k, Color32::WHITE, Stroke::NONE);
        }
        BuddyState::Error => {
            painter.text(
                center,
                Align2::CENTER_CENTER,
                "!",
                sans(10.0 * k * total_scale, Weight::Heavy),
                Color32::WHITE,
            );
        }
        BuddyState::Done => {
            components::paint_checkmark(
                painter,
                center,
                3.6 * k * total_scale,
                Stroke::new((1.9 * k * total_scale).max(1.4), Color32::WHITE),
            );
        }
        _ => {}
    }
}

/// Paint the entire overlay viewport: ink -> trail -> ripple -> buddy -> bubble -> pill.
pub fn paint_overlay(
    ui: &mut Ui,
    model: &BuddyModel,
    screen_rect: Rect,
    pal: &Palette,
) -> OverlayInteraction {
    let mut inter = OverlayInteraction::default();
    let painter = ui.painter();
    let t_now = model.pose.time;

    // 1. Guide ink layer.
    for item in &model.ink {
        paint_ink_item(painter, item, screen_rect, t_now, pal);
    }

    if !model.visible {
        return inter;
    }
    if !screen_rect.expand(60.0).contains(model.pose.tip) {
        return inter;
    }

    // 2. Trail dots.
    for dot in &model.pose.trail {
        painter.circle_filled(
            dot.pos,
            dot.diameter * 0.5,
            op(pal.canopy, dot.alpha),
        );
    }

    // 3. Landing ripple.
    if let Some(rip) = model.ripple {
        let k = ((t_now - rip.started) / 0.6).clamp(0.0, 1.0) as f32;
        if k < 1.0 {
            let r = 13.0 * (0.4 + 1.2 * k);
            painter.circle_stroke(rip.center, r, Stroke::new(2.0, op(pal.canopy, 0.7 * (1.0 - k))));
        }
    }

    // 4. Buddy drop.
    let box_min = pos2(
        model.pose.tip.x - bconst::TIP.0 + model.pose.shake,
        model.pose.tip.y - bconst::TIP.1,
    );
    let box_rect = Rect::from_min_size(box_min, vec2(bconst::SIZE, bconst::SIZE));
    let body_center = box_rect.center();
    paint_buddy(
        painter,
        box_rect,
        model.state,
        model.mic_level,
        t_now,
        model.burst_start,
        model.pose.tilt_deg,
        model.pose.scale,
        model.pose.breath,
        pal,
    );

    // 5. Speech / transcript bubble.
    if let Some(bubble) = &model.bubble {
        paint_bubble(painter, bubble, body_center, screen_rect, t_now, pal);
    }

    // 6. Pill (ConfirmPill or LabelPill) centred at (center.x, center.y + 22 + 15).
    let pill_center = pos2(body_center.x, body_center.y + bconst::PILL_GAP + 15.0);
    if let Some(confirm) = &model.confirm {
        let (rect, ans, hov) = paint_confirm_pill(ui, confirm, pill_center, t_now, pal);
        inter.pill_rect = Some(rect);
        inter.confirm_answer = ans;
        inter.confirm_hovered = hov;
    } else if model.state != BuddyState::Idle && !model.label_text.is_empty() {
        let (rect, stop) = paint_label_pill(ui, model.state, &model.label_text, pill_center, t_now, pal);
        inter.pill_rect = Some(rect);
        inter.stop_clicked = stop;
    }

    inter
}

fn paint_bubble(
    painter: &Painter,
    bubble: &Bubble,
    body_center: Pos2,
    screen_rect: Rect,
    time: f64,
    pal: &Palette,
) {
    let alpha = bubble.alpha(time);
    if alpha <= 0.01 {
        return;
    }
    let text = bubble.visible_text(time);
    let fg = if bubble.is_transcript {
        op(pal.ink2, alpha)
    } else {
        op(pal.ink, alpha)
    };
    let galley = painter.layout(text.to_string(), t::bubble(), fg, 216.0);
    let text_sz = galley.size();
    let pad_h = 12.0;
    let pad_v = 9.0;
    let bw = (text_sz.x + pad_h * 2.0 + 6.0).min(244.0);
    let bh = (text_sz.y + pad_v * 2.0).max(34.0);

    let flipped = body_center.x + 24.0 + 240.0 > screen_rect.right();
    let bx = if flipped {
        body_center.x - 16.0 - bw
    } else {
        body_center.x + 16.0
    };
    let by = body_center.y - bh * 0.5 + bubble.y_offset(time);
    let rect = Rect::from_min_size(pos2(bx, by), vec2(bw, bh));
    let rad = radius::BUBBLE.min(bh * 0.5);

    components::paint_floating_surface(painter, rect, rad, pal);

    // Small triangular tail pointing toward the buddy.
    let mid_y = rect.center().y;
    let tail = if flipped {
        vec![
            pos2(rect.right() - 1.0, mid_y - 5.0),
            pos2(rect.right() + 7.0, mid_y),
            pos2(rect.right() - 1.0, mid_y + 5.0),
        ]
    } else {
        vec![
            pos2(rect.left() + 1.0, mid_y - 5.0),
            pos2(rect.left() - 7.0, mid_y),
            pos2(rect.left() + 1.0, mid_y + 5.0),
        ]
    };
    shapes::fill_convex(painter, tail, op(pal.surface, 0.94 * alpha));

    let text_pos = pos2(rect.left() + pad_h, rect.top() + pad_v);
    painter.galley(text_pos, galley, fg);

    // Blinking canopy caret for live transcript.
    if bubble.is_transcript && ((time * 2.0).floor() as i64) % 2 == 0 {
        let caret = Rect::from_min_size(
            pos2(text_pos.x + text_sz.x + 2.0, text_pos.y + 1.0),
            vec2(1.5, 15.0),
        );
        painter.rect_filled(caret, 0.5, pal.canopy);
    }
}

pub fn paint_label_pill(
    ui: &mut Ui,
    state: BuddyState,
    text: &str,
    center: Pos2,
    time: f64,
    pal: &Palette,
) -> (Rect, bool) {
    let h = 26.0;
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), t::label(), pal.ink);
    let w = 10.0 + 6.0 + 7.0 + galley.size().x + 7.0 + 18.0 + 4.0;
    let rect = Rect::from_center_size(center, vec2(w, h));
    components::paint_floating_surface(ui.painter(), rect, h * 0.5, pal);

    // Dot 6 pt.
    let dot_c = pos2(rect.left() + 13.0, rect.center().y);
    let dot_col = if state == BuddyState::Listening && !theme::reduce_motion() {
        let a = (0.55 + 0.45 * (2.0 * std::f64::consts::PI * time / 1.2).cos()) as f32;
        op(pal.state_dot(state), a)
    } else {
        pal.state_dot(state)
    };
    ui.painter().circle_filled(dot_c, 3.0, dot_col);

    // Label text (sky tint shimmer when Thinking).
    let text_col = if state == BuddyState::Thinking && !theme::reduce_motion() {
        let phase = ((time % 1.1) / 1.1) as f32;
        let pulse = (PI * phase).sin();
        shapes::lerp_color(pal.ink, pal.sky, pulse * 0.45)
    } else {
        pal.ink
    };
    let text_pos = pos2(
        rect.left() + 23.0,
        rect.center().y - galley.size().y * 0.5,
    );
    ui.painter().galley(text_pos, galley, text_col);

    // Stop button 18×18.
    let stop_rect = Rect::from_center_size(pos2(rect.right() - 13.0, rect.center().y), vec2(18.0, 18.0));
    let resp = ui.interact(
        stop_rect,
        ui.scope_id().with(("label_pill_stop", state, text)),
        Sense::click(),
    );
    let bg_a = if resp.hovered() { 0.18 } else { 0.10 };
    ui.painter()
        .circle_filled(stop_rect.center(), 9.0, op(pal.ink, bg_a));
    let sq = Rect::from_center_size(stop_rect.center(), vec2(7.0, 7.0));
    shapes::rrect(ui.painter(), sq, 1.5, pal.ink, Stroke::NONE);

    (rect, resp.clicked())
}

pub fn paint_confirm_pill(
    ui: &mut Ui,
    confirm: &ConfirmPrompt,
    center: Pos2,
    time: f64,
    pal: &Palette,
) -> (Rect, Option<bool>, bool) {
    let h = 34.0;
    let rem = confirm.remaining(time);
    let secs = rem.ceil().max(0.0) as i32;
    let frac = (rem / confirm.total.max(1.0)).clamp(0.0, 1.0) as f32;

    let sum_g = ui
        .painter()
        .layout_no_wrap(confirm.summary.clone(), t::label(), pal.ink);
    let in_g = ui
        .painter()
        .layout_no_wrap(format!("in {secs} s"), t::callout(), pal.ink2);
    let cancel_g = ui
        .painter()
        .layout_no_wrap("Cancel".into(), t::label(), pal.ink);
    let now_g = ui
        .painter()
        .layout_no_wrap("Now".into(), t::label(), pal.canopy);

    let cancel_w = cancel_g.size().x + 18.0;
    let now_w = now_g.size().x + 12.0;
    let total_w = 6.0 + 22.0 + 8.0 + sum_g.size().x + 8.0 + in_g.size().x + 8.0 + 1.0 + 8.0 + cancel_w + 6.0 + now_w + 6.0;
    let rect = Rect::from_center_size(center, vec2(total_w, h));
    components::paint_floating_surface(ui.painter(), rect, h * 0.5, pal);

    let pill_resp = ui.interact(rect, ui.scope_id().with("confirm_pill_bg"), Sense::hover());
    let hovered = pill_resp.hovered();

    // Countdown ring 22×22.
    let ring_c = pos2(rect.left() + 6.0 + 11.0, rect.center().y);
    let track_col = if hovered {
        op(pal.hold, 0.20)
    } else {
        op(pal.ink, 0.12)
    };
    ui.painter()
        .circle_stroke(ring_c, 9.5, Stroke::new(2.2, track_col));
    if frac > 0.01 {
        let a0 = -PI * 0.5;
        let a1 = a0 + 2.0 * PI * frac;
        let arc = shapes::arc_points(ring_c, 9.5, a0, a1, 28);
        shapes::polyline(ui.painter(), arc, 2.2, pal.hold);
    }
    ui.painter().text(
        ring_c,
        Align2::CENTER_CENTER,
        format!("{secs}"),
        t::mono_strong(),
        pal.ink,
    );

    // Summary & "in N s".
    let mut x = rect.left() + 6.0 + 22.0 + 8.0;
    ui.painter().galley(
        pos2(x, rect.center().y - sum_g.size().y * 0.5),
        sum_g.clone(),
        pal.ink,
    );
    x += sum_g.size().x + 8.0;
    ui.painter().galley(
        pos2(x, rect.center().y - in_g.size().y * 0.5),
        in_g.clone(),
        pal.ink2,
    );
    x += in_g.size().x + 8.0;

    // Divider 0.5 × 18.
    ui.painter().line_segment(
        [pos2(x, rect.center().y - 9.0), pos2(x, rect.center().y + 9.0)],
        Stroke::new(0.5, pal.hairline_strong),
    );
    x += 9.0;

    // Cancel button.
    let cancel_rect = Rect::from_min_size(pos2(x, rect.center().y - 11.0), vec2(cancel_w, 22.0));
    let cancel_resp = ui.interact(cancel_rect, ui.scope_id().with("confirm_cancel"), Sense::click());
    let cancel_bg = op(
        pal.ink,
        if cancel_resp.is_pointer_button_down_on() {
            0.14
        } else {
            0.07
        },
    );
    shapes::rrect(ui.painter(), cancel_rect, 11.0, cancel_bg, Stroke::NONE);
    ui.painter().galley(
        pos2(
            cancel_rect.center().x - cancel_g.size().x * 0.5,
            cancel_rect.center().y - cancel_g.size().y * 0.5,
        ),
        cancel_g,
        pal.ink,
    );
    x += cancel_w + 6.0;

    // Now button.
    let now_rect = Rect::from_min_size(pos2(x, rect.center().y - 11.0), vec2(now_w, 22.0));
    let now_resp = ui.interact(now_rect, ui.scope_id().with("confirm_now"), Sense::click());
    ui.painter().galley(
        pos2(
            now_rect.center().x - now_g.size().x * 0.5,
            now_rect.center().y - now_g.size().y * 0.5,
        ),
        now_g,
        pal.canopy,
    );

    let mut answer = None;
    if cancel_resp.clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        answer = Some(false);
    } else if now_resp.clicked() || ui.input(|i| i.key_pressed(egui::Key::Enter)) {
        answer = Some(true);
    }

    (rect, answer, hovered || cancel_resp.hovered() || now_resp.hovered())
}

fn paint_ink_item(
    painter: &Painter,
    item: &InkItem,
    screen_rect: Rect,
    time: f64,
    pal: &Palette,
) {
    let alpha = item.opacity(time);
    if alpha <= 0.01 {
        return;
    }
    let col = op(pal.canopy, alpha);
    match item.kind {
        InkKind::Circle => {
            let pts = shapes::ellipse_points(
                item.rect.center(),
                item.rect.width() * 0.5,
                item.rect.height() * 0.5,
                0.0,
                36,
            );
            shapes::stroke_closed(painter, pts, Stroke::new(3.0, col));
        }
        InkKind::Highlight => {
            let r = item.rect.expand(3.0);
            shapes::rrect(painter, r, 6.0, op(pal.canopy, 0.14 * alpha), Stroke::new(2.5, col));
        }
        InkKind::Arrow => {
            let dir = item.to - item.from;
            let len = dir.length();
            if len > 1.0 {
                let u = dir / len;
                let shaft_end = item.to - u * (0.6 * 14.0);
                painter.line_segment([item.from, shaft_end], Stroke::new(3.0, col));
                let a = dir.y.atan2(dir.x);
                let head_len = 14.0;
                let spread = PI / 7.0;
                let p1 = item.to - vec2((a - spread).cos(), (a - spread).sin()) * head_len;
                let p2 = item.to - vec2((a + spread).cos(), (a + spread).sin()) * head_len;
                shapes::fill_convex(painter, vec![item.to, p1, p2], col);
            }
        }
        InkKind::Label => {
            let galley = painter.layout(item.text.clone(), t::headline(), Color32::WHITE, 280.0);
            let bw = galley.size().x + 20.0;
            let bh = galley.size().y + 10.0;
            let mut y = item.rect.bottom() + 10.0;
            if y + bh > screen_rect.bottom() - 8.0 {
                y = (item.rect.top() - 10.0 - bh).max(screen_rect.top() + 8.0);
            }
            let x = (item.rect.center().x - bw * 0.5)
                .clamp(screen_rect.left() + 8.0, (screen_rect.right() - 8.0 - bw).max(8.0));
            let r = Rect::from_min_size(pos2(x, y), vec2(bw, bh));
            shapes::rrect(painter, r, bh * 0.5, col, Stroke::NONE);
            painter.galley(
                pos2(r.center().x - galley.size().x * 0.5, r.center().y - galley.size().y * 0.5),
                galley,
                op(Color32::WHITE, alpha),
            );
        }
        InkKind::Text => {
            painter.text(item.rect.center(), Align2::CENTER_CENTER, &item.text, t::headline(), col);
        }
        InkKind::Rect => {
            // Dashed outline [6, 4] width 2.
            let r = item.rect;
            let corners = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()];
            for i in 0..4 {
                paint_dashed_segment(painter, corners[i], corners[(i + 1) % 4], 6.0, 4.0, Stroke::new(2.0, col));
            }
        }
    }
}

pub fn paint_dashed_segment(
    painter: &Painter,
    a: Pos2,
    b: Pos2,
    dash: f32,
    gap: f32,
    stroke: Stroke,
) {
    let d = b - a;
    let len = d.length();
    if len <= 1e-3 {
        return;
    }
    let u = d / len;
    let mut pos = 0.0;
    while pos < len {
        let end = (pos + dash).min(len);
        painter.line_segment([a + u * pos, a + u * end], stroke);
        pos += dash + gap;
    }
}

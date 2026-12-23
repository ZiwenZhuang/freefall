//! Shared UI components (port of `A/Components.swift`).

use crate::model::buddy::BuddyState;
use crate::model::history::StepStatus;
use crate::model::settings::InputMode;
use crate::shapes;
use crate::theme::{self, Palette, Weight, op, radius, sans, t};
use eframe::egui::{
    self, Align2, Color32, Painter, Pos2, Rect, Response, Sense, Stroke, Ui, pos2, vec2,
};
use std::f32::consts::PI;

/// Apply Freefall's palette to egui's visuals so native widgets (TextEdit, ComboBox,
/// Slider, ScrollArea) blend seamlessly with our custom-painted components.
pub fn apply_visuals(ctx: &egui::Context, pal: &Palette) {
    let mut v = if pal.dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    v.panel_fill = pal.surface;
    v.window_fill = pal.surface;
    v.faint_bg_color = pal.surface_sunken;
    v.extreme_bg_color = pal.surface_sunken;
    v.override_text_color = Some(pal.ink);
    v.selection.bg_fill = op(pal.canopy, 0.25);
    v.selection.stroke = Stroke::new(1.0, pal.canopy);
    v.widgets.noninteractive.bg_fill = pal.surface_sunken;
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, pal.ink);
    v.widgets.noninteractive.bg_stroke = Stroke::new(0.5, pal.hairline);
    v.widgets.inactive.bg_fill = pal.surface_sunken;
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, pal.ink);
    v.widgets.inactive.bg_stroke = Stroke::new(0.5, pal.hairline_strong);
    v.widgets.hovered.bg_fill = pal.surface;
    v.widgets.hovered.fg_stroke = Stroke::new(1.0, pal.ink);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, pal.hairline_strong);
    v.widgets.active.bg_fill = pal.surface;
    v.widgets.active.fg_stroke = Stroke::new(1.0, pal.ink);
    v.widgets.active.bg_stroke = Stroke::new(1.0, pal.canopy);
    ctx.set_visuals(v);
}

/// `DropMark(size)`: DropShape filled with the idle canopy gradient, stroked white 90% at 1 pt.
pub fn drop_mark(ui: &mut Ui, size: f32, pal: &Palette) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    paint_drop_mark(ui.painter(), rect, pal);
    resp
}

pub fn paint_drop_mark(painter: &Painter, rect: Rect, pal: &Palette) {
    let pts = shapes::drop_points(rect);
    let stops = pal.body_gradient(BuddyState::Idle);
    painter.add(shapes::gradient_convex(
        &pts,
        &stops,
        rect.left_top(),
        rect.right_bottom(),
    ));
    shapes::stroke_closed(painter, pts, Stroke::new(1.0, op(Color32::WHITE, 0.90)));
}

/// `Keycap(text, lit)`: mono 11, ink2, h-padding 6, height 20, radius 5 `surface`.
pub fn keycap(ui: &mut Ui, text: &str, lit: bool, pal: &Palette) -> Response {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), t::mono(), pal.ink2);
    let w = (galley.size().x + 12.0).max(24.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 20.0), Sense::hover());
    let stroke = if lit {
        Stroke::new(1.5, pal.canopy)
    } else {
        Stroke::new(0.5, pal.hairline_strong)
    };
    shapes::rrect(ui.painter(), rect, 5.0, pal.surface, stroke);
    let pos = pos2(
        rect.center().x - galley.size().x * 0.5,
        rect.center().y - galley.size().y * 0.5,
    );
    ui.painter().galley(pos, galley, pal.ink2);
    resp
}

/// Tall keycap for the Say Hi onboarding page (e.g. "control" / "⌃" or wide "space").
#[allow(clippy::too_many_arguments)]
pub fn tall_keycap(
    ui: &mut Ui,
    sub_label: Option<&str>,
    main_label: &str,
    width: f32,
    height: f32,
    wide: bool,
    lit: bool,
    pal: &Palette,
) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let stroke = if lit {
        Stroke::new(1.5, pal.canopy)
    } else {
        Stroke::new(1.0, pal.hairline_strong)
    };
    shapes::rrect(ui.painter(), rect, radius::KEYCAP, pal.surface, stroke);
    if let Some(sub) = sub_label {
        ui.painter().text(
            pos2(rect.center().x, rect.top() + 8.0),
            Align2::CENTER_CENTER,
            sub,
            sans(8.0, Weight::Regular),
            pal.ink3,
        );
        ui.painter().text(
            pos2(rect.center().x, rect.bottom() - 10.5),
            Align2::CENTER_CENTER,
            main_label,
            sans(15.0, Weight::Medium),
            pal.ink,
        );
    } else if wide {
        ui.painter().text(
            pos2(rect.left() + 10.0, rect.center().y),
            Align2::LEFT_CENTER,
            main_label,
            sans(13.0, Weight::Medium),
            pal.ink,
        );
    } else {
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            main_label,
            sans(15.0, Weight::Medium),
            pal.ink,
        );
    }
}

/// `ModeSegments(mode, driveAllowed)` (`Components.swift:34-65`).
/// Returns `true` if `mode` changed.
pub fn mode_segments(
    ui: &mut Ui,
    mode: &mut InputMode,
    drive_allowed: bool,
    width: f32,
    pal: &Palette,
) -> bool {
    let mut changed = false;
    let total_h = 28.0; // 24 + 2*2 padding
    let (track_rect, _) = ui.allocate_exact_size(vec2(width, total_h), Sense::hover());
    shapes::rrect(
        ui.painter(),
        track_rect,
        9.0,
        op(pal.ink, if pal.dark { 0.08 } else { 0.05 }),
        Stroke::NONE,
    );

    let inner = track_rect.shrink(2.0);
    let gap = 2.0;
    let count = InputMode::ALL.len() as f32;
    let seg_w = (inner.width() - gap * (count - 1.0)) / count;

    for (i, &m) in InputMode::ALL.iter().enumerate() {
        let x0 = inner.left() + i as f32 * (seg_w + gap);
        let seg_rect = Rect::from_min_size(pos2(x0, inner.top()), vec2(seg_w, inner.height()));
        let disabled = m == InputMode::Drive && !drive_allowed;
        let selected = *mode == m;

        let resp = ui.interact(
            seg_rect,
            ui.scope_id().with(("mode_seg", i)),
            if disabled { Sense::hover() } else { Sense::click() },
        );

        if selected {
            shapes::shadow_rect(
                ui.painter(),
                seg_rect,
                radius::SEGMENT,
                op(Color32::BLACK, 0.08),
                1.5,
                1.0,
            );
            shapes::rrect(
                ui.painter(),
                seg_rect,
                radius::SEGMENT,
                pal.surface,
                Stroke::NONE,
            );
        }

        let font = if selected {
            sans(12.0, Weight::Semibold)
        } else {
            sans(12.0, Weight::Regular)
        };
        let color = if disabled { pal.ink3 } else { pal.ink };
        ui.painter()
            .text(seg_rect.center(), Align2::CENTER_CENTER, m.title(), font, color);

        let tip = if disabled {
            "Turn on Allow Drive mode in Settings first".to_string()
        } else {
            m.note()
        };
        let resp = resp.on_hover_text(tip);
        if !disabled && resp.clicked() && *mode != m {
            *mode = m;
            changed = true;
        }
    }
    changed
}

/// `StepGlyph(status, time)`, 16×16 (`Components.swift:87-112`).
pub fn step_glyph(ui: &mut Ui, status: StepStatus, time: f64, pal: &Palette) {
    let (rect, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
    paint_step_glyph(ui.painter(), rect, status, time, pal, None);
}

pub fn paint_step_glyph(
    painter: &Painter,
    rect: Rect,
    status: StepStatus,
    time: f64,
    pal: &Palette,
    backing_fill: Option<Color32>,
) {
    let c = rect.center();
    let r = rect.width().min(rect.height()) * 0.5;
    if let Some(bg) = backing_fill {
        painter.circle_filled(c, r, bg);
    }
    match status {
        StepStatus::Done => {
            painter.circle_filled(c, r, pal.canopy_soft);
            paint_checkmark(painter, c, 3.8, Stroke::new(1.6, pal.canopy));
        }
        StepStatus::Active => {
            painter.circle_filled(c, r, pal.canopy_soft);
            let a = if theme::reduce_motion() {
                1.0
            } else {
                (0.5 + 0.5 * (time * 4.0).cos()) as f32
            };
            painter.circle_filled(c, 3.0, op(pal.canopy, a));
        }
        StepStatus::Waiting => {
            painter.circle_stroke(c, r - 2.0, Stroke::new(2.0, pal.hold));
        }
        StepStatus::Todo => {
            painter.circle_stroke(c, r - 1.5, Stroke::new(1.0, pal.ink3));
        }
        StepStatus::Failed => {
            painter.circle_filled(c, r, op(pal.cutaway, 0.14));
            paint_xmark(painter, c, 3.0, Stroke::new(1.6, pal.cutaway));
        }
    }
}

pub fn paint_checkmark(painter: &Painter, center: Pos2, size: f32, stroke: Stroke) {
    let pts = vec![
        center + vec2(-size * 0.85, size * 0.05),
        center + vec2(-size * 0.15, size * 0.72),
        center + vec2(size * 0.95, -size * 0.65),
    ];
    shapes::polyline(painter, pts, stroke.width, stroke.color);
}

pub fn paint_xmark(painter: &Painter, center: Pos2, size: f32, stroke: Stroke) {
    painter.line_segment(
        [center + vec2(-size, -size), center + vec2(size, size)],
        stroke,
    );
    painter.line_segment(
        [center + vec2(size, -size), center + vec2(-size, size)],
        stroke,
    );
}

/// `SectionHeader(text, trailing)` (`Components.swift`). Returns true if trailing link clicked.
pub fn section_header(ui: &mut Ui, text: &str, trailing: Option<&str>, pal: &Palette) -> bool {
    let mut clicked = false;
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(text).font(t::caption()).color(pal.ink3));
        if let Some(link) = trailing {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if link_button(ui, link, pal).clicked() {
                    clicked = true;
                }
            });
        }
    });
    clicked
}

/// `PrimaryButton`: 12.5 semibold white, h-pad 12, h 28, radius 7, vertical gradient canopyHi -> canopy.
pub fn primary_button(ui: &mut Ui, text: &str, enabled: bool, pal: &Palette) -> Response {
    let font = sans(12.5, Weight::Semibold);
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), font, Color32::WHITE);
    let w = (galley.size().x + 24.0).max(64.0);
    let (rect, resp) = ui.allocate_exact_size(
        vec2(w, 28.0),
        if enabled { Sense::click() } else { Sense::hover() },
    );
    let alpha = if enabled { 1.0 } else { 0.45 };
    let top = op(pal.canopy_hi, alpha);
    let bot = op(
        if resp.is_pointer_button_down_on() && enabled {
            pal.canopy_deep
        } else {
            pal.canopy
        },
        alpha,
    );
    if enabled {
        shapes::shadow_rect(
            ui.painter(),
            rect,
            radius::BUTTON,
            op(pal.canopy, 0.35),
            4.0,
            2.0,
        );
    }
    shapes::vgradient_rrect(ui.painter(), rect, radius::BUTTON, top, bot);
    let pos = pos2(
        rect.center().x - galley.size().x * 0.5,
        rect.center().y - galley.size().y * 0.5,
    );
    ui.painter()
        .galley(pos, galley, op(Color32::WHITE, alpha));
    resp
}

/// `SecondaryButton`: 12.5 medium ink, h-pad 12, h 28, radius 7 `surface` fill, hairlineStrong 0.5 border.
pub fn secondary_button(ui: &mut Ui, text: &str, enabled: bool, pal: &Palette) -> Response {
    let font = sans(12.5, Weight::Medium);
    let fg = if enabled { pal.ink } else { pal.ink3 };
    let galley = ui.painter().layout_no_wrap(text.to_string(), font, fg);
    let w = (galley.size().x + 24.0).max(60.0);
    let (rect, resp) = ui.allocate_exact_size(
        vec2(w, 28.0),
        if enabled { Sense::click() } else { Sense::hover() },
    );
    let press_a = if resp.is_pointer_button_down_on() && enabled {
        0.7
    } else {
        1.0
    };
    shapes::rrect(
        ui.painter(),
        rect,
        radius::BUTTON,
        op(pal.surface, press_a),
        Stroke::new(0.5, pal.hairline_strong),
    );
    let pos = pos2(
        rect.center().x - galley.size().x * 0.5,
        rect.center().y - galley.size().y * 0.5,
    );
    ui.painter().galley(pos, galley, op(fg, press_a));
    resp
}

/// `LinkButton`: callout (12) ink2 text only, 0.6 opacity when pressed.
pub fn link_button(ui: &mut Ui, text: &str, pal: &Palette) -> Response {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), t::callout(), pal.ink2);
    let (rect, resp) = ui.allocate_exact_size(galley.size() + vec2(4.0, 4.0), Sense::click());
    let color = if resp.is_pointer_button_down_on() {
        op(pal.ink2, 0.6)
    } else if resp.hovered() {
        pal.ink
    } else {
        pal.ink2
    };
    let pos = pos2(
        rect.center().x - galley.size().x * 0.5,
        rect.center().y - galley.size().y * 0.5,
    );
    ui.painter().galley(pos, galley, color);
    resp
}

/// `CanopySwitch`: capsule 32×19 (on: canopy; off: ink 12%) with 17 pt white knob.
pub fn canopy_switch(ui: &mut Ui, on: &mut bool, pal: &Palette) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(32.0, 19.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
    }
    let fill = if *on {
        pal.canopy
    } else {
        op(pal.ink, 0.12)
    };
    shapes::rrect(ui.painter(), rect, 9.5, fill, Stroke::NONE);
    let anim = ui
        .ctx()
        .animate_bool_with_time(resp.id, *on, theme::SNAPPY.time());
    let knob_r = 8.5;
    let cx = egui::lerp((rect.left() + 1.0 + knob_r)..=(rect.right() - 1.0 - knob_r), anim);
    let center = pos2(cx, rect.center().y);
    ui.painter()
        .circle_filled(center + vec2(0.0, 0.5), knob_r, op(Color32::BLACK, 0.20));
    ui.painter().circle_filled(center, knob_r, Color32::WHITE);
    resp
}

pub fn form_header(ui: &mut Ui, text: &str, pal: &Palette) {
    ui.label(egui::RichText::new(text).font(t::caption()).color(pal.ink3));
}

pub fn divider(ui: &mut Ui, pal: &Palette) {
    let avail = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(avail, 1.0), Sense::hover());
    ui.painter().line_segment(
        [pos2(rect.left(), rect.center().y), pos2(rect.right(), rect.center().y)],
        Stroke::new(1.0, pal.hairline),
    );
}

pub fn status_dot(ui: &mut Ui, color: Color32, diameter: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(diameter, diameter), Sense::hover());
    ui.painter()
        .circle_filled(rect.center(), diameter * 0.5, color);
}

pub fn paint_gear_icon(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let r_outer = size * 0.44;
    let r_inner = size * 0.22;
    let stroke = Stroke::new(1.3, color);
    painter.circle_stroke(center, r_inner, stroke);
    painter.circle_stroke(center, r_outer * 0.80, Stroke::new(1.1, color));
    for i in 0..8 {
        let a = i as f32 * PI / 4.0;
        let dir = vec2(a.cos(), a.sin());
        painter.line_segment(
            [center + dir * (r_outer * 0.72), center + dir * r_outer],
            Stroke::new(1.8, color),
        );
    }
}

pub fn paint_mic_icon(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let k = size / 14.0;
    // Capsule body
    let body = Rect::from_center_size(center + vec2(0.0, -1.8 * k), vec2(4.6 * k, 7.4 * k));
    shapes::rrect(painter, body, 2.3 * k, color, Stroke::NONE);
    // Stand arc
    let arc = shapes::arc_points(center + vec2(0.0, -0.8 * k), 4.4 * k, 0.15, PI - 0.15, 16);
    shapes::polyline(painter, arc, 1.3 * k, color);
    // Stem + base
    painter.line_segment(
        [center + vec2(0.0, 3.6 * k), center + vec2(0.0, 6.0 * k)],
        Stroke::new(1.3 * k, color),
    );
    painter.line_segment(
        [center + vec2(-2.6 * k, 6.0 * k), center + vec2(2.6 * k, 6.0 * k)],
        Stroke::new(1.3 * k, color),
    );
}

pub fn paint_warning_icon(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let h = size * 0.5;
    let pts = vec![
        center + vec2(0.0, -h),
        center + vec2(h * 1.05, h * 0.85),
        center + vec2(-h * 1.05, h * 0.85),
    ];
    shapes::fill_convex(painter, pts, color);
    painter.line_segment(
        [center + vec2(0.0, -h * 0.35), center + vec2(0.0, h * 0.28)],
        Stroke::new(1.5, Color32::WHITE),
    );
    painter.circle_filled(center + vec2(0.0, h * 0.56), 0.9, Color32::WHITE);
}

pub fn paint_check_circle(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    painter.circle_filled(center, size * 0.5, color);
    paint_checkmark(painter, center, size * 0.28, Stroke::new(1.6, Color32::WHITE));
}

pub fn paint_spinner(painter: &Painter, center: Pos2, size: f32, color: Color32, time: f64) {
    let r = size * 0.42;
    let base = if theme::reduce_motion() {
        0.0
    } else {
        (time * 5.0) as f32
    };
    let arc = shapes::arc_points(center, r, base, base + PI * 1.35, 18);
    shapes::polyline(painter, arc, 1.8, color);
}

pub fn paint_corner_brackets(painter: &Painter, rect: Rect, arm: f32, stroke: Stroke) {
    let l = rect.left();
    let r = rect.right();
    let t = rect.top();
    let b = rect.bottom();
    let corners = [
        (pos2(l, t + arm), pos2(l, t), pos2(l + arm, t)),
        (pos2(r - arm, t), pos2(r, t), pos2(r, t + arm)),
        (pos2(r, b - arm), pos2(r, b), pos2(r - arm, b)),
        (pos2(l + arm, b), pos2(l, b), pos2(l, b - arm)),
    ];
    for (a, mid, c) in corners {
        shapes::polyline(painter, vec![a, mid, c], stroke.width, stroke.color);
    }
}

/// `FloatingSurface` (pills and bubble): surface + shadows + hairline stroke.
pub fn paint_floating_surface(painter: &Painter, rect: Rect, rad: f32, pal: &Palette) {
    shapes::shadow_rect(painter, rect, rad, op(Color32::BLACK, 0.16), 9.0, 6.0);
    shapes::shadow_rect(painter, rect, rad, op(Color32::BLACK, 0.10), 1.0, 1.0);
    let fill = if theme::solid_surfaces() {
        pal.surface
    } else {
        op(pal.surface, 0.94)
    };
    shapes::rrect(painter, rect, rad, fill, Stroke::new(0.5, pal.hairline));
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SidebarIconKind {
    Gear,
    Mic,
    Cpu,
    Shield,
    Command,
    Lock,
    Info,
}

/// 20×20 radius-5 coloured icon tile for the Settings sidebar.
pub fn paint_sidebar_tile(
    painter: &Painter,
    rect: Rect,
    bg: Color32,
    kind: SidebarIconKind,
) {
    shapes::rrect(painter, rect, 5.0, op(bg, 0.85), Stroke::NONE);
    let c = rect.center();
    let fg = Color32::WHITE;
    match kind {
        SidebarIconKind::Gear => paint_gear_icon(painter, c, 12.0, fg),
        SidebarIconKind::Mic => paint_mic_icon(painter, c, 11.5, fg),
        SidebarIconKind::Cpu => {
            let sq = Rect::from_center_size(c, vec2(8.0, 8.0));
            shapes::rrect(painter, sq, 1.5, Color32::TRANSPARENT, Stroke::new(1.3, fg));
            for d in [-2.0f32, 2.0] {
                painter.line_segment([c + vec2(d, -6.0), c + vec2(d, -4.0)], Stroke::new(1.1, fg));
                painter.line_segment([c + vec2(d, 4.0), c + vec2(d, 6.0)], Stroke::new(1.1, fg));
                painter.line_segment([c + vec2(-6.0, d), c + vec2(-4.0, d)], Stroke::new(1.1, fg));
                painter.line_segment([c + vec2(4.0, d), c + vec2(6.0, d)], Stroke::new(1.1, fg));
            }
        }
        SidebarIconKind::Shield => {
            let pts = vec![
                c + vec2(0.0, -5.5),
                c + vec2(4.8, -3.5),
                c + vec2(4.2, 1.5),
                c + vec2(0.0, 5.5),
                c + vec2(-4.2, 1.5),
                c + vec2(-4.8, -3.5),
            ];
            shapes::fill_convex(painter, pts, fg);
        }
        SidebarIconKind::Command => {
            painter.text(
                c,
                Align2::CENTER_CENTER,
                "⌘",
                sans(11.0, Weight::Semibold),
                fg,
            );
        }
        SidebarIconKind::Lock => {
            let body = Rect::from_center_size(c + vec2(0.0, 2.0), vec2(8.5, 6.2));
            shapes::rrect(painter, body, 1.5, fg, Stroke::NONE);
            let arc = shapes::arc_points(c + vec2(0.0, -1.0), 2.8, PI, 2.0 * PI, 12);
            shapes::polyline(painter, arc, 1.4, fg);
        }
        SidebarIconKind::Info => {
            painter.text(
                c,
                Align2::CENTER_CENTER,
                "i",
                sans(11.5, Weight::Bold),
                fg,
            );
        }
    }
}

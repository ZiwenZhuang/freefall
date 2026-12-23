//! `DemoStageView` and `BuddySheetView` (port of `C/UI/DemoStage.swift`, spec §4.6).

use crate::model::buddy::BuddyState;
use crate::overlay::paint::{paint_buddy, paint_label_pill};
use crate::shapes;
use crate::theme::{self, Palette, hex, op, t};
use eframe::egui::{Align2, Color32, Rect, Sense, Stroke, Ui, pos2, vec2};

/// 7-card companion state showcase (`BuddySheetView`).
pub fn show_buddy_sheet(ui: &mut Ui, time: f64, pal: &Palette) {
    let cards: [(BuddyState, &str, &str, &str); 7] = [
        (BuddyState::Idle, "", "Idle", "Follows your cursor"),
        (BuddyState::Listening, "Listening", "Listening", "Rings follow your voice"),
        (BuddyState::Thinking, "Thinking", "Thinking", "A light shimmer"),
        (BuddyState::Working, "Working", "Working", "Flies, leaves a trail"),
        (BuddyState::Paused, "Paused", "Paused", "Amber and still"),
        (BuddyState::Error, "Can't find Search", "Error", "One shake, plain words"),
        (BuddyState::Done, "Done", "Done", "Landed, verified"),
    ];

    let bg_rect = ui.max_rect();
    ui.painter().rect_filled(bg_rect, 0.0, pal.surface_sunken);

    ui.add_space(16.0);
    ui.horizontal(|ui| {
        ui.add_space(16.0);
        ui.spacing_mut().item_spacing.x = 12.0;
        for (state, pill_text, title, sub) in cards {
            let (card_rect, _) = ui.allocate_exact_size(vec2(150.0, 178.0), Sense::hover());
            shapes::rrect(
                ui.painter(),
                card_rect,
                10.0,
                pal.surface,
                Stroke::new(0.5, pal.hairline),
            );
            let top = Rect::from_min_size(card_rect.min, vec2(150.0, 120.0));
            shapes::rrect(ui.painter(), top, 10.0, pal.surface_sunken, Stroke::NONE);

            let mic = 0.45 + 0.35 * (5.0 * time as f32).sin();
            let bsize = 28.0 * 1.6;
            let brect = Rect::from_center_size(pos2(top.center().x, top.top() + 44.0), vec2(bsize, bsize));
            paint_buddy(
                ui.painter(),
                brect,
                state,
                mic,
                time,
                None,
                0.0,
                1.0,
                0.0,
                pal,
            );
            if !pill_text.is_empty() {
                let _ = paint_label_pill(
                    ui,
                    state,
                    pill_text,
                    pos2(top.center().x, top.bottom() - 22.0),
                    time,
                    pal,
                );
            }

            ui.painter().text(
                pos2(card_rect.left() + 12.0, top.bottom() + 14.0),
                Align2::LEFT_TOP,
                title,
                t::headline(),
                pal.ink,
            );
            ui.painter().text(
                pos2(card_rect.left() + 12.0, top.bottom() + 34.0),
                Align2::LEFT_TOP,
                sub,
                t::callout(),
                pal.ink2,
            );
        }
    });
}

/// Altitude-gradient demo card (`DemoStageView`).
pub fn show_demo_stage(ui: &mut Ui, query: &str, result: &str) {
    let full = ui.max_rect();
    shapes::vgradient_rect(ui.painter(), full, &theme::ALTITUDE);

    let card = Rect::from_center_size(full.center() + vec2(-60.0, -20.0), vec2(360.0, 190.0));
    shapes::shadow_rect(ui.painter(), card, 12.0, op(Color32::BLACK, 0.18), 20.0, 12.0);
    shapes::rrect(ui.painter(), card, 12.0, Color32::WHITE, Stroke::NONE);

    // Traffic lights.
    let tl_y = card.top() + 22.0;
    for (i, c) in [hex(0xFF5F57), hex(0xFEBC2E), hex(0x28C840)].into_iter().enumerate() {
        ui.painter()
            .circle_filled(pos2(card.left() + 22.0 + i as f32 * 18.0, tl_y), 5.5, c);
    }

    ui.painter().text(
        pos2(card.left() + 16.0, card.top() + 44.0),
        Align2::LEFT_TOP,
        "Directory",
        t::title(),
        hex(0x15171C),
    );

    let field = Rect::from_min_size(pos2(card.left() + 16.0, card.top() + 74.0), vec2(220.0, 26.0));
    let border = if query.is_empty() {
        Stroke::new(0.5, op(Color32::BLACK, 0.12))
    } else {
        Stroke::new(1.5, op(Color32::BLACK, 0.35))
    };
    shapes::rrect(ui.painter(), field, 7.0, Color32::WHITE, border);
    ui.painter().text(
        pos2(field.left() + 10.0, field.center().y),
        Align2::LEFT_CENTER,
        if query.is_empty() { "Search" } else { query },
        t::body(),
        if query.is_empty() {
            hex(0x8C919C)
        } else {
            hex(0x15171C)
        },
    );

    let btn = Rect::from_min_size(pos2(field.right() + 10.0, field.top()), vec2(74.0, 26.0));
    shapes::rrect(
        ui.painter(),
        btn,
        7.0,
        hex(0xF2F3F5),
        Stroke::new(0.5, op(Color32::BLACK, 0.12)),
    );
    ui.painter().text(
        btn.center(),
        Align2::CENTER_CENTER,
        "Search",
        t::headline(),
        hex(0x15171C),
    );

    let res_text = if result.is_empty() {
        "No search yet"
    } else {
        result
    };
    ui.painter().text(
        pos2(card.left() + 16.0, field.bottom() + 18.0),
        Align2::LEFT_TOP,
        res_text,
        t::mono(),
        hex(0x5A606C),
    );
}

//! `ShareConsent` and `DisclosureView` (port of `A/ShareView.swift`, spec §2.5–2.6).

use crate::components;
use crate::model::disclosure::PRIVATE_MODE_HINT;
use crate::model::settings::CaptureMode;
use crate::state::AppState;
use crate::theme::{Palette, t};
use eframe::egui::{self, RichText, Ui};

/// Reusable consent body used both in Onboarding's Share step and in DisclosureView.
/// Returns `true` when the user clicks "I understand".
pub fn show_share_consent(ui: &mut Ui, state: &mut AppState, pal: &Palette) -> bool {
    let mut accepted = false;

    ui.label(
        RichText::new(state.disclosure_text())
            .font(t::body())
            .color(pal.ink),
    );
    ui.add_space(10.0);

    if state.settings.capture_mode == CaptureMode::App {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("App to share")
                    .font(t::callout())
                    .color(pal.ink2),
            );
            ui.add_space(8.0);
            let choices = state.app_choices();
            let selected_label = if state.settings.private_app.trim().is_empty() {
                "Pick an app".to_string()
            } else {
                state.settings.private_app.clone()
            };
            egui::ComboBox::from_id_salt("share_private_app_combo")
                .width(200.0)
                .selected_text(selected_label)
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(state.settings.private_app.is_empty(), "Pick an app")
                        .clicked()
                    {
                        state.settings.private_app.clear();
                        state.capture_changed();
                    }
                    for app in &choices {
                        let sel = state.settings.private_app == *app;
                        if ui.selectable_label(sel, app).clicked() {
                            state.settings.private_app = app.clone();
                            state.capture_changed();
                        }
                    }
                });
        });
        ui.add_space(6.0);
        ui.label(
            RichText::new(state.sending_text())
                .font(t::callout())
                .color(pal.ink2),
        );
        ui.add_space(12.0);
    } else {
        ui.label(
            RichText::new(PRIVATE_MODE_HINT)
                .font(t::callout())
                .color(pal.ink2),
        );
        ui.add_space(12.0);
    }

    let can_accept = state.settings.capture_mode != CaptureMode::App
        || !state.settings.private_app.trim().is_empty();

    ui.horizontal(|ui| {
        if components::primary_button(ui, "I understand", can_accept, pal).clicked() && can_accept {
            state.accept_disclosure();
            accepted = true;
        }
        ui.add_space(10.0);
        let toggle_label = if state.settings.capture_mode == CaptureMode::Screen {
            "Use Private mode instead"
        } else {
            "Share the whole screen"
        };
        if components::link_button(ui, toggle_label, pal).clicked() {
            state.settings.capture_mode = if state.settings.capture_mode == CaptureMode::Screen {
                CaptureMode::App
            } else {
                CaptureMode::Screen
            };
            state.capture_changed();
        }
    });

    accepted
}

/// Standalone `DisclosureView` (480×250, padding 28, `surface`).
/// Returns `true` when accepted.
pub fn show_disclosure(ui: &mut Ui, state: &mut AppState, pal: &Palette) -> bool {
    let mut accepted = false;
    egui::Frame::NONE
        .fill(pal.surface)
        .inner_margin(egui::Margin::same(28))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                components::drop_mark(ui, 28.0, pal);
                ui.add_space(8.0);
                ui.label(
                    RichText::new("Before Freefall starts")
                        .font(t::title())
                        .color(pal.ink),
                );
            });
            ui.add_space(14.0);
            accepted = show_share_consent(ui, state, pal);
        });
    accepted
}

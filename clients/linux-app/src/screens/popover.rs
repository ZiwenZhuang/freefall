//! Popover view (port of `A/PopoverView.swift`, spec §2.1, width 360).

use crate::components;
use crate::model::buddy::BuddyState;
use crate::model::format::{format_ago, format_duration, format_elapsed};
use crate::model::history::StepStatus;
use crate::model::providers::provider_named;
use crate::model::settings::InputMode;
use crate::shapes;
use crate::state::{AppState, ConnectionStatus};
use crate::theme::{Palette, op, radius, t};
use eframe::egui::{self, Color32, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};

#[derive(Clone, Copy, Debug, Default)]
pub struct PopoverActions {
    pub open_settings: bool,
    pub open_history: bool,
    pub quit: bool,
}

pub fn show_popover(
    ui: &mut Ui,
    state: &mut AppState,
    pal: &Palette,
    shot_frame: bool,
) -> PopoverActions {
    let mut actions = PopoverActions::default();

    let outer = egui::Frame::NONE
        .fill(pal.surface)
        .corner_radius(egui::CornerRadius::same(radius::POPOVER as u8))
        .stroke(if shot_frame {
            Stroke::new(0.5, pal.hairline)
        } else {
            Stroke::new(0.5, pal.hairline_strong)
        });

    outer.show(ui, |ui| {
        ui.set_width(360.0);
        ui.spacing_mut().item_spacing = vec2(6.0, 0.0);

        // 1. Header (pad h14 t12 b10)
        egui::Frame::NONE
            .inner_margin(egui::Margin {
                left: 14,
                right: 14,
                top: 12,
                bottom: 10,
            })
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    components::drop_mark(ui, 16.0, pal);
                    ui.add_space(4.0);
                    ui.label(RichText::new("Freefall").font(t::headline()).color(pal.ink));

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        // Gear button 24×24
                        let (gear_rect, gear_resp) =
                            ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
                        let gear_col = if gear_resp.hovered() { pal.ink } else { pal.ink2 };
                        components::paint_gear_icon(ui.painter(), gear_rect.center(), 14.0, gear_col);
                        if gear_resp.on_hover_text("Settings").clicked() {
                            actions.open_settings = true;
                        }

                        ui.add_space(6.0);
                        let (dot_col, status_word) = match &state.status {
                            ConnectionStatus::Off => (pal.ink3, "Not connected".to_string()),
                            ConnectionStatus::Connecting => (pal.hold, "Connecting".to_string()),
                            ConnectionStatus::Unreachable(_) => {
                                (pal.cutaway, "Not reachable".to_string())
                            }
                            ConnectionStatus::Connected => {
                                if state.label == BuddyState::Idle {
                                    (pal.landed, "Ready".to_string())
                                } else {
                                    (pal.state_dot(state.label), state.label.word().to_string())
                                }
                            }
                        };
                        ui.label(RichText::new(status_word).font(t::caption()).color(pal.ink2));
                        ui.add_space(4.0);
                        components::status_dot(ui, dot_col, 6.0);
                    });
                });
            });

        // 2. Brain problem (only if brain_note && status != Connected)
        if let Some(note) = state.brain_note.clone()
            && state.status != ConnectionStatus::Connected
        {
            let unreachable = matches!(state.status, ConnectionStatus::Unreachable(_));
            egui::Frame::NONE
                .inner_margin(egui::Margin {
                    left: 14,
                    right: 14,
                    top: 0,
                    bottom: 10,
                })
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (ic_rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                        if unreachable {
                            components::paint_warning_icon(
                                ui.painter(),
                                ic_rect.center(),
                                11.0,
                                pal.cutaway,
                            );
                        } else {
                            components::paint_spinner(
                                ui.painter(),
                                ic_rect.center(),
                                11.0,
                                pal.ink2,
                                state.now_mono,
                            );
                        }
                        ui.add_space(4.0);
                        ui.label(RichText::new(note).font(t::callout()).color(pal.ink2));
                        if unreachable {
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if components::link_button(ui, "Retry", pal).clicked() {
                                        state.connect();
                                    }
                                },
                            );
                        }
                    });
                });
        }

        // 3. Sending indicator (only if Connected)
        if state.status == ConnectionStatus::Connected {
            egui::Frame::NONE
                .inner_margin(egui::Margin {
                    left: 14,
                    right: 14,
                    top: 0,
                    bottom: 10,
                })
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        components::status_dot(ui, pal.canopy, 6.0);
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(state.sending_text())
                                .font(t::callout())
                                .color(pal.ink2),
                        );
                    });
                });
        }

        // 4. Ask field + 5. Talk hint + 6. Mode block
        egui::Frame::NONE
            .inner_margin(egui::Margin {
                left: 14,
                right: 14,
                top: 0,
                bottom: 12,
            })
            .show(ui, |ui| {
                let inner_w = 332.0;

                // Ask field (height 40, radius 8 surfaceSunken)
                let (field_rect, _) = ui.allocate_exact_size(vec2(inner_w, 40.0), Sense::hover());
                let field_id = ui.scope_id().with("popover_ask_input");
                let focused = ui.memory(|m| m.has_focus(field_id));
                let border = if focused {
                    Stroke::new(1.5, op(pal.canopy, 0.60))
                } else {
                    Stroke::new(0.5, pal.hairline)
                };
                shapes::rrect(
                    ui.painter(),
                    field_rect,
                    radius::FIELD,
                    pal.surface_sunken,
                    border,
                );

                // Mic button 28×28 inside Ask field
                let mic_rect = Rect::from_min_size(
                    pos2(field_rect.left() + 6.0, field_rect.center().y - 14.0),
                    vec2(28.0, 28.0),
                );
                let mic_resp = ui.interact(mic_rect, ui.scope_id().with("popover_mic_btn"), Sense::click());
                if state.listening {
                    ui.painter().circle_filled(mic_rect.center(), 14.0, pal.canopy);
                    components::paint_mic_icon(ui.painter(), mic_rect.center(), 13.0, Color32::WHITE);
                } else {
                    ui.painter()
                        .circle_stroke(mic_rect.center(), 13.4, Stroke::new(1.2, pal.canopy));
                    components::paint_mic_icon(ui.painter(), mic_rect.center(), 13.0, pal.canopy);
                }
                if mic_resp.on_hover_text("Talk: hold ^Space").clicked() {
                    if state.listening {
                        state.stop_listening();
                    } else {
                        state.start_listening();
                    }
                }

                // TextEdit inside Ask field
                let text_rect = Rect::from_min_max(
                    pos2(mic_rect.right() + 8.0, field_rect.top() + 8.0),
                    pos2(field_rect.right() - 8.0, field_rect.bottom() - 8.0),
                );
                let mut submit = false;
                ui.scope_builder(egui::UiBuilder::new().max_rect(text_rect), |ui| {
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut state.draft)
                            .id(field_id)
                            .frame(egui::Frame::NONE)
                            .font(t::body())
                            .hint_text(
                                RichText::new("Ask Freefall to do something")
                                    .font(t::body())
                                    .color(pal.ink3),
                            )
                            .desired_width(text_rect.width()),
                    );
                    if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        submit = true;
                    }
                });
                if submit {
                    let text = state.draft.clone();
                    state.ask(&text);
                }

                // 5. Talk hint (pad t6)
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    ui.label(RichText::new("Hold").font(t::caption()).color(pal.ink2));
                    components::keycap(ui, "^Space", state.listening, pal);
                    ui.label(
                        RichText::new("to talk from any app")
                            .font(t::caption())
                            .color(pal.ink2),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new("Instant: “scroll down”")
                                .font(t::caption())
                                .color(pal.ink3),
                        )
                        .on_hover_text(
                            "Instant commands need no model: scroll down, next tab, zoom in, open Firefox, again",
                        );
                    });
                });

                // 6. Mode block (pad t10)
                ui.add_space(10.0);
                // Live row
                ui.horizontal(|ui| {
                    let dot_c = if state.live { pal.canopy } else { pal.ink3 };
                    components::status_dot(ui, dot_c, 6.0);
                    ui.add_space(6.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.label(RichText::new("Live").font(t::label()).color(pal.ink));
                        let sub = if state.live {
                            state
                                .live_detail
                                .as_deref()
                                .unwrap_or("Listening and watching")
                        } else {
                            "Talk while it watches and acts"
                        };
                        ui.label(RichText::new(sub).font(t::caption()).color(pal.ink2));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let mut live_on = state.live;
                        if components::canopy_switch(ui, &mut live_on, pal)
                            .on_hover_text("Live mode")
                            .clicked()
                        {
                            state.set_live(live_on);
                        }
                    });
                });

                ui.add_space(8.0);
                let mut mode = state.settings.mode;
                if components::mode_segments(
                    ui,
                    &mut mode,
                    state.settings.drive_consent,
                    inner_w,
                    pal,
                ) {
                    state.set_mode(mode);
                }

                ui.add_space(7.0);
                let mode_note = if provider_named(&state.settings.provider).scripted
                    && state.settings.mode != InputMode::Guide
                {
                    "The Demo model always runs as a dry run (or Guide): it plans and clicks nothing."
                        .to_string()
                } else {
                    state.settings.mode.note()
                };
                ui.label(RichText::new(mode_note).font(t::callout()).color(pal.ink2));
            });

        // 7. Now (only if an active task exists)
        if let Some(active) = state.current_task().cloned() {
            components::divider(ui, pal);
            let mut stop_clicked = false;
            egui::Frame::NONE
                .inner_margin(egui::Margin::same(14))
                .show(ui, |ui| {
                    components::section_header(ui, "Now", None, pal);
                    ui.add_space(6.0);
                    egui::Frame::NONE
                        .fill(pal.surface_sunken)
                        .corner_radius(egui::CornerRadius::same(radius::CARD as u8))
                        .inner_margin(egui::Margin::same(10))
                        .show(ui, |ui| {
                            ui.set_width(312.0);
                            // Header row: title, elapsed, Stop pill
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(&active.title)
                                        .font(t::headline())
                                        .color(pal.ink),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let (stop_rect, stop_resp) =
                                            ui.allocate_exact_size(vec2(54.0, 22.0), Sense::click());
                                        shapes::rrect(
                                            ui.painter(),
                                            stop_rect,
                                            11.0,
                                            pal.surface,
                                            Stroke::new(0.5, pal.hairline_strong),
                                        );
                                        let sq = Rect::from_center_size(
                                            pos2(stop_rect.left() + 12.0, stop_rect.center().y),
                                            vec2(7.0, 7.0),
                                        );
                                        shapes::rrect(
                                            ui.painter(),
                                            sq,
                                            1.5,
                                            pal.cutaway,
                                            Stroke::NONE,
                                        );
                                        ui.painter().text(
                                            pos2(stop_rect.left() + 21.0, stop_rect.center().y),
                                            egui::Align2::LEFT_CENTER,
                                            "Stop",
                                            t::label(),
                                            pal.ink,
                                        );
                                        if stop_resp.on_hover_text("Stop task").clicked() {
                                            stop_clicked = true;
                                        }
                                        ui.add_space(8.0);
                                        let elapsed = format_elapsed(active.duration_secs(state.now_unix));
                                        ui.label(
                                            RichText::new(elapsed).font(t::mono()).color(pal.ink2),
                                        );
                                    },
                                );
                            });
                            ui.add_space(8.0);

                            // Steps list with vertical timeline behind glyphs
                            let list_top = ui.cursor().min;
                            let step_count = active.steps.len();
                            if step_count > 1 {
                                let line_x = list_top.x + 8.0;
                                ui.painter().line_segment(
                                    [
                                        pos2(line_x, list_top.y + 8.0),
                                        pos2(line_x, list_top.y + (step_count as f32 - 1.0) * 24.0 + 12.0),
                                    ],
                                    Stroke::new(1.0, pal.hairline_strong),
                                );
                            }
                            for step in &active.steps {
                                let (row_rect, _) =
                                    ui.allocate_exact_size(vec2(312.0, 24.0), Sense::hover());
                                let g_rect = Rect::from_min_size(
                                    pos2(row_rect.left(), row_rect.center().y - 8.0),
                                    vec2(16.0, 16.0),
                                );
                                components::paint_step_glyph(
                                    ui.painter(),
                                    g_rect,
                                    step.status,
                                    state.now_mono,
                                    pal,
                                    Some(pal.surface_sunken),
                                );
                                let font = if matches!(step.status, StepStatus::Active | StepStatus::Waiting) {
                                    t::headline()
                                } else {
                                    t::body()
                                };
                                let fg = if step.status == StepStatus::Todo {
                                    pal.ink3
                                } else {
                                    pal.ink
                                };
                                ui.painter().text(
                                    pos2(row_rect.left() + 24.0, row_rect.center().y),
                                    egui::Align2::LEFT_CENTER,
                                    &step.text,
                                    font,
                                    fg,
                                );
                                if step.status == StepStatus::Waiting {
                                    ui.painter().text(
                                        pos2(row_rect.right(), row_rect.center().y),
                                        egui::Align2::RIGHT_CENTER,
                                        format!("in {} s", state.settings.countdown),
                                        t::mono(),
                                        pal.hold,
                                    );
                                } else if step.total_ms() > 0 {
                                    ui.painter().text(
                                        pos2(row_rect.right(), row_rect.center().y),
                                        egui::Align2::RIGHT_CENTER,
                                        format!("{:.1} s", step.total_ms() as f64 / 1000.0),
                                        t::mono(),
                                        pal.ink3,
                                    );
                                }
                            }
                        });
                });
            if stop_clicked {
                state.stop();
            }
        }

        // 8. Recent
        components::divider(ui, pal);
        egui::Frame::NONE
            .inner_margin(egui::Margin::same(14))
            .show(ui, |ui| {
                if components::section_header(ui, "Recent", Some("See all"), pal) {
                    actions.open_history = true;
                }
                ui.add_space(6.0);
                let recent: Vec<_> = state.recent_tasks().into_iter().cloned().collect();
                if recent.is_empty() {
                    let (r, _) = ui.allocate_exact_size(vec2(332.0, 26.0), Sense::hover());
                    ui.painter().text(
                        pos2(r.left(), r.center().y),
                        egui::Align2::LEFT_CENTER,
                        "Nothing yet. Ask for something above.",
                        t::callout(),
                        pal.ink2,
                    );
                } else {
                    for task in &recent {
                        let (r, _) = ui.allocate_exact_size(vec2(332.0, 26.0), Sense::hover());
                        let g_rect = Rect::from_min_size(
                            pos2(r.left(), r.center().y - 8.0),
                            vec2(16.0, 16.0),
                        );
                        let st = if task.is_done() {
                            StepStatus::Done
                        } else {
                            StepStatus::Failed
                        };
                        components::paint_step_glyph(ui.painter(), g_rect, st, state.now_mono, pal, None);
                        let dur = format_duration(task.duration_secs(state.now_unix));
                        let ago = format_ago(task.started, state.now_unix);
                        let title = truncate_middle(&task.title, 30);
                        ui.painter().text(
                            pos2(r.left() + 24.0, r.center().y),
                            egui::Align2::LEFT_CENTER,
                            title,
                            t::body(),
                            pal.ink,
                        );
                        ui.painter().text(
                            pos2(r.right() - 40.0, r.center().y),
                            egui::Align2::RIGHT_CENTER,
                            dur,
                            t::mono(),
                            pal.ink3,
                        );
                        ui.painter().text(
                            pos2(r.right(), r.center().y),
                            egui::Align2::RIGHT_CENTER,
                            ago,
                            t::caption(),
                            pal.ink3,
                        );
                    }
                }
            });

        // 9. Footer (pad h14 v9, spacing 14)
        components::divider(ui, pal);
        egui::Frame::NONE
            .inner_margin(egui::Margin {
                left: 14,
                right: 14,
                top: 9,
                bottom: 9,
            })
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 14.0;
                    if components::link_button(ui, "History", pal).clicked() {
                        actions.open_history = true;
                    }
                    if components::link_button(ui, "Settings", pal).clicked() {
                        actions.open_settings = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if components::link_button(ui, "Quit", pal).clicked() {
                            actions.quit = true;
                        }
                    });
                });
            });
    });

    actions
}

fn truncate_middle(s: &str, max_chars: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= max_chars {
        return s.to_string();
    }
    let keep = max_chars.saturating_sub(1);
    let head = keep / 2;
    let tail = keep - head;
    let mut out: String = chars[..head].iter().collect();
    out.push('…');
    out.extend(&chars[chars.len() - tail..]);
    out
}

//! Settings window (port of `A/SettingsView.swift`, spec §2.3, 700×520).

use crate::components::{self, SidebarIconKind};
use crate::keys::{self, KeyDraft};
use crate::model::providers::{
    API_KEY_ACCOUNTS, APP_VERSION, CUSTOM_STT_PROVIDER, DEEPSEEK_STT_PROVIDER,
    DEFAULT_STT_PROVIDER, GEMINI_STT_PROVIDER, PROVIDERS, is_cleartext_remote_base_url,
    is_custom_provider, is_valid_custom_base_url, provider_named,
};
use crate::model::settings::{CaptureMode, PointerTolerance, VoiceEngine};
use crate::permissions::{PermissionPane, open_permission_settings};
use crate::shapes;
use crate::speech::OPENAI_VOICES;
use crate::state::{AppState, ConnectionStatus};
use crate::theme::{Palette, hex, op, radius, t};
use eframe::egui::{self, Color32, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SettingsPane {
    #[default]
    General,
    Voice,
    Models,
    Safety,
    Shortcuts,
    Privacy,
    About,
}

impl SettingsPane {
    pub const ALL: [SettingsPane; 7] = [
        Self::General,
        Self::Voice,
        Self::Models,
        Self::Safety,
        Self::Shortcuts,
        Self::Privacy,
        Self::About,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Voice => "Voice",
            Self::Models => "Models",
            Self::Safety => "Safety",
            Self::Shortcuts => "Shortcuts",
            Self::Privacy => "Privacy",
            Self::About => "About",
        }
    }

    fn icon(self, pal: &Palette) -> (SidebarIconKind, Color32) {
        let gray = hex(0x8C919C);
        match self {
            Self::General => (SidebarIconKind::Gear, gray),
            Self::Voice => (SidebarIconKind::Mic, pal.canopy),
            Self::Models => (SidebarIconKind::Cpu, pal.sky),
            Self::Safety => (SidebarIconKind::Shield, pal.hold),
            Self::Shortcuts => (SidebarIconKind::Command, gray),
            Self::Privacy => (SidebarIconKind::Lock, pal.landed),
            Self::About => (SidebarIconKind::Info, gray),
        }
    }
}

#[derive(Clone, Debug)]
pub struct SettingsUiState {
    pub pane: SettingsPane,
    pub selected_key_account: String,
    pub key_draft: KeyDraft,
    pub stt_key_draft: KeyDraft,
}

impl Default for SettingsUiState {
    fn default() -> Self {
        Self {
            pane: SettingsPane::General,
            selected_key_account: "OPENAI_API_KEY".to_string(),
            key_draft: KeyDraft::default(),
            stt_key_draft: KeyDraft::default(),
        }
    }
}

pub fn show_settings(
    ui: &mut Ui,
    ui_state: &mut SettingsUiState,
    state: &mut AppState,
    pal: &Palette,
) {
    let full = ui.max_rect();
    ui.painter().rect_filled(full, 0.0, pal.surface);

    egui::Panel::left("settings_sidebar")
        .exact_size(170.0)
        .resizable(false)
        .frame(
            egui::Frame::NONE
                .fill(pal.surface_sunken)
                .inner_margin(egui::Margin::symmetric(10, 14)),
        )
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            for pane in SettingsPane::ALL {
                let selected = ui_state.pane == pane;
                let (row_rect, resp) = ui.allocate_exact_size(vec2(150.0, 30.0), Sense::click());
                if selected {
                    shapes::rrect(
                        ui.painter(),
                        row_rect,
                        7.0,
                        op(pal.canopy, 0.14),
                        Stroke::NONE,
                    );
                } else if resp.hovered() {
                    shapes::rrect(
                        ui.painter(),
                        row_rect,
                        7.0,
                        op(pal.ink, 0.05),
                        Stroke::NONE,
                    );
                }
                let (kind, col) = pane.icon(pal);
                let tile = Rect::from_min_size(
                    pos2(row_rect.left() + 6.0, row_rect.center().y - 10.0),
                    vec2(20.0, 20.0),
                );
                components::paint_sidebar_tile(ui.painter(), tile, col, kind);
                ui.painter().text(
                    pos2(tile.right() + 9.0, row_rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    pane.title(),
                    if selected { t::headline() } else { t::body() },
                    pal.ink,
                );
                if resp.clicked() {
                    ui_state.pane = pane;
                }
            }
        });

    egui::CentralPanel::default()
        .frame(egui::Frame::NONE.fill(pal.surface))
        .show(ui, |ui| {
            egui::Frame::NONE
                .inner_margin(egui::Margin {
                    left: 20,
                    right: 20,
                    top: 14,
                    bottom: 8,
                })
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(ui_state.pane.title())
                            .font(t::title())
                            .color(pal.ink),
                    );
                });

            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    egui::Frame::NONE
                        .inner_margin(egui::Margin {
                            left: 20,
                            right: 20,
                            top: 4,
                            bottom: 20,
                        })
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 12.0;
                            match ui_state.pane {
                                SettingsPane::General => {
                                    show_behaviour_section(ui, state, pal);
                                    show_safety_section(ui, state, pal);
                                    show_brain_section(ui, ui_state, state, pal);
                                }
                                SettingsPane::Voice => show_voice_pane(ui, ui_state, state, pal),
                                SettingsPane::Models => {
                                    show_brain_section(ui, ui_state, state, pal);
                                    show_api_keys_section(ui, ui_state, state, pal);
                                }
                                SettingsPane::Safety => show_safety_section(ui, state, pal),
                                SettingsPane::Shortcuts => show_shortcuts_pane(ui, pal),
                                SettingsPane::Privacy => show_privacy_pane(ui, state, pal),
                                SettingsPane::About => show_about_pane(ui, pal),
                            }
                        });
                });
        });
}

fn form_card(ui: &mut Ui, header: &str, pal: &Palette, body: impl FnOnce(&mut Ui)) {
    components::form_header(ui, header, pal);
    ui.add_space(4.0);
    egui::Frame::NONE
        .fill(pal.surface_sunken)
        .corner_radius(egui::CornerRadius::same(radius::CARD as u8))
        .stroke(Stroke::new(0.5, pal.hairline))
        .inner_margin(egui::Margin::same(14))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 10.0;
            body(ui);
        });
}

fn toggle_row(
    ui: &mut Ui,
    title: &str,
    sub: Option<&str>,
    value: &mut bool,
    pal: &Palette,
) -> bool {
    let before = *value;
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.label(RichText::new(title).font(t::body()).color(pal.ink));
            if let Some(s) = sub {
                ui.label(RichText::new(s).font(t::callout()).color(pal.ink2));
            }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            components::canopy_switch(ui, value, pal);
        });
    });
    *value != before
}

fn show_behaviour_section(ui: &mut Ui, state: &mut AppState, pal: &Palette) {
    form_card(ui, "Behaviour", pal, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Input mode").font(t::body()).color(pal.ink));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let mut mode = state.settings.mode;
                if components::mode_segments(
                    ui,
                    &mut mode,
                    state.settings.drive_consent,
                    320.0,
                    pal,
                ) {
                    state.set_mode(mode);
                }
            });
        });

        components::divider(ui, pal);

        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.horizontal(|ui| {
                ui.label(RichText::new("Speed").font(t::body()).color(pal.ink));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new("Fast").font(t::callout()).color(pal.ink2));
                    let resp = ui.add_sized(
                        vec2(150.0, 18.0),
                        egui::Slider::new(&mut state.settings.speed, 0.0..=1.0)
                            .step_by(0.5)
                            .show_value(false),
                    );
                    if resp.changed() {
                        state.save_settings();
                    }
                    ui.label(RichText::new("Careful").font(t::callout()).color(pal.ink2));
                });
            });
            ui.label(
                RichText::new("Careful waits for the screen to settle after every step.")
                    .font(t::callout())
                    .color(pal.ink2),
            );
        });

        components::divider(ui, pal);

        let mut show_buddy = state.settings.show_buddy;
        if toggle_row(ui, "Show the buddy", None, &mut show_buddy, pal) {
            state.set_show_buddy(show_buddy);
        }

        components::divider(ui, pal);

        let mut follow = state.settings.follow_cursor;
        if toggle_row(ui, "Follow my cursor when idle", None, &mut follow, pal) {
            state.set_follow_cursor(follow);
        }
    });
}

fn show_safety_section(ui: &mut Ui, state: &mut AppState, pal: &Palette) {
    form_card(ui, "Safety", pal, |ui| {
        let mut confirm = state.settings.confirm_risky;
        if toggle_row(
            ui,
            "Ask before sending, deleting, paying or entering a password",
            Some("Everything else runs without asking. Off: Freefall never asks."),
            &mut confirm,
            pal,
        ) {
            state.settings.confirm_risky = confirm;
            state.capture_changed();
        }

        components::divider(ui, pal);

        ui.horizontal(|ui| {
            ui.label(RichText::new("Countdown").font(t::body()).color(pal.ink));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if components::secondary_button(ui, "+", state.settings.countdown < 10, pal)
                    .clicked()
                    && state.settings.countdown < 10
                {
                    state.settings.countdown += 1;
                    state.save_settings();
                }
                if components::secondary_button(ui, "−", state.settings.countdown > 1, pal)
                    .clicked()
                    && state.settings.countdown > 1
                {
                    state.settings.countdown -= 1;
                    state.save_settings();
                }
                ui.add_space(6.0);
                ui.label(
                    RichText::new(format!("{} s", state.settings.countdown))
                        .font(t::mono())
                        .color(pal.ink2),
                );
            });
        });

        components::divider(ui, pal);

        let mut drive = state.settings.drive_consent;
        if toggle_row(
            ui,
            "Allow Drive mode",
            Some("Drive uses your real mouse and keyboard. Press Esc twice to stop."),
            &mut drive,
            pal,
        ) {
            state.set_drive_consent(drive);
        }

        components::divider(ui, pal);

        ui.horizontal(|ui| {
            ui.label(RichText::new("Stop").font(t::body()).color(pal.ink));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new("Esc twice, always on")
                        .font(t::body())
                        .color(pal.ink2),
                );
            });
        });

        components::divider(ui, pal);

        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Pointer tolerance")
                        .font(t::body())
                        .color(pal.ink),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let mut tol = state.settings.pointer_tolerance;
                    for &cand in PointerTolerance::ALL.iter().rev() {
                        let sel = tol == cand;
                        if ui.selectable_label(sel, cand.title()).clicked() && !sel {
                            tol = cand;
                        }
                    }
                    if tol != state.settings.pointer_tolerance {
                        state.set_pointer_tolerance(tol);
                    }
                });
            });
            ui.label(
                RichText::new(format!(
                    "{} Used in Drive and Dry-run.",
                    state.settings.pointer_tolerance.note()
                ))
                .font(t::callout())
                .color(pal.ink2),
            );
        });
    });
}

fn show_brain_section(
    ui: &mut Ui,
    ui_state: &mut SettingsUiState,
    state: &mut AppState,
    pal: &Palette,
) {
    form_card(ui, "Brain", pal, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Brain").font(t::body()).color(pal.ink));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if matches!(state.status, ConnectionStatus::Unreachable(_))
                    && components::secondary_button(ui, "Retry", true, pal).clicked()
                {
                    state.connect();
                }
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut state.settings.brain_url)
                        .font(t::mono())
                        .desired_width(230.0),
                );
                if resp.changed() {
                    state.save_settings();
                }
                let (dot_c, word) = match &state.status {
                    ConnectionStatus::Connected => (pal.landed, "Connected"),
                    ConnectionStatus::Connecting => (pal.hold, "Connecting"),
                    ConnectionStatus::Unreachable(_) => (pal.cutaway, "Not reachable"),
                    ConnectionStatus::Off => (pal.ink3, "Not connected"),
                };
                ui.label(RichText::new(word).font(t::caption()).color(pal.ink2));
                components::status_dot(ui, dot_c, 6.0);
            });
        });

        if let Some(note) = &state.brain_note {
            ui.label(RichText::new(note).font(t::callout()).color(pal.ink2));
        }

        components::divider(ui, pal);

        let mut auto_start = state.settings.auto_start_brain;
        if toggle_row(
            ui,
            "Start the brain automatically",
            Some("When nothing answers at a local brain URL, Freefall starts one with your model and keys."),
            &mut auto_start,
            pal,
        ) {
            state.settings.auto_start_brain = auto_start;
            state.save_settings();
        }

        components::divider(ui, pal);

        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Provider and model")
                    .font(t::body())
                    .color(pal.ink),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let model_resp = ui.add(
                    egui::TextEdit::singleline(&mut state.settings.model)
                        .font(t::mono())
                        .desired_width(150.0),
                );
                if model_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    state.brain_settings_changed();
                } else if model_resp.changed() {
                    state.save_settings();
                }

                let cur = provider_named(&state.settings.provider);
                egui::ComboBox::from_id_salt("settings_provider_combo")
                    .width(110.0)
                    .selected_text(cur.name)
                    .show_ui(ui, |ui| {
                        for p in &PROVIDERS {
                            if ui.selectable_label(p.name == cur.name, p.name).clicked() {
                                state.settings.provider = p.name.to_string();
                                state.settings.model = p.default_model.to_string();
                                if let Some(acc) = p.key_account {
                                    ui_state.selected_key_account = acc.to_string();
                                    ui_state.key_draft.reset();
                                }
                                state.brain_settings_changed();
                            }
                        }
                    });
            });
        });

        if is_custom_provider(&state.settings.provider) {
            components::divider(ui, pal);

            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Base URL")
                        .font(t::body())
                        .color(pal.ink),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let trimmed = state.settings.custom_base_url.trim();
                    let can_apply = is_valid_custom_base_url(trimmed);
                    if components::secondary_button(ui, "Apply", can_apply, pal).clicked() {
                        state.brain_settings_changed();
                    }
                    let url_resp = ui.add(
                        egui::TextEdit::singleline(&mut state.settings.custom_base_url)
                            .font(t::mono())
                            .hint_text("https://api.example.com/v1")
                            .desired_width(240.0),
                    );
                    if url_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && can_apply {
                        state.brain_settings_changed();
                    } else if url_resp.changed() {
                        state.save_settings();
                    }
                });
            });

            let trimmed = state.settings.custom_base_url.trim();
            if !trimmed.is_empty() && !is_valid_custom_base_url(trimmed) {
                ui.label(
                    RichText::new("Enter a valid http:// or https:// URL without credentials.")
                        .font(t::caption())
                        .color(pal.cutaway),
                );
            } else if is_cleartext_remote_base_url(trimmed) {
                ui.label(
                    RichText::new("Use https:// for remote hosts (plain http:// is allowed for localhost only).")
                        .font(t::caption())
                        .color(pal.hold),
                );
            } else {
                ui.label(
                    RichText::new("OpenAI-compatible /v1/chat/completions endpoint. Save an optional API key below under OPENAI_COMPATIBLE_API_KEY.")
                        .font(t::callout())
                        .color(pal.ink2),
                );
            }
        }
    });
}

fn show_api_keys_section(
    ui: &mut Ui,
    ui_state: &mut SettingsUiState,
    state: &mut AppState,
    pal: &Palette,
) {
    form_card(ui, "API keys", pal, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Key").font(t::body()).color(pal.ink));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                egui::ComboBox::from_id_salt("settings_key_account")
                    .width(245.0)
                    .selected_text(RichText::new(&ui_state.selected_key_account).font(t::mono()))
                    .show_ui(ui, |ui| {
                        for &acc in &API_KEY_ACCOUNTS {
                            let sel = ui_state.selected_key_account == acc;
                            if ui
                                .selectable_label(sel, RichText::new(acc).font(t::mono()))
                                .clicked()
                            {
                                ui_state.selected_key_account = acc.to_string();
                                ui_state.key_draft.reset();
                            }
                        }
                    });
            });
        });

        let account = ui_state.selected_key_account.clone();
        let saved = state.persist && keys::has_key(&account);
        if saved && !ui_state.key_draft.replacing {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Saved in login keyring")
                        .font(t::body())
                        .color(pal.ink),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if components::secondary_button(ui, "Replace", true, pal).clicked() {
                        ui_state.key_draft.begin_replacement();
                    }
                });
            });
        } else {
            let mut do_save = false;
            ui.horizontal(|ui| {
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut ui_state.key_draft.value)
                        .password(true)
                        .hint_text("Paste the key")
                        .desired_width(340.0),
                );
                if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    do_save = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if components::secondary_button(ui, "Save", ui_state.key_draft.can_save(), pal)
                        .clicked()
                    {
                        do_save = true;
                    }
                });
            });
            if do_save
                && ui_state
                    .key_draft
                    .save_with(|v| keys::save_key(&account, v))
            {
                state.brain_settings_changed();
            }
            if ui_state.key_draft.save_failed {
                ui.label(
                    RichText::new("Could not save to keyring. Try again.")
                        .font(t::caption())
                        .color(pal.cutaway),
                );
            }
        }

        ui.label(
            RichText::new(
                "Keys stay in your login keyring (Secret Service). Freefall hands the selected model's key (and the OpenAI key, for voice) only to the brain it starts on this computer, as that process's environment: never over the network, never to files or logs. Saving a key or changing the model restarts that brain. A brain you start yourself, or a remote one, uses its own environment.",
            )
            .font(t::callout())
            .color(pal.ink2),
        );
    });
}

fn show_voice_pane(
    ui: &mut Ui,
    ui_state: &mut SettingsUiState,
    state: &mut AppState,
    pal: &Palette,
) {
    form_card(ui, "Voice", pal, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Microphone").font(t::body()).color(pal.ink));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new("System default")
                        .font(t::body())
                        .color(pal.ink2),
                );
            });
        });
        components::divider(ui, pal);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Format").font(t::body()).color(pal.ink));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new("24 kHz mono, 40 ms chunks")
                        .font(t::mono())
                        .color(pal.ink2),
                );
            });
        });
        ui.label(
            RichText::new(
                "The microphone opens while you hold the talk keys, and stays open while Live is on.",
            )
            .font(t::callout())
            .color(pal.ink2),
        );
        components::divider(ui, pal);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Speech-to-text")
                    .font(t::body())
                    .color(pal.ink),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if components::secondary_button(ui, "Apply", true, pal).clicked() {
                    state.brain_settings_changed();
                }
                let stt_resp = ui.add(
                    egui::TextEdit::singleline(&mut state.settings.stt_provider)
                        .font(t::mono())
                        .hint_text("Auto (OpenAI / Gemini / Custom)")
                        .desired_width(210.0),
                );
                if stt_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    state.brain_settings_changed();
                } else if stt_resp.changed() {
                    state.save_settings();
                }
            });
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new("Presets").font(t::caption()).color(pal.ink3));
            for (label, val) in [
                ("Auto", ""),
                ("OpenAI", DEFAULT_STT_PROVIDER),
                ("Gemini", GEMINI_STT_PROVIDER),
                ("DeepSeek", DEEPSEEK_STT_PROVIDER),
                ("Custom", CUSTOM_STT_PROVIDER),
            ] {
                ui.add_space(4.0);
                if components::link_button(ui, label, pal).clicked() {
                    state.settings.stt_provider = val.to_string();
                    state.brain_settings_changed();
                }
            }
        });

        components::divider(ui, pal);

        ui.horizontal(|ui| {
            ui.label(
                RichText::new("STT Base URL")
                    .font(t::body())
                    .color(pal.ink),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let trimmed = state.settings.stt_base_url.trim();
                let can_apply = trimmed.is_empty() || is_valid_custom_base_url(trimmed);
                if components::secondary_button(ui, "Apply", can_apply, pal).clicked() {
                    state.brain_settings_changed();
                }
                let url_resp = ui.add(
                    egui::TextEdit::singleline(&mut state.settings.stt_base_url)
                        .font(t::mono())
                        .hint_text("Optional override, e.g. https://api.deepseek.com/v1")
                        .desired_width(240.0),
                );
                if url_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && can_apply {
                    state.brain_settings_changed();
                } else if url_resp.changed() {
                    state.save_settings();
                }
            });
        });
        let stt_url_trimmed = state.settings.stt_base_url.trim();
        if !stt_url_trimmed.is_empty() && !is_valid_custom_base_url(stt_url_trimmed) {
            ui.label(
                RichText::new("Enter a valid http:// or https:// URL without credentials.")
                    .font(t::caption())
                    .color(pal.cutaway),
            );
        } else if is_cleartext_remote_base_url(stt_url_trimmed) {
            ui.label(
                RichText::new("Use https:// for remote hosts (plain http:// is allowed for localhost only).")
                    .font(t::caption())
                    .color(pal.hold),
            );
        }

        components::divider(ui, pal);

        let stt_key_saved = state.persist && keys::has_key("STT_API_KEY");
        if stt_key_saved && !ui_state.stt_key_draft.replacing {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("STT API key")
                        .font(t::body())
                        .color(pal.ink),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if components::secondary_button(ui, "Clear", true, pal).clicked() {
                        let _ = keys::delete_key("STT_API_KEY");
                        ui_state.stt_key_draft.reset();
                        state.brain_settings_changed();
                    }
                    ui.add_space(4.0);
                    if components::secondary_button(ui, "Replace", true, pal).clicked() {
                        ui_state.stt_key_draft.begin_replacement();
                    }
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new("Saved in keyring")
                            .font(t::callout())
                            .color(pal.ink2),
                    );
                });
            });
        } else {
            let mut do_save = false;
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("STT API key")
                        .font(t::body())
                        .color(pal.ink),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if components::secondary_button(
                        ui,
                        "Save",
                        ui_state.stt_key_draft.can_save(),
                        pal,
                    )
                    .clicked()
                    {
                        do_save = true;
                    }
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut ui_state.stt_key_draft.value)
                            .password(true)
                            .hint_text("Optional override (uses provider key if blank)")
                            .desired_width(240.0),
                    );
                    if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        do_save = true;
                    }
                });
            });
            if do_save
                && ui_state
                    .stt_key_draft
                    .save_with(|v| keys::save_key("STT_API_KEY", v))
            {
                state.brain_settings_changed();
            }
            if ui_state.stt_key_draft.save_failed {
                ui.label(
                    RichText::new("Could not save STT_API_KEY to keyring. Try again.")
                        .font(t::caption())
                        .color(pal.cutaway),
                );
            }
        }

        ui.label(
            RichText::new(
                "Auto picks DeepSeek/Gemini if active, else OpenAI -> DeepSeek -> Gemini -> Custom. Leave Base URL & API key blank to reuse your provider's settings.",
            )
            .font(t::callout())
            .color(pal.ink2),
        );
    });

    form_card(ui, "Spoken replies", pal, |ui| {
        let mut voice_on = state.settings.voice_on;
        if toggle_row(ui, "Speak replies", None, &mut voice_on, pal) {
            state.settings.voice_on = voice_on;
            state.speech_changed();
        }
        components::divider(ui, pal);

        ui.add_enabled_ui(state.settings.voice_on, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Voice engine").font(t::body()).color(pal.ink));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    egui::ComboBox::from_id_salt("settings_voice_engine")
                        .width(170.0)
                        .selected_text(state.settings.voice_engine.title())
                        .show_ui(ui, |ui| {
                            for eng in [VoiceEngine::System, VoiceEngine::OpenAi] {
                                if ui
                                    .selectable_label(state.settings.voice_engine == eng, eng.title())
                                    .clicked()
                                {
                                    state.settings.voice_engine = eng;
                                    state.settings.voice_name.clear();
                                    state.speech_changed();
                                }
                            }
                        });
                });
            });

            components::divider(ui, pal);

            ui.horizontal(|ui| {
                ui.label(RichText::new("Voice").font(t::body()).color(pal.ink));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let cur_label = if state.settings.voice_name.is_empty() {
                        "Default".to_string()
                    } else {
                        state.settings.voice_name.clone()
                    };
                    egui::ComboBox::from_id_salt("settings_voice_name")
                        .width(170.0)
                        .selected_text(cur_label)
                        .show_ui(ui, |ui| {
                            if ui
                                .selectable_label(state.settings.voice_name.is_empty(), "Default")
                                .clicked()
                            {
                                state.settings.voice_name.clear();
                                state.speech_changed();
                            }
                            if state.settings.voice_engine == VoiceEngine::System {
                                let voices = state.system_voices.clone();
                                for v in voices {
                                    let sel = state.settings.voice_name == v;
                                    if ui.selectable_label(sel, &v).clicked() {
                                        state.settings.voice_name = v;
                                        state.speech_changed();
                                    }
                                }
                            } else {
                                for v in OPENAI_VOICES {
                                    let cap = capitalize(v);
                                    let sel = state.settings.voice_name.eq_ignore_ascii_case(v);
                                    if ui.selectable_label(sel, &cap).clicked() {
                                        state.settings.voice_name = cap;
                                        state.speech_changed();
                                    }
                                }
                            }
                        });
                });
            });

            components::divider(ui, pal);

            ui.horizontal(|ui| {
                ui.label(RichText::new("Rate").font(t::body()).color(pal.ink));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new("Fast").font(t::callout()).color(pal.ink2));
                    let resp = ui.add_sized(
                        vec2(150.0, 18.0),
                        egui::Slider::new(&mut state.settings.voice_rate, 0.0..=1.0)
                            .show_value(false),
                    );
                    if resp.changed() {
                        state.speech_changed();
                    }
                    ui.label(RichText::new("Slow").font(t::callout()).color(pal.ink2));
                });
            });
        });

        let footer = match state.settings.voice_engine {
            VoiceEngine::System => {
                "Spoken on this computer: no key, nothing leaves your computer. The talk keys or Esc stop it at once."
            }
            VoiceEngine::OpenAi if state.has_openai_key() => {
                "Each reply's text goes to OpenAI with your OpenAI key and plays as it streams. The talk keys or Esc stop it at once."
            }
            VoiceEngine::OpenAi => {
                "Needs an OpenAI key (Settings > Models). Until then replies are spoken on this computer."
            }
        };
        ui.label(RichText::new(footer).font(t::callout()).color(pal.ink2));
    });
}

fn show_shortcuts_pane(ui: &mut Ui, pal: &Palette) {
    form_card(ui, "Keys", pal, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Push to talk").font(t::body()).color(pal.ink));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                components::keycap(ui, "^Space", false, pal);
            });
        });
        components::divider(ui, pal);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Stop everything")
                    .font(t::body())
                    .color(pal.ink),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                components::keycap(ui, "Esc Esc", false, pal);
            });
        });
        components::divider(ui, pal);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Confirm / cancel")
                    .font(t::body())
                    .color(pal.ink),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                components::keycap(ui, "Esc", false, pal);
                ui.add_space(4.0);
                components::keycap(ui, "Return", false, pal);
            });
        });
    });
}

fn show_privacy_pane(ui: &mut Ui, state: &mut AppState, pal: &Palette) {
    form_card(ui, "What leaves your computer", pal, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Share").font(t::body()).color(pal.ink));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let cur = match state.settings.capture_mode {
                    CaptureMode::Screen => "Whole screen",
                    CaptureMode::App => "Private mode: one app",
                };
                egui::ComboBox::from_id_salt("privacy_capture_mode")
                    .width(200.0)
                    .selected_text(cur)
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_label(
                                state.settings.capture_mode == CaptureMode::Screen,
                                "Whole screen",
                            )
                            .clicked()
                        {
                            state.settings.capture_mode = CaptureMode::Screen;
                            state.capture_changed();
                        }
                        if ui
                            .selectable_label(
                                state.settings.capture_mode == CaptureMode::App,
                                "Private mode: one app",
                            )
                            .clicked()
                        {
                            state.settings.capture_mode = CaptureMode::App;
                            state.capture_changed();
                        }
                    });
            });
        });

        if state.settings.capture_mode == CaptureMode::App {
            ui.horizontal(|ui| {
                ui.label(RichText::new("App to share").font(t::body()).color(pal.ink));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let choices = state.app_choices();
                    let label = if state.settings.private_app.trim().is_empty() {
                        "Pick an app".to_string()
                    } else {
                        state.settings.private_app.clone()
                    };
                    egui::ComboBox::from_id_salt("privacy_private_app")
                        .width(200.0)
                        .selected_text(label)
                        .show_ui(ui, |ui| {
                            if ui
                                .selectable_label(state.settings.private_app.is_empty(), "Pick an app")
                                .clicked()
                            {
                                state.settings.private_app.clear();
                                state.capture_changed();
                            }
                            for app in &choices {
                                if ui
                                    .selectable_label(state.settings.private_app == *app, app)
                                    .clicked()
                                {
                                    state.settings.private_app = app.clone();
                                    state.capture_changed();
                                }
                            }
                        });
                });
            });
        }

        ui.label(
            RichText::new(format!("{}.", state.sending_text()))
                .font(t::callout())
                .color(pal.ink2),
        );
        let desc = match state.settings.capture_mode {
            CaptureMode::Screen => {
                "Every window on the display you are using streams to the model while Freefall runs, plus your voice and the text of the app you are using."
            }
            CaptureMode::App => {
                "Only that app's windows are sent; everything else is blacked out, and Freefall reads and acts in that app only."
            }
        };
        ui.label(RichText::new(desc).font(t::callout()).color(pal.ink2));
    });

    form_card(ui, "What the model sees", pal, |ui| {
        let mut see = state.settings.let_model_see_freefall;
        if toggle_row(
            ui,
            "Let the model see Freefall",
            Some("Off: the buddy, pills and popover are hidden from screen capture."),
            &mut see,
            pal,
        ) {
            state.settings.let_model_see_freefall = see;
            state.save_settings();
        }
    });

    form_card(ui, "Permissions", pal, |ui| {
        let rows = [
            ("Screen Recording", PermissionPane::Screen),
            ("Accessibility", PermissionPane::Accessibility),
            ("Microphone", PermissionPane::Microphone),
        ];
        for (i, (label, pane)) in rows.into_iter().enumerate() {
            if i > 0 {
                components::divider(ui, pal);
            }
            let granted = state.permissions.is_granted(pane);
            ui.horizontal(|ui| {
                let (ic, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                if granted {
                    components::paint_check_circle(ui.painter(), ic.center(), 12.0, pal.landed);
                } else {
                    ui.painter()
                        .circle_stroke(ic.center(), 5.5, Stroke::new(1.2, pal.ink3));
                }
                ui.add_space(6.0);
                ui.label(RichText::new(label).font(t::body()).color(pal.ink));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if components::secondary_button(ui, "Open", true, pal).clicked() {
                        open_permission_settings(pane);
                    }
                });
            });
        }
    });
}

fn show_about_pane(ui: &mut Ui, pal: &Palette) {
    ui.add_space(8.0);
    components::drop_mark(ui, 36.0, pal);
    ui.add_space(10.0);
    ui.label(RichText::new("Freefall").font(t::title()).color(pal.ink));
    ui.add_space(4.0);
    ui.label(
        RichText::new(format!("Version {APP_VERSION}. Open source, model-agnostic."))
            .font(t::callout())
            .color(pal.ink2),
    );
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        None => String::new(),
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
    }
}

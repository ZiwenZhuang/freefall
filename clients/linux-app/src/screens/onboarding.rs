//! 7-step Onboarding window (port of `A/OnboardingView.swift`, spec §2.2, 540×470).

use crate::components;
use crate::keys::{self, KeyDraft};
use crate::model::buddy::BuddyState;
use crate::model::providers::{
    PROVIDERS, is_cleartext_remote_base_url, is_custom_provider, is_valid_custom_base_url,
    provider_named,
};
use crate::overlay::paint::paint_buddy;
use crate::permissions::{PermissionAdvance, PermissionPane, open_permission_settings};
use crate::screens::share::show_share_consent;
use crate::shapes;
use crate::state::{AppState, ConnectionStatus, DemoState};
use crate::theme::{self, Palette, Weight, op, sans, t};
use eframe::egui::{self, Align2, Color32, Painter, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnboardingPage {
    Microphone,
    Screen,
    Accessibility,
    Model,
    Share,
    TryIt,
    SayHi,
}

impl OnboardingPage {
    pub const ALL: [OnboardingPage; 7] = [
        Self::Microphone,
        Self::Screen,
        Self::Accessibility,
        Self::Model,
        Self::Share,
        Self::TryIt,
        Self::SayHi,
    ];

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|&p| p == self).unwrap_or(0)
    }

    pub fn next(self) -> Option<Self> {
        Self::ALL.get(self.index() + 1).copied()
    }

    pub fn permission_pane(self) -> Option<PermissionPane> {
        match self {
            Self::Microphone => Some(PermissionPane::Microphone),
            Self::Screen => Some(PermissionPane::Screen),
            Self::Accessibility => Some(PermissionPane::Accessibility),
            _ => None,
        }
    }

    pub fn art_height(self) -> f32 {
        match self {
            Self::SayHi => 232.0,
            Self::Model => 160.0,
            Self::Share => 120.0,
            _ => 200.0,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Microphone => "Let Freefall hear you",
            Self::Screen => "Let Freefall see your screen",
            Self::Accessibility => "Let Freefall use your apps",
            Self::Model => "Pick a model",
            Self::Share => "What Freefall sends",
            Self::TryIt => "Try a dry run",
            Self::SayHi => "Say hi",
        }
    }

    pub fn body(self) -> &'static str {
        match self {
            Self::Microphone => {
                "Freefall hears you while you hold the talk keys, and all the time in Live mode. Your voice goes to the model you pick."
            }
            Self::Screen => {
                "While it is running, Freefall streams your whole screen to the model you pick, so it can see what you see and where to click."
            }
            Self::Accessibility => {
                "Accessibility lets Freefall press buttons and type for you, and stop the moment you touch the mouse or keyboard."
            }
            Self::Model => {
                "Any provider works. Your key goes to the login keyring (Secret Service) and is handed only to the brain Freefall starts on this computer."
            }
            Self::Share => "",
            Self::TryIt => {
                "Freefall looks at your screen and plans its steps. Dry run: it draws where it would act and clicks nothing."
            }
            Self::SayHi => "Hold ^Space and say hello. Let go when you are done.",
        }
    }

    pub fn waiting_text(self) -> &'static str {
        match self {
            Self::Microphone => "Waiting for Microphone",
            Self::Screen => "Waiting for Screen Recording",
            Self::Accessibility => "Waiting for Accessibility",
            _ => "",
        }
    }
}

#[derive(Clone, Debug)]
pub struct OnboardingUiState {
    pub page: OnboardingPage,
    pub key_draft: KeyDraft,
    pub replied: bool,
    pub perm_advance: PermissionAdvance,
}

impl Default for OnboardingUiState {
    fn default() -> Self {
        Self {
            page: OnboardingPage::Microphone,
            key_draft: KeyDraft::default(),
            replied: false,
            perm_advance: PermissionAdvance::default(),
        }
    }
}

/// Render Onboarding (540×470). Returns `true` when finished.
pub fn show_onboarding(
    ui: &mut Ui,
    ui_state: &mut OnboardingUiState,
    state: &mut AppState,
    pal: &Palette,
) -> bool {
    let mut finished = false;

    // Permission auto-advance (600 ms after granted).
    if let Some(pane) = ui_state.page.permission_pane() {
        let granted = state.permissions.is_granted(pane);
        if ui_state
            .perm_advance
            .update(Some(pane), granted, state.now_mono)
            && let Some(next) = ui_state.page.next()
        {
            ui_state.page = next;
        }
    } else {
        ui_state.perm_advance.update(None, false, state.now_mono);
    }

    let full = ui.max_rect();
    ui.painter().rect_filled(full, 0.0, pal.surface);

    ui.spacing_mut().item_spacing.y = 0.0;

    // 1. Top Art band (always light palette, Altitude gradient).
    let art_h = ui_state.page.art_height();
    let (art_rect, _) = ui.allocate_exact_size(vec2(full.width(), art_h), Sense::hover());
    paint_art_band(
        &ui.painter().with_clip_rect(art_rect),
        art_rect,
        ui_state.page,
        &state.settings.provider,
        ui_state.replied,
        state.now_mono,
    );

    // 2. Content area (padding h32 t18 b22).
    egui::Frame::NONE
        .inner_margin(egui::Margin {
            left: 32,
            right: 32,
            top: 18,
            bottom: 22,
        })
        .show(ui, |ui| {
            let idx = ui_state.page.index();
            // Progress capsules (7 capsules 16×3 spacing 4 + "Step N of 7")
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                for i in 0..7 {
                    let (cap_rect, _) = ui.allocate_exact_size(vec2(16.0, 3.0), Sense::hover());
                    let col = if i == idx {
                        pal.canopy
                    } else if i < idx {
                        op(pal.canopy, 0.50)
                    } else {
                        pal.hairline_strong
                    };
                    shapes::rrect(ui.painter(), cap_rect, 1.5, col, Stroke::NONE);
                }
                ui.add_space(6.0);
                ui.label(
                    RichText::new(format!("Step {} of 7", idx + 1))
                        .font(t::caption())
                        .color(pal.ink3),
                );
            });

            ui.add_space(14.0);
            ui.label(
                RichText::new(ui_state.page.title())
                    .font(t::display())
                    .color(pal.ink),
            );
            ui.add_space(8.0);

            let body = ui_state.page.body();
            if !body.is_empty() {
                ui.label(RichText::new(body).font(t::body()).color(pal.ink2));
                ui.add_space(if ui_state.page == OnboardingPage::Model {
                    12.0
                } else {
                    18.0
                });
            }

            // Page-specific content
            match ui_state.page {
                OnboardingPage::Microphone
                | OnboardingPage::Screen
                | OnboardingPage::Accessibility => {
                    let pane = ui_state.page.permission_pane().unwrap();
                    let granted = state.permissions.is_granted(pane);
                    ui.horizontal(|ui| {
                        let btn_label = match pane {
                            PermissionPane::Accessibility => "Enable Accessibility",
                            PermissionPane::Microphone => "Open Sound Settings",
                            PermissionPane::Screen => "Open Display Settings",
                        };
                        if granted {
                            if components::primary_button(ui, "Continue", true, pal).clicked()
                                && let Some(next) = ui_state.page.next()
                            {
                                ui_state.page = next;
                            }
                            ui.add_space(8.0);
                            if components::secondary_button(ui, btn_label, true, pal).clicked() {
                                open_permission_settings(pane);
                            }
                        } else {
                            if components::primary_button(ui, btn_label, true, pal).clicked() {
                                open_permission_settings(pane);
                            }
                            ui.add_space(8.0);
                            if components::secondary_button(ui, "Not now", true, pal).clicked()
                                && let Some(next) = ui_state.page.next()
                            {
                                ui_state.page = next;
                            }
                        }
                    });
                    ui.add_space(14.0);
                    ui.horizontal(|ui| {
                        let (ic, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                        if granted {
                            components::paint_check_circle(
                                ui.painter(),
                                ic.center(),
                                12.0,
                                pal.landed,
                            );
                            ui.add_space(4.0);
                            ui.label(RichText::new("Done").font(t::callout()).color(pal.ink2));
                        } else {
                            components::paint_spinner(
                                ui.painter(),
                                ic.center(),
                                12.0,
                                pal.ink2,
                                state.now_mono,
                            );
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(ui_state.page.waiting_text())
                                    .font(t::callout())
                                    .color(pal.ink2),
                            );
                        }
                    });
                }

                OnboardingPage::Model => {
                    show_model_page(ui, ui_state, state, pal);
                }

                OnboardingPage::Share => {
                    if show_share_consent(ui, state, pal)
                        && let Some(next) = ui_state.page.next()
                    {
                        ui_state.page = next;
                    }
                }

                OnboardingPage::TryIt => {
                    show_try_page(ui, ui_state, state, pal);
                }

                OnboardingPage::SayHi => {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        components::tall_keycap(
                            ui,
                            Some("control"),
                            "^",
                            50.0,
                            34.0,
                            false,
                            state.listening,
                            pal,
                        );
                        ui.label(RichText::new("+").font(t::body()).color(pal.ink3));
                        components::tall_keycap(
                            ui,
                            None,
                            "space",
                            96.0,
                            34.0,
                            true,
                            state.listening,
                            pal,
                        );
                        ui.add_space(6.0);
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new("Your talk shortcut")
                                    .font(t::label())
                                    .color(pal.ink),
                            );
                            ui.label(
                                RichText::new("Works in any app. Also shown in the tray menu and Settings > Shortcuts.")
                                    .font(t::caption())
                                    .color(pal.ink2),
                            );
                        });
                    });
                    ui.add_space(16.0);
                    ui.horizontal(|ui| {
                        if components::primary_button(ui, "Start using Freefall", true, pal)
                            .clicked()
                        {
                            state.settings.onboarded = true;
                            state.save_settings();
                            finished = true;
                        }
                        ui.add_space(10.0);
                        if components::link_button(ui, "Skip for now", pal).clicked() {
                            state.settings.onboarded = true;
                            state.save_settings();
                            finished = true;
                        }
                    });
                }
            }
        });

    finished
}

fn show_model_page(
    ui: &mut Ui,
    ui_state: &mut OnboardingUiState,
    state: &mut AppState,
    pal: &Palette,
) {
    let prov = provider_named(&state.settings.provider);

    // Row 1: Provider picker (130) + Model TextEdit (mono)
    ui.horizontal(|ui| {
        egui::ComboBox::from_id_salt("onboarding_provider_combo")
            .width(130.0)
            .selected_text(prov.name)
            .show_ui(ui, |ui| {
                for p in &PROVIDERS {
                    let sel = p.name == prov.name;
                    if ui.selectable_label(sel, p.name).clicked() {
                        state.settings.provider = p.name.to_string();
                        state.settings.model = p.default_model.to_string();
                        ui_state.key_draft.reset();
                        state.save_settings();
                    }
                }
            });
        ui.add_space(8.0);
        let resp = ui.add(
            egui::TextEdit::singleline(&mut state.settings.model)
                .font(t::mono())
                .hint_text("Model")
                .desired_width(260.0),
        );
        if resp.changed() {
            state.save_settings();
        }
    });
    let is_custom = is_custom_provider(&state.settings.provider);
    ui.add_space(if is_custom { 6.0 } else { 8.0 });

    // Base URL row for Custom (OpenAI-compatible) provider
    if is_custom {
        ui.horizontal(|ui| {
            let resp = ui.add(
                egui::TextEdit::singleline(&mut state.settings.custom_base_url)
                    .font(t::mono())
                    .hint_text("Base URL, e.g. https://api.example.com/v1")
                    .desired_width(398.0),
            );
            if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                state.brain_settings_changed();
            } else if resp.changed() {
                state.save_settings();
            }
        });
        let trimmed = state.settings.custom_base_url.trim();
        if !trimmed.is_empty() && !is_valid_custom_base_url(trimmed) {
            ui.add_space(2.0);
            ui.label(
                RichText::new("Enter a valid http:// or https:// URL without credentials.")
                    .font(t::caption())
                    .color(pal.cutaway),
            );
        } else if is_cleartext_remote_base_url(trimmed) {
            ui.add_space(2.0);
            ui.label(
                RichText::new("Use https:// for remote hosts (plain http:// is localhost only).")
                    .font(t::caption())
                    .color(pal.hold),
            );
        }
        ui.add_space(6.0);
    }

    // Key row (if provider needs a key account)
    if let Some(account) = prov.key_account {
        let saved = state.persist && keys::has_key(account);
        if saved && !ui_state.key_draft.replacing {
            ui.horizontal(|ui| {
                let (ic, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                components::paint_check_circle(ui.painter(), ic.center(), 12.0, pal.landed);
                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!("{account} saved in keyring"))
                        .font(t::callout())
                        .color(pal.ink2),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if components::link_button(ui, "Replace", pal).clicked() {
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
                        .hint_text(format!("Paste your {} key", prov.name))
                        .desired_width(310.0),
                );
                if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    do_save = true;
                }
                ui.add_space(8.0);
                if components::secondary_button(ui, "Save", ui_state.key_draft.can_save(), pal)
                    .clicked()
                {
                    do_save = true;
                }
            });
            if do_save
                && ui_state
                    .key_draft
                    .save_with(|v| keys::save_key(account, v))
            {
                state.brain_settings_changed();
            }
            if ui_state.key_draft.save_failed {
                ui.add_space(4.0);
                ui.label(
                    RichText::new("Could not save to keyring. Try again.")
                        .font(t::caption())
                        .color(pal.cutaway),
                );
            }
        }
        ui.add_space(6.0);
    }

    ui.label(
        RichText::new(prov.key_hint)
            .font(t::caption())
            .color(pal.ink3),
    );
    ui.add_space(12.0);

    let has_key = state.has_provider_key();
    ui.horizontal(|ui| {
        if components::primary_button(ui, "Continue", true, pal).clicked()
            && let Some(next) = ui_state.page.next()
        {
            ui_state.page = next;
        }
        if !has_key {
            ui.add_space(10.0);
            if components::link_button(ui, "Use the Demo model", pal).clicked() {
                state.settings.provider = "Demo".into();
                state.settings.model = "demo".into();
                ui_state.key_draft.reset();
                state.save_settings();
            }
        }
    });
}

fn show_try_page(
    ui: &mut Ui,
    ui_state: &mut OnboardingUiState,
    state: &mut AppState,
    pal: &Palette,
) {
    let has_key = state.has_provider_key();
    let running = matches!(state.demo, DemoState::Running);

    // Status row (min height 34, pad b12)
    ui.horizontal(|ui| {
        ui.set_min_height(34.0);
        let (ic, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
        match &state.demo {
            DemoState::Idle => {
                ui.painter().circle_stroke(
                    ic.center(),
                    5.0,
                    Stroke::new(1.4, pal.ink3),
                );
                ui.add_space(4.0);
                let msg = if has_key {
                    format!("Model: {}", state.provider_spec())
                } else {
                    "No key yet? Instant commands like “scroll down” and “next tab” need no model."
                        .to_string()
                };
                ui.label(RichText::new(msg).font(t::callout()).color(pal.ink2));
            }
            DemoState::Running => {
                components::paint_spinner(ui.painter(), ic.center(), 12.0, pal.ink2, state.now_mono);
                ui.add_space(4.0);
                let msg = state.brain_note.clone().unwrap_or_else(|| {
                    if state.status == ConnectionStatus::Connected {
                        "Planning on your screen".to_string()
                    } else {
                        "Connecting".to_string()
                    }
                });
                ui.label(RichText::new(msg).font(t::callout()).color(pal.ink2));
            }
            DemoState::Done { planned, said } => {
                components::paint_check_circle(ui.painter(), ic.center(), 12.0, pal.landed);
                ui.add_space(4.0);
                let msg = if state.demo_instant {
                    "“scroll down” ran instantly: no model, no key, no network. Dry run, so nothing moved. Try “next tab” or “zoom in” any time.".to_string()
                } else {
                    let s = if *planned == 1 { "" } else { "s" };
                    if said.trim().is_empty() {
                        format!("Planned {planned} step{s}. Nothing was clicked or typed.")
                    } else {
                        format!(
                            "“{said}”\nPlanned {planned} step{s}. Nothing was clicked or typed."
                        )
                    }
                };
                ui.label(RichText::new(msg).font(t::callout()).color(pal.ink2));
            }
            DemoState::Failed(why) => {
                components::paint_warning_icon(ui.painter(), ic.center(), 12.0, pal.cutaway);
                ui.add_space(4.0);
                ui.label(RichText::new(why).font(t::callout()).color(pal.ink2));
            }
        }
    });
    ui.add_space(12.0);

    // Action buttons
    ui.horizontal(|ui| {
        if matches!(state.demo, DemoState::Done { .. }) {
            if components::primary_button(ui, "Continue", true, pal).clicked()
                && let Some(next) = ui_state.page.next()
            {
                ui_state.page = next;
            }
            ui.add_space(8.0);
            if components::secondary_button(ui, "Run again", true, pal).clicked() {
                if state.demo_instant {
                    state.run_instant_demo();
                } else {
                    state.run_demo();
                }
            }
        } else if !has_key {
            if components::primary_button(ui, "Try “scroll down”", !running, pal).clicked() {
                state.run_instant_demo();
            }
            ui.add_space(8.0);
            if components::secondary_button(ui, "Run a dry run", !running, pal).clicked() {
                state.run_demo();
            }
            ui.add_space(10.0);
            if components::link_button(ui, "Skip", pal).clicked()
                && let Some(next) = ui_state.page.next()
            {
                ui_state.page = next;
            }
        } else {
            if components::primary_button(ui, "Run a dry run", !running, pal).clicked() {
                state.run_demo();
            }
            ui.add_space(8.0);
            if components::secondary_button(ui, "Try “scroll down”", !running, pal).clicked() {
                state.run_instant_demo();
            }
            ui.add_space(10.0);
            if components::link_button(ui, "Skip", pal).clicked()
                && let Some(next) = ui_state.page.next()
            {
                ui_state.page = next;
            }
        }
    });
}

/// Paint the Altitude-gradient top art band (always light palette, spec §2.2 Art).
fn paint_art_band(
    painter: &Painter,
    rect: Rect,
    page: OnboardingPage,
    selected_provider: &str,
    replied: bool,
    time: f64,
) {
    let light = Palette::light();
    shapes::vgradient_rect(painter, rect, &theme::ALTITUDE);
    let c = rect.center();

    match page {
        OnboardingPage::Microphone => {
            for (d, a) in [(70.0f32, 0.35), (104.0, 0.25), (138.0, 0.15)] {
                painter.circle_stroke(c, d * 0.5, Stroke::new(2.0, op(light.canopy, a)));
            }
            let sz = 28.0 * 2.2;
            let br = Rect::from_center_size(c, vec2(sz, sz));
            paint_buddy(painter, br, BuddyState::Listening, 0.5, time, None, 0.0, 1.0, 0.0, &light);
        }

        OnboardingPage::Screen => {
            let card = Rect::from_center_size(c, vec2(180.0, 110.0));
            shapes::shadow_rect(painter, card, 8.0, op(Color32::BLACK, 0.15), 10.0, 6.0);
            shapes::rrect(painter, card, 8.0, op(Color32::WHITE, 0.85), Stroke::NONE);
            for (i, w) in [120.0f32, 140.0, 90.0, 130.0].into_iter().enumerate() {
                let bar = Rect::from_min_size(
                    pos2(card.left() + 14.0, card.top() + 16.0 + i as f32 * 12.0),
                    vec2(w, 5.0),
                );
                shapes::rrect(painter, bar, 2.5, op(Color32::BLACK, 0.12), Stroke::NONE);
            }
            let brk = Rect::from_center_size(c, vec2(206.0, 136.0));
            components::paint_corner_brackets(painter, brk, 16.0, Stroke::new(2.0, light.canopy));
            let sz = 28.0 * 1.6;
            let br = Rect::from_center_size(c + vec2(94.0, 52.0), vec2(sz, sz));
            paint_buddy(painter, br, BuddyState::Idle, 0.0, time, None, 0.0, 1.0, 0.0, &light);
        }

        OnboardingPage::Accessibility => {
            let btn = Rect::from_center_size(c, vec2(84.0, 30.0));
            shapes::shadow_rect(painter, btn, 8.0, op(Color32::BLACK, 0.12), 6.0, 3.0);
            shapes::rrect(painter, btn, 8.0, Color32::WHITE, Stroke::NONE);
            painter.text(
                btn.center(),
                Align2::CENTER_CENTER,
                "Search",
                sans(13.0, Weight::Semibold),
                op(Color32::BLACK, 0.80),
            );
            painter.circle_stroke(
                c + vec2(34.0, 14.0),
                20.0,
                Stroke::new(2.0, op(light.canopy, 0.60)),
            );
            let sz = 28.0 * 1.6;
            let br = Rect::from_center_size(
                c + vec2(34.0 + 13.0 * 1.6 - 4.0, 14.0 + 13.0 * 1.6 - 4.0),
                vec2(sz, sz),
            );
            paint_buddy(painter, br, BuddyState::Working, 0.0, time, None, 0.0, 1.0, 0.0, &light);
        }

        OnboardingPage::Model => {
            let chips = [
                ("OpenRouter", vec2(-150.0, -24.0)),
                ("OpenAI", vec2(-55.0, 14.0)),
                ("Anthropic", vec2(55.0, -24.0)),
                ("Gemini", vec2(150.0, 14.0)),
                ("Local", vec2(0.0, -56.0)),
            ];
            for (name, off) in chips {
                let sel = selected_provider.eq_ignore_ascii_case(name);
                let g = painter.layout_no_wrap(
                    name.to_string(),
                    sans(12.0, Weight::Semibold),
                    op(Color32::BLACK, 0.75),
                );
                let r = Rect::from_center_size(c + off, vec2(g.size().x + 24.0, 28.0));
                let fill = if sel {
                    Color32::WHITE
                } else {
                    op(Color32::WHITE, 0.70)
                };
                let stroke = if sel {
                    Stroke::new(2.0, light.canopy)
                } else {
                    Stroke::NONE
                };
                shapes::rrect(painter, r, 14.0, fill, stroke);
                painter.galley(
                    pos2(r.center().x - g.size().x * 0.5, r.center().y - g.size().y * 0.5),
                    g,
                    op(Color32::BLACK, 0.75),
                );
            }
            let sz = 28.0 * 1.8;
            let br = Rect::from_center_size(c + vec2(0.0, 50.0), vec2(sz, sz));
            paint_buddy(painter, br, BuddyState::Thinking, 0.0, time, None, 0.0, 1.0, 0.0, &light);
        }

        OnboardingPage::Share => {
            let brk = Rect::from_center_size(c, vec2(220.0, 84.0));
            components::paint_corner_brackets(painter, brk, 16.0, Stroke::new(2.0, light.canopy));
            let sz = 28.0 * 1.5;
            let br = Rect::from_center_size(c + vec2(102.0, 34.0), vec2(sz, sz));
            paint_buddy(painter, br, BuddyState::Idle, 0.0, time, None, 0.0, 1.0, 0.0, &light);
        }

        OnboardingPage::TryIt => {
            let card = Rect::from_center_size(c, vec2(200.0, 120.0));
            shapes::shadow_rect(painter, card, 8.0, op(Color32::BLACK, 0.15), 10.0, 6.0);
            shapes::rrect(painter, card, 8.0, op(Color32::WHITE, 0.85), Stroke::NONE);
            painter.text(
                c + vec2(-54.0, -42.0),
                Align2::CENTER_CENTER,
                "DRY RUN",
                sans(10.0, Weight::Bold),
                light.canopy,
            );
            // Dashed canopy circle 40 at (+40, +10)
            let dc = c + vec2(40.0, 10.0);
            let segs = 24;
            for i in (0..segs).step_by(2) {
                let a0 = 2.0 * std::f32::consts::PI * i as f32 / segs as f32;
                let a1 = 2.0 * std::f32::consts::PI * (i as f32 + 1.1) / segs as f32;
                let arc = shapes::arc_points(dc, 20.0, a0, a1, 4);
                shapes::polyline(painter, arc, 2.0, light.canopy);
            }
            let sz = 28.0 * 1.6;
            let br = Rect::from_center_size(c + vec2(58.0, 28.0), vec2(sz, sz));
            paint_buddy(painter, br, BuddyState::Working, 0.0, time, None, 0.0, 1.0, 0.0, &light);
        }

        OnboardingPage::SayHi => {
            for (d, a) in [(96.0f32, 0.30), (136.0, 0.18)] {
                painter.circle_stroke(c, d * 0.5, Stroke::new(2.0, op(light.canopy, a)));
            }
            let sz = 28.0 * 2.4;
            let br = Rect::from_center_size(c, vec2(sz, sz));
            paint_buddy(painter, br, BuddyState::Listening, 0.4, time, None, 0.0, 1.0, 0.0, &light);
            if replied {
                let g = painter.layout_no_wrap(
                    "Hi. I'm here when you need me.".to_string(),
                    t::bubble(),
                    light.ink,
                );
                let b_rect = Rect::from_center_size(
                    c + vec2(150.0, -6.0),
                    vec2(g.size().x + 24.0, g.size().y + 18.0),
                );
                components::paint_floating_surface(painter, b_rect, b_rect.height() * 0.5, &light);
                painter.galley(
                    pos2(
                        b_rect.center().x - g.size().x * 0.5,
                        b_rect.center().y - g.size().y * 0.5,
                    ),
                    g,
                    light.ink,
                );
            }
        }
    }
}

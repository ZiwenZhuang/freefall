//! `--shot NAME --theme light|dark --out PATH.png` screenshot renderer
//! (port of `A/Shots.swift`, spec §1.6).

use crate::components;
use crate::fonts;
use crate::overlay::sheet::show_buddy_sheet;
use crate::png_io;
use crate::screens::history::{HistoryUiState, show_history};
use crate::screens::onboarding::{OnboardingPage, OnboardingUiState, show_onboarding};
use crate::screens::popover::show_popover;
use crate::screens::settings::{SettingsUiState, show_settings};
use crate::screens::share::show_disclosure;
use crate::state::AppState;
use crate::theme::{self, Palette};
use eframe::egui::{self, Vec2, vec2};
use std::path::PathBuf;

pub fn shot_size(name: &str) -> Result<Vec2, String> {
    match name {
        "popover" => Ok(vec2(360.0, 656.0)),
        "onboarding"
        | "onboarding-model"
        | "onboarding-try"
        | "onboarding-instant"
        | "onboarding-share"
        | "onboarding-sayhi" => Ok(vec2(540.0, 470.0)),
        "settings" => Ok(vec2(700.0, 520.0)),
        "history" => Ok(vec2(780.0, 520.0)),
        "disclosure" => Ok(vec2(480.0, 250.0)),
        "buddy-sheet" => Ok(vec2(1160.0, 210.0)),
        _ => Err(format!(
            "unknown shot '{name}'. Valid: popover onboarding onboarding-model onboarding-try onboarding-instant onboarding-share onboarding-sayhi settings history disclosure"
        )),
    }
}

pub fn run_shot(name: &str, dark: bool, out_path: PathBuf) -> Result<(), String> {
    let size = shot_size(name)?;
    theme::set_dark(dark);
    theme::set_reduce_motion(true);

    let mut onboarding = OnboardingUiState::default();
    match name {
        "onboarding" => onboarding.page = OnboardingPage::Screen,
        "onboarding-model" => onboarding.page = OnboardingPage::Model,
        "onboarding-try" | "onboarding-instant" => onboarding.page = OnboardingPage::TryIt,
        "onboarding-share" => onboarding.page = OnboardingPage::Share,
        "onboarding-sayhi" => {
            onboarding.page = OnboardingPage::SayHi;
            onboarding.replied = true;
        }
        _ => {}
    }

    let state = AppState::sample_for_shot(name);
    let shot_name = name.to_string();

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size(size)
            .with_min_inner_size(size)
            .with_max_inner_size(size)
            .with_resizable(false)
            .with_decorations(false)
            .with_always_on_top()
            .with_title(format!("Freefall shot: {name}")),
        ..Default::default()
    };

    let saved_ok = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let saved_flag = saved_ok.clone();

    eframe::run_native(
        "Freefall Shot",
        native_options,
        Box::new(move |cc| {
            fonts::install(&cc.egui_ctx);
            components::apply_visuals(&cc.egui_ctx, &Palette::for_dark(dark));
            Ok(Box::new(ShotApp {
                shot_name,
                dark,
                out_path,
                state,
                onboarding,
                settings: SettingsUiState::default(),
                history: HistoryUiState::default(),
                frames: 0,
                requested: false,
                saved_flag,
            }))
        }),
    )
    .map_err(|e| format!("eframe error: {e}"))?;

    if !saved_ok.load(std::sync::atomic::Ordering::SeqCst) {
        return Err("screenshot was not captured before window closed".to_string());
    }
    Ok(())
}

struct ShotApp {
    shot_name: String,
    dark: bool,
    out_path: PathBuf,
    state: AppState,
    onboarding: OnboardingUiState,
    settings: SettingsUiState,
    history: HistoryUiState,
    frames: u32,
    requested: bool,
    saved_flag: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl eframe::App for ShotApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let pal = Palette::for_dark(self.dark);

        if self.saved_flag.load(std::sync::atomic::Ordering::SeqCst) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(pal.surface))
            .show(ui, |ui| match self.shot_name.as_str() {
                "popover" => {
                    let _ = show_popover(ui, &mut self.state, &pal, true);
                }
                "onboarding"
                | "onboarding-model"
                | "onboarding-try"
                | "onboarding-instant"
                | "onboarding-share"
                | "onboarding-sayhi" => {
                    let _ = show_onboarding(ui, &mut self.onboarding, &mut self.state, &pal);
                }
                "settings" => {
                    show_settings(ui, &mut self.settings, &mut self.state, &pal);
                }
                "history" => {
                    show_history(ui, &mut self.history, &mut self.state, &pal);
                }
                "disclosure" => {
                    let _ = show_disclosure(ui, &mut self.state, &pal);
                }
                "buddy-sheet" => {
                    show_buddy_sheet(ui, 0.8, &pal);
                }
                _ => {}
            });

        self.frames += 1;
        if self.frames >= 4 && !self.requested {
            self.requested = true;
            let out_path = self.out_path.clone();
            let flag = self.saved_flag.clone();
            let ctx_cb = ctx.clone();
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(
                egui::ScreenshotCallback::new(move |img| {
                    let w = img.width() as u32;
                    let h = img.height() as u32;
                    let mut rgba = Vec::with_capacity(img.pixels().len() * 4);
                    for c in img.pixels() {
                        rgba.extend_from_slice(&c.to_srgba_unmultiplied());
                    }
                    if png_io::write_rgba_png(&out_path, w, h, &rgba).is_ok() {
                        flag.store(true, std::sync::atomic::Ordering::SeqCst);
                    }
                    ctx_cb.send_viewport_cmd(egui::ViewportCommand::Close);
                    ctx_cb.request_repaint();
                }),
            ));
        }
        ctx.request_repaint();
    }
}

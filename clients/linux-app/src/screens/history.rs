//! History window (port of `A/HistoryView.swift`, spec §2.4, 780×520).

use crate::components;
use crate::model::format::{
    DayGroup, day_group, format_day_and_time, format_duration, format_short_time,
};
use crate::model::history::{StepStatus, TaskRecord, filter_tasks, resolve_selection};
use crate::model::settings::InputMode;
use crate::shapes;
use crate::state::AppState;
use crate::theme::{Palette, Weight, op, radius, sans, t};
use eframe::egui::{self, Color32, Painter, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};

#[derive(Clone, Debug, Default)]
pub struct HistoryUiState {
    pub query: String,
    pub selected_id: Option<String>,
    pub copied_notice: Option<f64>,
}

pub fn show_history(
    ui: &mut Ui,
    ui_state: &mut HistoryUiState,
    state: &mut AppState,
    pal: &Palette,
) {
    let full = ui.max_rect();
    ui.painter().rect_filled(full, 0.0, pal.surface);

    let filtered_ids: Vec<String> = filter_tasks(&state.tasks, &ui_state.query)
        .into_iter()
        .map(|t| t.id.clone())
        .collect();

    let selected_task: Option<TaskRecord> = {
        let filtered = filter_tasks(&state.tasks, &ui_state.query);
        resolve_selection(&filtered, ui_state.selected_id.as_deref()).cloned()
    };
    if let Some(sel) = &selected_task {
        ui_state.selected_id = Some(sel.id.clone());
    }

    // Left sidebar (width 230)
    egui::Panel::left("history_sidebar")
        .exact_size(230.0)
        .resizable(false)
        .frame(
            egui::Frame::NONE
                .fill(pal.surface_sunken)
                .inner_margin(egui::Margin::same(10)),
        )
        .show(ui, |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut ui_state.query)
                    .hint_text("Search tasks")
                    .desired_width(210.0),
            );
            ui.add_space(10.0);

            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for group in [DayGroup::Today, DayGroup::Yesterday, DayGroup::Earlier] {
                        let group_tasks: Vec<&TaskRecord> = state
                            .tasks
                            .iter()
                            .filter(|t| {
                                filtered_ids.contains(&t.id)
                                    && day_group(t.started, state.now_unix) == group
                            })
                            .collect();
                        if group_tasks.is_empty() {
                            continue;
                        }
                        ui.label(
                            RichText::new(group.title())
                                .font(t::caption())
                                .color(pal.ink3),
                        );
                        ui.add_space(4.0);
                        for task in group_tasks {
                            let is_sel = ui_state.selected_id.as_deref() == Some(&task.id);
                            let (row, resp) =
                                ui.allocate_exact_size(vec2(210.0, 34.0), Sense::click());
                            if is_sel {
                                shapes::rrect(
                                    ui.painter(),
                                    row,
                                    7.0,
                                    op(pal.canopy, 0.14),
                                    Stroke::NONE,
                                );
                            } else if resp.hovered() {
                                shapes::rrect(
                                    ui.painter(),
                                    row,
                                    7.0,
                                    op(pal.ink, 0.05),
                                    Stroke::NONE,
                                );
                            }

                            let g_rect = Rect::from_min_size(
                                pos2(row.left() + 6.0, row.center().y - 8.0),
                                vec2(16.0, 16.0),
                            );
                            let st = if task.is_active() {
                                StepStatus::Active
                            } else if task.is_done() {
                                StepStatus::Done
                            } else {
                                StepStatus::Failed
                            };
                            components::paint_step_glyph(
                                ui.painter(),
                                g_rect,
                                st,
                                state.now_mono,
                                pal,
                                None,
                            );

                            let dur = format_duration(task.duration_secs(state.now_unix));
                            let short_t = format_short_time(task.started);
                            let title = truncate_end(&task.title, 20);
                            ui.painter().text(
                                pos2(row.left() + 28.0, row.top() + 10.0),
                                egui::Align2::LEFT_CENTER,
                                title,
                                t::body(),
                                pal.ink,
                            );
                            ui.painter().text(
                                pos2(row.left() + 28.0, row.bottom() - 9.0),
                                egui::Align2::LEFT_CENTER,
                                short_t,
                                t::caption(),
                                pal.ink3,
                            );
                            ui.painter().text(
                                pos2(row.right() - 6.0, row.center().y),
                                egui::Align2::RIGHT_CENTER,
                                dur,
                                t::mono(),
                                pal.ink3,
                            );

                            if resp.clicked() {
                                ui_state.selected_id = Some(task.id.clone());
                            }
                        }
                        ui.add_space(10.0);
                    }
                });
        });

    // Detail panel
    egui::CentralPanel::default()
        .frame(egui::Frame::NONE.fill(pal.surface))
        .show(ui, |ui| {
            let Some(task) = selected_task else {
                ui.centered_and_justified(|ui| {
                    let msg = if state.tasks.is_empty() {
                        "No tasks yet"
                    } else {
                        "No tasks match your search"
                    };
                    ui.label(RichText::new(msg).font(t::body()).color(pal.ink2));
                });
                return;
            };

            let mut replay_title: Option<String> = None;

            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    egui::Frame::NONE
                        .inner_margin(egui::Margin::same(20))
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 14.0;

                            // Title
                            ui.label(RichText::new(&task.title).font(t::title()).color(pal.ink));

                            // Meta line
                            let day_time = format_day_and_time(task.started, state.now_unix);
                            let mode_cap = InputMode::from_raw(&task.mode).capitalized();
                            let dur = task.duration_secs(state.now_unix);
                            let mut meta = format!(
                                "{day_time} · {mode_cap} · {} actions · {dur:.1} s",
                                task.steps.len()
                            );
                            let waited = task.total_waited_ms();
                            if waited > 0 {
                                meta.push_str(&format!(
                                    ", {:.1} s of it waiting for you",
                                    waited as f64 / 1000.0
                                ));
                            }
                            ui.label(RichText::new(meta).font(t::caption()).color(pal.ink2));

                            // Notes box
                            if !task.notes.is_empty() {
                                egui::Frame::NONE
                                    .fill(pal.surface_sunken)
                                    .corner_radius(egui::CornerRadius::same(radius::CARD as u8))
                                    .inner_margin(egui::Margin::same(12))
                                    .show(ui, |ui| {
                                        ui.set_min_width(ui.available_width());
                                        ui.label(
                                            RichText::new(task.notes.join(" "))
                                                .font(t::body())
                                                .color(pal.ink),
                                        );
                                    });
                            }

                            // Legend
                            let clock_colors = clock_palette(pal);
                            let names = ["See", "Send", "Think", "Act", "App", "Check"];
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing.x = 10.0;
                                for (name, col) in names.iter().zip(clock_colors.iter()) {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 4.0;
                                        let (sw, _) =
                                            ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                                        shapes::rrect(ui.painter(), sw, 2.0, *col, Stroke::NONE);
                                        ui.label(
                                            RichText::new(*name)
                                                .font(t::caption())
                                                .color(pal.ink2),
                                        );
                                    });
                                }
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    let (sw, _) =
                                        ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                                    paint_hatch(&ui.painter().with_clip_rect(sw), sw, pal.hold);
                                    ui.label(
                                        RichText::new("Waited for you")
                                            .font(t::caption())
                                            .color(pal.ink2),
                                    );
                                });
                            });

                            // Action rows
                            let scale = task
                                .steps
                                .iter()
                                .map(|s| s.total_ms())
                                .max()
                                .unwrap_or(1)
                                .max(1) as f32;

                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 0.0;
                                for (idx, step) in task.steps.iter().enumerate() {
                                    if idx > 0 {
                                        components::divider(ui, pal);
                                    }
                                    let has_err = !step.ok
                                        && step.error.as_deref().is_some_and(|e| !e.is_empty());
                                    let row_h = if step.waited_ms.unwrap_or(0) > 0 || has_err {
                                        50.0
                                    } else {
                                        38.0
                                    };
                                    let (row, resp) = ui.allocate_exact_size(
                                        vec2(ui.available_width(), row_h),
                                        Sense::hover(),
                                    );
                                    let y_mid = row.top() + 19.0;

                                    // Index (width 16)
                                    ui.painter().text(
                                        pos2(row.left(), y_mid),
                                        egui::Align2::LEFT_CENTER,
                                        format!("{}", idx + 1),
                                        t::mono(),
                                        pal.ink3,
                                    );

                                    // Line + words column (width 170)
                                    ui.painter().text(
                                        pos2(row.left() + 20.0, row.top() + 12.0),
                                        egui::Align2::LEFT_CENTER,
                                        truncate_end(&step.line, 24),
                                        t::mono(),
                                        pal.ink,
                                    );
                                    ui.painter().text(
                                        pos2(row.left() + 20.0, row.top() + 27.0),
                                        egui::Align2::LEFT_CENTER,
                                        truncate_end(&step.text, 26),
                                        t::caption(),
                                        pal.ink3,
                                    );

                                    // Check / x mark
                                    let mark_c = pos2(row.left() + 198.0, y_mid);
                                    if step.ok {
                                        components::paint_checkmark(
                                            ui.painter(),
                                            mark_c,
                                            4.2,
                                            Stroke::new(1.8, pal.canopy),
                                        );
                                    } else {
                                        components::paint_xmark(
                                            ui.painter(),
                                            mark_c,
                                            3.6,
                                            Stroke::new(1.8, pal.cutaway),
                                        );
                                    }

                                    // Stacked bar width 230, height 10
                                    let bar_x = row.left() + 214.0;
                                    let bar_y = y_mid - 5.0;
                                    let bar_w = 230.0f32;
                                    let clocks = step.clocks();
                                    let mut cx = bar_x;
                                    for (ci, (&val, &col)) in
                                        clocks.iter().zip(clock_colors.iter()).enumerate()
                                    {
                                        if val == 0 {
                                            continue;
                                        }
                                        let w = ((val as f32 / scale) * bar_w).max(1.5);
                                        let seg = Rect::from_min_size(pos2(cx, bar_y), vec2(w, 10.0));
                                        if ci == 3
                                            && let Some(wait) = step.waited_ms
                                            && wait > 0
                                        {
                                            let hw = ((wait as f32 / scale) * bar_w).min(w);
                                            let hrect = Rect::from_min_size(
                                                pos2(cx, bar_y),
                                                vec2(hw, 10.0),
                                            );
                                            paint_hatch(
                                                &ui.painter().with_clip_rect(hrect),
                                                hrect,
                                                pal.hold,
                                            );
                                            if w > hw {
                                                let rest = Rect::from_min_size(
                                                    pos2(cx + hw, bar_y),
                                                    vec2(w - hw, 10.0),
                                                );
                                                shapes::rrect(ui.painter(), rest, 2.0, col, Stroke::NONE);
                                            }
                                        } else {
                                            shapes::rrect(ui.painter(), seg, 2.0, col, Stroke::NONE);
                                        }
                                        cx += w + 1.0;
                                    }

                                    if let Some(err) = step.error.as_deref().filter(|e| !step.ok && !e.is_empty()) {
                                        ui.painter().text(
                                            pos2(bar_x, bar_y + 15.0),
                                            egui::Align2::LEFT_TOP,
                                            truncate_end(err, 46),
                                            sans(9.5, Weight::Medium),
                                            pal.cutaway,
                                        );
                                    } else if let Some(wait) = step.waited_ms
                                        && wait > 0
                                    {
                                        ui.painter().text(
                                            pos2(bar_x, bar_y + 15.0),
                                            egui::Align2::LEFT_TOP,
                                            format!("waited {:.1} s for you", wait as f64 / 1000.0),
                                            sans(9.5, Weight::Medium),
                                            pal.hold,
                                        );
                                    }

                                    // Total time (width 58, trailing)
                                    ui.painter().text(
                                        pos2(row.right(), y_mid),
                                        egui::Align2::RIGHT_CENTER,
                                        format!("{:.2} s", step.total_ms() as f64 / 1000.0),
                                        t::mono_strong(),
                                        pal.ink,
                                    );

                                    let tip = match step.error.as_deref().filter(|e| !step.ok && !e.is_empty()) {
                                        Some(err) => format!("{err}\n{}", step.clock_tooltip()),
                                        None => step.clock_tooltip(),
                                    };
                                    resp.on_hover_text(tip);
                                }
                            });

                            // Footer buttons
                            ui.horizontal(|ui| {
                                if components::secondary_button(ui, "Replay in Dry-run", true, pal)
                                    .clicked()
                                {
                                    replay_title = Some(task.title.clone());
                                }
                                ui.add_space(8.0);
                                if components::secondary_button(ui, "Copy log", true, pal).clicked()
                                {
                                    ui.ctx().copy_text(task.copy_log());
                                    ui_state.copied_notice = Some(state.now_mono + 2.0);
                                }
                                if let Some(until) = ui_state.copied_notice
                                    && state.now_mono < until
                                {
                                    ui.add_space(8.0);
                                    ui.label(
                                        RichText::new("Copied")
                                            .font(t::caption())
                                            .color(pal.landed),
                                    );
                                }
                            });
                        });
                });

            if let Some(title) = replay_title {
                state.set_mode(InputMode::DryRun);
                state.ask(&title);
            }
        });
}

fn clock_palette(pal: &Palette) -> [Color32; 6] {
    [
        pal.ink3,
        op(pal.ink3, 0.50),
        pal.canopy,
        op(pal.canopy_hi, 0.60),
        pal.sky,
        op(pal.sky, 0.45),
    ]
}

fn paint_hatch(painter: &Painter, rect: Rect, hold: Color32) {
    shapes::rrect(painter, rect, 2.0, op(hold, 0.25), Stroke::NONE);
    let h = rect.height();
    let mut x = rect.left() - h;
    while x < rect.right() + h {
        painter.line_segment(
            [pos2(x, rect.bottom()), pos2(x + h, rect.top())],
            Stroke::new(1.6, hold),
        );
        x += 4.0;
    }
}

fn truncate_end(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

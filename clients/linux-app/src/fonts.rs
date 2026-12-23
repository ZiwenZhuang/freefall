//! Font installation for egui: loads system Ubuntu Sans / DejaVu / Liberation
//! fonts into the named weight families used by `theme::sans` and `theme::mono_w`.

use eframe::egui::{self, FontData, FontDefinitions, FontFamily};
use std::sync::Arc;

/// Install system sans and monospace fonts (with egui's built-in defaults as fallback).
pub fn install(ctx: &egui::Context) {
    let mut defs = FontDefinitions::default();

    // Load regular and bold sans fonts from standard Linux paths.
    let sans_regular = load_first(&[
        "/usr/share/fonts/truetype/ubuntu/UbuntuSans[wdth,wght].ttf",
        "/usr/share/fonts/truetype/ubuntu/Ubuntu-R.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
    ]);
    let sans_bold = load_first(&[
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
        "/usr/share/fonts/truetype/ubuntu/Ubuntu-B.ttf",
    ]);
    let mono_regular = load_first(&[
        "/usr/share/fonts/truetype/ubuntu/UbuntuSansMono[wght].ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf",
        "/usr/share/fonts/truetype/noto/NotoSansMono-Regular.ttf",
    ]);
    let mono_bold = load_first(&[
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono-Bold.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationMono-Bold.ttf",
        "/usr/share/fonts/truetype/noto/NotoSansMono-Bold.ttf",
    ]);

    let default_prop: Vec<String> = defs
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let default_mono: Vec<String> = defs
        .families
        .get(&FontFamily::Monospace)
        .cloned()
        .unwrap_or_default();

    let mut reg_chain = Vec::new();
    if let Some(bytes) = sans_regular {
        defs.font_data
            .insert("ff-sans-reg".into(), Arc::new(FontData::from_owned(bytes)));
        reg_chain.push("ff-sans-reg".to_string());
    }
    reg_chain.extend(default_prop.iter().cloned());

    let mut bold_chain = Vec::new();
    if let Some(bytes) = sans_bold {
        defs.font_data
            .insert("ff-sans-bold".into(), Arc::new(FontData::from_owned(bytes)));
        bold_chain.push("ff-sans-bold".to_string());
    }
    bold_chain.extend(reg_chain.iter().cloned());

    let mut mono_reg_chain = Vec::new();
    if let Some(bytes) = mono_regular {
        defs.font_data
            .insert("ff-mono-reg".into(), Arc::new(FontData::from_owned(bytes)));
        mono_reg_chain.push("ff-mono-reg".to_string());
    }
    mono_reg_chain.extend(default_mono.iter().cloned());

    let mut mono_bold_chain = Vec::new();
    if let Some(bytes) = mono_bold {
        defs.font_data
            .insert("ff-mono-bold".into(), Arc::new(FontData::from_owned(bytes)));
        mono_bold_chain.push("ff-mono-bold".to_string());
    }
    mono_bold_chain.extend(mono_reg_chain.iter().cloned());

    defs.families.insert(FontFamily::Proportional, reg_chain.clone());
    defs.families.insert(FontFamily::Monospace, mono_reg_chain.clone());

    defs.families.insert(FontFamily::Name("sans-400".into()), reg_chain.clone());
    defs.families.insert(FontFamily::Name("sans-500".into()), reg_chain);
    defs.families.insert(FontFamily::Name("sans-600".into()), bold_chain.clone());
    defs.families.insert(FontFamily::Name("sans-700".into()), bold_chain.clone());
    defs.families.insert(FontFamily::Name("sans-800".into()), bold_chain);
    defs.families.insert(FontFamily::Name("mono-400".into()), mono_reg_chain);
    defs.families.insert(FontFamily::Name("mono-600".into()), mono_bold_chain);

    ctx.set_fonts(defs);
}

fn load_first(paths: &[&str]) -> Option<Vec<u8>> {
    for p in paths {
        if let Ok(bytes) = std::fs::read(p) {
            return Some(bytes);
        }
    }
    None
}

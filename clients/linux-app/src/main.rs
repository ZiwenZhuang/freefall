//! Freefall desktop app entrypoint (`freefall-app`).
//!
//! Supports:
//!   --version
//!   --write-icon PATH.png [--size 256]
//!   --shot NAME --theme light|dark --out PATH.png

use std::path::PathBuf;
use std::process::ExitCode;

#[cfg(not(target_os = "linux"))]
fn main() -> ExitCode {
    eprintln!("freefall-app runs on Linux; on macOS use app/");
    ExitCode::from(2)
}

#[cfg(target_os = "linux")]
fn main() -> ExitCode {
    use freefall_app::model::providers::APP_VERSION;
    use freefall_app::{app, png_io, shots};

    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    let mut write_icon: Option<PathBuf> = None;
    let mut icon_size: u32 = 256;
    let mut shot_name: Option<String> = None;
    let mut shot_theme = "light".to_string();
    let mut shot_out: Option<PathBuf> = None;

    while i < args.len() {
        match args[i].as_str() {
            "--version" | "-V" => {
                println!("freefall-app {APP_VERSION}");
                return ExitCode::SUCCESS;
            }
            "--help" | "-h" => {
                println!(
                    "Usage: freefall-app [OPTIONS]\n\
                     \n\
                     Options:\n\
                     \x20 --version                              Print version and exit\n\
                     \x20 --write-icon PATH.png [--size 256]     Write the app icon PNG and exit\n\
                     \x20 --shot NAME --theme light|dark --out PATH.png\n\
                     \x20                                        Render a screen with sample data and exit"
                );
                return ExitCode::SUCCESS;
            }
            "--write-icon" => {
                i += 1;
                if i >= args.len() {
                    eprintln!("error: --write-icon requires a path");
                    return ExitCode::from(2);
                }
                write_icon = Some(PathBuf::from(&args[i]));
            }
            "--size" => {
                i += 1;
                if i >= args.len() {
                    eprintln!("error: --size requires a number");
                    return ExitCode::from(2);
                }
                match args[i].parse::<u32>() {
                    Ok(sz) if (16..=1024).contains(&sz) => icon_size = sz,
                    _ => {
                        eprintln!("error: --size must be between 16 and 1024");
                        return ExitCode::from(2);
                    }
                }
            }
            "--shot" => {
                i += 1;
                if i >= args.len() {
                    eprintln!("error: --shot requires a screen name");
                    return ExitCode::from(2);
                }
                shot_name = Some(args[i].clone());
            }
            "--theme" => {
                i += 1;
                if i >= args.len() {
                    eprintln!("error: --theme requires 'light' or 'dark'");
                    return ExitCode::from(2);
                }
                shot_theme = args[i].clone();
            }
            "--out" => {
                i += 1;
                if i >= args.len() {
                    eprintln!("error: --out requires a path");
                    return ExitCode::from(2);
                }
                shot_out = Some(PathBuf::from(&args[i]));
            }
            other => {
                eprintln!("error: unknown option '{other}' (see --help)");
                return ExitCode::from(2);
            }
        }
        i += 1;
    }

    if let Some(path) = write_icon {
        let rgba = png_io::render_app_icon(icon_size);
        match png_io::write_rgba_png(&path, icon_size, icon_size, &rgba) {
            Ok(()) => return ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("error writing icon: {e}");
                return ExitCode::from(1);
            }
        }
    }

    if let Some(name) = shot_name {
        let dark = match shot_theme.as_str() {
            "light" => false,
            "dark" => true,
            other => {
                eprintln!("error: invalid --theme '{other}' (expected light or dark)");
                return ExitCode::from(2);
            }
        };
        let out = shot_out.unwrap_or_else(|| PathBuf::from(format!("{name}-{shot_theme}.png")));
        match shots::run_shot(&name, dark, out) {
            Ok(()) => return ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("error rendering shot: {e}");
                return ExitCode::from(1);
            }
        }
    }

    match app::linux_shell::run_app() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("freefall-app: {e}");
            ExitCode::from(1)
        }
    }
}

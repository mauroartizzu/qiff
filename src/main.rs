#![cfg_attr(windows, windows_subsystem = "windows")] // no console window on Windows
mod app;
mod ui;
mod update;

use app::QiffApp;
use eframe::egui;
use std::path::PathBuf;

fn mascot_icon() -> Option<egui::IconData> {
    let image = image::load_from_memory(include_bytes!("../assets/qiff-mascot.png"))
        .ok()?
        .into_rgba8();
    let (width, height) = image.dimensions();
    Some(egui::IconData {
        rgba: image.into_raw(),
        width,
        height,
    })
}

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut screenshot = false;
    let mut paths = Vec::new();
    let mut i = 0;
    let mut positional_only = false;
    while i < args.len() {
        if positional_only {
            paths.push(PathBuf::from(&args[i]));
            i += 1;
            continue;
        }
        match args[i].as_str() {
            "--" => positional_only = true,
            "--screenshot" => {
                i += 1;
                let Some(path) = args.get(i) else {
                    eprintln!(
                        "Usage: qiff [--screenshot <file.png>] [two to four files or folders]"
                    );
                    std::process::exit(2);
                };
                std::env::set_var("QIFF_SCREENSHOT_TO", path);
                screenshot = true;
            }
            "--help" | "-h" => {
                println!("qiff — clear two-, three- and four-way comparisons\n\nUsage: qiff [OPTIONS] [PATHS...]\n\n  --screenshot <file.png>  Draw about 120 frames, save the window, then exit\n  --update                Download and install the latest release (the only time qiff uses the network)\n  --help                  Show this help\n\nChoose two to four files or folders of the same kind. Text files up to 16 MB are supported.\n\nExamples:\n  qiff first.txt second.txt\n  qiff first.txt second.txt third.txt fourth.txt\n  qiff old-folder new-folder review-folder release-folder\n  qiff -- -name-starting-with-dash.txt other.txt\n\nQuote paths containing spaces. Use -- before paths beginning with a dash.");
                return Ok(());
            }
            "--update" => match update::update() {
                Ok(message) => {
                    println!("{message}");
                    return Ok(());
                }
                Err(error) => {
                    eprintln!("{error}");
                    std::process::exit(1);
                }
            },
            "--version" | "-V" => {
                println!("qiff {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            option if option.starts_with('-') => {
                eprintln!("Unknown option: {option}. Try --help.");
                std::process::exit(2);
            }
            path => paths.push(PathBuf::from(path)),
        }
        i += 1;
    }
    if !paths.is_empty() && !(2..=4).contains(&paths.len()) {
        eprintln!("Qiff compares two, three or four paths.");
        std::process::exit(2);
    }

    // Bad paths fail here, in the terminal, instead of opening the example comparison.
    if !paths.is_empty() {
        if let Err(error) = qiff::model::from_paths(0, paths.clone()) {
            eprintln!("qiff: {error}");
            std::process::exit(2);
        }
    }

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("qiff — see every side")
        .with_inner_size([1500.0, 960.0])
        .with_min_inner_size([980.0, 650.0])
        .with_app_id("qiff");
    if let Some(icon) = mascot_icon() {
        viewport = viewport.with_icon(std::sync::Arc::new(icon));
    }
    if screenshot {
        viewport = viewport.with_active(false);
        #[cfg(target_os = "windows")]
        {
            viewport = viewport.with_window_level(egui::WindowLevel::AlwaysOnBottom);
        }
    }
    let native = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        run_and_return: true,
        ..Default::default()
    };
    let result = eframe::run_native(
        "qiff",
        native,
        Box::new(move |cc| {
            Ok(Box::new(QiffApp::new(
                &cc.egui_ctx,
                if paths.is_empty() { None } else { Some(paths) },
                screenshot,
            )))
        }),
    );
    if screenshot {
        if let Ok(path) = std::env::var("QIFF_SCREENSHOT_TO") {
            if std::path::Path::new(&path).exists() {
                eprintln!("Screenshot: {path}");
            } else {
                eprintln!("No screenshot was written; the graphics environment may not support background rendering.");
            }
        }
    }
    result
}

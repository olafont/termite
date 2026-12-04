//! Termite: a fast, simple terminal.
//!
//! `termite` opens your login shell; `termite -e command args…` runs a command instead.

mod app;
mod boxes;
mod commands;
mod crash;
mod fonts;
mod keys;
mod layout;
mod mouse;
mod palette;
mod pane;
mod process;
mod render;
mod session;
mod theme;
mod title_bar;
mod window_bar;

use pane::Pane;

fn main() -> eframe::Result {
    crash::install();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = match args.first().map(String::as_str) {
        Some("-e") => Some(args[1..].to_vec()),
        _ => None,
    };

    // TERMITE_WINDOW=WIDTHxHEIGHT (points) sets the starting size, for benchmarks.
    let size = std::env::var("TERMITE_WINDOW")
        .ok()
        .and_then(|s| s.split_once('x').and_then(|(w, h)| Some([w.parse().ok()?, h.parse().ok()?])))
        .unwrap_or([900.0, 560.0]);
    // The last session comes back, unless a command was given.
    let saved = if command.is_none() { session::load() } else { None };
    let window = saved.as_ref().and_then(|s| s.window.as_ref());
    let size = if std::env::var_os("TERMITE_WINDOW").is_none()
        && let Some(window) = window
    {
        window.size
    } else {
        size
    };
    let mut viewport = egui::ViewportBuilder::default().with_title("Termite").with_inner_size(size).with_min_inner_size([300.0, 160.0]);
    // The rusted > in the Dock (and the window, where macOS shows one).
    if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon-256.png")) {
        viewport = viewport.with_icon(icon);
    }
    if let Some([x, y]) = window.and_then(|w| w.position) {
        viewport = viewport.with_position([x, y]);
    }
    let options = eframe::NativeOptions { viewport: title_bar::viewport(viewport), ..Default::default() };
    eframe::run_native(
        "Termite",
        options,
        Box::new(move |creation| {
            let ctx = &creation.egui_ctx;
            fonts::install(ctx);
            // Tooltips are the only egui widgets left: dark pills with light text.
            ctx.set_visuals(egui::Visuals::dark());
            let (choice, theme) = app::starting_theme(ctx);
            if let Some(app) = saved.as_ref().and_then(|saved| app::App::restore(ctx, saved, theme.clone())) {
                return Ok(Box::new(app.with_theme_choice(choice)));
            }
            let persist = command.is_none();
            // A new shell starts in ~; a command given with -e runs where Termite was started.
            let cwd = if persist { app::home() } else { None };
            let pane = Pane::spawn(ctx, command, cwd, theme.clone(), app::DEFAULT_FONT_SIZE)?;
            Ok(Box::new(app::App::new(pane, theme, persist).with_theme_choice(choice)))
        }),
    )
}

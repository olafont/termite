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
mod mcp;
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

/// Removes the variables of a Claude Code session Termite may have been started from
/// (`CLAUDECODE`, `CLAUDE_CODE_CHILD_SESSION`, …): passed on to every shell, they would make a
/// `claude` run there believe it is a helper inside that session. Variables set in the shell's
/// own startup files come back, since the shells read those files themselves.
fn forget_launcher_session() {
    let inherited: Vec<_> = std::env::vars_os().map(|(name, _)| name).filter(|name| name.to_string_lossy().starts_with("CLAUDE")).collect();
    for name in inherited {
        // SAFETY: called first thing in main, before any other thread exists.
        unsafe { std::env::remove_var(name) };
    }
}

fn main() -> eframe::Result {
    forget_launcher_session();
    crash::install();
    crash::log_signals();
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
    let shown = |path: Option<std::path::PathBuf>| path.map_or("(nothing)".to_owned(), |path| path.display().to_string());
    let saved = if command.is_none() {
        session::load().unwrap_or_else(|error| {
            // Unreadable: set it aside rather than overwrite it.
            let kept = session::set_aside_as("session-unreadable.json");
            crash::note(&format!("couldn't read the saved session ({error}); kept as {}", shown(kept)));
            None
        })
    } else {
        None
    };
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
            if title_bar::integrated() {
                title_bar::keep_window_still(creation);
            }
            fonts::install(ctx);
            // Tooltips are the only egui widgets left: dark pills with light text.
            ctx.set_visuals(egui::Visuals::dark());
            let (choice, theme) = app::starting_theme(ctx);
            if let Some(saved) = &saved {
                if let Some(app) = app::App::restore(ctx, saved, theme.clone()) {
                    crash::note(&format!("launched, restored {} tab(s)", saved.tabs.len()));
                    return Ok(Box::new(app.with_theme_choice(choice)));
                }
                // Starting afresh would overwrite it at the first save: set it aside first.
                let kept = session::set_aside();
                crash::note(&format!("couldn't restore the saved session; started afresh, the session is kept as {}", shown(kept)));
            } else if command.is_none() {
                crash::note("launched with one new pane");
            }
            let persist = command.is_none();
            // A new shell starts in ~; a command given with -e runs where Termite was started.
            let cwd = if persist { app::home() } else { None };
            let pane = Pane::spawn(ctx, command, cwd, theme.clone(), app::DEFAULT_FONT_SIZE)?;
            Ok(Box::new(app::App::new(pane, theme, persist).with_theme_choice(choice)))
        }),
    )
}

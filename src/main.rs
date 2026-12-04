//! Termite: a fast, simple terminal.
//!
//! `termite` opens your login shell; `termite -e command args…` runs a command instead.

mod boxes;
mod commands;
mod fonts;
mod keys;
mod palette;
mod pane;
mod render;
mod theme;

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use egui::{Key, KeyboardShortcut, Modifiers};

use palette::{DoubleTap, Outcome, Palette};
use pane::Pane;
use theme::Theme;

const DEFAULT_FONT_SIZE: f32 = 13.0;
const ZOOM_IN: [KeyboardShortcut; 2] =
    [KeyboardShortcut::new(Modifiers::COMMAND, Key::Equals), KeyboardShortcut::new(Modifiers::COMMAND, Key::Plus)];
const ZOOM_OUT: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::Minus);
const ZOOM_RESET: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::Num0);
const TOGGLE_STATS: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND.plus(Modifiers::ALT), Key::P);

fn main() -> eframe::Result {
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
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title("Termite").with_inner_size(size).with_min_inner_size([300.0, 160.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Termite",
        options,
        Box::new(move |creation| {
            fonts::install(&creation.egui_ctx);
            let theme = match creation.egui_ctx.system_theme() {
                Some(egui::Theme::Dark) => Theme::DARK,
                _ => Theme::LIGHT,
            };
            let pane = Pane::spawn(&creation.egui_ctx, command, None, theme, DEFAULT_FONT_SIZE)?;
            // TERMITE_STATS=1 starts with the frame-time overlay shown.
            let stats = std::env::var_os("TERMITE_STATS").map(|_| FrameStats::default());
            // TERMITE_LIST=query opens the command list at launch, for screenshots.
            let palette = std::env::var("TERMITE_LIST").ok().map(|query| Palette::with_query(&query));
            Ok(Box::new(App { pane, stats, palette, double_tap: DoubleTap::default() }))
        }),
    )
}

struct App {
    pane: Pane,
    /// The frame-time overlay, when shown (⌘⌥P).
    stats: Option<FrameStats>,
    /// The command list, when open (double-press ⌘).
    palette: Option<Palette>,
    double_tap: DoubleTap,
}

#[derive(Default)]
struct FrameStats {
    /// How long our own code took on recent frames, and when each frame started.
    frames: VecDeque<(Instant, Duration)>,
    /// When the stats were last printed to stderr (with `TERMITE_STATS` set).
    printed: Option<Instant>,
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let started = Instant::now();
        self.shortcuts(ui.ctx());

        self.command_list_input(ui.ctx());

        let rect = ui.max_rect();
        self.pane.show(ui, rect, self.palette.is_none());
        if let Some(palette) = &self.palette {
            let view = self.pane.view();
            palette.paint(ui.painter(), rect, view.theme(), view.font_size(), view.cell());
        }
        if self.pane.exited {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }
        // Only when it changes: sending a viewport command asks for another frame.
        if std::mem::take(&mut self.pane.title_changed) {
            let title = self.pane.title.clone().unwrap_or_else(|| "Termite".to_owned());
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Title(title));
        }

        if let Some(stats) = &mut self.stats {
            stats.frames.push_back((started, started.elapsed()));
            while stats.frames.front().is_some_and(|(at, _)| started.duration_since(*at) > Duration::from_secs(1)) {
                stats.frames.pop_front();
            }
            let worst = stats.frames.iter().map(|(_, d)| *d).max().unwrap_or_default();
            let grid = self.pane.view().stats;
            let text = format!(
                "{} fps · ours {:.2} ms (worst {:.2}; lock {:.2}, layout {:.2}) · frame cpu {:.2} ms · {} rows redone · {} runs",
                stats.frames.len(),
                started.elapsed().as_secs_f64() * 1000.0,
                worst.as_secs_f64() * 1000.0,
                self.pane.timings.lock_wait.as_secs_f64() * 1000.0,
                self.pane.timings.layout.as_secs_f64() * 1000.0,
                frame.info().cpu_usage.unwrap_or(0.0) * 1000.0,
                grid.dirty_rows,
                grid.runs,
            );
            let slow = started.elapsed() > Duration::from_millis(4);
            if std::env::var_os("TERMITE_STATS").is_some() && (slow || stats.printed.is_none_or(|at| at.elapsed() >= Duration::from_secs(1))) {
                stats.printed = Some(started);
                eprintln!("{text}");
            }
            let font = egui::FontId::proportional(11.0);
            let galley = ui.painter().layout_no_wrap(text, font, egui::Color32::WHITE);
            let pos = rect.right_bottom() - galley.size() - egui::vec2(14.0, 12.0);
            ui.painter().rect_filled(egui::Rect::from_min_size(pos, galley.size()).expand(5.0), 6.0, egui::Color32::from_black_alpha(190));
            ui.painter().galley(pos, galley, egui::Color32::WHITE);
        }
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        self.pane.view().theme().background.to_normalized_gamma_f32()
    }
}

impl App {
    /// Opens the command list on a double ⌘ press, and while it is open, gives it the keyboard.
    fn command_list_input(&mut self, ctx: &egui::Context) {
        let (events, time) = ctx.input(|input| (input.events.clone(), input.time));
        // TERMITE_TRACE_KEYS=1 prints the keyboard events, to debug shortcuts.
        if std::env::var_os("TERMITE_TRACE_KEYS").is_some() {
            for event in events.iter().filter(|e| matches!(e, egui::Event::Key { .. } | egui::Event::ModifiersChanged(_))) {
                eprintln!("{time:.3} {event:?}");
            }
        }
        if self.double_tap.update(&events, time) {
            self.palette = if self.palette.is_some() { None } else { Some(Palette::default()) };
        }
        let Some(palette) = &mut self.palette else { return };
        // Keys and text go to the list, not to the shell.
        let typed = ctx.input_mut(|input| {
            let (typed, rest) = std::mem::take(&mut input.events)
                .into_iter()
                .partition(|event| matches!(event, egui::Event::Key { .. } | egui::Event::Text(_) | egui::Event::Paste(_)));
            input.events = rest;
            typed
        });
        match palette.handle(typed) {
            Outcome::Stay => {}
            Outcome::Close => self.palette = None,
            Outcome::Run(command, args) => {
                let cwd = self.pane.cwd().or_else(|| std::env::var_os("HOME").map(Into::into)).unwrap_or_else(|| "/".into());
                match (command.run)(&commands::Context { cwd }, &args) {
                    Ok(()) => self.palette = None,
                    Err(error) => palette.error = Some(error),
                }
            }
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        let size = self.pane.view().font_size();
        let mut new_size = size;
        ctx.input_mut(|input| {
            if ZOOM_IN.iter().any(|shortcut| input.consume_shortcut(shortcut)) {
                new_size = (size + 1.0).min(36.0);
            }
            if input.consume_shortcut(&ZOOM_OUT) {
                new_size = (size - 1.0).max(8.0);
            }
            if input.consume_shortcut(&ZOOM_RESET) {
                new_size = DEFAULT_FONT_SIZE;
            }
            if input.consume_shortcut(&TOGGLE_STATS) {
                self.stats = if self.stats.is_some() { None } else { Some(FrameStats::default()) };
            }
        });
        if new_size != size {
            self.pane.set_font_size(new_size);
        }
    }
}

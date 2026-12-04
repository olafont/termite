//! A terminal pane: a shell in a pseudo-terminal, alacritty's terminal state, and its view.
//!
//! alacritty's event loop runs on its own thread: it reads the shell's output and parses it into
//! the terminal state (`Term`), which it shares with the UI behind a fair mutex. It tells us
//! about new output with `Event::Wakeup`; we turn bursts of wakeups into one repaint per frame,
//! and none at all when the shell is quiet.

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::Arc;

use alacritty_terminal::Term;
use alacritty_terminal::event::{Event, EventListener, Notify, OnResize, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, Msg, Notifier};
use alacritty_terminal::grid::Scroll;
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::test::TermSize;
use alacritty_terminal::term::{Config, TermMode};
use alacritty_terminal::tty;
use egui::{Event as UiEvent, Rect, Sense, Ui, Vec2};

use crate::keys;
use crate::render::GridView;
use crate::theme::Theme;

/// Space between the pane's edge and the text, in points.
const PADDING: f32 = 8.0;

/// Receives alacritty's events on its I/O thread.
#[derive(Clone)]
struct Listener {
    ctx: egui::Context,
    /// Set when a repaint has been asked for and not done yet, so a flood of output asks once.
    repaint_pending: Arc<AtomicBool>,
    events: Sender<Event>,
}

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        if !matches!(event, Event::Wakeup | Event::MouseCursorDirty | Event::CursorBlinkingChange) {
            // Titles, exits, replies: always looked at, even for a pane in a hidden tab.
            let _ = self.events.send(event);
            self.ctx.request_repaint();
        } else if !self.repaint_pending.swap(true, Ordering::AcqRel) {
            // New output: at most one repaint per frame, however much arrives.
            self.ctx.request_repaint();
        }
    }
}

/// Where a frame's time went, for the stats overlay.
#[derive(Default, Clone, Copy)]
pub struct Timings {
    pub lock_wait: std::time::Duration,
    pub layout: std::time::Duration,
}

pub struct Pane {
    term: Arc<FairMutex<Term<Listener>>>,
    notifier: Notifier,
    events: Receiver<Event>,
    repaint_pending: Arc<AtomicBool>,
    view: GridView,
    size: WindowSize,
    /// Wheel movement not yet turned into whole lines.
    scroll_remainder: f32,
    pub title: Option<String>,
    /// Set when `title` changed and the window hasn't been told yet.
    pub title_changed: bool,
    /// The pseudo-terminal, to find which folder its foreground process is in.
    pty_fd: std::os::fd::RawFd,
    /// The folder the shell was started in.
    start_cwd: Option<PathBuf>,
    pub exited: bool,
    pub timings: Timings,
    /// The terminal's modes as of the last sync (cursor keys, bracketed paste, …).
    mode: TermMode,
    /// Frames in a row painted without syncing because the reader held the terminal.
    skipped_frames: u32,
}

impl Pane {
    /// Starts `command` (or the user's login shell) in `cwd`.
    pub fn spawn(ctx: &egui::Context, command: Option<Vec<String>>, cwd: Option<PathBuf>, theme: Theme, font_size: f32) -> std::io::Result<Self> {
        let (sender, events) = channel();
        let repaint_pending = Arc::new(AtomicBool::new(false));
        let listener = Listener { ctx: ctx.clone(), repaint_pending: repaint_pending.clone(), events: sender };

        let size = WindowSize { num_lines: 24, num_cols: 80, cell_width: 8, cell_height: 16 };
        let options = tty::Options {
            shell: command.and_then(|mut words| {
                (!words.is_empty()).then(|| {
                    let program = words.remove(0);
                    tty::Shell::new(program, words)
                })
            }),
            working_directory: cwd.clone(),
            drain_on_exit: true,
            env: HashMap::from([
                ("TERM".to_owned(), "xterm-256color".to_owned()),
                ("COLORTERM".to_owned(), "truecolor".to_owned()),
                ("TERM_PROGRAM".to_owned(), "Termite".to_owned()),
            ]),
        };
        let pty = tty::new(&options, size, 0)?;
        let pty_fd = std::os::fd::AsRawFd::as_raw_fd(pty.file());
        let config = Config { scrolling_history: 10_000, ..Config::default() };
        let term = Term::new(config, &TermSize::new(size.num_cols as usize, size.num_lines as usize), listener.clone());
        let term = Arc::new(FairMutex::new(term));
        let event_loop = EventLoop::new(term.clone(), listener, pty, options.drain_on_exit, false)?;
        let notifier = Notifier(event_loop.channel());
        event_loop.spawn();

        Ok(Self {
            term,
            notifier,
            events,
            repaint_pending,
            view: GridView::new(theme, font_size),
            size,
            scroll_remainder: 0.0,
            title: None,
            title_changed: false,
            pty_fd,
            start_cwd: cwd.or_else(|| std::env::current_dir().ok()),
            exited: false,
            timings: Timings::default(),
            mode: TermMode::default(),
            skipped_frames: 0,
        })
    }

    /// The folder the shell (or the program running in it) is in.
    pub fn cwd(&self) -> Option<PathBuf> {
        // Until the shell is up, the folder it was started in.
        crate::process::foreground_cwd(self.pty_fd).or_else(|| self.start_cwd.clone())
    }

    /// The program running in the pane, if it isn't just the shell waiting at its prompt.
    pub fn running_program(&self) -> Option<String> {
        if self.exited { None } else { crate::process::running_program(self.pty_fd) }
    }

    pub fn view(&self) -> &GridView {
        &self.view
    }

    pub fn set_font_size(&mut self, size: f32) {
        self.view.set_font_size(size);
    }

    fn write(&self, bytes: impl Into<Cow<'static, [u8]>>) {
        self.notifier.notify(bytes);
    }

    /// Draws the pane in `rect` and, if `focused`, sends it this frame's keyboard input.
    /// Returns true when the pane was clicked (to take the focus).
    pub fn show(&mut self, ui: &mut Ui, rect: Rect, id: egui::Id, focused: bool) -> bool {
        self.repaint_pending.store(false, Ordering::Release);
        self.handle_events(ui.ctx());

        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, self.view.theme().background);

        let pixels_per_point = ui.ctx().pixels_per_point();
        let cell = painter.fonts_mut(|fonts| self.view.cell_size(fonts, pixels_per_point));
        let inner = rect.shrink(PADDING);
        let columns = ((inner.width() / cell.x).floor() as u16).max(2);
        let lines = ((inner.height() / cell.y).floor() as u16).max(1);
        let response = ui.interact(rect, id, Sense::click_and_drag());
        let hovered = response.contains_pointer();
        let pressed = hovered && ui.input(|input| input.pointer.any_pressed());

        // Never wait long for the reader thread: if it is busy parsing, paint what we have and
        // catch up next frame. After two frames in a row, wait (fairly) so output still shows.
        let term = self.term.clone();
        let waited = std::time::Instant::now();
        let guard = match term.try_lock_unfair() {
            Some(guard) => Some(guard),
            None if self.skipped_frames >= 2 => Some(term.lock()),
            None => None,
        };
        self.timings.lock_wait = waited.elapsed();
        match guard {
            Some(mut term) => {
                self.skipped_frames = 0;
                if (columns, lines) != (self.size.num_cols, self.size.num_lines) {
                    self.size = WindowSize { num_lines: lines, num_cols: columns, cell_width: cell.x as u16, cell_height: cell.y as u16 };
                    term.resize(TermSize::new(columns as usize, lines as usize));
                    self.notifier.on_resize(self.size);
                }
                // The wheel scrolls the pane under the pointer, focused or not.
                if hovered {
                    self.scroll(ui, &mut term, cell);
                }
                self.view.sync(&mut term);
                self.mode = *term.mode();
            }
            None => {
                self.skipped_frames += 1;
                ui.ctx().request_repaint();
            }
        }
        let mode = self.mode;

        if focused {
            self.handle_input(ui, mode);
        }
        if response.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
        }

        let laid_out = std::time::Instant::now();
        painter.fonts_mut(|fonts| self.view.layout(fonts));
        self.timings.layout = laid_out.elapsed();
        // Start the grid on a whole pixel so glyphs stay sharp.
        let snap = |v: f32| (v * pixels_per_point).round() / pixels_per_point;
        let origin = egui::pos2(snap(inner.min.x), snap(inner.min.y));
        self.view.paint(&painter, origin, focused);
        pressed
    }

    fn set_title(&mut self, title: Option<String>) {
        if title != self.title {
            self.title = title;
            self.title_changed = true;
        }
    }

    /// Handles what the terminal asked for since the last frame.
    pub fn handle_events(&mut self, ctx: &egui::Context) {
        while let Ok(event) = self.events.try_recv() {
            match event {
                Event::Title(title) => self.set_title(Some(title)),
                Event::ResetTitle => self.set_title(None),
                Event::PtyWrite(text) => self.write(text.into_bytes()),
                Event::ClipboardStore(_, text) => ctx.copy_text(text),
                Event::ColorRequest(index, format) => {
                    let rgb = self.view.theme().slot(index, self.term.lock().colors());
                    self.write(format(rgb).into_bytes());
                }
                Event::TextAreaSizeRequest(format) => self.write(format(self.size).into_bytes()),
                Event::ChildExit(_) | Event::Exit => self.exited = true,
                _ => {}
            }
        }
    }

    /// Mouse wheel and trackpad: scroll back through history, or, in full-screen programs like
    /// `less` and `vim`, send arrow keys as they expect.
    fn scroll(&mut self, ui: &Ui, term: &mut Term<Listener>, cell: Vec2) {
        let delta = ui.input(|input| input.smooth_scroll_delta.y);
        if delta == 0.0 {
            return;
        }
        self.scroll_remainder += delta / cell.y;
        let lines = self.scroll_remainder.trunc() as i32;
        self.scroll_remainder -= lines as f32;
        if lines == 0 {
            return;
        }
        let mode = *term.mode();
        if mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL) {
            let key: &[u8] = match (lines > 0, mode.contains(TermMode::APP_CURSOR)) {
                (true, true) => b"\x1bOA",
                (true, false) => b"\x1b[A",
                (false, true) => b"\x1bOB",
                (false, false) => b"\x1b[B",
            };
            self.write(key.repeat(lines.unsigned_abs() as usize));
        } else {
            term.scroll_display(Scroll::Delta(lines));
        }
    }

    fn handle_input(&mut self, ui: &Ui, mode: TermMode) {
        let app_cursor = mode.contains(TermMode::APP_CURSOR);
        let mut typed = false;
        for event in ui.input(|input| input.events.clone()) {
            let bytes = match event {
                UiEvent::Text(text) => text.into_bytes(),
                UiEvent::Paste(text) => {
                    let text = text.replace("\r\n", "\r").replace('\n', "\r");
                    if mode.contains(TermMode::BRACKETED_PASTE) {
                        format!("\x1b[200~{}\x1b[201~", text.replace('\x1b', "")).into_bytes()
                    } else {
                        text.into_bytes()
                    }
                }
                UiEvent::Key { key, pressed: true, modifiers, .. } => match keys::bytes(key, modifiers, app_cursor) {
                    Some(bytes) => bytes,
                    None => continue,
                },
                _ => continue,
            };
            typed = true;
            self.write(bytes);
        }
        if typed {
            // Typing brings the live screen back, as in any terminal.
            let mut term = self.term.lock();
            if term.grid().display_offset() != 0 {
                term.scroll_display(Scroll::Bottom);
            }
        }
    }
}

impl Drop for Pane {
    fn drop(&mut self) {
        let _ = self.notifier.0.send(Msg::Shutdown);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_the_folder_its_shell_is_in() {
        let ctx = egui::Context::default();
        let command = ["/bin/sh", "-c", "cd /usr/share && sleep 3"].map(String::from).to_vec();
        let pane = Pane::spawn(&ctx, Some(command), None, Theme::LIGHT, 13.0).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(700));
        assert_eq!(pane.cwd(), Some(PathBuf::from("/usr/share")));
    }

    #[test]
    fn tells_a_running_program_from_a_waiting_shell() {
        let ctx = egui::Context::default();
        let spawn = |words: &[&str]| {
            let command = words.iter().map(|w| w.to_string()).collect();
            Pane::spawn(&ctx, Some(command), None, Theme::LIGHT, 13.0).unwrap()
        };
        let busy = spawn(&["/bin/sleep", "3"]);
        let idle = spawn(&["/bin/sh"]); // waits at its prompt
        let root = spawn(&["/usr/bin/top", "-l", "0"]); // setuid: its name can't be read
        std::thread::sleep(std::time::Duration::from_millis(700));
        assert_eq!(busy.running_program().as_deref(), Some("sleep"));
        assert_eq!(idle.running_program(), None);
        assert_eq!(root.running_program().as_deref(), Some("a program"));
    }
}

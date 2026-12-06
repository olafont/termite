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
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Boundary, Column, Direction, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::search::{Match, RegexSearch};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::test::TermSize;
use alacritty_terminal::term::{Config, TermMode};
use alacritty_terminal::tty;
use egui::{Event as UiEvent, PointerButton, Pos2, Rect, Sense, Ui, Vec2};

use crate::{keys, mouse};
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
    mouse: MouseState,
    /// The selection's cells on screen, row by row: (line, first column, last column).
    selected: Vec<(usize, usize, usize)>,
    /// The link under the pointer while ⌘ is held: its line, its columns, its address.
    hover_link: Option<(usize, std::ops::Range<usize>, String)>,
    /// The search match shown (selected), to go on from.
    found: Option<Match>,
    /// The folder's path for the banner, and when it was last looked up.
    folder: Option<(std::time::Instant, String)>,
}

/// The height of the banner above each pane, in points.
pub const BANNER_HEIGHT: f32 = 24.0;

#[derive(Default)]
struct MouseState {
    /// A selection is being dragged out.
    selecting: bool,
    /// The pointer moved since the button went down.
    moved: bool,
    /// The last press: when, where, and how many clicks in a row (for words and lines).
    last_press: Option<(f64, (usize, usize), u8)>,
    /// The button held down, as reported to the program.
    reported_button: Option<u8>,
    /// The cell of the last reported move, so a move within a cell isn't reported again.
    reported_cell: Option<(usize, usize)>,
}

/// A cell of the pane on screen: line and column from the top left, and which half was hit.
#[derive(Clone, Copy)]
struct CellHit {
    line: usize,
    column: usize,
    side: Side,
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
            env: shell_env(),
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
            mouse: MouseState::default(),
            selected: Vec::new(),
            hover_link: None,
            found: None,
            folder: None,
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

    /// The text of the last `lines` lines (the screen and the history above it), or of the
    /// screen when None. Lines the terminal wrapped are joined back; trailing blanks dropped.
    pub fn text(&self, lines: Option<usize>) -> String {
        use alacritty_terminal::term::cell::Flags;
        let term = self.term.lock();
        let screen = term.screen_lines() as i32;
        // The lines counted end at the last one with text (or the cursor), not at the blank
        // rows below a prompt.
        let blank = |line: i32| term.grid()[Line(line)].into_iter().all(|cell| cell.c == ' ' || cell.c == '\0');
        let mut end = screen - 1;
        while end > term.grid().cursor.point.line.0 && blank(end) {
            end -= 1;
        }
        let (first, end) = match lines {
            None => (0, screen - 1),
            Some(lines) => ((end + 1 - lines.min(1_000_000) as i32).max(term.topmost_line().0), end),
        };
        let mut text = String::new();
        for line in first..=end {
            let row = &term.grid()[Line(line)];
            let mut chars = String::new();
            for column in 0..term.columns() {
                let cell = &row[Column(column)];
                if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                    continue;
                }
                chars.push(cell.c);
                if let Some(zerowidth) = cell.zerowidth() {
                    chars.extend(zerowidth);
                }
            }
            let wrapped = row[Column(term.columns() - 1)].flags.contains(Flags::WRAPLINE);
            if wrapped {
                text.push_str(&chars);
            } else {
                text.push_str(chars.trim_end());
                text.push('\n');
            }
        }
        let kept = text.trim_end().len();
        text.truncate(kept);
        text
    }

    /// The terminal's size: columns and lines.
    pub fn grid_size(&self) -> (u16, u16) {
        (self.size.num_cols, self.size.num_lines)
    }

    /// Whether the program asked for application cursor keys (as vim and less do).
    pub fn app_cursor(&self) -> bool {
        self.mode.contains(TermMode::APP_CURSOR)
    }

    /// Sends `bytes` to the program, as if typed.
    pub fn type_bytes(&self, bytes: Vec<u8>) {
        if !bytes.is_empty() {
            self.write(bytes);
        }
    }

    /// Draws the banner in `rect`: one line with the path of the folder the shell is in, on a
    /// background a shade off the terminal's. Not editable. The folder is looked up at most
    /// twice a second, to keep frames cheap.
    pub fn show_banner(&mut self, ui: &Ui, rect: Rect) {
        const EVERY: std::time::Duration = std::time::Duration::from_millis(500);
        let now = std::time::Instant::now();
        let looked_up = match &self.folder {
            Some((at, _)) if now.duration_since(*at) < EVERY => *at,
            _ => {
                self.folder = Some((now, folder_name(self.cwd())));
                now
            }
        };
        // Asked on every frame: egui drops a delayed repaint when another frame comes first (the
        // shell's output right after a `cd`), and the banner would keep the old folder.
        ui.ctx().request_repaint_after((looked_up + EVERY).saturating_duration_since(now));
        let theme = self.view.theme();
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, banner_color(theme.foreground, theme.background));
        let text_color = banner_text(theme.background);
        let name = self.folder.as_ref().map_or("", |(_, name)| name.as_str());
        let mut job = egui::text::LayoutJob::single_section(name.to_owned(), egui::TextFormat::simple(crate::fonts::sans(13.0, false), text_color));
        job.wrap = egui::text::TextWrapping::truncate_at_width((rect.width() - 2.0 * PADDING).max(10.0));
        let galley = painter.layout_job(job);
        let at = egui::pos2(rect.left() + PADDING, rect.center().y - galley.size().y / 2.0);
        painter.galley(at, galley, text_color);
    }

    pub fn view(&self) -> &GridView {
        &self.view
    }

    pub fn set_theme(&mut self, theme: Theme) {
        self.view.set_theme(theme);
    }

    /// This pane's text size, in points (each pane has its own: ⌘+ / ⌘− / ⌘0).
    pub fn font_size(&self) -> f32 {
        self.view.font_size()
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
        // Start the grid on a whole pixel so glyphs stay sharp.
        let snap = |v: f32| (v * pixels_per_point).round() / pixels_per_point;
        let origin = egui::pos2(snap(inner.min.x), snap(inner.min.y));
        let response = ui.interact(rect, id, Sense::CLICK | Sense::DRAG);
        let hovered = response.contains_pointer();
        let pressed = hovered && ui.input(|input| input.pointer.any_pressed());
        // Mouse events must not be lost (a release would leave a selection or a program's
        // button stuck), so with any, wait for the terminal rather than skip the frame.
        let mouse_events = (hovered || self.mouse.selecting || self.mouse.reported_button.is_some())
            && ui.input(|input| input.events.iter().any(|e| matches!(e, UiEvent::PointerButton { .. } | UiEvent::PointerMoved(_))));

        // Never wait long for the reader thread: if it is busy parsing, paint what we have and
        // catch up next frame. After two frames in a row, wait (fairly) so output still shows.
        let term = self.term.clone();
        let waited = std::time::Instant::now();
        let guard = match term.try_lock_unfair() {
            Some(guard) => Some(guard),
            None if self.skipped_frames >= 2 || mouse_events => Some(term.lock()),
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
                let grid = Grid { origin, cell, columns: columns as usize, lines: lines as usize };
                if mouse_events {
                    self.mouse_input(ui, &mut term, rect, grid);
                }
                // The wheel scrolls the pane under the pointer, focused or not.
                if hovered {
                    self.scroll(ui, &mut term, grid);
                }
                self.hover_link = if hovered && ui.input(|input| input.modifiers.command) {
                    ui.input(|input| input.pointer.hover_pos()).and_then(|pos| link_at(&term, grid.hit(pos)))
                } else {
                    None
                };
                self.view.sync(&mut term);
                self.selected = selected_cells(&term, grid.lines);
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
        if self.hover_link.is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        } else if response.hovered() && !(mode.intersects(TermMode::MOUSE_MODE) && !ui.input(|input| input.modifiers.shift)) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
        }

        let laid_out = std::time::Instant::now();
        painter.fonts_mut(|fonts| self.view.layout(fonts));
        self.timings.layout = laid_out.elapsed();
        self.view.paint(&painter, origin, focused);
        self.paint_overlays(&painter, origin, cell);
        pressed
    }

    /// The selection, as a tint over its cells, and the underline of the link under the pointer.
    fn paint_overlays(&self, painter: &egui::Painter, origin: Pos2, cell: Vec2) {
        let theme = self.view.theme();
        let tint = theme.cursor.gamma_multiply(0.32);
        for &(line, first, last) in &self.selected {
            let top_left = origin + egui::vec2(first as f32 * cell.x, line as f32 * cell.y);
            painter.rect_filled(Rect::from_min_size(top_left, egui::vec2((last + 1 - first) as f32 * cell.x, cell.y)), 0.0, tint);
        }
        if let Some((line, columns, _)) = &self.hover_link {
            let y = origin.y + (*line as f32 + 1.0) * cell.y - 2.0;
            let x = origin.x + columns.start as f32 * cell.x..=origin.x + columns.end as f32 * cell.x;
            painter.hline(x, y, egui::Stroke::new(1.0, theme.cursor));
        }
    }

    /// Clicks, drags and moves: reported to the program if it asked for the mouse (unless ⇧ is
    /// held), else they select text. ⌘-click opens a link.
    fn mouse_input(&mut self, ui: &Ui, term: &mut Term<Listener>, rect: Rect, grid: Grid) {
        let mode = *term.mode();
        let shift = ui.input(|input| input.modifiers.shift);
        let report = mode.intersects(TermMode::MOUSE_MODE) && !shift;
        let encoding = encoding(mode);
        let offset = term.grid().display_offset();
        let point = |hit: CellHit| Point::new(Line(hit.line as i32 - offset as i32), Column(hit.column));
        let time = ui.input(|input| input.time);
        for event in ui.input(|input| input.events.clone()) {
            match event {
                UiEvent::PointerButton { pos, button, pressed, modifiers } => {
                    if pressed && !rect.contains(pos) {
                        continue;
                    }
                    let hit = grid.hit(pos);
                    if pressed && button == PointerButton::Primary && modifiers.command {
                        if let Some((_, _, url)) = link_at(term, hit) {
                            let _ = match mouse::to_open(&url) {
                                Some(mouse::Open::Url(url)) => std::process::Command::new("open").arg(url).spawn(),
                                Some(mouse::Open::Reveal(path)) => std::process::Command::new("open").arg("-R").arg(path).spawn(),
                                None => continue,
                            };
                        }
                        continue;
                    }
                    let code = match button {
                        PointerButton::Primary => mouse::LEFT,
                        PointerButton::Middle => mouse::MIDDLE,
                        PointerButton::Secondary => mouse::RIGHT,
                        _ => continue,
                    };
                    // Whether a press goes to the program or selects is decided when it goes
                    // down; its release goes the same way, even if ⇧ or the program's mouse
                    // mode changed in between (else the program would see a button held forever).
                    if !pressed && self.mouse.reported_button == Some(code) {
                        self.mouse.reported_button = None;
                        if mode.intersects(TermMode::MOUSE_MODE)
                            && let Some(bytes) = mouse::report(code, hit.column, hit.line, false, false, mouse_modifiers(modifiers), encoding)
                        {
                            self.write(bytes);
                        }
                        continue;
                    }
                    if pressed && report {
                        self.mouse.reported_button = Some(code);
                        self.mouse.selecting = false;
                        if let Some(bytes) = mouse::report(code, hit.column, hit.line, true, false, mouse_modifiers(modifiers), encoding) {
                            self.write(bytes);
                        }
                        continue;
                    }
                    if button != PointerButton::Primary {
                        continue;
                    }
                    if pressed {
                        // Clicks in a row on the same cell: 2 selects a word, 3 a line.
                        let clicks = match self.mouse.last_press {
                            Some((at, cell, clicks)) if time - at < 0.4 && cell == (hit.line, hit.column) => clicks % 3 + 1,
                            _ => 1,
                        };
                        self.mouse.last_press = Some((time, (hit.line, hit.column), clicks));
                        let kind = match clicks {
                            1 => SelectionType::Simple,
                            2 => SelectionType::Semantic,
                            _ => SelectionType::Lines,
                        };
                        term.selection = Some(Selection::new(kind, point(hit), hit.side));
                        self.mouse.selecting = true;
                        self.mouse.moved = false;
                        self.found = None;
                    } else if std::mem::take(&mut self.mouse.selecting) {
                        let single = self.mouse.last_press.is_some_and(|(_, _, clicks)| clicks == 1);
                        if single && !self.mouse.moved {
                            term.selection = None; // a plain click selects nothing
                        }
                    }
                }
                UiEvent::PointerMoved(pos) => {
                    let hit = grid.hit(pos);
                    if self.mouse.selecting {
                        if let Some(selection) = &mut term.selection {
                            selection.update(point(hit), hit.side);
                            self.mouse.moved = true;
                        }
                    } else if report || self.mouse.reported_button.is_some() {
                        if !mode.intersects(TermMode::MOUSE_MODE) {
                            continue;
                        }
                        if self.mouse.reported_cell == Some((hit.line, hit.column)) {
                            continue;
                        }
                        self.mouse.reported_cell = Some((hit.line, hit.column));
                        let modifiers = mouse_modifiers(ui.input(|input| input.modifiers));
                        let button = match self.mouse.reported_button {
                            Some(button) if mode.intersects(TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION) => button,
                            None if mode.contains(TermMode::MOUSE_MOTION) && rect.contains(pos) => mouse::NO_BUTTON,
                            _ => continue,
                        };
                        if let Some(bytes) = mouse::report(button, hit.column, hit.line, true, true, modifiers, encoding) {
                            self.write(bytes);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// The selected text, for ⌘C.
    pub fn selected_text(&self) -> Option<String> {
        self.term.lock().selection_to_string().filter(|text| !text.is_empty())
    }

    /// Finds `query` in the screen and the scrollback, selects the match and scrolls to it.
    /// `older`: search up (towards the history), else down. `again`: go on from the last match
    /// instead of starting from the bottom. Ok(false) when there is no match.
    pub fn find(&mut self, query: &str, older: bool, again: bool) -> Result<bool, String> {
        let mut term = self.term.lock();
        if query.is_empty() {
            term.selection = None;
            self.found = None;
            return Ok(true);
        }
        // Smart case: a query in lower case finds any case.
        let escaped = escape(query);
        let pattern = if query.chars().any(char::is_uppercase) { escaped } else { format!("(?i){escaped}") };
        let mut regex = RegexSearch::new(&pattern).map_err(|error| error.to_string())?;
        // Go on from the match as it is now: the term moves the selection when new output
        // scrolls the history, so it is still on the match, unlike the points saved with it.
        let last = if again { term.selection.as_ref().and_then(|selection| selection.to_range(&term)).map(|range| (range.start, range.end)) } else { None };
        let found = if older {
            let origin = match &last {
                Some((start, _)) => start.sub(&*term, Boundary::None, 1),
                None => Point::new(term.bottommost_line(), term.last_column()),
            };
            term.search_next(&mut regex, origin, Direction::Left, Side::Left, None)
        } else {
            let origin = match &last {
                Some((_, end)) => end.add(&*term, Boundary::None, 1),
                None => Point::new(term.topmost_line(), Column(0)),
            };
            term.search_next(&mut regex, origin, Direction::Right, Side::Right, None)
        };
        match &found {
            Some(range) => {
                let mut selection = Selection::new(SelectionType::Simple, *range.start(), Side::Left);
                selection.update(*range.end(), Side::Right);
                term.selection = Some(selection);
                term.scroll_to_point(*range.start());
            }
            None => term.selection = None,
        }
        self.found = found.clone();
        self.repaint_pending.store(false, Ordering::Release);
        Ok(found.is_some())
    }

    /// Leaves the search: the match stays selected, to copy it.
    pub fn end_find(&mut self) {
        self.found = None;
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

    /// Mouse wheel and trackpad: reported to programs that asked for the mouse; otherwise
    /// they scroll back through history, or, in full-screen programs like `less` and `vim`,
    /// send arrow keys as they expect.
    fn scroll(&mut self, ui: &Ui, term: &mut Term<Listener>, grid: Grid) {
        let delta = ui.input(|input| input.smooth_scroll_delta.y);
        if delta == 0.0 {
            return;
        }
        self.scroll_remainder += delta / grid.cell.y;
        let lines = self.scroll_remainder.trunc() as i32;
        self.scroll_remainder -= lines as f32;
        if lines == 0 {
            return;
        }
        let mode = *term.mode();
        let modifiers = ui.input(|input| input.modifiers);
        if mode.intersects(TermMode::MOUSE_MODE) && !modifiers.shift {
            let Some(pos) = ui.input(|input| input.pointer.hover_pos()) else { return };
            let hit = grid.hit(pos);
            let button = if lines > 0 { mouse::WHEEL_UP } else { mouse::WHEEL_DOWN };
            for _ in 0..lines.unsigned_abs() {
                if let Some(bytes) = mouse::report(button, hit.column, hit.line, true, false, mouse_modifiers(modifiers), encoding(mode)) {
                    self.write(bytes);
                }
            }
        } else if mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL) {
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
                // ⌘C: the selection to the clipboard.
                UiEvent::Copy => {
                    if let Some(text) = self.term.lock().selection_to_string().filter(|text| !text.is_empty()) {
                        ui.ctx().copy_text(text);
                    }
                    continue;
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

/// What the shell finds in its environment besides Termite's own: the terminal type, and a
/// UTF-8 language when Termite has none (as when it is opened from the Finder or the Dock).
fn shell_env() -> HashMap<String, String> {
    let mut env = HashMap::from([
        ("TERM".to_owned(), "xterm-256color".to_owned()),
        ("COLORTERM".to_owned(), "truecolor".to_owned()),
        ("TERM_PROGRAM".to_owned(), "Termite".to_owned()),
        ("TERM_PROGRAM_VERSION".to_owned(), env!("CARGO_PKG_VERSION").to_owned()),
    ]);
    if std::env::var_os("LANG").is_none() && std::env::var_os("LC_ALL").is_none() && std::env::var_os("LC_CTYPE").is_none() {
        env.insert("LANG".to_owned(), "en_US.UTF-8".to_owned());
    }
    env
}

/// Whether a colour is dark (a dark theme's background).
fn is_dark(color: egui::Color32) -> bool {
    (color.r() as u32 * 299 + color.g() as u32 * 587 + color.b() as u32 * 114) / 1000 < 128
}

/// The banner's background: the terminal's, a little brighter. On a dark theme it moves 10%
/// towards the text colour; on a light one, which is already bright, 3% (a faint shade, so the
/// strip still shows).
fn banner_color(foreground: egui::Color32, background: egui::Color32) -> egui::Color32 {
    let amount = if is_dark(background) { 0.10 } else { 0.03 };
    let mix = |text: u8, back: u8| ((back as f32) + (text as f32 - back as f32) * amount).round() as u8;
    egui::Color32::from_rgb(mix(foreground.r(), background.r()), mix(foreground.g(), background.g()), mix(foreground.b(), background.b()))
}

/// The banner's text: orange, lighter on a dark background, deeper on a light one so it
/// stays readable.
fn banner_text(background: egui::Color32) -> egui::Color32 {
    if is_dark(background) { egui::Color32::from_rgb(0xF0, 0x9A, 0x5C) } else { egui::Color32::from_rgb(0xC2, 0x5A, 0x14) }
}

/// What the banner says for `cwd`: its path, with "~" for the home folder.
fn folder_name(cwd: Option<PathBuf>) -> String {
    let Some(cwd) = cwd else { return String::new() };
    if let Some(home) = std::env::var_os("HOME")
        && let Ok(rest) = cwd.strip_prefix(&home)
    {
        return if rest.as_os_str().is_empty() { "~".to_owned() } else { format!("~/{}", rest.display()) };
    }
    cwd.display().to_string()
}

/// Where the grid is drawn, to turn pointer positions into cells.
#[derive(Clone, Copy)]
struct Grid {
    origin: Pos2,
    cell: Vec2,
    columns: usize,
    lines: usize,
}

impl Grid {
    /// The cell at `pos`, clamped to the grid (a drag past the edge stays on the edge cell).
    fn hit(&self, pos: Pos2) -> CellHit {
        let x = ((pos.x - self.origin.x) / self.cell.x).max(0.0);
        let y = ((pos.y - self.origin.y) / self.cell.y).max(0.0);
        let column = (x as usize).min(self.columns - 1);
        let side = if x as usize >= self.columns || x.fract() >= 0.5 { Side::Right } else { Side::Left };
        CellHit { line: (y as usize).min(self.lines - 1), column, side }
    }
}

fn encoding(mode: TermMode) -> mouse::Encoding {
    if mode.contains(TermMode::SGR_MOUSE) {
        mouse::Encoding::Sgr
    } else if mode.contains(TermMode::UTF8_MOUSE) {
        mouse::Encoding::Utf8
    } else {
        mouse::Encoding::Normal
    }
}

fn mouse_modifiers(modifiers: egui::Modifiers) -> mouse::Modifiers {
    mouse::Modifiers { shift: modifiers.shift, alt: modifiers.alt, ctrl: modifiers.ctrl }
}

/// The selection's cells on screen, row by row.
fn selected_cells(term: &Term<Listener>, lines: usize) -> Vec<(usize, usize, usize)> {
    let Some(range) = term.selection.as_ref().and_then(|selection| selection.to_range(term)) else { return Vec::new() };
    let offset = term.grid().display_offset() as i32;
    let last_column = term.columns() - 1;
    let first_line = range.start.line.0 + offset;
    let last_line = range.end.line.0 + offset;
    (first_line.max(0)..=last_line.min(lines as i32 - 1))
        .map(|line| {
            let (first, last) = if range.is_block {
                (range.start.column.0, range.end.column.0)
            } else {
                (
                    if line == first_line { range.start.column.0 } else { 0 },
                    if line == last_line { range.end.column.0 } else { last_column },
                )
            };
            (line as usize, first, last.min(last_column))
        })
        .collect()
}

/// The link at `hit`: an OSC 8 hyperlink if the program wrote one, else a web address in the
/// text. Its line, its columns, its address.
fn link_at(term: &Term<Listener>, hit: CellHit) -> Option<(usize, std::ops::Range<usize>, String)> {
    let offset = term.grid().display_offset() as i32;
    let row = &term.grid()[Line(hit.line as i32 - offset)];
    let columns = term.columns();
    if let Some(link) = row[Column(hit.column)].hyperlink() {
        let same = |column: usize| row[Column(column)].hyperlink().is_some_and(|other| other == link);
        let start = (0..=hit.column).rev().take_while(|&c| same(c)).last().unwrap_or(hit.column);
        let end = (hit.column..columns).take_while(|&c| same(c)).last().unwrap_or(hit.column) + 1;
        // A link Termite won't open isn't shown as one either.
        let uri = link.uri().to_owned();
        return mouse::to_open(&uri).is_some().then_some((hit.line, start..end, uri));
    }
    let text: Vec<char> = (0..columns).map(|column| row[Column(column)].c).collect();
    let range = mouse::link_at(&text, hit.column)?;
    let url: String = text[range.clone()].iter().collect();
    mouse::to_open(&url).is_some().then_some((hit.line, range, url))
}

/// `text` as a regular expression that matches it literally.
fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        if "\\.+*?()|[]{}^$#&-~".contains(c) {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    escaped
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
    fn the_banner_names_the_folder() {
        assert_eq!(folder_name(Some("/usr/share".into())), "/usr/share");
        assert_eq!(folder_name(Some("/".into())), "/");
        assert_eq!(folder_name(None), "");
        if let Some(home) = std::env::var_os("HOME") {
            let home = PathBuf::from(home);
            assert_eq!(folder_name(Some(home.clone())), "~");
            assert_eq!(folder_name(Some(home.join("work/termite"))), "~/work/termite");
        }
        let dark = banner_color(egui::Color32::WHITE, egui::Color32::BLACK);
        assert!(dark.r() > 15 && dark.r() < 35, "a shade lighter than black");
        assert!(banner_text(egui::Color32::BLACK).r() > banner_text(egui::Color32::WHITE).r(), "lighter orange on dark");
    }

    #[test]
    fn knows_the_folder_its_shell_is_in() {
        let ctx = egui::Context::default();
        let command = ["/bin/sh", "-c", "cd /usr/share && sleep 3"].map(String::from).to_vec();
        let pane = Pane::spawn(&ctx, Some(command), None, Theme::LIGHT, 13.0).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(700));
        assert_eq!(pane.cwd(), Some(PathBuf::from("/usr/share")));
    }

    #[test]
    fn the_banner_keeps_asking_for_its_next_look_up() {
        // egui forgets a delayed repaint once another frame runs, and the shell's output brings
        // one right after a `cd`: every frame must ask again, or the banner shows the old folder
        // until something else happens.
        let shell = egui::Context::default(); // the pane's own repaints go here, not to `ui`
        let command = ["/bin/sh", "-c", "sleep 3"].map(String::from).to_vec();
        let mut pane = Pane::spawn(&shell, Some(command), None, Theme::LIGHT, 13.0).unwrap();
        let ctx = egui::Context::default();
        let mut frame = |time: f64| {
            let input = egui::RawInput { time: Some(time), ..Default::default() };
            let mut output = ctx.run_ui(input, |ui| pane.show_banner(ui, Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(300.0, BANNER_HEIGHT))));
            output.textures_delta.clear();
            output.viewport_output.remove(&egui::ViewportId::ROOT).unwrap().repaint_delay
        };
        // egui's first two frames repaint at once whatever is asked; the folder is looked up
        // in the first, and the third is one between look-ups.
        frame(0.0);
        frame(0.1);
        let delay = frame(0.2);
        assert!(delay <= std::time::Duration::from_millis(500), "a frame between look-ups must ask for the next one");
        assert!(delay > std::time::Duration::ZERO, "but not repaint without pause");
    }

    #[test]
    fn finds_text_and_selects_it_for_copying() {
        let ctx = egui::Context::default();
        let command = ["/bin/sh", "-c", "printf 'one Two three\\nfour two five\\n'; sleep 3"].map(String::from).to_vec();
        let mut pane = Pane::spawn(&ctx, Some(command), None, Theme::LIGHT, 13.0).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(700));
        // Lower case finds any case; the newest match comes first.
        assert_eq!(pane.find("two", true, false), Ok(true));
        assert_eq!(pane.selected_text().as_deref(), Some("two"));
        assert_eq!(pane.find("two", true, true), Ok(true));
        assert_eq!(pane.selected_text().as_deref(), Some("Two"));
        // A capital letter makes the case count; special characters are taken literally.
        assert_eq!(pane.find("TWO", true, false), Ok(false));
        assert_eq!(pane.find("e (", true, false), Ok(false));
        assert_eq!(pane.selected_text(), None);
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

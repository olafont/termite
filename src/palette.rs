//! The command list, in the style of Claude Code's slash commands: double-press ⌘ and a prompt
//! opens at the bottom of the pane, with the commands listed under it. Type to filter, ↑↓ to
//! choose, Tab to complete, Enter to run, Esc to close.

use egui::{Align2, Event, Key, Modifiers, Painter, Rect, Stroke, Vec2, pos2, vec2};

use crate::commands::{self, Command};
use crate::fonts;
use crate::theme::{Theme, dim};

/// Longest a ⌘ press can be held and still count as a tap, and longest between two taps.
const TAP: f64 = 0.35;
const BETWEEN_TAPS: f64 = 0.45;
const PADDING: f32 = 8.0;

/// Notices ⌘ (or, with `DoubleTap::control()`, Control) pressed twice quickly on its own (no
/// other key or click in between).
#[derive(Default)]
pub struct DoubleTap {
    /// Watch Control rather than ⌘.
    control: bool,
    /// When ⌘ went down, while it is down and nothing else happened.
    down_at: Option<f64>,
    clean: bool,
    last_tap: Option<f64>,
}

impl DoubleTap {
    /// Watches the Control key.
    pub fn control() -> Self {
        Self { control: true, ..Self::default() }
    }

    /// Feeds one frame's events (all stamped `time`); true when this frame completes a double tap.
    pub fn update(&mut self, events: &[Event], time: f64) -> bool {
        let mut fired = false;
        for event in events {
            match event {
                Event::ModifiersChanged(modifiers) => {
                    let (down, only_cmd) = if self.control {
                        (modifiers.ctrl, modifiers.ctrl && !modifiers.shift && !modifiers.alt && !modifiers.mac_cmd)
                    } else {
                        (modifiers.mac_cmd, modifiers.mac_cmd && !modifiers.shift && !modifiers.alt && !modifiers.ctrl)
                    };
                    if down {
                        if self.down_at.is_none() {
                            self.down_at = Some(time);
                            self.clean = only_cmd;
                        } else if !only_cmd {
                            self.clean = false;
                        }
                    } else if let Some(down_at) = self.down_at.take() {
                        let tap = self.clean && time - down_at <= TAP && *modifiers == Modifiers::NONE;
                        if !tap {
                            self.last_tap = None;
                        } else if self.last_tap.is_some_and(|last| time - last <= BETWEEN_TAPS) {
                            self.last_tap = None;
                            fired = true;
                        } else {
                            self.last_tap = Some(time);
                        }
                    }
                }
                // egui also reports the modifier keys themselves (⌘ is `SuperLeft`) as key
                // events; those are tracked by `ModifiersChanged` above.
                Event::Key { key, .. } if is_modifier(*key) => {}
                Event::Key { .. } | Event::Text(_) | Event::PointerButton { .. } | Event::Paste(_) | Event::Copy | Event::Cut => {
                    self.clean = false;
                    self.last_tap = None;
                }
                _ => {}
            }
        }
        fired
    }
}

fn is_modifier(key: Key) -> bool {
    matches!(
        key,
        Key::SuperLeft | Key::SuperRight | Key::ShiftLeft | Key::ShiftRight | Key::ControlLeft | Key::ControlRight | Key::AltLeft | Key::AltRight
    )
}

pub enum Outcome {
    Stay,
    Close,
    Run(&'static Command, String),
}

#[derive(Default)]
pub struct Palette {
    query: String,
    selected: usize,
    /// What went wrong with the last command run, shown under the prompt.
    pub error: Option<String>,
}

impl Palette {
    pub fn handle(&mut self, events: Vec<Event>) -> Outcome {
        for event in events {
            let matches = commands::matching(&self.query);
            match event {
                Event::Text(text) | Event::Paste(text) => {
                    self.query.extend(text.chars().filter(|c| !c.is_control()));
                    self.edited();
                }
                Event::Key { key, pressed: true, modifiers, .. } => match key {
                    Key::Escape => return Outcome::Close,
                    Key::Backspace if modifiers.mac_cmd || modifiers.alt => {
                        self.query.clear();
                        self.edited();
                    }
                    Key::Backspace => {
                        self.query.pop();
                        self.edited();
                    }
                    Key::ArrowDown if !matches.is_empty() => self.selected = (self.selected + 1) % matches.len(),
                    Key::ArrowUp if !matches.is_empty() => self.selected = (self.selected + matches.len() - 1) % matches.len(),
                    Key::Tab => {
                        if let Some(command) = matches.get(self.selected) {
                            self.query = format!("{} ", command.name);
                            self.edited();
                        }
                    }
                    Key::Enter => {
                        if let Some(command) = matches.get(self.selected) {
                            return Outcome::Run(command, commands::arguments(&self.query).to_owned());
                        }
                    }
                    _ => {}
                },
                _ => {}
            }
        }
        Outcome::Stay
    }

    pub fn with_query(query: &str) -> Self {
        Self { query: query.to_owned(), ..Self::default() }
    }

    fn edited(&mut self) {
        self.selected = 0;
        self.error = None;
    }

    /// Draws the list over the bottom of `pane`, in the terminal's font and colours.
    pub fn paint(&self, painter: &Painter, pane: Rect, theme: &Theme, font_size: f32, cell: Vec2) {
        let font = fonts::mono(font_size, false, false);
        let bold = fonts::mono(font_size, true, false);
        let faint = dim(theme.foreground, theme.background);
        let rule = dim(faint, theme.background);
        let accent = theme.cursor;

        let matches = commands::matching(&self.query);
        let rows = 1 + self.error.is_some() as usize + matches.len().max(1);
        let height = cell.y * (rows as f32 + 1.0) + 2.0 * PADDING;
        let card = Rect::from_min_max(pos2(pane.left(), pane.bottom() - height), pane.max);
        painter.rect_filled(card, 0.0, theme.background);
        painter.hline(card.x_range(), card.top(), Stroke::new(1.0, rule));

        let x = card.left() + PADDING;
        let mut y = card.top() + PADDING;
        let line = |y: f32| pos2(x, y + cell.y / 2.0);

        // The prompt: › query▌
        painter.text(line(y), Align2::LEFT_CENTER, "›", bold.clone(), accent);
        let typed = painter.text(line(y) + vec2(2.0 * cell.x, 0.0), Align2::LEFT_CENTER, &self.query, font.clone(), theme.foreground);
        let caret = Rect::from_min_size(pos2(typed.right(), y + 2.0), vec2(cell.x, cell.y - 4.0));
        painter.rect_filled(caret, 0.0, accent);
        y += cell.y;
        painter.hline(card.left()..=card.right(), y + cell.y / 2.0, Stroke::new(1.0, rule));
        y += cell.y;

        if let Some(error) = &self.error {
            painter.text(line(y) + vec2(2.0 * cell.x, 0.0), Align2::LEFT_CENTER, format!("✗ {error}"), font.clone(), theme.ansi[1]);
            y += cell.y;
        }
        if matches.is_empty() {
            painter.text(line(y) + vec2(2.0 * cell.x, 0.0), Align2::LEFT_CENTER, "No matching command", font.clone(), faint);
        }
        let name_width = commands::COMMANDS.iter().map(|c| c.name.len() + c.args.len() + 2).max().unwrap_or(0) + 3;
        for (i, command) in matches.iter().enumerate() {
            let selected = i == self.selected;
            let (name_color, text_color) = if selected { (accent, accent) } else { (theme.foreground, faint) };
            let start = line(y) + vec2(2.0 * cell.x, 0.0);
            let name = painter.text(start, Align2::LEFT_CENTER, format!("/{}", command.name), if selected { bold.clone() } else { font.clone() }, name_color);
            painter.text(pos2(name.right() + cell.x, start.y), Align2::LEFT_CENTER, command.args, font.clone(), faint);
            let description_x = start.x + name_width as f32 * cell.x;
            painter.text(pos2(description_x, start.y), Align2::LEFT_CENTER, command.description, font.clone(), text_color);
            y += cell.y;
        }
    }
}

/// A yes-or-no question over the bottom of `area`, in the style of the command list:
/// `question`, then `detail` and the keys to answer with.
pub fn paint_question(painter: &Painter, area: Rect, theme: &Theme, font_size: f32, cell: Vec2, question: &str, detail: &str) {
    let font = fonts::mono(font_size, false, false);
    let bold = fonts::mono(font_size, true, false);
    let faint = dim(theme.foreground, theme.background);
    let height = cell.y * 3.0 + 2.0 * PADDING;
    let card = Rect::from_min_max(pos2(area.left(), area.bottom() - height), area.max);
    painter.rect_filled(card, 0.0, theme.background);
    painter.hline(card.x_range(), card.top(), Stroke::new(1.0, dim(faint, theme.background)));
    let line = |row: f32| pos2(card.left() + PADDING, card.top() + PADDING + cell.y * (row + 0.5));
    let indent = vec2(2.0 * cell.x, 0.0);
    painter.text(line(0.0), Align2::LEFT_CENTER, "?", bold.clone(), theme.cursor);
    painter.text(line(0.0) + indent, Align2::LEFT_CENTER, question, bold, theme.foreground);
    painter.text(line(1.0) + indent, Align2::LEFT_CENTER, detail, font.clone(), faint);
    painter.text(line(2.0) + indent, Align2::LEFT_CENTER, "Enter to close · Esc to cancel", font, theme.cursor);
}

/// The find bar over the bottom of `area`: what is searched for, then the keys, or why
/// nothing was found.
pub fn paint_find(painter: &Painter, area: Rect, theme: &Theme, font_size: f32, cell: Vec2, query: &str, status: Option<&str>) {
    let font = fonts::mono(font_size, false, false);
    let bold = fonts::mono(font_size, true, false);
    let faint = dim(theme.foreground, theme.background);
    let height = cell.y * 2.0 + 2.0 * PADDING;
    let card = Rect::from_min_max(pos2(area.left(), area.bottom() - height), area.max);
    painter.rect_filled(card, 0.0, theme.background);
    painter.hline(card.x_range(), card.top(), Stroke::new(1.0, dim(faint, theme.background)));
    let line = |row: f32| pos2(card.left() + PADDING, card.top() + PADDING + cell.y * (row + 0.5));
    let indent = vec2(2.0 * cell.x, 0.0);
    painter.text(line(0.0), Align2::LEFT_CENTER, "/", bold.clone(), theme.cursor);
    let typed = painter.text(line(0.0) + indent, Align2::LEFT_CENTER, query, bold, theme.foreground);
    // A bar cursor after what was typed.
    let x = if query.is_empty() { line(0.0).x + indent.x } else { typed.right() + 1.0 };
    painter.vline(x, line(0.0).y - cell.y * 0.4..=line(0.0).y + cell.y * 0.4, Stroke::new(1.5, theme.cursor));
    match status {
        Some(status) => painter.text(line(1.0) + indent, Align2::LEFT_CENTER, status, font, theme.ansi[1]),
        None => painter.text(line(1.0) + indent, Align2::LEFT_CENTER, "Enter: older · ⇧Enter: newer · Esc: close", font, faint),
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd(down: bool) -> Event {
        Event::ModifiersChanged(if down { Modifiers::MAC_CMD | Modifiers::COMMAND } else { Modifiers::NONE })
    }

    fn key() -> Event {
        Event::Key { key: Key::C, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::COMMAND }
    }

    #[test]
    fn the_control_watcher_fires_on_control_only() {
        let ctrl = |down: bool| Event::ModifiersChanged(if down { Modifiers::CTRL } else { Modifiers::NONE });
        let mut tap = DoubleTap::control();
        assert!(!tap.update(&[ctrl(true)], 0.0));
        assert!(!tap.update(&[ctrl(false)], 0.1));
        assert!(!tap.update(&[ctrl(true)], 0.2));
        assert!(tap.update(&[ctrl(false)], 0.3));
        // ⌘ taps don't count, nor does Control+C.
        let mut tap = DoubleTap::control();
        assert!(!tap.update(&[cmd(true), cmd(false), cmd(true), cmd(false)], 0.0));
        assert!(!tap.update(&[ctrl(true)], 1.0));
        assert!(!tap.update(&[key(), ctrl(false)], 1.1));
        assert!(!tap.update(&[ctrl(true)], 1.2));
        assert!(!tap.update(&[ctrl(false)], 1.3), "the first tap had a key in it");
        // And the ⌘ watcher ignores Control.
        let mut tap = DoubleTap::default();
        assert!(!tap.update(&[ctrl(true), ctrl(false), ctrl(true), ctrl(false)], 0.0));
    }

    #[test]
    fn fires_on_two_quick_taps() {
        let mut tap = DoubleTap::default();
        assert!(!tap.update(&[cmd(true)], 0.0));
        assert!(!tap.update(&[cmd(false)], 0.1));
        assert!(!tap.update(&[cmd(true)], 0.2));
        assert!(tap.update(&[cmd(false)], 0.3));
        // A third tap starts over rather than firing again.
        assert!(!tap.update(&[cmd(true), cmd(false)], 0.4));
    }

    /// What egui really sends for one ⌘ press: the modifier change and a key event for ⌘ itself.
    fn cmd_key(down: bool) -> [Event; 2] {
        let modifiers = if down { Modifiers::MAC_CMD | Modifiers::COMMAND } else { Modifiers::NONE };
        [
            cmd(down),
            Event::Key { key: Key::SuperLeft, physical_key: Some(Key::SuperLeft), pressed: down, repeat: false, modifiers },
        ]
    }

    #[test]
    fn fires_with_the_key_events_egui_sends_for_cmd() {
        let mut tap = DoubleTap::default();
        assert!(!tap.update(&cmd_key(true), 0.0));
        assert!(!tap.update(&cmd_key(false), 0.08));
        assert!(!tap.update(&cmd_key(true), 0.18));
        assert!(tap.update(&cmd_key(false), 0.26));
    }

    #[test]
    fn ignores_shortcuts_slow_taps_and_long_presses() {
        let mut tap = DoubleTap::default();
        // ⌘C in between: not a double tap.
        tap.update(&[cmd(true)], 0.0);
        tap.update(&[cmd(false)], 0.1);
        tap.update(&[cmd(true), key()], 0.2);
        assert!(!tap.update(&[cmd(false)], 0.3));
        // Taps too far apart.
        tap.update(&[cmd(true), cmd(false)], 1.0);
        assert!(!tap.update(&[cmd(true), cmd(false)], 2.0));
        // Held too long.
        let mut tap = DoubleTap::default();
        tap.update(&[cmd(true), cmd(false)], 0.0);
        tap.update(&[cmd(true)], 0.1);
        assert!(!tap.update(&[cmd(false)], 0.9));
    }

    #[test]
    fn enter_runs_the_chosen_command_with_its_arguments() {
        let mut palette = Palette::default();
        let enter = Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
        let outcome = palette.handle(vec![Event::Text("github pulls".into()), enter]);
        assert!(matches!(outcome, Outcome::Run(command, args) if command.name == "github" && args == "pulls"));
    }
}

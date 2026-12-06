//! The bar across the top of the window: dark navy, with the tabs (the active one in white on
//! a lighter pill, with its ×), a + for a new tab, and at the right the button for a new pane.
//! It replaces the macOS title bar (see `title_bar.rs`), whose traffic lights stay at its left.

use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{Align, Color32, CornerRadius, Layout, Pos2, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};

use crate::theme::Choice;
use crate::{fonts, title_bar};

pub const NAVY: Color32 = Color32::from_rgb(0x1b, 0x24, 0x33);
const TEXT: Color32 = Color32::from_rgb(0xf2, 0xf4, 0xf7);
const DIMMED: Color32 = Color32::from_rgb(0x9a, 0xa5, 0xb5);
const ACCENT: Color32 = Color32::from_rgb(0x5b, 0x8d, 0xef);
const ICON: Color32 = Color32::from_rgb(0xd5, 0xdb, 0xe4);
const TAB_HEIGHT: f32 = 24.0;
const TAB_MAX_WIDTH: f32 = 200.0;
const TAB_MIN_WIDTH: f32 = 70.0;
/// Room kept at the right for the theme button and the two new-pane buttons.
const RIGHT_BUTTONS: f32 = 118.0;

/// What the user did in the bar this frame.
#[derive(Default)]
pub struct BarResponse {
    /// A new pane to the right (⌘D).
    pub new_pane: bool,
    /// A new pane below (⇧⌘D).
    pub new_pane_below: bool,
    pub new_tab: bool,
    pub select: Option<usize>,
    pub close: Option<usize>,
    /// A tab was dragged from one place to another: (from, to).
    pub moved: Option<(usize, usize)>,
    /// A tab was double-clicked: its name is to be edited.
    pub rename: Option<usize>,
    /// The name being edited is done with: kept (true, Enter or a click elsewhere) or not (Esc).
    pub rename_done: Option<bool>,
    /// A theme was picked in the theme menu.
    pub theme: Option<Choice>,
    /// "Edit custom colours…" was picked.
    pub edit_custom: bool,
    /// "Let agents connect" was clicked.
    pub toggle_agents: bool,
}

/// What the theme menu shows: the current choice, and the Custom file's error if it has one.
pub struct ThemeMenu<'a> {
    pub current: Choice,
    pub error: Option<&'a str>,
    /// Open the menu now, without a click (for screenshots).
    pub open: bool,
    /// Whether agents may connect (MCP), and why the server couldn't start if it couldn't.
    pub agents: bool,
    pub agents_error: Option<&'a str>,
}

/// A tab name being edited.
pub struct Rename {
    pub index: usize,
    pub text: String,
    /// Whether the field has had the keyboard yet (it gets it, with all its text selected,
    /// on its first frame).
    pub started: bool,
}

/// Draws the bar in `bar` with one tab per title, `active` being the one shown, and the field
/// for a tab's new name when one is being edited. `keys` name the tabs for good (unlike their
/// places, which change as they are dragged), one per title.
pub fn show(ui: &mut Ui, bar: Rect, titles: &[String], keys: &[u64], active: usize, mut renaming: Option<&mut Rename>, theme: ThemeMenu) -> BarResponse {
    let mut response = BarResponse::default();
    ui.painter().rect_filled(bar, 0.0, NAVY);
    title_bar::show(ui, bar, ui.make_persistent_id("window-bar"), |ui| {
        let left = ui.max_rect().left();
        let space = (bar.right() - RIGHT_BUTTONS - left - 32.0).max(0.0);
        let width = (space / titles.len().max(1) as f32).clamp(TAB_MIN_WIDTH, TAB_MAX_WIDTH);
        let mut x = left;
        for (index, title) in titles.iter().enumerate() {
            let rect = Rect::from_min_size(pos2(x, bar.center().y - TAB_HEIGHT / 2.0), vec2(width, TAB_HEIGHT));
            match renaming.as_deref_mut().filter(|rename| rename.index == index) {
                Some(rename) => response.rename_done = rename_field(ui, rect, rename),
                None => {
                    let (click, dragged) = tab(ui, rect, title, index == active, keys.get(index).copied().unwrap_or(index as u64));
                    match click {
                        TabClick::Select => response.select = Some(index),
                        TabClick::Close => response.close = Some(index),
                        TabClick::Rename => response.rename = Some(index),
                        TabClick::None => {}
                    }
                    // Dragged: the tab takes the place under the pointer, the others make room.
                    if let Some(x) = dragged {
                        let to = (((x - left) / (width + 4.0)).floor().max(0.0) as usize).min(titles.len() - 1);
                        if to != index {
                            response.moved = Some((index, to));
                        }
                    }
                }
            }
            x += width + 4.0;
        }
        let plus = Rect::from_min_size(pos2(x, bar.center().y - 12.0), vec2(24.0, 24.0));
        response.new_tab = icon_button(ui, plus, "plus", "New tab (⌘T)", plus_icon).clicked();

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add_space(8.0);
            let (rect, _) = ui.allocate_exact_size(vec2(28.0, 24.0), Sense::hover());
            response.new_pane = icon_button(ui, rect, "split", "New pane to the right (⌘D)", split_icon).clicked();
            ui.add_space(2.0);
            let (rect, _) = ui.allocate_exact_size(vec2(28.0, 24.0), Sense::hover());
            response.new_pane_below = icon_button(ui, rect, "split-below", "New pane below (⇧⌘D)", split_below_icon).clicked();
            ui.add_space(6.0);
            let (rect, _) = ui.allocate_exact_size(vec2(28.0, 24.0), Sense::hover());
            let button = icon_button(ui, rect, "theme", "Theme", theme_icon);
            theme_menu(&button, &theme, &mut response);
        });
    });
    response
}

enum TabClick {
    None,
    Select,
    Close,
    Rename,
}

/// The field for a tab's new name, in place of the tab. Some(true) when done (Enter, or a
/// click elsewhere), Some(false) when cancelled (Esc).
fn rename_field(ui: &mut Ui, rect: Rect, rename: &mut Rename) -> Option<bool> {
    ui.painter().rect_filled(rect, CornerRadius::same(6), Color32::from_white_alpha(34));
    ui.painter().rect_stroke(rect, CornerRadius::same(6), Stroke::new(1.0, ACCENT), egui::StrokeKind::Inside);
    let field = egui::TextEdit::singleline(&mut rename.text)
        .id(ui.make_persistent_id("tab-rename"))
        .frame(egui::Frame::NONE)
        .font(fonts::sans(12.0, true))
        .text_color(TEXT)
        .align(egui::Align2::LEFT_CENTER);
    let inner = rect.shrink2(vec2(10.0, 0.0));
    let mut output = ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| field.show(ui)).inner;
    if !rename.started {
        rename.started = true;
        output.response.request_focus();
        let all = egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(rename.text.chars().count()));
        output.state.cursor.set_char_range(Some(all));
        output.state.store(ui.ctx(), output.response.id);
        return None;
    }
    if output.response.lost_focus() || !output.response.has_focus() {
        return Some(!ui.input(|input| input.key_pressed(egui::Key::Escape)));
    }
    None
}

/// One tab: its title, cut with … when too long, and a × (always on the active tab, on hover
/// on the others). Also returns the pointer's x while the tab is being dragged.
fn tab(ui: &mut Ui, rect: Rect, title: &str, active: bool, key: u64) -> (TabClick, Option<f32>) {
    let response = ui.interact(rect, ui.make_persistent_id(("tab", key)), Sense::CLICK | Sense::DRAG);
    let close_rect = Rect::from_center_size(pos2(rect.right() - 12.0, rect.center().y), vec2(16.0, 16.0));
    let close = ui.interact(close_rect, ui.make_persistent_id(("tab-close", key)), Sense::CLICK);
    let dragged = response.dragged().then(|| response.interact_pointer_pos().map(|pos| pos.x)).flatten();
    if response.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    }
    if response.drag_started() && !active {
        // Selected and, already, moved: `App::select_and_move_tab` selects first, by the place
        // the tab had when pressed. Still painted (`tab_click` draws it); no click ends on the
        // frame a drag starts.
        let _ = tab_click(ui, rect, title, active, &response, &close);
        return (TabClick::Select, dragged);
    }
    let click = tab_click(ui, rect, title, active, &response, &close);
    (click, dragged)
}

fn tab_click(ui: &Ui, rect: Rect, title: &str, active: bool, response: &egui::Response, close: &egui::Response) -> TabClick {
    let close_rect = close.rect;
    let hovered = response.hovered() || close.hovered();

    let fill = if active {
        Color32::from_white_alpha(34)
    } else if hovered {
        Color32::from_white_alpha(16)
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, CornerRadius::same(6), fill);

    let show_close = active || hovered;
    let text_width = rect.width() - 20.0 - if show_close { 16.0 } else { 0.0 };
    let color = if active { TEXT } else { DIMMED };
    let mut job = LayoutJob::single_section(title.to_owned(), TextFormat::simple(fonts::sans(12.0, active), color));
    job.wrap = TextWrapping::truncate_at_width(text_width.max(10.0));
    let galley = ui.painter().layout_job(job);
    let at = Pos2::new(rect.left() + 10.0, rect.center().y - galley.size().y / 2.0);
    ui.painter().galley(at, galley, color);

    if show_close {
        if close.hovered() {
            ui.painter().rect_filled(close_rect, CornerRadius::same(4), Color32::from_white_alpha(30));
        }
        let c = close_rect.center();
        let stroke = Stroke::new(1.2, if active { TEXT } else { DIMMED });
        ui.painter().line_segment([c + vec2(-3.5, -3.5), c + vec2(3.5, 3.5)], stroke);
        ui.painter().line_segment([c + vec2(-3.5, 3.5), c + vec2(3.5, -3.5)], stroke);
        if close.clicked() {
            return TabClick::Close;
        }
    }
    if response.double_clicked() {
        return TabClick::Rename;
    }
    if response.middle_clicked() {
        return TabClick::Close;
    }
    if response.clicked() && !active {
        return TabClick::Select;
    }
    TabClick::None
}

/// A borderless button showing `icon`, with a light pill behind it on hover.
fn icon_button(ui: &mut Ui, rect: Rect, id: &str, tooltip: &str, icon: fn(&egui::Painter, Rect)) -> egui::Response {
    let response = ui.interact(rect, ui.make_persistent_id(("bar-button", id)), Sense::CLICK);
    if response.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(6), Color32::from_white_alpha(28));
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    icon(ui.painter(), rect);
    response.on_hover_text(RichText::new(tooltip).size(12.0))
}

/// Two panes side by side: a rounded rectangle with a line down its middle.
fn split_icon(painter: &egui::Painter, rect: Rect) {
    let frame = Rect::from_center_size(rect.center(), vec2(15.0, 12.0));
    let stroke = Stroke::new(1.3, ICON);
    painter.rect_stroke(frame, CornerRadius::same(2), stroke, egui::StrokeKind::Inside);
    let x = frame.center().x;
    painter.line_segment([pos2(x, frame.top()), pos2(x, frame.bottom())], stroke);
}

/// Two panes one above the other: a rounded rectangle with a line across its middle.
fn split_below_icon(painter: &egui::Painter, rect: Rect) {
    let frame = Rect::from_center_size(rect.center(), vec2(15.0, 12.0));
    let stroke = Stroke::new(1.3, ICON);
    painter.rect_stroke(frame, CornerRadius::same(2), stroke, egui::StrokeKind::Inside);
    let y = frame.center().y;
    painter.line_segment([pos2(frame.left(), y), pos2(frame.right(), y)], stroke);
}

/// The theme menu, opened by clicking the theme button: Light, Dark, Custom, and a way to
/// edit the Custom colours.
fn theme_menu(button: &egui::Response, theme: &ThemeMenu, response: &mut BarResponse) {
    if theme.open {
        egui::Popup::open_id(&button.ctx, egui::Popup::default_response_id(button));
    }
    egui::Popup::menu(button).gap(6.0).show(|ui| {
        ui.set_min_width(170.0);
        ui.style_mut().override_font_id = Some(fonts::sans(12.0, false));
        for choice in Choice::ALL {
            if ui.selectable_label(choice == theme.current, choice.label()).clicked() {
                response.theme = Some(choice);
            }
        }
        ui.separator();
        if ui.button("Edit custom colours…").on_hover_text("Opens the Custom theme's file in RustyText").clicked() {
            response.edit_custom = true;
        }
        if let Some(error) = theme.error {
            ui.separator();
            ui.label(RichText::new(error).size(11.0).color(Color32::from_rgb(0xf0, 0x7f, 0x88)));
        }
        ui.separator();
        let mut agents = theme.agents;
        let hint = format!("Lets AI agents on this Mac (Claude Code…) read and type in Termite's panes, over MCP at {}", crate::mcp::url());
        if ui.checkbox(&mut agents, "Let agents connect").on_hover_text(hint).clicked() {
            response.toggle_agents = true;
        }
        if let Some(error) = theme.agents_error {
            ui.label(RichText::new(error).size(11.0).color(Color32::from_rgb(0xf0, 0x7f, 0x88)));
        }
    });
}

/// A circle, half filled: light and dark.
fn theme_icon(painter: &egui::Painter, rect: Rect) {
    let center = rect.center();
    let radius = 7.0;
    let stroke = Stroke::new(1.3, ICON);
    // The right half, filled.
    let half: Vec<egui::Pos2> =
        (0..=16).map(|i| std::f32::consts::PI * (i as f32 / 16.0 - 0.5)).map(|a| center + vec2(a.cos(), a.sin()) * radius).collect();
    painter.add(egui::Shape::convex_polygon(half, ICON, Stroke::NONE));
    painter.circle_stroke(center, radius, stroke);
}

fn plus_icon(painter: &egui::Painter, rect: Rect) {
    let c = rect.center();
    let stroke = Stroke::new(1.4, ICON);
    painter.line_segment([c + vec2(-5.0, 0.0), c + vec2(5.0, 0.0)], stroke);
    painter.line_segment([c + vec2(0.0, -5.0), c + vec2(0.0, 5.0)], stroke);
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, PointerButton, RawInput, ViewportCommand, ViewportId};

    /// Drags from `from` to `to` over a bar with tabs a, b, c (a shown); the moves the bar
    /// asked for, whether it asked to move the window, the tabs' order after, and the one shown.
    fn drag(from: Pos2, to: Pos2) -> (Vec<(usize, usize)>, bool, String, String) {
        let ctx = egui::Context::default();
        let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Default::default() };
        let mut frames = vec![vec![Event::PointerMoved(from)], vec![button(from, true)]];
        for step in 1..=10 {
            frames.push(vec![Event::PointerMoved(from + (to - from) * (step as f32 / 10.0))]);
        }
        frames.push(vec![button(to, false)]);
        let mut titles = vec!["a".to_owned(), "b".to_owned(), "c".to_owned()];
        let mut keys = vec![1, 2, 3];
        let mut active = 0;
        let (mut moves, mut window) = (Vec::new(), false);
        for (index, events) in frames.into_iter().enumerate() {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 400.0))),
                time: Some(index as f64 * 0.05),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                let bar = Rect::from_min_size(Pos2::ZERO, vec2(1000.0, title_bar::HEIGHT));
                let theme = ThemeMenu { current: Choice::Light, error: None, open: false, agents: false, agents_error: None };
                let response = show(ui, bar, &titles, &keys, active, None, theme);
                // In the order `App::select_and_move_tab` applies them: the selection, then the
                // move (the shown tab followed by its key, as `App::move_tab` does).
                if let Some(index) = response.select {
                    active = index;
                }
                if let Some((from, to)) = response.moved {
                    moves.push((from, to));
                    let shown = keys[active];
                    let title = titles.remove(from);
                    titles.insert(to, title);
                    let key = keys.remove(from);
                    keys.insert(to, key);
                    active = keys.iter().position(|key| *key == shown).unwrap();
                }
            });
            output.textures_delta.clear();
            let commands = output.viewport_output.remove(&ViewportId::ROOT).map(|viewport| viewport.commands).unwrap_or_default();
            window |= commands.iter().any(|command| matches!(command, ViewportCommand::StartDrag));
        }
        let shown = titles[active].clone();
        (moves, window, titles.concat(), shown)
    }

    #[test]
    fn dragging_a_tab_moves_it() {
        let y = title_bar::HEIGHT / 2.0;
        let start = title_bar::TRAFFIC_LIGHTS + 30.0;
        let (moves, window, order, shown) = drag(pos2(start, y), pos2(start + 2.5 * (TAB_MAX_WIDTH + 4.0), y));
        assert!(!window, "the window must not move");
        assert_eq!(moves.last().map(|(_, to)| *to), Some(2), "moves: {moves:?}");
        assert_eq!((order.as_str(), shown.as_str()), ("bca", "a"));
    }

    #[test]
    fn a_tab_dragged_from_near_its_edge_is_the_one_shown() {
        // Pressed just inside b's right edge: the drag starts past it, in c's place, on the
        // frame that also selects b (not shown). The bar must ask for both at once without
        // losing the drag. (Which tab is then shown depends on the order `App` applies them
        // in: `app::tests::a_tab_selected_and_moved_in_one_frame_is_the_one_shown`.)
        let y = title_bar::HEIGHT / 2.0;
        let b_right = title_bar::TRAFFIC_LIGHTS + 2.0 * TAB_MAX_WIDTH + 4.0;
        let (moves, _, order, shown) = drag(pos2(b_right - 3.0, y), pos2(b_right + 100.0, y));
        assert_eq!((order.as_str(), shown.as_str()), ("acb", "b"), "moves: {moves:?}");
    }
}

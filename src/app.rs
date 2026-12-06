//! The window: tabs, each holding panes split the way the user chose, the window bar, the
//! command list, and the question asked before closing something that still runs a program.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use egui::{Key, KeyboardShortcut, Modifiers, Rect, Sense};

use crate::layout::{Direction, Node, PaneId};
use crate::palette::{self, DoubleTap, Outcome, Palette};
use crate::pane::Pane;
use crate::theme::{Choice, Theme, dim};
use crate::session::{self, SavedNode, SavedTab, SavedWindow, Session};
use crate::{commands, title_bar, window_bar};

mod agent;

pub const DEFAULT_FONT_SIZE: f32 = 17.0;
const ZOOM_IN: [KeyboardShortcut; 2] =
    [KeyboardShortcut::new(Modifiers::COMMAND, Key::Equals), KeyboardShortcut::new(Modifiers::COMMAND, Key::Plus)];
const ZOOM_OUT: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::Minus);
const ZOOM_RESET: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::Num0);
const TOGGLE_STATS: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND.plus(Modifiers::ALT), Key::P);
const SPLIT_RIGHT: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::D);
const SPLIT_BELOW: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::D);
const CLOSE_PANE: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::W);
const NEW_TAB: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::T);
const REOPEN_TAB: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::T);
const NEXT_TAB: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::CloseBracket);
const PREVIOUS_TAB: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::OpenBracket);
const TAB_KEYS: [Key; 9] = [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9];
const FIND: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::F);
const FOCUS_KEYS: [Key; 4] = [Key::ArrowLeft, Key::ArrowRight, Key::ArrowUp, Key::ArrowDown];

/// A tab: panes sharing the window's space.
struct Tab {
    /// Names the tab for as long as it lives, wherever it is dragged (its place doesn't).
    key: u64,
    /// The name the user gave it (double-click the tab); "untitled" until then.
    name: Option<String>,
    tree: Node,
    focused: PaneId,
    /// Where each pane was drawn last time, to move the focus with ⌘⌥ arrows.
    rects: Vec<(PaneId, Rect)>,
    /// The focused pane takes most of the room, the others shrink but stay visible
    /// (double-press Control to switch). Follows the focus to another pane.
    zoomed: bool,
}

/// What a confirmed question closes.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Closing {
    Pane(PaneId),
    /// The tab that holds this pane: a pane, unlike an index, still names the same tab
    /// if other tabs open or close while the question is shown.
    Tab(PaneId),
    Window,
}

/// The find bar (⌘F), searching the pane it was opened in.
struct FindBar {
    pane: PaneId,
    query: String,
    /// "No match", or why the search couldn't run.
    status: Option<String>,
}

struct Question {
    closing: Closing,
    question: String,
    detail: String,
}

pub struct App {
    panes: HashMap<PaneId, Pane>,
    tabs: Vec<Tab>,
    active: usize,
    next_id: PaneId,
    theme: Theme,
    /// The command list, when open (double-press ⌘).
    palette: Option<Palette>,
    double_tap: DoubleTap,
    /// Tabs closed since launch, newest last, for ⇧⌘T: where each was and what it held.
    closed_tabs: Vec<(usize, SavedTab)>,
    /// Double-press Control: the focused pane grows (`Tab::zoomed`).
    control_tap: DoubleTap,
    /// Asked before closing a pane, tab or window that still runs a program.
    question: Option<Question>,
    /// The window may close: the user said so, or nothing was running.
    closing_window: bool,
    /// The frame-time overlay, when shown (⌘⌥P).
    stats: Option<FrameStats>,
    /// TERMITE_SCRIPT: actions run once, a second after launch, for screenshots.
    script: Option<String>,
    /// The tab whose name is being edited.
    renaming: Option<window_bar::Rename>,
    /// Whether the session is saved for the next launch (not with `termite -e command`).
    persist: bool,
    /// Something to save changed (tabs, panes, splits, names).
    dirty: bool,
    saved_at: Instant,
    /// The window's place, kept up to date to save it.
    window: Option<SavedWindow>,
    /// The theme picked in the window bar (or the one macOS's appearance gave).
    theme_choice: Choice,
    /// Why the Custom theme's file couldn't be used, shown in the theme menu.
    theme_error: Option<String>,
    /// "Let agents connect" is ticked: the MCP server should be listening.
    agents_on: bool,
    /// The MCP server, while it listens.
    agents: Option<crate::mcp::Server>,
    /// Why it couldn't listen, for the ◐ menu.
    agents_error: Option<String>,
    /// When the Custom theme's file was last read, to reread it when it changes.
    custom_read: Option<std::time::SystemTime>,
    /// Whether the window had the focus last frame (the Custom file is checked on coming back).
    was_focused: bool,
    /// TERMITE_SCRIPT asked for the theme menu to open.
    open_theme_menu: bool,
    /// The find bar, when open (⌘F).
    find: Option<FindBar>,
}

/// The theme Termite starts with: the one picked last time, else Light or Dark as macOS is.
pub fn starting_theme(ctx: &egui::Context) -> (Choice, Theme) {
    let system = match ctx.system_theme() {
        Some(egui::Theme::Dark) => Choice::Dark,
        _ => Choice::Light,
    };
    let choice = session::load_settings().theme.unwrap_or(system);
    let fallback = if system == Choice::Dark { Theme::DARK } else { Theme::LIGHT };
    match theme_for(choice, &fallback) {
        Ok(theme) => (choice, theme),
        Err(error) => {
            eprintln!("termite: {error}");
            (system, fallback)
        }
    }
}

/// The colours of `choice`. Custom reads its file, first writing `current` there if there is
/// none yet, to start from.
fn theme_for(choice: Choice, current: &Theme) -> Result<Theme, String> {
    match choice {
        Choice::Light => Ok(Theme::LIGHT),
        Choice::Dark => Ok(Theme::DARK),
        Choice::Custom => {
            let path = crate::theme::custom_path().ok_or("no home folder")?;
            if !path.exists() {
                current.write(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            }
            Theme::read(&path)
        }
    }
}

fn custom_modified() -> Option<std::time::SystemTime> {
    std::fs::metadata(crate::theme::custom_path()?).ok()?.modified().ok()
}

/// A key for a new tab, never given before.
fn next_tab_key() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// The smallest and largest text sizes ⌘− and ⌘+ go to.
const MIN_FONT_SIZE: f32 = 8.0;
const MAX_FONT_SIZE: f32 = 36.0;

/// How many closed tabs ⇧⌘T can bring back.
const CLOSED_TABS_KEPT: usize = 10;

/// The name of a tab the user hasn't named.
const UNTITLED: &str = "untitled";

/// How often the session is saved while Termite is in use, for the shells' folders.
const SAVE_EVERY: Duration = Duration::from_secs(30);

#[derive(Default)]
struct FrameStats {
    /// How long our own code took on recent frames, and when each frame started.
    frames: VecDeque<(Instant, Duration)>,
    /// When the stats were last printed to stderr (with `TERMITE_STATS` set).
    printed: Option<Instant>,
}

impl App {
    /// A window with one pane running `first`. `persist`: whether to save the session.
    pub fn new(first: Pane, theme: Theme, persist: bool) -> Self {
        let mut app = Self::empty(theme, persist);
        app.panes.insert(1, first);
        app.tabs.push(Tab { key: next_tab_key(), name: None, tree: Node::Pane(1), focused: 1, rects: Vec::new(), zoomed: false });
        app.next_id = 2;
        app
    }

    /// The window as it was saved: its tabs, their splits and names, and a new shell in each
    /// pane's folder. None if a shell couldn't start.
    pub fn restore(ctx: &egui::Context, saved: &Session, theme: Theme) -> Option<Self> {
        let mut app = Self::empty(theme, true);
        for tab in &saved.tabs {
            let mut ids = Vec::new();
            let tree = app.build(ctx, &tab.layout, &mut ids)?;
            let focused = ids.get(tab.focused).or(ids.first()).copied()?;
            app.tabs.push(Tab { key: next_tab_key(), name: tab.name.clone(), tree, focused, rects: Vec::new(), zoomed: false });
        }
        if app.tabs.is_empty() {
            return None;
        }
        app.active = saved.active.min(app.tabs.len() - 1);
        Some(app)
    }

    fn build(&mut self, ctx: &egui::Context, saved: &SavedNode, ids: &mut Vec<PaneId>) -> Option<Node> {
        Some(match saved {
            SavedNode::Pane { cwd, font_size } => {
                // A folder that is gone gives ~, as a new pane would.
                let cwd = cwd.clone().filter(|cwd| cwd.is_dir()).or_else(home);
                let size = font_size.filter(|size| (MIN_FONT_SIZE..=MAX_FONT_SIZE).contains(size)).unwrap_or(DEFAULT_FONT_SIZE);
                let id = self.spawn_sized(ctx, cwd, size)?;
                ids.push(id);
                Node::Pane(id)
            }
            SavedNode::Split { direction, ratio, first, second } => Node::Split {
                direction: *direction,
                ratio: ratio.clamp(0.1, 0.9),
                first: Box::new(self.build(ctx, first, ids)?),
                second: Box::new(self.build(ctx, second, ids)?),
            },
        })
    }

    fn empty(theme: Theme, persist: bool) -> Self {
        Self {
            panes: HashMap::new(),
            tabs: Vec::new(),
            active: 0,
            next_id: 1,
            theme,
            palette: std::env::var("TERMITE_LIST").ok().map(|query| Palette::with_query(&query)),
            double_tap: DoubleTap::default(),
            closed_tabs: Vec::new(),
            control_tap: DoubleTap::control(),
            question: None,
            closing_window: false,
            stats: std::env::var_os("TERMITE_STATS").map(|_| FrameStats::default()),
            script: std::env::var("TERMITE_SCRIPT").ok(),
            renaming: None,
            persist,
            dirty: false,
            saved_at: Instant::now(),
            window: None,
            theme_choice: Choice::Light,
            theme_error: None,
            agents_on: session::load_settings().agents,
            agents: None,
            agents_error: None,
            custom_read: None,
            was_focused: true,
            open_theme_menu: false,
            find: None,
        }
    }

    /// Records which theme the app started with (see [`starting_theme`]).
    pub fn with_theme_choice(mut self, choice: Choice) -> Self {
        self.theme_choice = choice;
        if choice == Choice::Custom {
            self.custom_read = custom_modified();
        }
        self
    }

    // MARK: - Theme

    /// Switches every pane to `choice`'s colours and remembers it for the next launch. If the
    /// Custom file can't be read, the colours stay and the menu says why.
    fn choose_theme(&mut self, choice: Choice) {
        match theme_for(choice, &self.theme) {
            Ok(theme) => {
                self.theme_error = None;
                self.theme_choice = choice;
                if choice == Choice::Custom {
                    self.custom_read = custom_modified();
                }
                for pane in self.panes.values_mut() {
                    pane.set_theme(theme.clone());
                }
                self.theme = theme;
                self.save_settings(Some(choice));
            }
            Err(error) => {
                self.custom_read = custom_modified(); // don't retry until the file changes again
                self.theme_error = Some(error);
            }
        }
    }

    /// Writes the settings: whether agents may connect and, if given, the theme
    /// picked (left as it was otherwise, so a theme never picked keeps following macOS).
    fn save_settings(&self, theme: Option<Choice>) {
        let mut settings = session::load_settings();
        if theme.is_some() {
            settings.theme = theme;
        }
        settings.agents = self.agents_on;
        session::save_settings(&settings);
    }

    /// Opens the Custom theme's file in RustyText (or the default text editor), switching to
    /// Custom first so that the changes show when the user comes back.
    fn edit_custom_theme(&mut self) {
        self.choose_theme(Choice::Custom);
        let Some(path) = crate::theme::custom_path() else { return };
        let opened = std::process::Command::new("open").arg("-a").arg("RustyText").arg(&path).status().is_ok_and(|s| s.success());
        if !opened {
            let _ = std::process::Command::new("open").arg("-t").arg(&path).status();
        }
    }

    /// Coming back to the window: if the Custom file changed meanwhile, its new colours apply.
    fn reload_custom_theme(&mut self, ctx: &egui::Context) {
        let focused = ctx.input(|input| input.focused);
        if focused && !self.was_focused && self.theme_choice == Choice::Custom && custom_modified() != self.custom_read {
            self.choose_theme(Choice::Custom);
        }
        self.was_focused = focused;
    }

    // MARK: - Saving the session

    fn snapshot(&self) -> Session {
        let tabs = self
            .tabs
            .iter()
            .map(|tab| SavedTab {
                name: tab.name.clone(),
                layout: self.saved_node(&tab.tree),
                focused: tab.tree.panes().iter().position(|id| *id == tab.focused).unwrap_or(0),
            })
            .collect();
        let window = self.window.as_ref().map(|w| SavedWindow { position: w.position, size: w.size });
        Session { tabs, active: self.active, window }
    }

    fn saved_node(&self, node: &Node) -> SavedNode {
        match node {
            Node::Pane(id) => SavedNode::Pane {
                cwd: self.panes.get(id).and_then(Pane::cwd),
                font_size: self.panes.get(id).map(Pane::font_size).filter(|size| *size != DEFAULT_FONT_SIZE),
            },
            Node::Split { direction, ratio, first, second } => SavedNode::Split {
                direction: *direction,
                ratio: *ratio,
                first: Box::new(self.saved_node(first)),
                second: Box::new(self.saved_node(second)),
            },
        }
    }

    fn save(&mut self) {
        self.save_with(None);
    }

    /// Saves the session, with `closing` (a tab just taken out, its panes still alive) at the
    /// end: so the last tab is in the session set aside when it closes.
    fn save_with(&mut self, closing: Option<Tab>) {
        if self.persist && (!self.tabs.is_empty() || closing.is_some()) {
            let mut snapshot = self.snapshot();
            if let Some(tab) = &closing {
                snapshot.tabs.push(SavedTab {
                    name: tab.name.clone(),
                    layout: self.saved_node(&tab.tree),
                    focused: tab.tree.panes().iter().position(|id| *id == tab.focused).unwrap_or(0),
                });
                snapshot.active = snapshot.tabs.len() - 1;
            }
            session::save(&snapshot);
        }
        self.dirty = false;
        self.saved_at = Instant::now();
    }

    fn tab(&self) -> &Tab {
        &self.tabs[self.active]
    }

    fn focused(&self) -> PaneId {
        self.tab().focused
    }

    fn focused_pane(&self) -> Option<&Pane> {
        self.panes.get(&self.focused())
    }

    fn focused_rect(&self) -> Option<Rect> {
        let tab = self.tab();
        tab.rects.iter().find(|(id, _)| *id == tab.focused).map(|(_, rect)| *rect)
    }

    // MARK: - Opening and closing

    /// A new shell in the home folder (~).
    fn spawn(&mut self, ctx: &egui::Context) -> Option<PaneId> {
        self.spawn_in(ctx, home())
    }

    fn spawn_in(&mut self, ctx: &egui::Context, cwd: Option<std::path::PathBuf>) -> Option<PaneId> {
        self.spawn_sized(ctx, cwd, DEFAULT_FONT_SIZE)
    }

    /// A new shell in `cwd`, its text at `size` points.
    fn spawn_sized(&mut self, ctx: &egui::Context, cwd: Option<std::path::PathBuf>, size: f32) -> Option<PaneId> {
        self.dirty = true;
        match Pane::spawn(ctx, None, cwd, self.theme.clone(), size) {
            Ok(pane) => {
                let id = self.next_id;
                self.next_id += 1;
                self.panes.insert(id, pane);
                Some(id)
            }
            Err(error) => {
                eprintln!("termite: couldn't start a shell: {error}");
                crate::crash::note(&format!("couldn't start a shell: {error}"));
                None
            }
        }
    }

    /// Opens a new pane beside the focused one, in the home folder.
    fn new_pane(&mut self, ctx: &egui::Context, direction: Direction) {
        let Some(id) = self.spawn(ctx) else { return };
        let tab = &mut self.tabs[self.active];
        tab.tree.split(tab.focused, id, direction);
        tab.focused = id;
        self.palette = None;
    }

    /// Opens a new tab after the current one, in the home folder.
    fn new_tab(&mut self, ctx: &egui::Context) {
        let Some(id) = self.spawn(ctx) else { return };
        self.tabs.insert(self.active + 1, Tab { key: next_tab_key(), name: None, tree: Node::Pane(id), focused: id, rects: Vec::new(), zoomed: false });
        self.select_tab(self.active + 1);
    }

    fn select_tab(&mut self, index: usize) {
        if index < self.tabs.len() {
            self.active = index;
            self.palette = None;
            self.dirty = true;
            let focused = self.focused();
            if let Some(pane) = self.panes.get_mut(&focused) {
                pane.title_changed = true; // the window's title follows
            }
        }
    }

    /// Opens the tab closed last (⇧⌘T) where it was, with its name, splits and folders, each
    /// pane with a new shell.
    fn reopen_tab(&mut self, ctx: &egui::Context) {
        let Some((index, saved)) = self.closed_tabs.pop() else { return };
        let mut ids = Vec::new();
        let Some(tree) = self.build(ctx, &saved.layout, &mut ids) else { return };
        let Some(focused) = ids.get(saved.focused).or(ids.first()).copied() else { return };
        let at = index.min(self.tabs.len());
        self.tabs.insert(at, Tab { key: next_tab_key(), name: saved.name, tree, focused, rects: Vec::new(), zoomed: false });
        self.select_tab(at);
        crate::crash::note(&format!("reopened a closed tab ({} pane(s))", ids.len()));
    }

    /// Moves the tab at `from` to `to`, the others shifting to make room; the shown tab stays
    /// shown.
    fn move_tab(&mut self, from: usize, to: usize) {
        if from >= self.tabs.len() || to >= self.tabs.len() || from == to {
            return;
        }
        let shown = self.tabs[self.active].key;
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        self.active = self.tabs.iter().position(|tab| tab.key == shown).unwrap_or(to);
        self.renaming = None;
        self.dirty = true;
    }

    /// A tab picked in the bar, then dragged (both can come in one frame, when a drag starts on
    /// a tab not shown): the selection names the tab by the place it had, so it goes first.
    fn select_and_move_tab(&mut self, select: Option<usize>, moved: Option<(usize, usize)>) {
        if let Some(index) = select {
            self.select_tab(index);
        }
        if let Some((from, to)) = moved {
            self.move_tab(from, to);
        }
    }

    /// The index of the tab that holds `pane`.
    fn tab_holding(&self, pane: PaneId) -> Option<usize> {
        self.tabs.iter().position(|tab| tab.tree.panes().contains(&pane))
    }

    /// Closes `closing`, or asks first if a program still runs there.
    fn request_close(&mut self, closing: Closing) {
        let panes: Vec<PaneId> = match closing {
            Closing::Pane(id) => vec![id],
            Closing::Tab(pane) => self.tab_holding(pane).map(|index| self.tabs[index].tree.panes()).unwrap_or_default(),
            Closing::Window => self.panes.keys().copied().collect(),
        };
        let running: Vec<String> = panes.iter().filter_map(|id| self.panes.get(id)?.running_program()).collect();
        if running.is_empty() {
            if closing == Closing::Window || (self.tabs.len() == 1 && panes.len() == self.panes.len()) {
                crate::crash::note(&format!("closing {closing:?} (nothing running there)"));
            }
            self.close(closing);
            return;
        }
        let what = match closing {
            Closing::Pane(_) => "this pane",
            Closing::Tab(_) => "this tab",
            Closing::Window => "this window",
        };
        let detail = match running.as_slice() {
            [one] => format!("{one} is still running."),
            [first, rest @ ..] => format!("{first} and {} more are still running.", rest.len()),
            [] => unreachable!(),
        };
        self.palette = None;
        self.question = Some(Question { closing, question: format!("Close {what}?"), detail });
    }

    fn close(&mut self, closing: Closing) {
        self.renaming = None;
        self.dirty = true;
        match closing {
            Closing::Pane(id) => {
                let Some(index) = self.tabs.iter().position(|tab| tab.tree.panes().contains(&id)) else { return };
                let tab = &mut self.tabs[index];
                if !tab.tree.remove(id) {
                    self.close(Closing::Tab(id)); // its last pane
                    return;
                }
                self.panes.remove(&id);
                if tab.tree.panes().len() < 2 {
                    tab.zoomed = false; // nothing left to shrink, and double-Control is off
                }
                if tab.focused == id {
                    // The focus goes to the pane that takes the closed one's place.
                    let center = tab.rects.iter().find(|(pane, _)| *pane == id).map(|(_, rect)| rect.center());
                    let remaining = tab.tree.panes();
                    tab.focused = center
                        .and_then(|c| {
                            tab.rects
                                .iter()
                                .filter(|(pane, _)| remaining.contains(pane))
                                .min_by(|a, b| a.1.distance_to_pos(c).total_cmp(&b.1.distance_to_pos(c)))
                                .map(|(pane, _)| *pane)
                        })
                        .unwrap_or(remaining[0]);
                    let focused = tab.focused;
                    if let Some(pane) = self.panes.get_mut(&focused) {
                        pane.title_changed = true;
                    }
                }
            }
            Closing::Tab(pane) => {
                let Some(index) = self.tab_holding(pane) else { return };
                let tab = self.tabs.remove(index);
                let panes = tab.tree.panes();
                // Kept for ⇧⌘T, while its panes can still say which folder they were in.
                if !self.tabs.is_empty() {
                    let saved = SavedTab {
                        name: tab.name.clone(),
                        layout: self.saved_node(&tab.tree),
                        focused: panes.iter().position(|id| *id == tab.focused).unwrap_or(0),
                    };
                    self.closed_tabs.push((index, saved));
                    if self.closed_tabs.len() > CLOSED_TABS_KEPT {
                        self.closed_tabs.remove(0);
                    }
                }
                if self.tabs.is_empty() {
                    // Closed down to nothing: the next launch starts afresh, but the session is
                    // kept aside in case this wasn't meant.
                    if self.persist {
                        self.save_with(Some(tab));
                        let kept = session::set_aside();
                        crate::crash::note(&format!(
                            "the last tab closed, so Termite quits; its session is kept as {}",
                            kept.map_or("(nothing)".to_owned(), |path| path.display().to_string())
                        ));
                    }
                }
                // After the save above, which reads the panes' folders.
                for id in panes {
                    self.panes.remove(&id);
                }
                if self.tabs.is_empty() {
                    self.closing_window = true;
                    return;
                }
                if self.active > index || self.active >= self.tabs.len() {
                    self.active = self.active.saturating_sub(1);
                }
                self.select_tab(self.active);
            }
            Closing::Window => {
                // Closing the window keeps the session for the next launch.
                self.save();
                self.tabs.clear();
                self.panes.clear();
                self.closing_window = true;
            }
        }
    }

    /// Panes whose shell ended close by themselves, without asking.
    fn close_exited_panes(&mut self) {
        let exited: Vec<PaneId> = self.panes.iter().filter(|(_, pane)| pane.exited).map(|(id, _)| *id).collect();
        for id in exited {
            let tab = self.tabs.iter().position(|tab| tab.tree.panes().contains(&id)).map_or(0, |index| index + 1);
            crate::crash::note(&format!("a shell ended (tab {tab}), so its pane closes"));
            self.close(Closing::Pane(id));
        }
    }

    /// Moves the focus to the nearest pane in the direction of `key`.
    fn move_focus(&mut self, key: Key) {
        let Some(from) = self.focused_rect() else { return };
        let tab = &mut self.tabs[self.active];
        let ahead = |rect: &Rect| match key {
            Key::ArrowLeft => rect.right() <= from.left() + 1.0,
            Key::ArrowRight => rect.left() >= from.right() - 1.0,
            Key::ArrowUp => rect.bottom() <= from.top() + 1.0,
            _ => rect.top() >= from.bottom() - 1.0,
        };
        let target = tab
            .rects
            .iter()
            .filter(|(id, rect)| *id != tab.focused && ahead(rect) && self.panes.contains_key(id))
            .min_by(|a, b| a.1.distance_to_pos(from.center()).total_cmp(&b.1.distance_to_pos(from.center())))
            .map(|(id, _)| *id);
        if let Some(id) = target {
            tab.focused = id;
            if let Some(pane) = self.panes.get_mut(&id) {
                pane.title_changed = true;
            }
        }
    }

    // MARK: - Drawing

    /// The active tab's panes, the lines between them (dragged to resize), and the dimming of
    /// the panes that don't have the focus.
    fn show_panes(&mut self, ui: &mut egui::Ui, area: Rect) {
        let tab = &mut self.tabs[self.active];
        let mut rects = Vec::new();
        let mut dividers = Vec::new();
        let zoomed = tab.zoomed.then_some(tab.focused);
        tab.tree.layout(area, zoomed, &mut rects, &mut dividers, &mut Vec::new());

        let several = rects.len() > 1;
        let keyboard = self.palette.is_none() && self.question.is_none() && self.renaming.is_none() && self.find.is_none();
        for &(id, rect) in &rects {
            let focused = id == tab.focused;
            let Some(pane) = self.panes.get_mut(&id) else { continue };
            let (banner, body) = rect.split_top_bottom_at_y(rect.top() + crate::pane::BANNER_HEIGHT);
            pane.show_banner(ui, banner);
            if pane.show(ui, body, ui.make_persistent_id(("pane", id)), focused && keyboard) {
                tab.focused = id;
                pane.title_changed = true;
            }
            if several && !focused {
                ui.painter().rect_filled(rect, 0.0, self.theme.background.gamma_multiply(0.35));
            }
        }

        let line = dim(dim(self.theme.foreground, self.theme.background), self.theme.background);
        for divider in &dividers {
            ui.painter().rect_filled(divider.line, 0.0, line);
            // A wider strip than the line itself is easier to grab.
            let grip = divider.line.expand(3.0);
            let response = ui.interact(grip, ui.make_persistent_id(("divider", &divider.path)), Sense::DRAG);
            if response.hovered() || response.dragged() {
                ui.ctx().set_cursor_icon(match divider.direction {
                    Direction::Right => egui::CursorIcon::ResizeHorizontal,
                    Direction::Below => egui::CursorIcon::ResizeVertical,
                });
            }
            if response.dragged()
                && let Some(pointer) = response.interact_pointer_pos()
            {
                let ratio = match divider.direction {
                    Direction::Right => (pointer.x - divider.area.left()) / divider.area.width(),
                    Direction::Below => (pointer.y - divider.area.top()) / divider.area.height(),
                };
                tab.tree.set_ratio(&divider.path, ratio);
                tab.zoomed = false; // dragging a divider sizes the panes by hand again
            }
            if response.drag_stopped() {
                self.dirty = true;
            }
        }
        tab.rects = rects;
    }

    /// The tabs' names: the one the user gave, or "untitled". A name is only a label: it
    /// doesn't follow the shell's folder or title, and changing it changes nothing else.
    fn tab_titles(&self) -> Vec<String> {
        self.tabs.iter().map(|tab| tab.name.clone().unwrap_or_else(|| UNTITLED.to_owned())).collect()
    }

    // MARK: - Keyboard

    /// The answer to the question, if one is asked: Enter or Y closes, Esc or N cancels.
    /// The question takes every key while it is shown.
    fn question_input(&mut self, ctx: &egui::Context) {
        let Some(question) = &self.question else { return };
        let closing = question.closing;
        let mut answer = None;
        ctx.input_mut(|input| {
            for event in std::mem::take(&mut input.events) {
                match event {
                    egui::Event::Key { key: Key::Enter | Key::Y, pressed: true, .. } => answer = Some(true),
                    egui::Event::Key { key: Key::Escape | Key::N, pressed: true, .. } => answer = Some(false),
                    egui::Event::Key { .. } | egui::Event::Text(_) | egui::Event::Paste(_) => {}
                    other => input.events.push(other),
                }
            }
        });
        match answer {
            Some(true) => {
                self.question = None;
                self.close(closing);
            }
            Some(false) => self.question = None,
            None => {}
        }
    }

    /// While the find bar is open, it takes the keyboard: typing searches (from the bottom up),
    /// Enter or ↑ goes to an older match, ⇧Enter or ↓ to a newer one, Esc closes. ⌘C copies
    /// the match.
    fn find_input(&mut self, ctx: &egui::Context) {
        let Some(find) = &mut self.find else { return };
        let focused = self.tabs[self.active].focused;
        let Some(pane) = self.panes.get_mut(&find.pane).filter(|_| find.pane == focused) else {
            self.find = None; // its pane closed or lost the focus
            return;
        };
        let events = ctx.input_mut(|input| {
            let (taken, rest) = std::mem::take(&mut input.events).into_iter().partition(|event| {
                matches!(event, egui::Event::Key { .. } | egui::Event::Text(_) | egui::Event::Paste(_) | egui::Event::Copy)
            });
            input.events = rest;
            taken
        });
        let mut search = None; // (older, again)
        let mut close = false;
        for event in events {
            match event {
                egui::Event::Text(text) | egui::Event::Paste(text) => {
                    find.query.push_str(&text.replace(['\n', '\r'], " "));
                    search = Some((true, false));
                }
                egui::Event::Copy => {
                    if let Some(text) = pane.selected_text() {
                        ctx.copy_text(text);
                    }
                }
                egui::Event::Key { key, pressed: true, modifiers, .. } => match key {
                    Key::Escape => close = true,
                    Key::Backspace if modifiers.command || modifiers.alt => {
                        find.query.clear();
                        search = Some((true, false));
                    }
                    Key::Backspace => {
                        find.query.pop();
                        search = Some((true, false));
                    }
                    Key::Enter => search = Some((!modifiers.shift, true)),
                    Key::ArrowUp => search = Some((true, true)),
                    Key::ArrowDown => search = Some((false, true)),
                    // ⌘G and ⇧⌘G, as in other Mac apps.
                    Key::G if modifiers.command => search = Some((modifiers.shift, true)),
                    _ => {}
                },
                _ => {}
            }
        }
        if let Some((older, again)) = search {
            find.status = match pane.find(&find.query, older, again) {
                Ok(true) => None,
                Ok(false) => Some(format!("No match for “{}”", find.query)),
                Err(error) => Some(error),
            };
        }
        if close {
            pane.end_find();
            self.find = None;
        }
    }

    /// Opens the command list on a double ⌘ press, and while it is open, gives it the keyboard.
    fn command_list_input(&mut self, ctx: &egui::Context) {
        let (events, time) = ctx.input(|input| (input.events.clone(), input.time));
        // TERMITE_TRACE_KEYS=1 prints the keyboard events, to debug shortcuts.
        if std::env::var_os("TERMITE_TRACE_KEYS").is_some() {
            for event in events.iter().filter(|e| matches!(e, egui::Event::Key { .. } | egui::Event::ModifiersChanged(_))) {
                eprintln!("{time:.3} {event:?}");
            }
        }
        if self.double_tap.update(&events, time) && self.question.is_none() && self.renaming.is_none() && self.find.is_none() {
            self.palette = if self.palette.is_some() { None } else { Some(Palette::default()) };
        }
        if self.control_tap.update(&events, time)
            && self.question.is_none()
            && self.renaming.is_none()
            && let Some(tab) = self.tabs.get_mut(self.active)
            && tab.tree.panes().len() > 1
        {
            tab.zoomed = !tab.zoomed;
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
                let cwd = self.panes.get(&self.tabs[self.active].focused).and_then(Pane::cwd);
                let cwd = cwd.or_else(|| std::env::var_os("HOME").map(Into::into)).unwrap_or_else(|| "/".into());
                match (command.run)(&commands::Context { cwd }, &args) {
                    Ok(()) => self.palette = None,
                    Err(error) => palette.error = Some(error),
                }
            }
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        if self.question.is_some() || self.renaming.is_some() {
            return;
        }
        #[derive(Default)]
        struct Asked {
            zoom: Option<f32>,
            split: Option<Direction>,
            close: bool,
            new_tab: bool,
            reopen: bool,
            tab: Option<usize>,
            step: i32,
            focus: Option<Key>,
            find: bool,
        }
        let mut asked = Asked::default();
        // Each pane has its own size: the keys change the focused one's.
        let size = self.focused_pane().map_or(DEFAULT_FONT_SIZE, Pane::font_size);
        ctx.input_mut(|input| {
            if ZOOM_IN.iter().any(|shortcut| input.consume_shortcut(shortcut)) {
                asked.zoom = Some((size + 1.0).min(MAX_FONT_SIZE));
            }
            if input.consume_shortcut(&ZOOM_OUT) {
                asked.zoom = Some((size - 1.0).max(MIN_FONT_SIZE));
            }
            if input.consume_shortcut(&ZOOM_RESET) {
                asked.zoom = Some(DEFAULT_FONT_SIZE);
            }
            if input.consume_shortcut(&TOGGLE_STATS) {
                self.stats = if self.stats.is_some() { None } else { Some(FrameStats::default()) };
            }
            // The ⇧ versions first: ⌘D would also match ⇧⌘D.
            if input.consume_shortcut(&SPLIT_BELOW) {
                asked.split = Some(Direction::Below);
            } else if input.consume_shortcut(&SPLIT_RIGHT) {
                asked.split = Some(Direction::Right);
            }
            asked.close = input.consume_shortcut(&CLOSE_PANE);
            asked.find = input.consume_shortcut(&FIND);
            // ⇧⌘T first: ⌘T would also match it.
            if input.consume_shortcut(&REOPEN_TAB) {
                asked.reopen = true;
            } else {
                asked.new_tab = input.consume_shortcut(&NEW_TAB);
            }
            if input.consume_shortcut(&NEXT_TAB) {
                asked.step = 1;
            } else if input.consume_shortcut(&PREVIOUS_TAB) {
                asked.step = -1;
            }
            asked.tab = TAB_KEYS.iter().position(|key| input.consume_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, *key)));
            let move_focus = Modifiers::COMMAND.plus(Modifiers::ALT);
            asked.focus = FOCUS_KEYS.into_iter().find(|key| input.consume_shortcut(&KeyboardShortcut::new(move_focus, *key)));
        });
        if let Some(size) = asked.zoom {
            let focused = self.focused();
            if let Some(pane) = self.panes.get_mut(&focused) {
                pane.set_font_size(size);
            }
            self.dirty = true; // saved with the session, so it comes back at the next launch
        }
        if asked.reopen {
            self.reopen_tab(ctx);
        }
        if let Some(direction) = asked.split {
            self.new_pane(ctx, direction);
        }
        if asked.close {
            self.request_close(Closing::Pane(self.focused()));
        }
        if asked.new_tab {
            self.new_tab(ctx);
        }
        if asked.find {
            self.palette = None;
            self.find = Some(FindBar { pane: self.focused(), query: String::new(), status: None });
        }
        if asked.step != 0 {
            let count = self.tabs.len() as i32;
            self.select_tab(((self.active as i32 + asked.step).rem_euclid(count)) as usize);
        }
        if let Some(index) = asked.tab {
            // ⌘9 is the last tab, as in browsers.
            self.select_tab(if index == 8 { self.tabs.len() - 1 } else { index });
        }
        if let Some(key) = asked.focus {
            self.move_focus(key);
        }
    }

    /// TERMITE_SCRIPT: `t` new tab, `r` / `b` split right / below, `w` close the focused pane,
    /// `e` edit the tab's name, `1`–`9` select a tab, `L` / `D` / `C` a theme, `m` open the theme
    /// menu, `f` open the find bar (searching `TERMITE_FIND`), `P` crash (to test the crash log). Run once, a second after launch (once the shells are up).
    fn run_script(&mut self, ctx: &egui::Context) {
        if self.script.is_none() {
            return;
        }
        if ctx.input(|input| input.time) < 1.0 {
            ctx.request_repaint_after(Duration::from_millis(100));
            return;
        }
        for c in self.script.take().unwrap_or_default().chars() {
            match c {
                't' => self.new_tab(ctx),
                'r' => self.new_pane(ctx, Direction::Right),
                'b' => self.new_pane(ctx, Direction::Below),
                'w' => self.request_close(Closing::Pane(self.focused())),
                'z' => self.tabs[self.active].zoomed ^= true,
                'T' => self.reopen_tab(ctx),
                '+' => {
                    let focused = self.focused();
                    if let Some(pane) = self.panes.get_mut(&focused) {
                        pane.set_font_size(pane.font_size() + 1.0);
                    }
                    self.dirty = true;
                }
                'e' => {
                    let text = self.tab_titles()[self.active].clone();
                    self.renaming = Some(window_bar::Rename { index: self.active, text, started: false });
                }
                '1'..='9' => self.select_tab(c as usize - '1' as usize),
                'L' => self.choose_theme(Choice::Light),
                'D' => self.choose_theme(Choice::Dark),
                'C' => self.choose_theme(Choice::Custom),
                'm' => self.open_theme_menu = true,
                'P' => panic!("TERMITE_SCRIPT asked for a crash, to test the crash log"),
                'f' => {
                    // TERMITE_FIND=query: what to search for.
                    let query = std::env::var("TERMITE_FIND").unwrap_or_default();
                    let pane = self.focused();
                    let status = match self.panes.get_mut(&pane).map(|p| p.find(&query, true, false)) {
                        Some(Ok(false)) => Some(format!("No match for “{query}”")),
                        Some(Err(error)) => Some(error),
                        _ => None,
                    };
                    self.find = Some(FindBar { pane, query, status });
                }
                _ => {}
            }
        }
    }

    fn paint_stats(&mut self, ui: &egui::Ui, window: Rect, started: Instant, frame: &eframe::Frame) {
        let focused = self.tabs[self.active].focused;
        let (Some(stats), Some(pane)) = (&mut self.stats, self.panes.get(&focused)) else { return };
        stats.frames.push_back((started, started.elapsed()));
        while stats.frames.front().is_some_and(|(at, _)| started.duration_since(*at) > Duration::from_secs(1)) {
            stats.frames.pop_front();
        }
        let worst = stats.frames.iter().map(|(_, d)| *d).max().unwrap_or_default();
        let grid = pane.view().stats;
        let text = format!(
            "{} fps · ours {:.2} ms (worst {:.2}; lock {:.2}, layout {:.2}) · frame cpu {:.2} ms · {} rows redone · {} runs",
            stats.frames.len(),
            started.elapsed().as_secs_f64() * 1000.0,
            worst.as_secs_f64() * 1000.0,
            pane.timings.lock_wait.as_secs_f64() * 1000.0,
            pane.timings.layout.as_secs_f64() * 1000.0,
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
        let pos = window.right_bottom() - galley.size() - egui::vec2(14.0, 12.0);
        ui.painter().rect_filled(Rect::from_min_size(pos, galley.size()).expand(5.0), 6.0, egui::Color32::from_black_alpha(190));
        ui.painter().galley(pos, galley, egui::Color32::WHITE);
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let started = Instant::now();
        let ctx = ui.ctx().clone();

        // The window's close button: ask first if programs still run.
        if ctx.input(|input| input.viewport().close_requested()) && !self.closing_window {
            crate::crash::note("the window's close button, or ⌘Q");
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.request_close(Closing::Window);
        }
        // Hidden tabs' panes too: their shells may set a title or exit.
        for pane in self.panes.values_mut() {
            pane.handle_events(&ctx);
        }
        // The keyboard belongs to the terminal: no widget of the window keeps egui's keyboard
        // focus (else Tab, for completion, moves it to a tab, and Space or Enter clicks that
        // tab). The tab-name field is the one exception, while it is open.
        if self.renaming.is_none()
            && let Some(id) = ctx.memory(|memory| memory.focused())
        {
            ctx.memory_mut(|memory| memory.surrender_focus(id));
        }
        // Each step can close the last tab: stop there, as nothing is left to work on.
        let closed = |app: &mut Self| {
            let closed = app.closing_window || app.tabs.is_empty();
            if closed {
                app.find = None;
                app.palette = None;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            closed
        };
        self.close_exited_panes();
        if closed(self) {
            return;
        }
        self.listen_to_agents(&ctx);
        self.answer_agents(&ctx);
        if closed(self) {
            return;
        }
        self.reload_custom_theme(&ctx);
        self.run_script(&ctx);
        if closed(self) {
            return;
        }
        self.question_input(&ctx);
        if closed(self) {
            return;
        }
        // While a tab is being renamed, the keyboard goes to its name, not to the find bar.
        if self.renaming.is_none() {
            self.find_input(&ctx);
        }
        self.shortcuts(&ctx);
        self.command_list_input(&ctx);
        if closed(self) {
            return;
        }

        let window = ui.max_rect();
        let (bar, area) = if title_bar::integrated() {
            window.split_top_bottom_at_y(window.top() + title_bar::HEIGHT)
        } else {
            (Rect::NOTHING, window)
        };
        if title_bar::integrated() {
            let titles = self.tab_titles();
            let menu = window_bar::ThemeMenu {
                current: self.theme_choice,
                error: self.theme_error.as_deref(),
                open: std::mem::take(&mut self.open_theme_menu),
                agents: self.agents_on,
                agents_error: self.agents_error.as_deref(),
            };
            let keys: Vec<u64> = self.tabs.iter().map(|tab| tab.key).collect();
            let response = window_bar::show(ui, bar, &titles, &keys, self.active, self.renaming.as_mut(), menu);
            self.select_and_move_tab(response.select, response.moved);
            if let Some(choice) = response.theme {
                self.choose_theme(choice);
            }
            if response.edit_custom {
                self.edit_custom_theme();
            }
            if response.toggle_agents {
                self.agents_on = !self.agents_on;
                crate::crash::note(if self.agents_on { "agents may connect" } else { "agents may no longer connect" });
                self.save_settings(None);
                ctx.request_repaint();
            }
            if let Some(index) = response.rename {
                self.select_tab(index);
                self.renaming = Some(window_bar::Rename { index, text: titles[index].clone(), started: false });
                ctx.request_repaint();
            }
            if let Some(keep) = response.rename_done
                && let Some(rename) = self.renaming.take()
                && keep
                && let Some(tab) = self.tabs.get_mut(rename.index)
            {
                // An empty name makes it "untitled" again.
                let name = rename.text.trim();
                tab.name = (!name.is_empty()).then(|| name.to_owned());
                self.dirty = true;
            }
            if response.new_pane {
                self.new_pane(&ctx, Direction::Right);
            }
            if response.new_pane_below {
                self.new_pane(&ctx, Direction::Below);
            }
            if response.new_tab {
                self.new_tab(&ctx);
            }
            if let Some(tab) = response.close.and_then(|index| self.tabs.get(index)) {
                self.request_close(Closing::Tab(tab.focused));
            }
            if self.closing_window {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
        }

        self.show_panes(ui, area);

        let cell = self.focused_pane().map(|pane| pane.view().cell()).unwrap_or_default();
        let font_size = self.focused_pane().map_or(DEFAULT_FONT_SIZE, Pane::font_size);
        if let Some(question) = &self.question {
            let over = if question.closing == Closing::Window { Some(area) } else { self.focused_rect() };
            if let Some(rect) = over {
                palette::paint_question(ui.painter(), rect, &self.theme, font_size, cell, &question.question, &question.detail);
            }
        } else if let Some(palette) = &self.palette
            && let Some(rect) = self.focused_rect()
        {
            palette.paint(ui.painter(), rect, &self.theme, font_size, cell);
        } else if let Some(find) = &self.find
            && let Some(rect) = self.focused_rect()
        {
            palette::paint_find(ui.painter(), rect, &self.theme, font_size, cell, &find.query, find.status.as_deref());
        }

        // The window's title (Mission Control, the Window menu) follows the focused pane.
        // Only when it changes: sending a viewport command asks for another frame.
        let focused = self.focused();
        if let Some(pane) = self.panes.get_mut(&focused)
            && std::mem::take(&mut pane.title_changed)
        {
            let title = pane.title.clone().unwrap_or_else(|| "Termite".to_owned());
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
        }

        self.window = ctx.input(|input| {
            let viewport = input.viewport();
            let size = viewport.inner_rect?.size();
            Some(SavedWindow { position: viewport.outer_rect.map(|r| [r.min.x, r.min.y]), size: [size.x, size.y] })
        });
        if self.dirty || self.saved_at.elapsed() >= SAVE_EVERY {
            self.save();
        }

        if self.stats.is_some() {
            self.paint_stats(ui, window, started, frame);
        }
    }

    fn on_exit(&mut self) {
        self.save();
        crate::crash::note(&format!("quit, with {} tab(s) saved", self.tabs.len()));
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        self.theme.background.to_normalized_gamma_f32()
    }
}

/// The home folder (~), where new terminals start.
pub fn home() -> Option<std::path::PathBuf> {
    std::env::var_os("HOME").map(Into::into)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_closed_tab_comes_back_with_its_name_splits_and_place() {
        let ctx = egui::Context::default();
        let mut app = App::empty(Theme::LIGHT, false);
        let layout = SavedNode::Split {
            direction: Direction::Below,
            ratio: 0.3,
            first: Box::new(SavedNode::Pane { cwd: Some("/usr".into()), font_size: Some(21.0) }),
            second: Box::new(SavedNode::Pane { cwd: Some("/tmp".into()), font_size: None }),
        };
        for name in ["first", "split", "last"] {
            let mut ids = Vec::new();
            let tree = if name == "split" { app.build(&ctx, &layout, &mut ids).unwrap() } else { Node::Pane(app.spawn(&ctx).unwrap()) };
            let focused = tree.panes()[0];
            app.tabs.push(Tab { key: next_tab_key(), name: Some(name.into()), tree, focused, rects: Vec::new(), zoomed: false });
        }
        let pane = app.tabs[1].focused;
        app.close(Closing::Tab(pane));
        assert_eq!(app.tabs.len(), 2);
        app.reopen_tab(&ctx);
        assert_eq!(app.tabs.len(), 3);
        assert_eq!(app.active, 1, "back in its place, and shown");
        let tab = &app.tabs[1];
        assert_eq!(tab.name.as_deref(), Some("split"));
        match &tab.tree {
            Node::Split { direction: Direction::Below, ratio, .. } => assert_eq!(*ratio, 0.3),
            other => panic!("not the split it had: {other:?}"),
        }
        let sizes: Vec<f32> = tab.tree.panes().iter().map(|id| app.panes[id].font_size()).collect();
        assert_eq!(sizes, [21.0, DEFAULT_FONT_SIZE], "each pane keeps its own text size");
        assert!(app.closed_tabs.is_empty());
        app.reopen_tab(&ctx); // nothing left to reopen: nothing happens
        assert_eq!(app.tabs.len(), 3);
    }

    #[test]
    fn a_dragged_tab_takes_its_new_place_and_the_shown_tab_stays_shown() {
        let mut app = App::empty(Theme::LIGHT, false);
        for name in ["a", "b", "c", "d"] {
            app.tabs.push(Tab { key: next_tab_key(), name: Some(name.into()), tree: Node::Pane(1), focused: 1, rects: Vec::new(), zoomed: false });
        }
        let names = |app: &App| app.tabs.iter().map(|tab| tab.name.clone().unwrap()).collect::<Vec<_>>().join("");
        app.active = 2; // "c" shown
        app.move_tab(0, 3);
        assert_eq!(names(&app), "bcda");
        assert_eq!(app.tabs[app.active].name.as_deref(), Some("c"));
        app.move_tab(app.active, 0); // drag the shown tab to the front
        assert_eq!(names(&app), "cbda");
        assert_eq!(app.active, 0);
        app.move_tab(1, 9); // out of range: nothing moves
        assert_eq!(names(&app), "cbda");
    }

    #[test]
    fn a_tab_selected_and_moved_in_one_frame_is_the_one_shown() {
        let mut app = App::empty(Theme::LIGHT, false);
        for name in ["a", "b", "c"] {
            app.tabs.push(Tab { key: next_tab_key(), name: Some(name.into()), tree: Node::Pane(1), focused: 1, rects: Vec::new(), zoomed: false });
        }
        app.select_and_move_tab(Some(1), Some((1, 2))); // b pressed while a shown, dragged past c
        let names = app.tabs.iter().map(|tab| tab.name.clone().unwrap()).collect::<String>();
        assert_eq!((names.as_str(), app.tabs[app.active].name.as_deref()), ("acb", Some("b")));
    }

    #[test]
    fn the_zoom_ends_when_one_pane_is_left() {
        // With one pane, double-Control is ignored: a zoom left on could not be turned off, and
        // the next split would open with the new pane squeezed.
        let mut app = App::empty(Theme::LIGHT, false);
        let mut tree = Node::Pane(1);
        tree.split(1, 2, Direction::Right);
        app.tabs.push(Tab { key: next_tab_key(), name: None, tree, focused: 1, rects: Vec::new(), zoomed: true });
        app.close(Closing::Pane(2));
        assert_eq!(app.tabs[0].tree.panes(), vec![1]);
        assert!(!app.tabs[0].zoomed);
    }
}

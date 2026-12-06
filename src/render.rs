//! Drawing a terminal grid, fast.
//!
//! The work is split in three so the terminal stays locked as briefly as possible:
//!
//! 1. [`GridView::sync`] (terminal locked): asks alacritty which rows changed since last time
//!    (its "damage") and copies only those rows, with their colours resolved.
//! 2. [`GridView::layout`] (unlocked): turns each changed row into a few text runs laid out by
//!    egui, plus the background rectangles, and caches them. Unchanged rows are not touched.
//! 3. [`GridView::paint`]: draws the cached rows: one mesh for all the backgrounds, one shape
//!    per text run.
//!
//! Characters whose glyph is exactly one cell wide in IBM Plex Mono are laid out in runs (a run
//! breaks only where a character doesn't fit), so the run's glyphs land on the grid by
//! themselves. Wide characters (CJK, emoji) and glyphs from fallback fonts are placed one by one
//! at their own cell.

use std::collections::HashMap;
use std::sync::Arc;

use alacritty_terminal::Term;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::TermDamage;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::vte::ansi::CursorShape;
use egui::epaint::text::FontsView;
use egui::text::{LayoutJob, TextFormat};
use egui::{Align, Color32, Galley, Mesh, Painter, Pos2, Rect, Stroke, Vec2, pos2, vec2};

use crate::{boxes, fonts};
use crate::theme::{Theme, dim};

/// Line spacing, as a multiple of the font's own line height.
const LINE_SPACING: f32 = 1.15;

/// One cell, copied out of the terminal with its colours resolved.
#[derive(Clone)]
struct CellSnap {
    c: char,
    fg: Color32,
    bg: Color32,
    flags: Flags,
    /// Combining characters drawn on top of `c` (accents, emoji modifiers).
    zerowidth: Option<Box<[char]>>,
}

/// A row ready to paint, in points from the row's top-left corner.
#[derive(Default)]
struct RowCache {
    backgrounds: Vec<(f32, f32, Color32)>,
    runs: Vec<(f32, Arc<Galley>)>,
    /// Box-drawing and block characters, as rectangles.
    boxes: Vec<(Rect, Color32)>,
}

pub struct Cursor {
    pub line: usize,
    pub column: usize,
    pub shape: CursorShape,
    pub wide: bool,
    cell: CellSnap,
}

#[derive(Default, Clone, Copy)]
pub struct Stats {
    /// Rows laid out again on the last update.
    pub dirty_rows: usize,
    /// Text runs painted on the last frame.
    pub runs: usize,
}

pub struct GridView {
    theme: Theme,
    font_size: f32,
    cell: Vec2,
    pixels_per_point: f32,
    columns: usize,
    lines: usize,
    rows: Vec<RowCache>,
    snapshot: Vec<Vec<CellSnap>>,
    dirty: Vec<usize>,
    display_offset: usize,
    /// Set when everything must be redrawn: new theme, font size or grid size.
    invalid: bool,
    /// Whether a character's glyph is exactly one cell wide (cleared when the font changes).
    fits: HashMap<char, bool>,
    pub cursor: Option<Cursor>,
    pub stats: Stats,
}

impl GridView {
    pub fn new(theme: Theme, font_size: f32) -> Self {
        Self {
            theme,
            font_size,
            cell: Vec2::ZERO,
            pixels_per_point: 1.0,
            columns: 0,
            lines: 0,
            rows: Vec::new(),
            snapshot: Vec::new(),
            dirty: Vec::new(),
            display_offset: 0,
            invalid: true,
            fits: HashMap::new(),
            cursor: None,
            stats: Stats::default(),
        }
    }

    pub fn theme(&self) -> &Theme {
        &self.theme
    }

    pub fn cell(&self) -> Vec2 {
        self.cell
    }

    pub fn set_theme(&mut self, theme: Theme) {
        if theme != self.theme {
            self.theme = theme;
            self.invalid = true;
        }
    }

    pub fn font_size(&self) -> f32 {
        self.font_size
    }

    pub fn set_font_size(&mut self, size: f32) {
        if size != self.font_size {
            self.font_size = size;
            self.cell = Vec2::ZERO;
            self.fits.clear();
            self.invalid = true;
        }
    }

    /// The size of a cell, in points. Computed from the font on first use.
    pub fn cell_size(&mut self, fonts: &mut FontsView<'_>, pixels_per_point: f32) -> Vec2 {
        if pixels_per_point != self.pixels_per_point {
            self.pixels_per_point = pixels_per_point;
            self.cell = Vec2::ZERO;
            self.invalid = true;
        }
        if self.cell == Vec2::ZERO {
            let font = fonts::mono(self.font_size, false, false);
            let width = fonts.glyph_width(&font, 'M');
            // Whole pixels for the height, so rows don't blur on their edges.
            let height = (fonts.row_height(&font) * LINE_SPACING * pixels_per_point).round() / pixels_per_point;
            self.cell = vec2(width, height);
        }
        self.cell
    }

    /// Copies the rows that changed since the last call. Call with the terminal locked, and
    /// keep the lock no longer than this.
    pub fn sync<L: alacritty_terminal::event::EventListener>(&mut self, term: &mut Term<L>) {
        let (columns, lines) = (term.columns(), term.screen_lines());
        if (columns, lines) != (self.columns, self.lines) {
            self.columns = columns;
            self.lines = lines;
            self.rows.resize_with(lines, RowCache::default);
            self.snapshot.resize_with(lines, Vec::new);
            self.invalid = true;
        }
        let display_offset = term.grid().display_offset();
        let mut full = std::mem::take(&mut self.invalid) || display_offset != self.display_offset;
        self.display_offset = display_offset;

        self.dirty.clear();
        match term.damage() {
            TermDamage::Full => full = true,
            TermDamage::Partial(lines) => {
                self.dirty.extend(lines.map(|damage| damage.line).filter(|&line| line < self.lines));
            }
        }
        term.reset_damage();
        if full {
            self.dirty.clear();
            self.dirty.extend(0..lines);
        } else {
            self.dirty.sort_unstable();
            self.dirty.dedup();
        }

        let colors = term.colors();
        let theme = &self.theme;
        for &line in &self.dirty {
            let row = &term.grid()[Line(line as i32 - display_offset as i32)];
            let snap = &mut self.snapshot[line];
            snap.clear();
            snap.extend((0..columns).map(|column| {
                let cell = &row[Column(column)];
                let mut fg = theme.resolve(cell.fg, colors);
                let mut bg = theme.resolve(cell.bg, colors);
                if cell.flags.contains(Flags::DIM) {
                    fg = dim(fg, theme.background);
                }
                if cell.flags.contains(Flags::INVERSE) {
                    std::mem::swap(&mut fg, &mut bg);
                }
                if cell.flags.contains(Flags::HIDDEN) {
                    fg = bg;
                }
                CellSnap { c: cell.c, fg, bg, flags: cell.flags, zerowidth: cell.zerowidth().map(Into::into) }
            }));
        }

        let cursor = term.renderable_content().cursor;
        let line = cursor.point.line.0 + display_offset as i32;
        self.cursor = (cursor.shape != CursorShape::Hidden && (0..lines as i32).contains(&line)).then(|| {
            let cell = &term.grid()[cursor.point];
            let wide = cell.flags.contains(Flags::WIDE_CHAR);
            let cursor_color = colors[alacritty_terminal::vte::ansi::NamedColor::Cursor]
                .map(|c| Color32::from_rgb(c.r, c.g, c.b))
                .unwrap_or(theme.cursor);
            Cursor {
                line: line as usize,
                column: cursor.point.column.0,
                shape: cursor.shape,
                wide,
                // The character under a block cursor is drawn in the background colour.
                cell: CellSnap { c: cell.c, fg: cursor_color, bg: theme.background, flags: cell.flags, zerowidth: None },
            }
        });
    }

    /// Lays out the rows `sync` copied. Doesn't need the terminal.
    pub fn layout(&mut self, fonts: &mut FontsView<'_>) {
        self.stats.dirty_rows = self.dirty.len();
        for &line in &self.dirty {
            let row = &mut self.rows[line];
            let metrics = Metrics { font_size: self.font_size, cell: self.cell, pixels_per_point: self.pixels_per_point };
            build_row(row, &self.snapshot[line], &self.theme, metrics, &mut self.fits, fonts);
        }
        self.dirty.clear();
    }

    /// Paints the grid with its top-left corner at `origin`.
    pub fn paint(&mut self, painter: &Painter, origin: Pos2, focused: bool) {
        let cell = self.cell;
        let mut mesh = Mesh::default();
        let mut runs = 0;
        for (line, row) in self.rows.iter().enumerate() {
            let y = origin.y + line as f32 * cell.y;
            for &(x0, x1, color) in &row.backgrounds {
                mesh.add_colored_rect(Rect::from_x_y_ranges(origin.x + x0..=origin.x + x1, y..=y + cell.y), color);
            }
            for &(rect, color) in &row.boxes {
                mesh.add_colored_rect(rect.translate(vec2(origin.x, y)), color);
            }
            runs += row.runs.len();
        }
        painter.add(mesh);

        let fallback = self.theme.foreground;
        for (line, row) in self.rows.iter().enumerate() {
            let y = origin.y + line as f32 * cell.y;
            for (x, galley) in &row.runs {
                painter.galley(pos2(origin.x + x, y), galley.clone(), fallback);
            }
        }
        self.stats.runs = runs;

        if let Some(cursor) = &self.cursor {
            let width = if cursor.wide { 2.0 } else { 1.0 } * cell.x;
            let top_left = pos2(origin.x + cursor.column as f32 * cell.x, origin.y + cursor.line as f32 * cell.y);
            let rect = Rect::from_min_size(top_left, vec2(width, cell.y));
            let color = cursor.cell.fg;
            match cursor.shape {
                _ if !focused => {
                    painter.rect_stroke(rect.shrink(0.5), 0.0, Stroke::new(1.0, color), egui::StrokeKind::Inside);
                }
                CursorShape::Block => {
                    painter.rect_filled(rect, 0.0, color);
                    let text: String = [cursor.cell.c].into_iter().filter(|c| *c != ' ').collect();
                    if !text.is_empty() {
                        let flags = cursor.cell.flags;
                        let font = fonts::mono(self.font_size, flags.contains(Flags::BOLD), flags.contains(Flags::ITALIC));
                        let galley = painter.layout_no_wrap(text, font, cursor.cell.bg);
                        let offset = vec2(0.0, (cell.y - galley.size().y) / 2.0);
                        painter.galley(top_left + offset, galley, cursor.cell.bg);
                    }
                }
                CursorShape::Beam => {
                    painter.rect_filled(Rect::from_min_size(top_left, vec2(2.0, cell.y)), 0.0, color);
                }
                CursorShape::Underline => {
                    painter.rect_filled(Rect::from_min_size(pos2(rect.left(), rect.bottom() - 2.0), vec2(width, 2.0)), 0.0, color);
                }
                CursorShape::HollowBlock | CursorShape::Hidden => {
                    painter.rect_stroke(rect.shrink(0.5), 0.0, Stroke::new(1.0, color), egui::StrokeKind::Inside);
                }
            }
        }
    }
}

/// The style a run of text is broken on.
#[derive(Clone, Copy, PartialEq)]
struct Style {
    fg: Color32,
    flags: Flags,
}

const STYLE_FLAGS: Flags = Flags::BOLD
    .union(Flags::ITALIC)
    .union(Flags::ALL_UNDERLINES)
    .union(Flags::STRIKEOUT);

fn text_format(style: Style, font_size: f32, line_height: f32) -> TextFormat {
    let flags = style.flags;
    let line = |on: bool| if on { Stroke::new(1.0, style.fg) } else { Stroke::NONE };
    TextFormat {
        font_id: fonts::mono(font_size, flags.contains(Flags::BOLD), flags.contains(Flags::ITALIC)),
        color: style.fg,
        line_height: Some(line_height),
        underline: line(flags.intersects(Flags::ALL_UNDERLINES)),
        strikethrough: line(flags.contains(Flags::STRIKEOUT)),
        valign: Align::Center,
        ..Default::default()
    }
}

/// A run of text being collected: it starts at `column` and its next cell is `end`.
struct Run {
    column: usize,
    end: usize,
    job: LayoutJob,
    text: String,
    style: Style,
}

#[derive(Clone, Copy)]
struct Metrics {
    font_size: f32,
    cell: Vec2,
    pixels_per_point: f32,
}

fn build_row(
    row: &mut RowCache,
    cells: &[CellSnap],
    theme: &Theme,
    metrics: Metrics,
    fits: &mut HashMap<char, bool>,
    fonts: &mut FontsView<'_>,
) {
    let Metrics { font_size, cell, pixels_per_point } = metrics;
    row.backgrounds.clear();
    row.runs.clear();
    row.boxes.clear();

    // Backgrounds: one rectangle per run of the same non-default colour.
    for (column, snap) in cells.iter().enumerate() {
        if snap.bg == theme.background {
            continue;
        }
        let (x0, x1) = (column as f32 * cell.x, (column + 1) as f32 * cell.x);
        match row.backgrounds.last_mut() {
            Some(last) if last.2 == snap.bg && (last.1 - x0).abs() < 0.01 => last.1 = x1,
            _ => row.backgrounds.push((x0, x1, snap.bg)),
        }
    }

    // Text: stop after the last cell that shows something.
    let visible = |snap: &CellSnap| {
        snap.c != ' ' || snap.zerowidth.is_some() || snap.flags.intersects(Flags::ALL_UNDERLINES | Flags::STRIKEOUT)
    };
    let Some(last) = cells.iter().rposition(visible) else { return };

    let regular = fonts::mono(font_size, false, false);
    let mut run: Option<Run> = None;
    let flush = |run: &mut Option<Run>, row: &mut RowCache, fonts: &mut FontsView<'_>| {
        if let Some(mut run) = run.take() {
            run.job.append(&run.text, 0.0, text_format(run.style, font_size, cell.y));
            row.runs.push((run.column as f32 * cell.x, fonts.layout_job(run.job)));
        }
    };

    for (column, snap) in cells[..=last].iter().enumerate() {
        if snap.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
            continue; // the second half of a wide character, drawn with its first half
        }
        let style = Style { fg: snap.fg, flags: snap.flags & STYLE_FLAGS };
        let wide = snap.flags.contains(Flags::WIDE_CHAR);
        if !wide && boxes::handles(snap.c) {
            // Drawn as rectangles; the text run (if any) breaks here.
            let mut shapes = Vec::new();
            let (x0, x1) = (column as f32 * cell.x, (column + 1) as f32 * cell.x);
            let line_width = (font_size / 13.0).max(1.0 / pixels_per_point);
            boxes::shapes(snap.c, x0, x1, cell.y, line_width, pixels_per_point, &mut shapes);
            row.boxes.extend(shapes.into_iter().map(|(rect, alpha)| (rect, snap.fg.gamma_multiply(alpha))));
            continue;
        }
        let in_run = !wide
            && snap.zerowidth.is_none()
            && *fits.entry(snap.c).or_insert_with(|| one_cell_wide(snap.c, &regular, cell.x, fonts));

        if !in_run {
            flush(&mut run, row, fonts);
            let mut text = String::from(snap.c);
            text.extend(snap.zerowidth.iter().flat_map(|chars| chars.iter()));
            let mut job = LayoutJob::default();
            job.append(&text, 0.0, text_format(style, font_size, cell.y));
            let galley = fonts.layout_job(job);
            // Centre the glyph in its cells.
            let cells_wide = if wide { 2.0 } else { 1.0 };
            let x = column as f32 * cell.x + ((cells_wide * cell.x - galley.size().x) / 2.0).max(0.0);
            row.runs.push((x, galley));
            continue;
        }

        match &mut run {
            Some(current) if current.end == column => {
                if current.style != style {
                    let format = text_format(current.style, font_size, cell.y);
                    current.job.append(&current.text, 0.0, format);
                    current.text.clear();
                    current.style = style;
                }
                current.text.push(snap.c);
                current.end = column + 1;
            }
            _ => {
                flush(&mut run, row, fonts);
                run = Some(Run { column, end: column + 1, job: LayoutJob::default(), text: String::from(snap.c), style });
            }
        }
    }
    flush(&mut run, row, fonts);
}

fn one_cell_wide(c: char, font: &egui::FontId, cell_width: f32, fonts: &mut FontsView<'_>) -> bool {
    if c.is_ascii_graphic() || c == ' ' {
        return true;
    }
    fonts.has_glyph(font, c) && (fonts.glyph_width(font, c) - cell_width).abs() < 0.01
}

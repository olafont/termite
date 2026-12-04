//! Box-drawing (U+2500–U+257F) and block (U+2580–U+259F) characters, drawn as rectangles
//! instead of font glyphs, so lines meet exactly from cell to cell whatever the line spacing.
//!
//! Everything is computed in whole device pixels, then returned in points.

use egui::{Rect, pos2};

/// For U+2500 + i: the weight of the arm going up, right, down, left
/// (0 none, 1 light, 2 heavy, 3 double), or `x` for characters left to the font (diagonals).
const ARMS: [&str; 128] = [
    "0101", "0202", "1010", "2020", "0101", "0202", "1010", "2020", // ─ ━ │ ┃ ┄ ┅ ┆ ┇
    "0101", "0202", "1010", "2020", "0110", "0210", "0120", "0220", // ┈ ┉ ┊ ┋ ┌ ┍ ┎ ┏
    "0011", "0012", "0021", "0022", "1100", "1200", "2100", "2200", // ┐ ┑ ┒ ┓ └ ┕ ┖ ┗
    "1001", "1002", "2001", "2002", "1110", "1210", "2110", "1120", // ┘ ┙ ┚ ┛ ├ ┝ ┞ ┟
    "2120", "2210", "1220", "2220", "1011", "1012", "2011", "1021", // ┠ ┡ ┢ ┣ ┤ ┥ ┦ ┧
    "2021", "2012", "1022", "2022", "0111", "0112", "0211", "0212", // ┨ ┩ ┪ ┫ ┬ ┭ ┮ ┯
    "0121", "0122", "0221", "0222", "1101", "1102", "1201", "1202", // ┰ ┱ ┲ ┳ ┴ ┵ ┶ ┷
    "2101", "2102", "2201", "2202", "1111", "1112", "1211", "1212", // ┸ ┹ ┺ ┻ ┼ ┽ ┾ ┿
    "2111", "1121", "2121", "2112", "2211", "1122", "1221", "2212", // ╀ ╁ ╂ ╃ ╄ ╅ ╆ ╇
    "1222", "2122", "2221", "2222", "0101", "0202", "1010", "2020", // ╈ ╉ ╊ ╋ ╌ ╍ ╎ ╏
    "0303", "3030", "0310", "0130", "0330", "0013", "0031", "0033", // ═ ║ ╒ ╓ ╔ ╕ ╖ ╗
    "1300", "3100", "3300", "1003", "3001", "3003", "1310", "3130", // ╘ ╙ ╚ ╛ ╜ ╝ ╞ ╟
    "3330", "1013", "3031", "3033", "0313", "0131", "0333", "1303", // ╠ ╡ ╢ ╣ ╤ ╥ ╦ ╧
    "3101", "3303", "1313", "3131", "3333", "0110", "0011", "1001", // ╨ ╩ ╪ ╫ ╬ ╭ ╮ ╯
    "1100", "x", "x", "x", "0001", "1000", "0100", "0010", //          ╰ ╱ ╲ ╳ ╴ ╵ ╶ ╷
    "0002", "2000", "0200", "0020", "0201", "1020", "0102", "2010", // ╸ ╹ ╺ ╻ ╼ ╽ ╾ ╿
];

/// Whether `c` is drawn by this module.
pub fn handles(c: char) -> bool {
    match c as u32 {
        0x2500..=0x257f => ARMS[c as usize - 0x2500] != "x",
        0x2580..=0x259f => true,
        _ => false,
    }
}

/// The rectangles that draw `c` in the cell spanning `x0..x1` (points, from the row's left) on
/// a row `height` points high, each with an opacity (1.0 except for shades).
pub fn shapes(c: char, x0: f32, x1: f32, height: f32, line_width: f32, ppp: f32, out: &mut Vec<(Rect, f32)>) {
    let px = |v: f32| (v * ppp).round() as i32;
    let cell = Cell { x0: px(x0), x1: px(x1), y0: 0, y1: px(height), ppp };
    let code = c as u32;
    if code >= 0x2580 {
        block(code, &cell, out);
    } else {
        let arms: Vec<u8> = ARMS[code as usize - 0x2500].bytes().map(|b| b - b'0').collect();
        lines([arms[0], arms[1], arms[2], arms[3]], &cell, px(line_width).max(1), out);
    }
}

struct Cell {
    x0: i32,
    x1: i32,
    y0: i32,
    y1: i32,
    ppp: f32,
}

impl Cell {
    fn push(&self, x0: i32, y0: i32, x1: i32, y1: i32, alpha: f32, out: &mut Vec<(Rect, f32)>) {
        let (x0, x1) = (x0.max(self.x0), x1.min(self.x1));
        let (y0, y1) = (y0.max(self.y0), y1.min(self.y1));
        if x1 > x0 && y1 > y0 {
            let p = |x: i32, y: i32| pos2(x as f32 / self.ppp, y as f32 / self.ppp);
            out.push((Rect::from_min_max(p(x0, y0), p(x1, y1)), alpha));
        }
    }

    /// A rectangle given as fractions of the cell.
    fn fraction(&self, fx0: f32, fy0: f32, fx1: f32, fy1: f32, alpha: f32, out: &mut Vec<(Rect, f32)>) {
        let x = |f: f32| self.x0 + ((self.x1 - self.x0) as f32 * f).round() as i32;
        let y = |f: f32| self.y0 + ((self.y1 - self.y0) as f32 * f).round() as i32;
        self.push(x(fx0), y(fy0), x(fx1), y(fy1), alpha, out);
    }
}

/// Lines from the cell's centre to its edges. `arms` is up, right, down, left.
fn lines(arms: [u8; 4], cell: &Cell, light: i32, out: &mut Vec<(Rect, f32)>) {
    let [up, right, down, left] = arms;
    let (cx, cy) = ((cell.x0 + cell.x1) / 2, (cell.y0 + cell.y1) / 2);
    let thickness = |weight: u8| if weight == 2 { light * 2 } else { light };
    // Double lines: two light lines whose centres are `gap` away from the cell's centre line.
    let gap = light;
    let half = light / 2;

    // How far an arm reaches past the centre, so that it covers the arms across it.
    let reach = |across: [u8; 2], own: u8| -> i32 {
        if across.contains(&3) {
            gap + light - half
        } else {
            let widest = across.iter().map(|&w| if w > 0 { thickness(w) } else { 0 }).max().unwrap_or(0);
            (widest.max(thickness(own)) + 1) / 2
        }
    };
    // Where one of the two lines of a double arm ends near the centre: `near` is the arm across
    // on this line's side, `far` the one on the other side.
    let double_reach = |near: u8, far: u8| -> i32 {
        if near == 3 {
            half - gap // stops at the inner line across
        } else if far == 3 {
            gap + light - half // goes on to the outer line across
        } else if near > 0 || far > 0 {
            (thickness(near.max(far)) + 1) / 2
        } else {
            light - half
        }
    };

    // Horizontal arms.
    for (weight, toward_right) in [(right, true), (left, false)] {
        if weight == 0 {
            continue;
        }
        let span = |e: i32| if toward_right { (cx - e, cell.x1) } else { (cell.x0, cx + e) };
        if weight == 3 {
            for (offset, near, far) in [(-gap, up, down), (gap, down, up)] {
                let (a, b) = span(double_reach(near, far));
                let y = cy + offset - half;
                cell.push(a, y, b, y + light, 1.0, out);
            }
        } else {
            let t = thickness(weight);
            let (a, b) = span(reach([up, down], weight));
            let y = cy - t / 2;
            cell.push(a, y, b, y + t, 1.0, out);
        }
    }
    // Vertical arms.
    for (weight, toward_down) in [(down, true), (up, false)] {
        if weight == 0 {
            continue;
        }
        let span = |e: i32| if toward_down { (cy - e, cell.y1) } else { (cell.y0, cy + e) };
        if weight == 3 {
            for (offset, near, far) in [(-gap, left, right), (gap, right, left)] {
                let (a, b) = span(double_reach(near, far));
                let x = cx + offset - half;
                cell.push(x, a, x + light, b, 1.0, out);
            }
        } else {
            let t = thickness(weight);
            let (a, b) = span(reach([left, right], weight));
            let x = cx - t / 2;
            cell.push(x, a, x + t, b, 1.0, out);
        }
    }
}

fn block(code: u32, cell: &Cell, out: &mut Vec<(Rect, f32)>) {
    let eighth = |n: u32| n as f32 / 8.0;
    match code {
        0x2580 => cell.fraction(0.0, 0.0, 1.0, 0.5, 1.0, out),                        // ▀
        0x2581..=0x2587 => cell.fraction(0.0, 1.0 - eighth(code - 0x2580), 1.0, 1.0, 1.0, out), // ▁…▇
        0x2588 => cell.fraction(0.0, 0.0, 1.0, 1.0, 1.0, out),                        // █
        0x2589..=0x258f => cell.fraction(0.0, 0.0, eighth(0x2590 - code), 1.0, 1.0, out), // ▉…▏
        0x2590 => cell.fraction(0.5, 0.0, 1.0, 1.0, 1.0, out),                        // ▐
        0x2591 => cell.fraction(0.0, 0.0, 1.0, 1.0, 0.25, out),                       // ░
        0x2592 => cell.fraction(0.0, 0.0, 1.0, 1.0, 0.5, out),                        // ▒
        0x2593 => cell.fraction(0.0, 0.0, 1.0, 1.0, 0.75, out),                       // ▓
        0x2594 => cell.fraction(0.0, 0.0, 1.0, eighth(1), 1.0, out),                  // ▔
        0x2595 => cell.fraction(1.0 - eighth(1), 0.0, 1.0, 1.0, 1.0, out),            // ▕
        _ => {
            // Quadrants ▖ ▗ ▘ ▙ ▚ ▛ ▜ ▝ ▞ ▟, as bits: upper left, upper right, lower left, lower right.
            let bits: u8 = match code {
                0x2596 => 0b0010,
                0x2597 => 0b0001,
                0x2598 => 0b1000,
                0x2599 => 0b1011,
                0x259a => 0b1001,
                0x259b => 0b1110,
                0x259c => 0b1101,
                0x259d => 0b0100,
                0x259e => 0b0110,
                _ => 0b0111, // ▟
            };
            let quadrants = [(0.0, 0.0), (0.5, 0.0), (0.0, 0.5), (0.5, 0.5)];
            for (i, (x, y)) in quadrants.into_iter().enumerate() {
                if bits & (0b1000 >> i) != 0 {
                    cell.fraction(x, y, x + 0.5, y + 0.5, 1.0, out);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn horizontal_lines_span_the_cell_and_meet_their_neighbours() {
        let mut out = Vec::new();
        shapes('─', 0.0, 8.0, 18.0, 1.0, 2.0, &mut out);
        assert_eq!(out.len(), 2);
        let left = out.iter().map(|(r, _)| r.left()).fold(f32::MAX, f32::min);
        let right = out.iter().map(|(r, _)| r.right()).fold(f32::MIN, f32::max);
        assert_eq!((left, right), (0.0, 8.0));
    }

    #[test]
    fn handles_lines_and_blocks_but_not_diagonals() {
        assert!(handles('┼') && handles('═') && handles('█') && handles('░'));
        assert!(!handles('╱') && !handles('a'));
    }
}

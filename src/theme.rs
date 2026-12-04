//! Terminal colours: a theme gives the 16 ANSI colours plus foreground, background and cursor;
//! the 240 others of the 256-colour palette are computed the standard xterm way.

use alacritty_terminal::term::color::Colors;
use alacritty_terminal::vte::ansi::{Color, NamedColor, Rgb};
use egui::Color32;

#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub foreground: Color32,
    pub background: Color32,
    pub cursor: Color32,
    pub ansi: [Color32; 16],
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

impl Theme {
    pub const LIGHT: Theme = Theme {
        foreground: rgb(0x1f2933),
        background: rgb(0xfbfcfd),
        cursor: rgb(0x2f6fdf),
        ansi: [
            rgb(0x1f2933), rgb(0xc4314b), rgb(0x2b8a3e), rgb(0x9a6700),
            rgb(0x2f6fdf), rgb(0x8e44ad), rgb(0x0b7f8a), rgb(0xc7ced6),
            rgb(0x6b7785), rgb(0xe03e5a), rgb(0x37a24b), rgb(0xb98500),
            rgb(0x4a86f0), rgb(0xa45bc4), rgb(0x1597a3), rgb(0xffffff),
        ],
    };

    pub const DARK: Theme = Theme {
        foreground: rgb(0xd8dee9),
        background: rgb(0x1b1f26),
        cursor: rgb(0x62a0fa),
        ansi: [
            rgb(0x2b313b), rgb(0xe06c75), rgb(0x98c379), rgb(0xe5c07b),
            rgb(0x61afef), rgb(0xc678dd), rgb(0x56b6c2), rgb(0xc8ced8),
            rgb(0x5c6370), rgb(0xf07f88), rgb(0xa9d68a), rgb(0xf0cd8c),
            rgb(0x7cbcf5), rgb(0xd68ce8), rgb(0x6cc7d2), rgb(0xffffff),
        ],
    };

    /// Colour `index` of the 256-colour palette.
    pub fn indexed(&self, index: u8) -> Color32 {
        match index {
            0..=15 => self.ansi[index as usize],
            16..=231 => {
                let i = index - 16;
                let level = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
                Color32::from_rgb(level(i / 36), level((i / 6) % 6), level(i % 6))
            }
            232..=255 => {
                let v = 8 + (index - 232) * 10;
                Color32::from_rgb(v, v, v)
            }
        }
    }

    /// The colour a cell asks for. `overrides` holds colours the program changed (OSC 4/10/11).
    pub fn resolve(&self, color: Color, overrides: &Colors) -> Color32 {
        match color {
            Color::Spec(Rgb { r, g, b }) => Color32::from_rgb(r, g, b),
            Color::Indexed(i) => match overrides[i as usize] {
                Some(c) => to_color32(c),
                None => self.indexed(i),
            },
            Color::Named(named) => match overrides[named] {
                Some(c) => to_color32(c),
                None => self.named(named),
            },
        }
    }

    pub fn named(&self, named: NamedColor) -> Color32 {
        use NamedColor::*;
        match named {
            Foreground | BrightForeground => self.foreground,
            Background => self.background,
            Cursor => self.cursor,
            DimForeground => dim(self.foreground, self.background),
            DimBlack | DimRed | DimGreen | DimYellow | DimBlue | DimMagenta | DimCyan | DimWhite => {
                let base = named as usize - DimBlack as usize;
                dim(self.ansi[base], self.background)
            }
            other => self.ansi[other as usize],
        }
    }

    /// The colour of palette slot `index` (0–255, then 256 foreground, 257 background, 258 cursor),
    /// for programs that ask for it.
    pub fn slot(&self, index: usize, overrides: &Colors) -> Rgb {
        let color = overrides[index].map(to_color32).unwrap_or_else(|| match index {
            0..=255 => self.indexed(index as u8),
            256 => self.foreground,
            257 => self.background,
            _ => self.cursor,
        });
        Rgb { r: color.r(), g: color.g(), b: color.b() }
    }
}

fn to_color32(c: Rgb) -> Color32 {
    Color32::from_rgb(c.r, c.g, c.b)
}

/// `color` two thirds of the way from the background: the "faint" text attribute.
pub fn dim(color: Color32, background: Color32) -> Color32 {
    let mix = |a: u8, b: u8| ((a as u16 * 2 + b as u16) / 3) as u8;
    Color32::from_rgb(mix(color.r(), background.r()), mix(color.g(), background.g()), mix(color.b(), background.b()))
}

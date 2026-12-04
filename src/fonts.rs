//! The bundled fonts: IBM Plex Mono for the terminal (one egui family per style, since egui
//! has no synthetic bold or italic) and IBM Plex Sans for the window's own text.
//! Both are under the SIL Open Font License, see `assets/fonts/OFL.txt`.

use std::sync::Arc;

use egui::{FontData, FontDefinitions, FontFamily, FontId};

const BOLD: &str = "mono-bold";
const ITALIC: &str = "mono-italic";
const BOLD_ITALIC: &str = "mono-bold-italic";
const SANS_SEMIBOLD: &str = "sans-semibold";

pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    // egui's own fonts stay after Plex, as fallbacks for symbols and emoji Plex doesn't have.
    let fallbacks = fonts.families.get(&FontFamily::Monospace).cloned().unwrap_or_default();
    let mut add = |name: &str, bytes: &'static [u8]| {
        fonts.font_data.insert(name.to_owned(), Arc::new(FontData::from_static(bytes)));
    };
    add("plex-mono", include_bytes!("../assets/fonts/IBMPlexMono-Regular.ttf"));
    add(BOLD, include_bytes!("../assets/fonts/IBMPlexMono-Bold.ttf"));
    add(ITALIC, include_bytes!("../assets/fonts/IBMPlexMono-Italic.ttf"));
    add(BOLD_ITALIC, include_bytes!("../assets/fonts/IBMPlexMono-BoldItalic.ttf"));
    add("plex-sans", include_bytes!("../assets/fonts/IBMPlexSans-Regular.ttf"));
    add(SANS_SEMIBOLD, include_bytes!("../assets/fonts/IBMPlexSans-SemiBold.ttf"));

    fonts.families.entry(FontFamily::Monospace).or_default().insert(0, "plex-mono".to_owned());
    fonts.families.entry(FontFamily::Proportional).or_default().insert(0, "plex-sans".to_owned());
    for name in [BOLD, ITALIC, BOLD_ITALIC, SANS_SEMIBOLD] {
        let mut family = vec![name.to_owned()];
        family.extend(fallbacks.iter().cloned());
        fonts.families.insert(FontFamily::Name(name.into()), family);
    }
    ctx.set_fonts(fonts);
}

/// The terminal font for a cell's style.
pub fn mono(size: f32, bold: bool, italic: bool) -> FontId {
    let family = match (bold, italic) {
        (false, false) => FontFamily::Monospace,
        (true, false) => FontFamily::Name(BOLD.into()),
        (false, true) => FontFamily::Name(ITALIC.into()),
        (true, true) => FontFamily::Name(BOLD_ITALIC.into()),
    };
    FontId::new(size, family)
}

/// The interface font: IBM Plex Sans, regular or semibold (titles, the active tab).
pub fn sans(size: f32, semibold: bool) -> FontId {
    if semibold { FontId::new(size, FontFamily::Name(SANS_SEMIBOLD.into())) } else { FontId::proportional(size) }
}

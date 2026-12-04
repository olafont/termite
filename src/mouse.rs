//! The mouse, for programs that ask for it (vim, htop, tmux…) and for links.
//!
//! [`report`] encodes a click, a release, a move or a wheel step the way xterm does, in the
//! format the program turned on: SGR (`ESC [ < b ; x ; y M`), UTF-8, or the original one.
//! [`link_at`] finds the web address under a cell in a line of text.

/// Buttons as the terminal numbers them.
pub const LEFT: u8 = 0;
pub const MIDDLE: u8 = 1;
pub const RIGHT: u8 = 2;
/// A move with no button down (reported only in "any motion" mode).
pub const NO_BUTTON: u8 = 3;
pub const WHEEL_UP: u8 = 64;
pub const WHEEL_DOWN: u8 = 65;

#[derive(Clone, Copy, Default)]
pub struct Modifiers {
    pub shift: bool,
    pub alt: bool,
    pub ctrl: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Encoding {
    /// `ESC [ < b ; x ; y M` (or `m` on release): any size, and says which button was released.
    Sgr,
    /// The original encoding, but with coordinates past 95 written as UTF-8.
    Utf8,
    /// `ESC [ M b x y`, each a byte plus 32: no coordinate past 223.
    Normal,
}

/// The bytes that tell the program about `button` at (`column`, `line`), counted from 0.
/// None when the place can't be written in this encoding.
pub fn report(button: u8, column: usize, line: usize, pressed: bool, motion: bool, modifiers: Modifiers, encoding: Encoding) -> Option<Vec<u8>> {
    let mut code = button;
    if motion {
        code += 32;
    }
    if modifiers.shift {
        code += 4;
    }
    if modifiers.alt {
        code += 8;
    }
    if modifiers.ctrl {
        code += 16;
    }
    let (x, y) = (column + 1, line + 1);
    match encoding {
        Encoding::Sgr => Some(format!("\x1b[<{code};{x};{y}{}", if pressed { 'M' } else { 'm' }).into_bytes()),
        Encoding::Utf8 | Encoding::Normal => {
            // These encodings can't say which button was released: 3 means "released".
            if !pressed && button < WHEEL_UP {
                code = (code & !3) | 3;
            }
            let mut bytes = b"\x1b[M".to_vec();
            bytes.push(32 + code);
            for value in [x, y] {
                let value = 32 + value;
                match encoding {
                    Encoding::Normal if value <= 255 => bytes.push(value as u8),
                    Encoding::Utf8 if value < 2048 => {
                        let mut buffer = [0; 4];
                        bytes.extend_from_slice(char::from_u32(value as u32)?.encode_utf8(&mut buffer).as_bytes());
                    }
                    _ => return None,
                }
            }
            Some(bytes)
        }
    }
}

const SCHEMES: &[&str] = &["https://", "http://", "file://", "ftp://", "mailto:"];

/// The web address in `text` that covers position `at`, as a range of positions.
pub fn link_at(text: &[char], at: usize) -> Option<std::ops::Range<usize>> {
    let string: String = text.iter().collect();
    // Byte offset of each char, to go from `string`'s matches back to positions in `text`.
    let starts: Vec<usize> = string.char_indices().map(|(i, _)| i).collect();
    let position = |byte: usize| starts.partition_point(|&start| start < byte);
    for scheme in SCHEMES {
        for (byte, _) in string.match_indices(scheme) {
            let start = position(byte);
            let mut end = start + scheme.chars().count();
            while end < text.len() && !ends_link(text[end]) {
                end += 1;
            }
            // Punctuation right after an address belongs to the sentence, not the address; a
            // closing bracket stays if the address opened one.
            while end > start {
                let last = text[end - 1];
                let opened = |open: char| text[start..end].iter().filter(|&&c| c == open).count();
                let closed = |close: char| text[start..end].iter().filter(|&&c| c == close).count();
                let unbalanced = match last {
                    ')' => closed(')') > opened('('),
                    ']' => closed(']') > opened('['),
                    _ => false,
                };
                if matches!(last, '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '"') || unbalanced {
                    end -= 1;
                } else {
                    break;
                }
            }
            if end > start + scheme.chars().count() && (start..end).contains(&at) {
                return Some(start..end);
            }
        }
    }
    None
}

/// What ⌘-clicking a link does. Links come from whatever runs in the terminal (a program can
/// tag any text with any address, OSC 8), so only harmless kinds are opened.
#[derive(Debug, PartialEq)]
pub enum Open {
    /// A web page, a mail, an FTP site: opened by the default app for it.
    Url(String),
    /// A local file: shown in the Finder, never opened (it could be an app or a script).
    Reveal(std::path::PathBuf),
}

/// How to open `link`, or None if it is not a kind Termite opens.
pub fn to_open(link: &str) -> Option<Open> {
    if link.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return None;
    }
    let lower = link.to_ascii_lowercase();
    for scheme in ["https://", "http://", "ftp://", "mailto:"] {
        if lower.starts_with(scheme) && link.len() > scheme.len() {
            return Some(Open::Url(link.to_owned()));
        }
    }
    if lower.starts_with("file://") {
        // file:///path or file://localhost/path; another host isn't this Mac.
        let rest = &link["file://".len()..];
        let path = if rest.starts_with('/') {
            rest
        } else if rest.to_ascii_lowercase().starts_with("localhost/") {
            &rest["localhost".len()..]
        } else {
            return None;
        };
        return Some(Open::Reveal(percent_decode(path)?.into()));
    }
    None
}

/// `%20` and the like back to the bytes they stand for.
fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    let decoded = String::from_utf8(out).ok()?;
    (!decoded.contains('\0')).then_some(decoded)
}

fn ends_link(c: char) -> bool {
    c.is_whitespace() || matches!(c, '<' | '>' | '"' | '`' | '{' | '}' | '|' | '\\' | '^') || c == '\0'
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_clicks_as_xterm_does() {
        let none = Modifiers::default();
        assert_eq!(report(LEFT, 4, 9, true, false, none, Encoding::Sgr).unwrap(), b"\x1b[<0;5;10M");
        assert_eq!(report(LEFT, 4, 9, false, false, none, Encoding::Sgr).unwrap(), b"\x1b[<0;5;10m");
        let ctrl = Modifiers { ctrl: true, ..none };
        assert_eq!(report(RIGHT, 0, 0, true, true, ctrl, Encoding::Sgr).unwrap(), b"\x1b[<50;1;1M");
        assert_eq!(report(WHEEL_UP, 0, 0, true, false, none, Encoding::Sgr).unwrap(), b"\x1b[<64;1;1M");
        // The original encoding: bytes plus 32, and 3 for any release.
        assert_eq!(report(LEFT, 4, 9, true, false, none, Encoding::Normal).unwrap(), b"\x1b[M %*");
        assert_eq!(report(RIGHT, 4, 9, false, false, none, Encoding::Normal).unwrap(), b"\x1b[M#%*");
        assert!(report(LEFT, 300, 0, true, false, none, Encoding::Normal).is_none());
        assert_eq!(report(LEFT, 300, 0, true, false, none, Encoding::Utf8).unwrap(), "\x1b[M \u{14d}!".as_bytes());
    }

    #[test]
    fn finds_the_link_under_the_pointer() {
        let text: Vec<char> = "see https://example.com/a_(b)/c?x=1. and (http://x.org)".chars().collect();
        let first = link_at(&text, 10).unwrap();
        assert_eq!(text[first].iter().collect::<String>(), "https://example.com/a_(b)/c?x=1");
        let second = link_at(&text, 45).unwrap();
        assert_eq!(text[second].iter().collect::<String>(), "http://x.org");
        assert!(link_at(&text, 1).is_none());
        assert!(link_at(&"https:// alone".chars().collect::<Vec<_>>(), 2).is_none());
    }

    #[test]
    fn opens_only_harmless_links() {
        assert_eq!(to_open("https://example.com/a"), Some(Open::Url("https://example.com/a".into())));
        assert_eq!(to_open("MAILTO:me@example.com"), Some(Open::Url("MAILTO:me@example.com".into())));
        assert_eq!(to_open("file:///Users/me/My%20Notes.txt"), Some(Open::Reveal("/Users/me/My Notes.txt".into())));
        assert_eq!(to_open("file://localhost/tmp/x"), Some(Open::Reveal("/tmp/x".into())));
        // Apps, scripts and other schemes are not opened, nor things `open` reads as options.
        for link in ["-a Calculator", "/System/Applications/Calculator.app", "x-apple.systempreferences:", "javascript:alert(1)", "file://evil.example/share", "https://", "https://a b", "https://a\x1b", "file:///tmp/%00x", "file:///tmp/%zz"] {
            assert_eq!(to_open(link), None, "{link}");
        }
    }
}

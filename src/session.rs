//! The session saved between launches: the window's place, its tabs with their names, how
//! each tab is split, and the folder each pane's shell was in. Programs that were running
//! aren't restored: each pane starts a new shell in its folder.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::layout::Direction;

#[derive(Serialize, Deserialize, Debug, PartialEq)]
pub struct Session {
    pub tabs: Vec<SavedTab>,
    pub active: usize,
    pub window: Option<SavedWindow>,
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
pub struct SavedWindow {
    /// Top-left corner of the window, in points on the desktop.
    pub position: Option<[f32; 2]>,
    /// Size of the window's content, in points.
    pub size: [f32; 2],
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
pub struct SavedTab {
    /// The name the user gave the tab, if any.
    pub name: Option<String>,
    pub layout: SavedNode,
    /// Which pane had the focus, counted in the order the panes appear in `layout`.
    pub focused: usize,
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
pub enum SavedNode {
    Pane {
        cwd: Option<PathBuf>,
        /// Its text size, when not the default.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        font_size: Option<f32>,
    },
    Split { direction: Direction, ratio: f32, first: Box<SavedNode>, second: Box<SavedNode> },
}

/// Termite's own folder: `~/Library/Application Support/Termite`.
pub fn folder() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("HOME")?).join("Library/Application Support/Termite"))
}

/// Where the session is kept: `TERMITE_SESSION` if set (for tests and screenshots), else
/// `session.json` in Termite's folder.
pub fn path() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("TERMITE_SESSION") {
        return Some(path.into());
    }
    Some(folder()?.join("session.json"))
}

/// What the user chose that isn't about one window: kept when the session is forgotten.
#[derive(Serialize, Deserialize, Debug, Default, PartialEq)]
pub struct Settings {
    /// None: follow macOS's appearance when Termite starts.
    pub theme: Option<crate::theme::Choice>,
    /// Let agents connect over MCP (`mcp.rs`). Off unless ticked in the ◐ menu.
    #[serde(default)]
    pub agents: bool,
}

/// `TERMITE_SETTINGS` if set, else `settings.json` in Termite's folder.
pub fn settings_path() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("TERMITE_SETTINGS") {
        return Some(path.into());
    }
    Some(folder()?.join("settings.json"))
}

pub fn load_settings() -> Settings {
    settings_path().and_then(|path| std::fs::read_to_string(path).ok()).and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

pub fn save_settings(settings: &Settings) {
    let Some(path) = settings_path() else { return };
    let write = || -> std::io::Result<()> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        std::fs::write(&path, serde_json::to_vec_pretty(settings)?)
    };
    if let Err(error) = write() {
        eprintln!("termite: couldn't save the settings to {}: {error}", path.display());
    }
}

/// The saved session: None if there is none, an error if it can't be read.
pub fn load() -> Result<Option<Session>, String> {
    let Some(path) = path() else { return Ok(None) };
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("{}: {error}", path.display())),
    };
    let session: Session = serde_json::from_str(&text).map_err(|error| format!("{}: {error}", path.display()))?;
    Ok((!session.tabs.is_empty()).then_some(session))
}

/// Writes the session, through a temporary file so that a crash never leaves half a file.
pub fn save(session: &Session) {
    let Some(path) = path() else { return };
    let write = || -> std::io::Result<()> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let temporary = path.with_extension("json.tmp");
        std::fs::write(&temporary, serde_json::to_vec_pretty(session)?)?;
        std::fs::rename(&temporary, &path)
    };
    if let Err(error) = write() {
        eprintln!("termite: couldn't save the session to {}: {error}", path.display());
    }
}

/// Sets the session aside as `session-previous.json`: the next launch starts with one pane,
/// and the old session can still be brought back by renaming the file.
pub fn set_aside() -> Option<PathBuf> {
    set_aside_as("session-previous.json")
}

/// Moves the session file to `name` in the same folder.
pub fn set_aside_as(name: &str) -> Option<PathBuf> {
    let path = path()?;
    let previous = path.with_file_name(name);
    std::fs::rename(&path, &previous).ok()?;
    Some(previous)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_from_before_text_sizes_still_reads() {
        let text = r#"{"tabs":[{"name":null,"layout":{"Pane":{"cwd":"/tmp"}},"focused":0}],"active":0,"window":null}"#;
        let session: Session = serde_json::from_str(text).unwrap();
        assert_eq!(session.tabs[0].layout, SavedNode::Pane { cwd: Some("/tmp".into()), font_size: None });
    }

    #[test]
    fn a_session_reads_back_as_written() {
        let session = Session {
            tabs: vec![SavedTab {
                name: Some("server".into()),
                layout: SavedNode::Split {
                    direction: Direction::Below,
                    ratio: 0.3,
                    first: Box::new(SavedNode::Pane { cwd: Some("/tmp".into()), font_size: Some(20.0) }),
                    second: Box::new(SavedNode::Pane { cwd: None, font_size: None }),
                },
                focused: 1,
            }],
            active: 0,
            window: Some(SavedWindow { position: Some([10.0, 20.0]), size: [900.0, 560.0] }),
        };
        let text = serde_json::to_string(&session).unwrap();
        assert_eq!(serde_json::from_str::<Session>(&text).unwrap(), session);
    }
}

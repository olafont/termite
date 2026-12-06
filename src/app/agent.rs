//! The tools agents can call over MCP (see `mcp.rs`): list the tabs and panes, read a pane,
//! type in it, open, split, rename, focus and close. They run here, on the UI thread, at the
//! start of a frame, since they touch the tabs and panes.

use egui::{Key, Modifiers};
use serde_json::{Value, json};

use super::{App, Closing, Tab};
use crate::layout::{Direction, Node, PaneId};

/// The most lines `read_pane` returns.
const MAX_LINES: u64 = 10_000;

/// The tools, as MCP's `tools/list` describes them.
pub fn tools() -> Value {
    let pane = json!({ "type": "integer", "description": "A pane's number, from list_panes. Left out: the focused pane." });
    let cwd = json!({ "type": "string", "description": "The folder its shell starts in. Left out: the home folder." });
    json!([
        {
            "name": "list_panes",
            "description": "Lists Termite's tabs and their panes: each pane's number, folder, the program running in it (none when its shell waits at the prompt), its title and size, and which tab and pane have the focus.",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": { "readOnlyHint": true },
        },
        {
            "name": "read_pane",
            "description": "The text in a pane: what is on its screen, or with `lines`, its last lines including the history above the screen.",
            "inputSchema": { "type": "object", "properties": {
                "pane": pane,
                "lines": { "type": "integer", "minimum": 1, "maximum": MAX_LINES, "description": "How many lines, counted from the bottom." },
            } },
            "annotations": { "readOnlyHint": true },
        },
        {
            "name": "send_text",
            "description": "Types text into a pane, as if the user typed it. With `enter: true`, presses Enter after it, which runs a command at a shell prompt. Read the pane afterwards to see the output.",
            "inputSchema": { "type": "object", "properties": {
                "pane": pane,
                "text": { "type": "string" },
                "enter": { "type": "boolean", "description": "Press Enter after the text. Default false." },
            }, "required": ["text"] },
        },
        {
            "name": "send_keys",
            "description": "Presses keys in a pane, in order. A key is a name (Enter, Tab, Escape, Backspace, Delete, Up, Down, Left, Right, Home, End, PageUp, PageDown, F1–F12, Space, or a letter or digit) with optional modifiers before it: \"ctrl+c\", \"alt+left\", \"shift+tab\".",
            "inputSchema": { "type": "object", "properties": {
                "pane": pane,
                "keys": { "type": "array", "items": { "type": "string" }, "minItems": 1 },
            }, "required": ["keys"] },
        },
        {
            "name": "new_tab",
            "description": "Opens a new tab with a shell, after the current tab, and shows it. Returns its pane's number.",
            "inputSchema": { "type": "object", "properties": {
                "cwd": cwd,
                "name": { "type": "string", "description": "The tab's name. Left out: \"untitled\"." },
            } },
        },
        {
            "name": "split_pane",
            "description": "Splits a pane in two, with a new shell in the new half, and gives it the focus. Returns its number.",
            "inputSchema": { "type": "object", "properties": {
                "pane": pane,
                "direction": { "type": "string", "enum": ["right", "below"], "description": "Where the new pane goes. Default right." },
                "cwd": cwd,
            } },
        },
        {
            "name": "rename_tab",
            "description": "Renames the tab holding a pane. An empty name makes it \"untitled\" again. The name is only a label.",
            "inputSchema": { "type": "object", "properties": {
                "pane": pane,
                "name": { "type": "string" },
            }, "required": ["name"] },
        },
        {
            "name": "focus_pane",
            "description": "Shows a pane's tab and gives the pane the keyboard focus.",
            "inputSchema": { "type": "object", "properties": { "pane": pane }, "required": ["pane"] },
        },
        {
            "name": "close_pane",
            "description": "Closes a pane, and its tab if it was the last pane there. If a program is running in it, Termite asks the user instead, and the pane stays open unless they agree.",
            "inputSchema": { "type": "object", "properties": { "pane": pane }, "required": ["pane"] },
            "annotations": { "destructiveHint": true },
        },
    ])
}

impl App {
    /// Starts or stops listening to agents, as the setting says. The error, if the port is
    /// taken, shows in the ◐ menu.
    pub(super) fn listen_to_agents(&mut self, ctx: &egui::Context) {
        if !self.agents_on {
            self.agents = None;
            self.agents_error = None;
            return;
        }
        if self.agents.is_some() {
            return;
        }
        let wake = ctx.clone();
        match crate::mcp::Server::start(crate::mcp::PORT, tools(), move || wake.request_repaint()) {
            Ok(server) => {
                crate::crash::note(&format!("listening to agents on port {}", server.port()));
                self.agents = Some(server);
                self.agents_error = None;
            }
            Err(error) => self.agents_error = Some(format!("Can't listen on port {}: {error}", crate::mcp::PORT)),
        }
    }

    /// Answers the tool calls that arrived since the last frame.
    pub(super) fn answer_agents(&mut self, ctx: &egui::Context) {
        let Some(server) = &self.agents else { return };
        let calls: Vec<_> = server.calls().collect();
        for call in calls {
            let result = self.run_tool(ctx, &call.tool, &call.arguments);
            call.respond(result);
        }
    }

    fn run_tool(&mut self, ctx: &egui::Context, tool: &str, arguments: &Value) -> Result<String, String> {
        match tool {
            "list_panes" => Ok(self.list_panes().to_string()),
            "read_pane" => {
                let lines = match arguments.get("lines") {
                    Some(lines) => Some(lines.as_u64().filter(|n| (1..=MAX_LINES).contains(n)).ok_or(format!("`lines` must be from 1 to {MAX_LINES}"))? as usize),
                    None => None,
                };
                let id = self.pane_argument(arguments)?;
                Ok(self.panes[&id].text(lines))
            }
            "send_text" => {
                let id = self.pane_argument(arguments)?;
                let text = arguments.get("text").and_then(Value::as_str).ok_or("`text` is missing")?;
                let enter = arguments.get("enter").and_then(Value::as_bool).unwrap_or(false);
                // A shell reads Return as Enter; a newline in the text is one too.
                let mut bytes = text.replace("\r\n", "\r").replace('\n', "\r").into_bytes();
                if enter {
                    bytes.push(b'\r');
                }
                self.panes[&id].type_bytes(bytes);
                Ok(format!("Typed into pane {id}."))
            }
            "send_keys" => {
                let id = self.pane_argument(arguments)?;
                let keys = arguments.get("keys").and_then(Value::as_array).ok_or("`keys` must be a list of key names")?;
                let app_cursor = self.panes[&id].app_cursor();
                let mut bytes = Vec::new();
                for key in keys {
                    let name = key.as_str().ok_or("each key must be a string")?;
                    bytes.extend(key_bytes(name, app_cursor)?);
                }
                self.panes[&id].type_bytes(bytes);
                Ok(format!("Pressed {} key(s) in pane {id}.", keys.len()))
            }
            "new_tab" => {
                let cwd = cwd_argument(arguments)?;
                let id = self.spawn_in(ctx, cwd.or_else(super::home)).ok_or("Couldn't start a shell.")?;
                let name = arguments.get("name").and_then(Value::as_str).map(str::trim).filter(|name| !name.is_empty()).map(str::to_owned);
                let at = (self.active + 1).min(self.tabs.len());
                self.tabs.insert(at, Tab { key: super::next_tab_key(), name, tree: Node::Pane(id), focused: id, rects: Vec::new(), zoomed: false });
                self.select_tab(at);
                Ok(json!({ "pane": id, "tab": at }).to_string())
            }
            "split_pane" => {
                let target = self.pane_argument(arguments)?;
                let direction = match arguments.get("direction").and_then(Value::as_str) {
                    None | Some("right") => Direction::Right,
                    Some("below") => Direction::Below,
                    Some(other) => return Err(format!("`direction` is \"right\" or \"below\", not \"{other}\"")),
                };
                let cwd = cwd_argument(arguments)?;
                let index = self.tab_holding(target).ok_or("That pane is gone.")?;
                let id = self.spawn_in(ctx, cwd.or_else(super::home)).ok_or("Couldn't start a shell.")?;
                let tab = &mut self.tabs[index];
                tab.tree.split(target, id, direction);
                tab.focused = id;
                self.select_tab(index);
                Ok(json!({ "pane": id }).to_string())
            }
            "rename_tab" => {
                let id = self.pane_argument(arguments)?;
                let name = arguments.get("name").and_then(Value::as_str).ok_or("`name` is missing")?.trim();
                let index = self.tab_holding(id).ok_or("That pane is gone.")?;
                self.tabs[index].name = (!name.is_empty()).then(|| name.to_owned());
                self.renaming = None;
                self.dirty = true;
                Ok(format!("Tab {index} is named \"{}\".", self.tabs[index].name.as_deref().unwrap_or(super::UNTITLED)))
            }
            "focus_pane" => {
                let id = self.pane_argument(arguments)?;
                let index = self.tab_holding(id).ok_or("That pane is gone.")?;
                self.tabs[index].focused = id;
                self.select_tab(index);
                if let Some(pane) = self.panes.get_mut(&id) {
                    pane.title_changed = true;
                }
                Ok(format!("Pane {id} has the focus."))
            }
            "close_pane" => {
                let id = self.pane_argument(arguments)?;
                if self.question.is_some() {
                    return Err("Termite is already asking the user a question; try again after it is answered.".to_owned());
                }
                self.request_close(Closing::Pane(id));
                Ok(if self.panes.contains_key(&id) {
                    format!("A program is running in pane {id}: Termite asks the user whether to close it.")
                } else {
                    format!("Pane {id} is closed.")
                })
            }
            _ => Err(format!("Unknown tool: {tool}")),
        }
    }

    /// The pane the call names, or the focused one.
    fn pane_argument(&self, arguments: &Value) -> Result<PaneId, String> {
        match arguments.get("pane") {
            None | Some(Value::Null) => self.tabs.get(self.active).map(|tab| tab.focused).filter(|id| self.panes.contains_key(id)).ok_or_else(|| "No pane has the focus.".to_owned()),
            Some(value) => {
                let id = value.as_u64().ok_or("`pane` must be a pane's number")?;
                if self.panes.contains_key(&id) && self.tab_holding(id).is_some() {
                    Ok(id)
                } else {
                    Err(format!("There is no pane {id}; list_panes gives the panes there are."))
                }
            }
        }
    }

    fn list_panes(&self) -> Value {
        let tabs: Vec<Value> = self
            .tabs
            .iter()
            .enumerate()
            .map(|(index, tab)| {
                let panes: Vec<Value> = tab
                    .tree
                    .panes()
                    .into_iter()
                    .filter_map(|id| {
                        let pane = self.panes.get(&id)?;
                        let (columns, lines) = pane.grid_size();
                        Some(json!({
                            "pane": id,
                            "focused": id == tab.focused,
                            "cwd": pane.cwd(),
                            "program": pane.running_program(),
                            "title": pane.title,
                            "columns": columns,
                            "lines": lines,
                        }))
                    })
                    .collect();
                json!({
                    "tab": index,
                    "name": tab.name.as_deref().unwrap_or(super::UNTITLED),
                    "active": index == self.active,
                    "panes": panes,
                })
            })
            .collect();
        json!({ "tabs": tabs })
    }
}

fn cwd_argument(arguments: &Value) -> Result<Option<std::path::PathBuf>, String> {
    let Some(cwd) = arguments.get("cwd").and_then(Value::as_str) else { return Ok(None) };
    let path = match cwd.strip_prefix("~") {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => super::home().ok_or("no home folder")?.join(rest.trim_start_matches('/')),
        _ => std::path::PathBuf::from(cwd),
    };
    if path.is_dir() { Ok(Some(path)) } else { Err(format!("{cwd} is not a folder.")) }
}

/// The bytes a key such as "enter", "ctrl+c" or "shift+tab" sends.
fn key_bytes(name: &str, app_cursor: bool) -> Result<Vec<u8>, String> {
    let unknown = || format!("Unknown key \"{name}\". Keys are names like Enter, Tab, Up, F5 or a letter, with ctrl+, alt+ or shift+ before them.");
    let mut parts: Vec<&str> = name.split('+').map(str::trim).collect();
    // "ctrl++" is ctrl and the + key.
    if name.ends_with("++") {
        parts.truncate(parts.len().saturating_sub(2));
        parts.push("+");
    }
    let key = parts.pop().filter(|key| !key.is_empty()).ok_or_else(unknown)?;
    let mut modifiers = Modifiers::NONE;
    for modifier in parts {
        match modifier.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => modifiers.ctrl = true,
            "alt" | "option" | "opt" | "meta" => modifiers.alt = true,
            "shift" => modifiers.shift = true,
            _ => return Err(unknown()),
        }
    }
    let alias = match key.to_ascii_lowercase().as_str() {
        "return" => "Enter",
        "esc" => "Escape",
        "arrowup" => "Up",
        "arrowdown" => "Down",
        "arrowleft" => "Left",
        "arrowright" => "Right",
        "del" => "Delete",
        "pgup" => "PageUp",
        "pgdn" | "pgdown" => "PageDown",
        _ => key,
    };
    let found = Key::ALL.iter().copied().find(|k| k.name().eq_ignore_ascii_case(alias) || k.symbol_or_name() == alias);
    if let Some(key) = found
        && let Some(bytes) = crate::keys::bytes(key, modifiers, app_cursor)
    {
        return Ok(bytes);
    }
    // A plain character, which the keyboard sends as text.
    let mut chars = key.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if !modifiers.ctrl => {
            let c = if modifiers.shift { c.to_uppercase().next().unwrap_or(c) } else { c };
            let mut bytes = if modifiers.alt { vec![0x1b] } else { Vec::new() };
            bytes.extend(c.to_string().into_bytes());
            Ok(bytes)
        }
        _ if key.eq_ignore_ascii_case("space") => Ok(b" ".to_vec()),
        _ => Err(unknown()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_keys_as_a_person_would() {
        assert_eq!(key_bytes("enter", false).unwrap(), b"\r");
        assert_eq!(key_bytes("Return", false).unwrap(), b"\r");
        assert_eq!(key_bytes("ctrl+c", false).unwrap(), [3]);
        assert_eq!(key_bytes("Ctrl+D", false).unwrap(), [4]);
        assert_eq!(key_bytes("up", false).unwrap(), b"\x1b[A");
        assert_eq!(key_bytes("up", true).unwrap(), b"\x1bOA");
        assert_eq!(key_bytes("shift+tab", false).unwrap(), b"\x1b[Z");
        assert_eq!(key_bytes("esc", false).unwrap(), b"\x1b");
        assert_eq!(key_bytes("q", false).unwrap(), b"q");
        assert_eq!(key_bytes("shift+q", false).unwrap(), b"Q");
        assert_eq!(key_bytes("alt+b", false).unwrap(), b"\x1bb");
        assert_eq!(key_bytes("space", false).unwrap(), b" ");
        assert!(key_bytes("hyper+x", false).is_err());
        assert!(key_bytes("nonsense", false).is_err());
    }

    #[test]
    fn every_tool_has_a_name_and_a_schema() {
        for tool in tools().as_array().unwrap() {
            assert!(tool["name"].is_string());
            assert_eq!(tool["inputSchema"]["type"], "object");
        }
    }
}

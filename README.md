# Termite

A fast, simple terminal for macOS, written in Rust with [egui](https://github.com/emilk/egui).
It has one window with tabs, and terminals split side by side or one above the other. There are
no toolbars, side panels or status bar: the window shows terminals and nothing else.

Its goals, in order: **speed**, **simplicity**, **a clean interface**.

## Features

- **Tabs** in the window bar. A new tab is "untitled" until you double-click it to give it a
  name. Drag a tab to put it somewhere else; the order is saved with the session.
- **Reopen a closed tab** with ⇧⌘T: it comes back where it was, with its name, splits and
  folders.
- **Split panes**: split any pane to the right or below, drag the line between two panes to
  resize them, click a pane or use the keyboard to move between them.
- **Zoom a pane**: press Control twice and the focused pane takes most of the window while the
  others shrink but stay visible; press it twice again to go back.
- **A text size per pane**: ⌘+ and ⌘− change the pane you are in, and each pane keeps its size
  across launches.
- **A banner on each pane**: one line across its top with the path of the folder its shell is
  in (`~/work/termite`), on a shade a little off the terminal's background. It follows `cd` and
  can't be edited.
- **New terminals open in your home folder** (`~`): new tabs, new panes, and the first pane
  when there is no saved session.
- **The command list**: press ⌘ twice to open a short list of commands at the bottom of the
  pane, like the slash commands in Claude Code.
- **Your session comes back**: tabs in their order, their names, the splits and their sizes,
  each pane's folder and text size, and the window's size and place are restored at the next
  launch, with a new shell in each folder.
- **No lost work by accident**: closing a pane, tab or window where a program is still running
  (vim, ssh, a build…) asks first. A shell waiting at its prompt closes without asking.
- **Light, Dark and Custom themes**, from the theme button in the window bar. Until you pick
  one, Termite follows macOS's appearance when it starts.
- **Select and copy**: drag to select, double-click for a word, triple-click for a line, ⌘C
  to copy.
- **Find** (⌘F) through the screen and the scrollback.
- **Links**: hold ⌘ to underline the web address under the pointer, ⌘-click to open it. Links
  that programs write with OSC 8 work too. Only web, mail and FTP links open; a `file://` link
  shows the file in the Finder instead of opening it, and other kinds do nothing (see
  [SECURITY.md](SECURITY.md)).
- **The mouse in programs** that ask for it (vim, htop, tmux, less with mouse support): clicks,
  drags and the wheel go to the program. Hold ⇧ to select text instead.
- **Agents can work in it** if you let them: Claude Code and other MCP clients can list, read
  and type into panes (see [Agents](#agents-mcp)). Off until you turn it on.
- **A full xterm-style terminal** (the [alacritty_terminal](https://crates.io/crates/alacritty_terminal)
  engine): 256 colours and true colour, bold and italic, the alternate screen for full-screen
  programs, bracketed paste, window titles, wide characters (CJK, emoji).

## Speed

Measured on an Apple Silicon Mac, release build:

| What | Result |
| --- | --- |
| `cat` of a 100 MB file | 0.9–1.0 s |
| Time to draw a frame while output floods in | 0.5–1 ms usually, 3.9 ms at worst |
| CPU when nothing happens | 0.0 % |

Termite only redraws the rows that changed, asks for at most one redraw per frame however much
output arrives, and never redraws when nothing changes.

## Install

**Download it**: get `Termite-<version>-macos-arm64.zip` from the
[latest release](https://github.com/olafont/termite/releases/latest), unzip it and move
**Termite.app** to Applications. It is signed and notarized by Apple, so it opens without a
warning. It runs on Apple Silicon Macs with macOS 11 or later.

**Or build it** from the source. You need macOS and a recent Rust (edition 2024, so Rust 1.85
or later).

```sh
git clone https://github.com/olafont/termite.git
cd termite
scripts/bundle.sh --install     # builds Termite.app and copies it to /Applications
```

Without `--install`, the app is left in `target/Termite.app`. It is signed with your Developer
ID certificate if one is in your keychain, otherwise ad hoc (it then opens only on this Mac).
`scripts/bundle.sh --notarize` also has Apple notarize it, so that other Macs open it without a
warning; it needs the Developer ID certificate and a `notarytool` profile in the keychain
(`NOTARY_PROFILE`, made with `xcrun notarytool store-credentials`).
To run it without making the app: `cargo run --release`.

To run a command instead of your login shell:

```sh
termite -e htop
```

A window started with `-e` doesn't load or save the session.

## Keyboard shortcuts

| Keys | What it does |
| --- | --- |
| ⌘T | New tab |
| ⇧⌘T | Reopen the last closed tab, where it was, with its name, splits and folders (the last 10 can come back) |
| ⌘D | New pane to the right |
| ⇧⌘D | New pane below |
| ⌘W | Close the pane (the tab closes with its last pane) |
| ⌘C | Copy the selection |
| ⌘V | Paste |
| ⌘F | Find; then Enter or ↑ for an older match, ⇧Enter or ↓ for a newer one, Esc to close |
| ⌘⌥ ← → ↑ ↓ | Move to the pane in that direction |
| ⌃ ⌃ (Control twice) | Zoom the focused pane: it takes most of the window, the others shrink but stay visible; again to go back |
| ⌘1 … ⌘8 | Go to that tab; ⌘9 goes to the last tab |
| ⇧⌘[ and ⇧⌘] | Previous and next tab |
| ⌘ ⌘ (press twice) | Open or close the command list |
| ⌘+ / ⌘− / ⌘0 | Bigger text, smaller text, normal size (17 pt), in the focused pane: each pane has its own size, kept with the session |
| ⌘⌥P | Show or hide the frame-time overlay |

With the mouse: drag to select (double-click a word, triple-click a line; hold ⇧ in programs
that use the mouse), ⌘-click a link to open it, click **+** for a new tab and the two icons at
the right of the bar for a new pane to the right or below. On a tab: click to show it, drag it
to move it, double-click to rename it (Enter keeps the name, Esc cancels), and click its **×**
(or middle-click it) to close it.

## The command list

Press ⌘ twice, type to filter, then Enter to run. Each command acts on the folder of the
focused pane's shell.

| Command | What it does |
| --- | --- |
| `editor [file]` | Opens the folder, or a file in it, in [RustyText](https://github.com/olafont/RustyText) |
| `github [pulls\|issues\|actions]` | Opens the repository's page on GitHub, on the current branch |

To add a command, add an entry to `COMMANDS` in `src/commands.rs`.

## Themes

The theme button (the half-filled circle ◐ at the right of the window bar) opens a menu with
**Light**, **Dark** and **Custom**. The choice applies to every pane at once and is kept in
`~/Library/Application Support/Termite/settings.json`, with the **Let agents connect** setting
of the same menu.

**Edit custom colours…** opens the Custom theme's file, `custom-theme.json` in the same folder,
in RustyText (or your default text editor). The first time, it starts as a copy of the theme you
were using. Colours are written `#rrggbb`: `foreground`, `background`, `cursor`, and `ansi`, the
16 terminal colours (black, red, green, yellow, blue, magenta, cyan, white, then the bright
versions in the same order). Save the file and come back to Termite: the new colours apply. If
the file has a mistake, the theme menu says what it is.

## The saved session

The session is kept in `~/Library/Application Support/Termite/session.json`: the tabs in their
order with their names, how each is split, and each pane's folder and text size. It is saved
when any of these change, every 30 seconds while you use Termite, and when you close the
window. Closing the last tab quits Termite, and the next launch starts with a single pane; the
session isn't lost, though: it is kept as `session-previous.json`, and renaming it back to
`session.json` brings it back. A session that can't be read is kept as
`session-unreadable.json`.

Programs that were running and what was on screen are not restored: each pane gets a new shell
in its folder, or in ~ if that folder no longer exists. The closed tabs that ⇧⌘T can reopen
are kept only until Termite quits.

## When something goes wrong

`~/Library/Logs/Termite/termite.log` has a line for each launch, restore, close and quit, with
the reason (the last tab closed, a shell ended, the close button, a signal…). If Termite
crashes, it writes `crash-<date>.log` in the same folder: what went wrong, where in the code,
and the backtrace. Please attach both to a bug report.

## Agents (MCP)

Termite can let AI agents on this Mac, such as Claude Code, work in its panes over MCP (the
Model Context Protocol). It is off until you tick **Let agents connect** in the ◐ menu of the
window bar; the choice is kept in `settings.json`. Termite then listens on
`http://127.0.0.1:47824/mcp`, for programs on this Mac only; web pages are turned away.

```sh
claude mcp add --scope user --transport http termite http://127.0.0.1:47824/mcp
```

| Tool | What it does |
| --- | --- |
| `list_panes` | The tabs and their panes: number, folder, running program, title, size, focus |
| `read_pane` | A pane's screen, or its last N lines including the history |
| `send_text` | Types text into a pane; with `enter: true`, runs it |
| `send_keys` | Presses keys: `enter`, `ctrl+c`, `up`, `shift+tab`, `f5`… |
| `new_tab` | Opens a tab, optionally named and in a given folder |
| `split_pane` | Splits a pane right or below |
| `rename_tab` | Renames the tab holding a pane |
| `focus_pane` | Shows a pane and gives it the focus |
| `close_pane` | Closes a pane; if a program runs there, asks you first |

Start a new Claude Code session after ticking the box: sessions already running don't see a
server that wasn't there when they started. Everything an agent does shows in the window as it
happens. Typing into a shell means running commands as you: tick the box only while you want an
agent to work in Termite.

## Security

What programs running in Termite can make it do (set the title, write to the clipboard, show
links), which links open, how pasting is protected, and which files Termite writes:
[SECURITY.md](SECURITY.md).

## Not there yet

- Highlighting every match of a search at once (only the current one is shown)
- Settings beyond the theme (the font)

`PLAN.md` has the full plan, the design decisions and the measurements.

## Development

```sh
cargo test                                  # unit tests
cargo clippy --all-targets                  # lints
scripts/bundle.sh --notarize --install      # signed, notarized app in /Applications
cargo run --release --example bench         # parser speed, alacritty_terminal vs vt100
scripts/render-icon.sh                      # assets/icon.svg -> icon.png (needs Google Chrome)
```

Environment variables for testing and screenshots:

| Variable | Effect |
| --- | --- |
| `TERMITE_STATS=1` | Starts with the frame-time overlay, and prints it to stderr |
| `TERMITE_WINDOW=900x560` | Starting window size, in points |
| `TERMITE_SESSION=path` | Uses another session file |
| `TERMITE_LOGS=folder` | Writes the activity and crash logs there |
| `TERMITE_SETTINGS=path` | Uses another settings file (the Custom theme file goes next to it) |
| `TERMITE_SCRIPT=trb` | Runs actions a second after launch: `t` new tab, `r` / `b` split right / below, `w` close the pane, `T` reopen the last closed tab, `+` bigger text, `z` zoom the focused pane, `e` rename the tab, `1`–`9` go to a tab, `L` / `D` / `C` pick a theme, `m` open the theme menu, `f` open the find bar |
| `TERMITE_FIND=query` | What `f` in `TERMITE_SCRIPT` searches for |
| `TERMITE_LIST=query` | Opens the command list at launch, with `query` typed |
| `TERMITE_TRACE_KEYS=1` | Prints keyboard events to stderr |

## Licence

MIT, see [LICENSE](LICENSE). The bundled fonts, IBM Plex Mono and IBM Plex Sans, are under the
SIL Open Font License 1.1, see [assets/fonts/OFL.txt](assets/fonts/OFL.txt).

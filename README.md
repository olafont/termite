# Termite

A fast, simple terminal for macOS, written in Rust with [egui](https://github.com/emilk/egui).
It has one window with tabs, and terminals split side by side or one above the other. There are
no toolbars, side panels or status bar: the window shows terminals and nothing else.

Its goals, in order: **speed**, **simplicity**, **a clean interface**.

## Features

- **Tabs** in the window bar. A new tab is "untitled" until you double-click it to give it a
  name.
- **Split panes**: split any pane to the right or below, drag the line between two panes to
  resize them, click a pane or use the keyboard to move between them.
- **New terminals open in your home folder** (`~`): new tabs, new panes, and the first pane
  when there is no saved session.
- **The command list**: press ⌘ twice to open a short list of commands at the bottom of the
  pane, like the slash commands in Claude Code.
- **Your session comes back**: tabs, their names, the splits and their sizes, each pane's folder
  and the window's size and place are restored at the next launch, with a new shell in each
  folder.
- **No lost work by accident**: closing a pane, tab or window where a program is still running
  (vim, ssh, a build…) asks first. A shell waiting at its prompt closes without asking.
- **Light and dark themes**, chosen to match macOS when Termite starts.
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

You need macOS and a recent Rust (edition 2024, so Rust 1.85 or later).

```sh
git clone https://github.com/olafont/termite.git
cd termite
cargo build --release
./target/release/termite
```

To run a command instead of your login shell:

```sh
termite -e htop
```

A window started with `-e` doesn't load or save the session.

## Keyboard shortcuts

| Keys | What it does |
| --- | --- |
| ⌘T | New tab |
| ⌘D | New pane to the right |
| ⇧⌘D | New pane below |
| ⌘W | Close the pane (the tab closes with its last pane) |
| ⌘⌥ ← → ↑ ↓ | Move to the pane in that direction |
| ⌘1 … ⌘8 | Go to that tab; ⌘9 goes to the last tab |
| ⇧⌘[ and ⇧⌘] | Previous and next tab |
| ⌘ ⌘ (press twice) | Open or close the command list |
| ⌘+ / ⌘− / ⌘0 | Bigger text, smaller text, normal size |
| ⌘⌥P | Show or hide the frame-time overlay |

With the mouse: click **+** for a new tab, the two icons at the right of the bar for a new pane
to the right or below, a tab's **×** (or a middle click) to close it, and double-click a tab to
rename it (Enter keeps the name, Esc cancels).

## The command list

Press ⌘ twice, type to filter, then Enter to run. Each command acts on the folder of the
focused pane's shell.

| Command | What it does |
| --- | --- |
| `editor [file]` | Opens the folder, or a file in it, in [RustyText](https://github.com/olafont/RustyText) |
| `github [pulls\|issues\|actions]` | Opens the repository's page on GitHub, on the current branch |

To add a command, add an entry to `COMMANDS` in `src/commands.rs`.

## The saved session

The session is kept in `~/Library/Application Support/Termite/session.json`. It is saved when
tabs, panes, splits or names change, every 30 seconds while you use Termite, and when you close
the window. Closing the last tab forgets it, so the next launch starts with a single pane.

Programs that were running and what was on screen are not restored: each pane gets a new shell
in its folder.

## Not there yet

- Selecting text with the mouse and copying it
- Mouse reporting to programs (clicking in vim or htop)
- Find in the scrollback
- Clickable links
- The Custom theme, and settings
- An app bundle (`Termite.app`)

`PLAN.md` has the full plan, the design decisions and the measurements.

## Development

```sh
cargo test                                  # unit tests
cargo clippy --all-targets                  # lints
cargo run --release --example bench         # parser speed, alacritty_terminal vs vt100
```

Environment variables for testing and screenshots:

| Variable | Effect |
| --- | --- |
| `TERMITE_STATS=1` | Starts with the frame-time overlay, and prints it to stderr |
| `TERMITE_WINDOW=900x560` | Starting window size, in points |
| `TERMITE_SESSION=path` | Uses another session file |
| `TERMITE_SCRIPT=trb` | Runs actions a second after launch: `t` new tab, `r` / `b` split right / below, `w` close the pane, `e` rename the tab, `1`–`9` go to a tab |
| `TERMITE_LIST=query` | Opens the command list at launch, with `query` typed |
| `TERMITE_TRACE_KEYS=1` | Prints keyboard events to stderr |

## Licence

MIT, see [LICENSE](LICENSE). The bundled fonts, IBM Plex Mono and IBM Plex Sans, are under the
SIL Open Font License 1.1, see [assets/fonts/OFL.txt](assets/fonts/OFL.txt).

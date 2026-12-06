# Termite — plan

A clean-room terminal app for macOS in Rust and egui: one window, several terminals in tabs and
split panes. Three goals, in order: **speed**, **simplicity**, **great UI**.

## 1. Scope

In:

- Tabs (document tabs in the window bar), each holding a tree of split panes (horizontal and
  vertical, resizable by dragging the divider, keyboard navigation between panes).
- A full xterm-compatible terminal per pane: 256 colours and truecolor, bold/italic/underline,
  alternate screen, mouse reporting, bracketed paste, OSC 0/2 titles, OSC 7 cwd, OSC 8 links.
- Scrollback, mouse selection and copy, paste, find in the scrollback.
- New tabs and new panes open in the home folder (~).
- Font size zoom; themes: Light, Dark, and Custom (your own colours, edited in settings and
  saved in the settings file).
- Remember the window's tabs, splits and directories between launches.

Out (non-goals, to keep it simple):

- No ribbon, no side panels, no status bar, no toolbars: the window is terminals.
- No profiles system, triggers, tmux integration, shell integration marks, password manager,
  instant replay, hotkey window, inline images. (One exception came later: agents can work in
  panes over MCP, off by default; see §9.)
- No ligatures, no plugin system, no multiple windows in v1 (one window, many tabs).
- No Windows or Linux build in v1 (the code stays portable, but only macOS is tested).

## 2. Clean room

- The specification comes only from iTerm2's user-visible behaviour and its public
  documentation, plus the public xterm/ECMA-48 specs. No iTerm2 source code is read, and the
  app is not decompiled or inspected with reverse-engineering tools.
- Own name (Termite), own icons, own look (the window bar and fonts of `~/work/CLAUDE.md`, and
  nothing else of that layout).
- Dependencies are permissive crates (see §4). The VT engine is a library, not iTerm2 code.

## 3. Speed: targets and the decisions behind them

Targets, measured on an Apple Silicon Mac, release build:

| What | Target |
| --- | --- |
| `cat` of a 100 MB text file | under 1.5 s, UI stays responsive |
| Frame time, full 250×70 screen of changing coloured text | under 4 ms (CPU side) |
| Idle CPU, 10 panes open, nothing printing | ~0 % (no repaint at all) |
| Keystroke to glyph on screen | one frame (≤ 16 ms at 60 Hz, ≤ 8 ms at 120 Hz) |
| Launch to prompt | under 300 ms |

Decisions that get there:

1. **VT engine: `alacritty_terminal` 0.26** (Apache-2.0). Fast parser, correct, has a grid with
   scrollback, damage tracking, selection, search (regex), and its own PTY + event loop
   (`tty`, `event_loop`). RustyText uses `vt100` + `portable-pty`: simpler but slower, no damage
   tracking, weaker coverage. Benchmark both in M1 and keep alacritty unless it loses.
2. **Reader thread per pane, short locks.** The PTY thread parses straight into the
   `Term` under a `FairMutex` (what alacritty's own event loop does) and releases it every
   chunk. The UI locks only to copy the visible rows it needs, never across layout or paint.
3. **Repaint coalescing.** The reader thread does not call `request_repaint()` per chunk; it
   sets a dirty flag and asks for one repaint at most per frame (`request_repaint_after` of a
   few ms when output is streaming). Under a flood, the parser runs flat out and the screen
   shows the latest state at display rate. No output, no repaint: idle CPU stays at zero.
4. **Custom cell renderer, row cache.** No `LayoutJob` per row per frame. Each pane keeps a
   cache of laid-out rows keyed by a hash of the row's cells; only rows alacritty reports as
   damaged are re-laid out. Backgrounds go in one mesh of rectangles, merged per run of equal
   colour; glyphs come from egui's font atlas via cached galleys. Box-drawing and block
   characters are drawn as shapes so they join exactly.
5. **Monospace grid maths only.** Cell size from IBM Plex Mono's advance and line height;
   no proportional layout anywhere in the terminal area.
6. **Benchmarks from the start**: a `bench` binary that pipes a recorded byte stream through
   the engine (throughput), and an in-app frame-time overlay (toggle with a key) for
   renderer cost.

## 4. Stack

| Crate | Use |
| --- | --- |
| `eframe` / `egui` 0.38 | window, chrome, painting (wgpu backend) |
| `alacritty_terminal` 0.26 | VT parser, grid, scrollback, selection, search, PTY |
| `serde` + `serde_json` | settings, session file, MCP messages |
| `libc` | the shell's folder and program (`proc_pidinfo`), signals, time |
| `raw-window-handle` | the macOS window, to stop it moving from the bar's strip |

As built: the clipboard goes through egui (no `arboard`), and the window bar needs no `objc2`
(one `setMovable:` message sent through the Objective-C runtime directly).

Fonts: IBM Plex Sans + IBM Plex Mono, bundled with `OFL.txt`. RustyText registers static
per-weight TTFs (Regular, Medium, SemiBold, Bold) rather than the variable file named in
CLAUDE.md, because egui needs one file per weight; do the same.

Licence: **MIT**. Reuse from RustyText (your own code, so it can be relicensed): `look.rs`
(palette, font sizes), `title_bar.rs` (34 pt window bar with traffic lights), and the
key-to-bytes mapping from `terminal.rs` as a starting point.

## 5. The window: terminals, nothing else

The ribbon, side panel, bottom card and view toolbar of `~/work/CLAUDE.md` are left out on
purpose: this app is terminals.

As built (2026-12-06), the window differs from the plan below in these ways: the bar's right
end holds a theme menu ◐ (Light, Dark, Custom, Let agents connect) and the two split buttons,
not a ⚙; there is no settings window, no macOS app menu entries and no right-click menu yet;
each pane has a one-line banner with its folder's path; a pane zooms with a double press of
Control (not ⌘⇧↩); tabs are named by the user ("untitled" until then), not after the shell.

- **Window bar** (34 pt, navy, as in CLAUDE.md, replacing the macOS title bar): traffic lights,
  then **the tabs** (title from the shell or the running command, × on hover, + for a new one),
  and at the right end a settings ⚙. No menus in it, no logo, no version.
- **Below it, the terminals**, edge to edge. A tab holds one pane or several split panes,
  separated by a 1 pt line you can drag; the focused pane is the one with the live cursor
  (unfocused panes slightly dimmed). No cards, gaps or shadows around terminals.
- **Commands** are keyboard shortcuts first: ⌘T new tab, ⌘D split right, ⌘⇧D split below,
  ⌘W close, ⌘1…9 and ⌘⇧[ ⌘⇧] tabs, ⌘⌥arrows panes, ⌘⇧↩ zoom pane, ⌘F find, ⌘G / ⌘⇧G,
  ⌘+ ⌘− ⌘0 font, ⌘K clear, ⌘, settings. The macOS app menu (the system menu bar at the top
  of the screen) lists the same commands so they can be found, and a right-click in a pane
  gives Copy, Paste, Split Right, Split Below, Close.
- **Command list** (double-press ⌘), in the style of Claude Code's slash commands: a `›`
  prompt at the bottom of the pane with the matching commands under it, in the terminal font.
  Type to filter (letters in order: `gh` finds `github`), ↑↓ to choose, Tab to complete, Enter
  to run, Esc to close. Commands act on the folder the pane's shell is in:
  - `editor [file]`: open the folder, or that file, in RustyText.
  - `github [pulls|issues|actions]`: open the repository's GitHub page, on the current branch.

  More to come: each one is an entry in `src/commands.rs`.
- **Find** is a small bar that appears at the top right of the pane while in use, then goes.
- **Settings** (⌘, or ⚙) is one small window: font size, theme (Light / Dark / Custom, with
  colour pickers for background, foreground, cursor, selection and the 16 ANSI colours),
  Option as Meta, scrollback length.

## 6. Terminal correctness checklist

- Login shell from `$SHELL` (`-l`), `TERM=xterm-256color`, `COLORTERM=truecolor`,
  `TERM_PROGRAM=Termite`, UTF-8 locale.
- Resize: PTY size and grid size follow the pane's pixel size; text reflows.
- New tab/pane inherits the focused pane's cwd (OSC 7, fallback: `proc_pidinfo` on the
  child's pid).
- Pane exit: close the pane when the shell exits cleanly; keep it with a message if it failed.
  Closing a pane with a running command asks first.
- Keys: arrows, Home/End, PgUp/PgDn, F1–F12 with modifiers, application cursor/keypad modes,
  Option as Meta (setting, left/right separately), ⌘ shortcuts never reach the shell.
- IME and dead keys (egui `Ime` events), emoji and CJK wide cells.
- Selection: drag, double-click word, triple-click line, Alt-drag block; copy on ⌘C; selection
  survives scrolling.
- Paste: bracketed paste when the app asks for it; warn before pasting many lines.
- Mouse reporting (SGR 1006) when the app asks; Shift bypasses it.
- Scrollback 10 000 lines (setting), wheel and trackpad smooth scroll, jump to bottom on input.
- Find: regex or plain, highlights all matches, ⌘G / ⌘⇧G.
- Bell: visual flash of the pane, marker on the tab.
- Cursor: block/bar/underline (DECSCUSR), blink off by default.

## 7. Milestones (each one runnable)

1. **Engine and bench.** Crate, `alacritty_terminal` PTY + Term in a plain egui window, one
   pane, the row-cache renderer, coalesced repaint. `bench` binary and frame-time overlay.
   Check: `vim`, `htop`, `less`, 100 MB `cat` against the targets.
2. **Window bar and tabs.** Window bar, fonts, tabs, light theme.
3. **Splits.** Pane tree, divider drag, focus, zoom pane, cwd inheritance, close/exit
   handling.
4. **Input and selection.** Full key map, IME, Option as Meta, selection, copy/paste, mouse
   reporting, bracketed paste.
5. **Find, scrollback, themes, settings.** Find bar, Dark and Custom themes, settings window,
   font zoom, macOS app menu, right-click menu.
6. **Session restore and polish.** Save/restore tabs, splits and cwd; bell; app icon, bundle,
   signing as in RustyText.

## 8. Decisions

- No ribbon, no side panels, no status bar or toolbars: just terminals under a window bar.
  The one strip added since: each pane's folder banner, asked for by the user.
- Themes: Light (default), Dark, Custom.
- Licence: MIT.
- New tabs and panes open in ~, not in the focused pane's folder.
- Tab names are labels the user gives; they don't follow the shell or its title.
- Agents (MCP) are allowed only when ticked in the ◐ menu.
- Each pane has its own text size, saved with the session.

## 9. Status

**Step 1 done (2026-12-04).** One pane: `alacritty_terminal` engine, row-cached renderer with
box-drawing and block characters drawn as rectangles, xterm key mapping, wheel scrolling,
font zoom (⌘+ ⌘− ⌘0), light/dark theme following the system at launch, `termite -e cmd`.

Measured on this Mac (release build):

| What | Target | Measured |
| --- | --- | --- |
| Parser alone, 100 MB mixed output (`cargo run --release --example bench`) | — | 0.77 s (131 MB/s); vt100: 1.83 s |
| `cat` of a 100 MB file in the app | < 1.5 s | 0.9–1.0 s |
| Frame time while flooding, 217×49 window | < 4 ms | typical 0.5–1 ms, worst 3.9 ms, 60 fps |
| Idle CPU | ~0 % | 0.0 % |

The frame-time overlay: ⌘⌥P, or start with `TERMITE_STATS=1` (also prints to stderr).
`TERMITE_WINDOW=WIDTHxHEIGHT` sets the starting window size, for benchmarks.

Checked by screenshot: default login shell prompt, `top` (redraws in place), `less`, `vim`
with syntax colours (alternate screen), box tables, blocks, 256 colours and truecolor, CJK.
The reply path to the shell works (cursor-position report). The window title follows the
shell without keeping the app awake.

Not yet verified: typing in the app (keys, Ctrl+C, arrows, ⌘V paste). Scripts here can't
send keystrokes to the window; needs a manual try.

**Command list done (2026-12-04).** `TERMITE_LIST=query` opens it at launch (for screenshots).
RustyText accepts a folder (2026-12-04, branch `folder-support` in ~/work/RustyText, installed
in /Applications): the Open panel shows it, and the window's Open/Save panels and terminal
start there. Checked end to end with `open -a RustyText <folder>`.

**Window bar and panes (2026-12-04).** The navy window bar replaces the macOS title bar: the
focused pane's title, and at the right a new-pane button (⌘D right, ⇧⌘D below). Panes split
the window with 1 pt dividers you can drag; click or ⌘⌥ arrows to focus; ⌘W or `exit` closes a
pane, and the window closes with its last one. New tabs and panes, and the first pane without a saved session, start in ~.
Tabs live in the window bar: ⌘T new tab (in ~), ⌘1–9, ⇧⌘[ and ⇧⌘]
to switch, × or middle-click to close. Closing a pane, tab or window that still runs a program
asks first (Enter closes, Esc cancels); a shell at its prompt closes without asking. A setuid
program such as `top` can't be named, so it shows as "a program".
A tab is named "untitled" until renamed: double-click it (Enter keeps, Esc cancels, empty
goes back to "untitled"). The name is only a label, unrelated to the shell's folder or title.
The session (tabs, names, splits and their ratios, each pane's folder, the active tab, the
window's size and place) is saved in `~/Library/Application Support/Termite/session.json` when
something changes, every 30 s while in use, and on quit; the next launch restores it with new
shells in those folders. Closing the last tab sets the session aside (`session-previous.json`); `termite -e` neither loads nor saves
it; `TERMITE_SESSION=path` uses another file.
`TERMITE_SCRIPT=ttr` runs actions a second after launch (t tab, r/b split, w close, e rename,
1–9 select), for screenshots.

**Themes (2026-12-04).** A theme button in the window bar opens Light / Dark / Custom and
"Edit custom colours…". The choice is saved in `settings.json` (`TERMITE_SETTINGS` overrides);
until one is picked, the theme follows macOS at launch. Custom reads `custom-theme.json` next to
it (created from the current theme the first time), opened in RustyText for editing and reread
when Termite's window gets the focus back and the file changed. Errors show in the menu.

**Selection, find, links, mouse, bundle (2026-12-04).** Drag / double / triple click selects
(alacritty's `Selection`), drawn as a tint over the cells; ⌘C copies. Programs that turn on
mouse reporting get clicks, drags, motion and the wheel (SGR, UTF-8 or the original encoding,
`src/mouse.rs`); ⇧ bypasses them. ⌘F opens a find bar (smart case, literal text, newest match
first, Enter/⇧Enter or ↑/↓ to move, ⌘G/⇧⌘G), using alacritty's regex search; the match is the
selection. ⌘-hover underlines a link (OSC 8, else a URL in the row's text), ⌘-click opens it.
`scripts/bundle.sh [--install]` builds and signs `Termite.app` with the rusted-> icon
(`assets/icon.svg`, rendered by `scripts/render-icon.sh`). Shells get `LANG=en_US.UTF-8` when
Termite has no locale (opened from the Finder).

**Sessions kept, logs, review (2026-12-04).** Closing the last tab sets the session aside as
`session-previous.json` instead of deleting it; an unreadable session goes to
`session-unreadable.json` rather than being overwritten. `~/Library/Logs/Termite/termite.log`
records launches, restores, closes, quits and signals; panics write `crash-<date>.log`. Termite
drops inherited `CLAUDE…` variables. Default font size 17 pt.
Window widgets no longer take the keyboard focus: Tab moved egui's focus to a tab's ×, and the
next Enter or Space "clicked" it, closing or switching tabs while typing.
A security pass (`SECURITY.md`): ⌘-click opened any link with `open`, so an OSC 8 link could
launch an app or a script; now only http(s), ftp and mailto open, and `file://` reveals in the
Finder. `cargo audit`: no vulnerabilities, 4 unmaintained crates (ttf-parser, zbus*).
A code review fixed: a crash when the last tab closed with the find bar open; a pending "Close
this tab?" closing another tab if tabs changed meanwhile (it now names the tab by a pane); a
reported mouse button left held when ⇧ changed mid-click; typing in a tab's name going to the
find bar; ⌘⌥-arrows focusing a pane that just closed; "find again" starting from a stale place
after new output; a restored pane whose folder is gone starting in / (now ~).

**Agents over MCP (2026-12-04).** "Let agents connect" in the ◐ menu (off by default, saved in
`settings.json`) starts an MCP server on `http://127.0.0.1:47824/mcp` (Streamable HTTP, plain
JSON answers; `src/mcp.rs`, adapted from RustyText's). Tools (`src/app/agent.rs`), run on the UI
thread at the start of a frame: list_panes, read_pane, send_text, send_keys, new_tab,
split_pane, rename_tab, focus_pane, close_pane (which asks the user if a program runs).
Checked end to end with curl against a scratch Termite: every tool, errors, and a web page's
Origin refused (403).

**Banner, draggable tabs (2026-12-06).** Each pane has a 24 pt banner across its top: the
path of its shell's folder (home written `~`), Plex Sans 13, orange text (#F09A5C on dark, #C25A14 on light), on the terminal's background
moved towards its text colour (10 % on dark, 3 % on light). The folder is looked up at most twice a second. Tabs can be
dragged to reorder them (live, slot by slot); tabs carry a key that never changes, so their
egui ids survive the move; the shown tab stays shown; the order is saved with the session. A drag starting on a tab
used to move the window instead (macOS still treats the hidden title bar's strip as a handle);
the window is now set not "movable" (`title_bar::keep_window_still`), and Termite moves it
itself from the bar's empty space, as before.

**Zoom (2026-12-06).** Double-press Control: the focused pane's side of every split on the way
to it gets 80 % of the room (`layout::ZOOMED`), so it grows and the other panes stay visible;
again to go back. Per tab; it follows the focus to another pane; dragging a divider ends it.
The splits' own ratios are kept. `TERMITE_SCRIPT` letter `z` toggles it, for screenshots.

**Reopen a tab, remembered text size (2026-12-06).** ⇧⌘T reopens the last closed tab at its
place, with its name, splits, ratios and each pane's folder (new shells); up to 10 closed tabs
are kept, for this launch only. Each pane has its own text size: ⌘+ / ⌘− / ⌘0 change the focused
pane's; it is saved with the session (`font_size` on the pane, left out at the default) and
comes back with the pane, at launch and with ⇧⌘T. New panes start at 17 pt. The find bar, the
command list and the close question use the focused pane's size.

**Notarized (2026-12-06).** `scripts/bundle.sh --notarize` zips the signed app, submits it with
`notarytool` (keychain profile `NOTARY_PROFILE`, default the one RustyText uses), waits, and
staples the ticket. The first submission was accepted; Gatekeeper reports "Notarized Developer
ID" for /Applications/Termite.app.

# Security

A terminal shows whatever programs print, and programs can print more than text: escape
sequences that set the title, write to the clipboard, tag text as links or ask the terminal
questions. Anything that runs in a pane can send them, including a remote host over `ssh`
and a file you `cat`. This page says what Termite lets them do.

## What programs in a pane can do

| Request | What Termite does |
| --- | --- |
| Set the title (OSC 0/2) | Used as the window's title (Mission Control, the Window menu); tab names are yours alone |
| Write to the clipboard (OSC 52) | Allowed, so copying from `vim` or `tmux`, even over `ssh`, works. Programs can't read the clipboard |
| Tag text as a link (OSC 8) | Shown and opened only if it is a link Termite opens (below) |
| Ask for colours, the window size, the cursor position | Answered, as other terminals do. The answers hold no personal data |
| Turn on mouse reporting | Clicks go to the program; hold ⇧ to select text instead |

## Links

⌘-click opens a link, and only these kinds:

- `https://`, `http://`, `ftp://` and `mailto:`, with the app macOS uses for them;
- `file://` on this Mac: the file is **shown in the Finder, never opened**, since it could be
  an app or a script.

Any other link, from a program or from text that looks like one, isn't underlined and does
nothing when clicked. A link's text and its address can differ (OSC 8 allows it): hover with
⌘ held to see what is underlined before clicking.

## Pasting

When the program asks for it (bracketed paste, which zsh, bash, fish and vim do), Termite marks
pasted text as pasted and removes escape characters from it, so pasted text can't end the
paste early and run as typed commands. A program that doesn't ask gets the text as if typed:
a pasted line ending in a newline runs.

## Files Termite writes

All in your home folder, readable by you:

- `~/Library/Application Support/Termite/session.json`: tab names, how they are split, each
  pane's folder and text size (no output, no commands, no history);
  `session-previous.json` and `session-unreadable.json` next to it, when set aside;
- `settings.json` (the theme, and whether agents may connect) and `custom-theme.json` in the
  same folder;
- `~/Library/Logs/Termite/termite.log`: when Termite starts, restores, closes and quits;
  `crash-<date>.log` files with a backtrace if it crashes.

Termite sends nothing over the network. The only port it opens is the agents' one
(`127.0.0.1:47824`, below), and only while **Let agents connect** is ticked.

## Environment

Shells in Termite get Termite's environment, minus the `CLAUDE…` variables of a Claude Code
session Termite may have been started from, plus `TERM=xterm-256color`, `COLORTERM`,
`TERM_PROGRAM=Termite`, `TERM_PROGRAM_VERSION` and, if no locale is set, `LANG=en_US.UTF-8`.

## Agents (MCP)

**Let agents connect** in the ◐ menu is off by default. When ticked, Termite listens on
`127.0.0.1:47824` (this Mac only) and lets programs that connect list, read and type into its
panes. Typing into a shell runs commands as you, so any program on this Mac that connects
can do what you can in a terminal. Web pages can reach `127.0.0.1` too, so requests with
another site's `Origin`, or a `Host` other than `127.0.0.1`/`localhost` (DNS rebinding), are
refused. Closing a pane where a program runs still asks you. Each time the server starts, it
is noted in `termite.log`.

## The app

`scripts/bundle.sh` signs Termite.app with a Developer ID and the hardened runtime when one is
in the keychain. `scripts/bundle.sh --notarize` also has Apple notarize it and staples the
ticket, so Gatekeeper opens it on any Mac without asking, even offline.

## Reporting a problem

Open an issue on the repository, or, for anything you'd rather not make public, write to the
maintainer directly.

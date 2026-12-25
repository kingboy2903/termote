# Slash-command screens in the Chat

Status: built. Scope: the GPUI desktop app only (`crates/app`, `crates/term`); no server, PWA or Wails change.

## Why nothing showed before

Typing `/mcp` in the Chat sends it as a message: the server pastes it and presses Enter. Claude Code then opens a
full-screen view under its frame (a row of `▔` across the pane) and its session file says `waiting`, which the server
reports as status `blocked`. The server's dialog reader knows no such view (its footer, "↑/↓ to navigate · enter to
view · esc to close", is no dialog footer), so `prompt` is null. The Chat had no card for that: the screen-menu fallback
(`term/src/choices.rs`) takes only a numbered menu with exactly one marked option, and `/mcp` has no numbers. All that
was left was "Claude Code is waiting for you in the terminal" and, after 1.5 s, the terminal in the Chat's place, or
nothing when the Chat was kept. The transcript gets nothing for a view; Claude Code 2.1.35x writes a command's printed
output (`/context`, `/agents`) as a `system` row with `subtype: local_command`, which the server did not read then, so
that output never showed either.

## What the Chat does now

`ChatView::watch_slash` starts when a message that is a slash command goes to Claude Code or Codex: for 12 s (one
timer, which ends the wait) the pane's screen is read for what the command opens or prints. `/model` is not watched:
its picker has its own card and Claude Code's "Set model to …" is in the conversation already. Once the server says the
command was submitted, output under its line is taken as its own, but only output the screen did not show when the
command was sent: a line "❯ /cmd" more than then, or other text under the last one (so `/context` sent again does not
take the run before's output, still on screen). While the agent is `blocked` with no answerable card, the screen is
read as before. Nothing is read otherwise: the workspace reads the pane's terminal only while `wants_screen_menu` says
so (a thread reads its pane's text the same way). The workspace keeps its last read and the menu parsed from it while
the terminal's change counter (`Terminal::changes`: output, a resize, scrolling) and the palette stay the same, and the
Chat parses a screen once per such change (its rev), so a draw of the workspace reads nothing again.

The server's card always comes first: while the server sends a card the Chat can answer (a permission, a plan, a
question raised by the command's own turn), no menu is held for the command, and no view or live copy shows. Nor do
they right after an answer, while the agent's status and screen still lag it (`answer_pending`, a pick being sent): the
answered dialog's last frame is not offered again. A new slash command ends that hold.

What the screen shows decides the card, in the composer's place:

1. A numbered menu (Codex's `/permissions`, `/skills`, Claude Code's `/model`): the existing menu card
   (`chat_view/screen.rs`). After a slash command any such menu is taken, and kept until it leaves the screen.
2. A view (`term::screen_view`): the slash card shows its title, its tabs, its lines in their columns, group names, and
   its rows with their state marks (✔, ⚠, →) and counts, the pointer's row highlighted. It updates as the screen
   changes (into a server, back out) and goes when the view closes: once a screen without it is followed by another,
   or after 400 ms on the same one, so a half-drawn frame does not make the card flash.
3. Anything else the agent waits on there (a view taller than the pane, whose footer is off the screen; a trust
   screen without numbers; Codex's `/status` panel after a command): a live copy of the screen's last lines (from
   Claude Code's frame down, at most 40), in the terminal's colours, read only.

A server with `caps.commandOutput` sends Claude Code's command output in the transcript, as a note with a `command`
(`server/agent_claude_command.go`). The Chat draws it as a card, the command over its output (at most 16 KiB), in place
of the command's own line (`chat_view/command_card.rs`), also after a reconnect, and no longer reads output off the
screen. The rest of this section is for a server without it.

A command's printed output (`term::command_output`: the lines under "❯ /cmd" that start with "⎿", once the input box
follows them) shows as an entry: "Claude Code printed for /context" over the text in a monospace box. It goes right
after the command's own message when the transcript has it, else before the next message, else at the end; the pending
bubble of a command the transcript never shows goes once the screen shows it ran.

### A screen that waits for Enter

Claude Code's `/login` ends on "✓ Login successful. Press Enter to continue" under a "Login" dialog. That screen has no
input box and no dialog the server reads, so every message is refused (409 `input_not_ready`, "the screen is not the
input box"), and while the session file says `waiting` the Chat had only the live copy or the terminal in its place.
`term::confirm_screen` takes a screen whose last line asks for Enter ("Press Enter to continue", alone or after a
sentence of its own) and that is no numbered menu (Codex's trust screen also ends so; its menu card picks an option).
The card shows the dialog's lines from the rule above it and one button, "Continue (Enter)", which sends Enter only
while the screen still shows the same lines (`ScreenCheck::Confirm`); "Open terminal" stays. It comes before the live
copy. The screen is read for it while the agent asks, for 10 minutes after `/login` (signing in in a browser takes a
while, and the agent's status may not say it asks), and for 2 minutes after a message was refused with
`input_not_ready`, whose notice keeps saying the screen may show something the Chat can't read, with "Open terminal".
The earlier steps of `/login` (the sign-in method menu, "Paste code here if prompted >", "Login reached its time
limit") are the menu card, the live copy and the terminal as before.

### A view is strict

`screen_view` takes a screen only when all of this holds, so output in the conversation is never read as a view:

- the last line is a footer of key hints parted by " · ", each starting with a key name, Esc among them;
- a row of `▔` at the pane's left edge is above it, and the title is the first line under it;
- exactly one `❯` row, for rows a click can pick (`/memory` draws two: its lines show, no row is clickable).

Rows are the lines at the pointer's text column (and two further, where rows leave a mark's place blank). When rows
carry marks, a line at that column without one is a group's name ("claude.ai", "Other MCPs", "PreToolUse").

### Clicks and keys

A row is clickable only in a view known to only show something on Enter, never because of what a row says: a row
whose text the user wrote (a session to resume, a point to rewind to, a task) is never clicked, whatever it starts
with. Where the footer says "enter to view": `/mcp`'s list ("MCP servers"), a server's tools ("Tools for …") and
`/hooks` ("Hooks"). Where it says "enter to select": a server's page ("MCP server" under its name, then its status),
and there only "View tools" and "Back", written exactly so. A row that changes something ("Clear authentication",
"Disable in this project", a setting, a box to tick, a theme, a session to resume) is not clicked from the Chat.

A click brings the pointer there one arrow at a time: each arrow goes only after the screen showed the one before
move the pointer, Enter only once the row is the one marked on the same view (same title). Nothing more goes when the
view or the row is gone, the pointer does not move in time, or it passes the row (a group's name, which the pointer
skips). The main Chat steps through the pane's terminal (`TerminalView::step_to_row`), a thread through the pane's text
and `keys` (`slash_screen::thread_step`).

The card's buttons send exactly one key each to this pane: the footer's Esc ("Close", "Back" or "Cancel"), ↑, ↓, ←,
→, Enter and Tab; each press is the user's own choice, as in the terminal. A key goes only while the Chat still shows
the card (no card of the server's came, no answer went) and the screen still shows what the card shows
(`term::ScreenCheck`): the same view, by its title, tabs and footer, with the pointer on the same row; for a live copy,
the same lines and no view. Otherwise nothing is sent and the card says the screen changed. Once a key went, the
buttons wait until the screen changes, or 1.2 s, so a double click is one key, never a second one on the screen the
first left. "Open terminal" is there for anything typed (a search box, a new rule) or not understood.

## Commands

Claude Code 2.1.352 and Codex 0.178, measured in a private tmux in an empty folder ("blocked" is the server's status
while it shows).

| Claude Code                         | Terminal                                                                      | Status  | Chat before                  | Chat now                                                                   |
| ----------------------------------- | ----------------------------------------------------------------------------- | ------- | ---------------------------- | -------------------------------------------------------------------------- |
| `/mcp`                              | View: servers by group, ✔/⚠ and tool counts; Enter opens a server, then tools | blocked | waiting line, then terminal  | View card; list and tools rows click; a server's "View tools"/"Back" click |
| `/hooks`                            | View: hooks by event, read only; Enter shows a hook                           | blocked | waiting line, then terminal  | View card; rows click                                                      |
| `/permissions`                      | Tabbed view with a search box and "Add a new rule…"                           | blocked | waiting line, then terminal  | View card; keys; typing in the terminal                                    |
| `/config`, `/status`                | Tabbed settings (toggles, a search box) / version and account                 | blocked | waiting line, then terminal  | View card; ←/→ switch tabs; settings by keys or the terminal               |
| `/help`, `/ide`, `/tasks`           | Text views (Help has a Commands tab)                                          | blocked | waiting line, then terminal  | View card                                                                  |
| `/memory`                           | View with two `❯` (a toggle and the list); Enter opens an editor              | blocked | waiting line, then terminal  | View card without clickable rows; keys                                     |
| `/resume`, `/export`, `/theme`      | Lists where Enter resumes, exports, sets the theme                            | blocked | waiting line, then terminal  | View card; rows not clicked; keys                                          |
| `/effort`                           | Slider: ←/→, `s` this session only, Enter saves                               | blocked | waiting line, then terminal  | View card; keys                                                            |
| `/plugin`                           | Tabbed list of plugins with boxes to tick                                     | blocked | waiting line, then terminal  | View card; rows not clicked                                                |
| `/usage`, `/cost`, `/release-notes` | Views taller than the pane: the footer is off the screen                      | blocked | waiting line, then terminal  | Live copy with keys                                                        |
| `/skills`                           | List with toggles; "No changes" printed when it closes                        | blocked | waiting line, then terminal  | View card (live copy if taller than the pane), then the output             |
| `/context`, `/agents`, `/diff`      | Output under the command (`/diff` outside a git repository)                   | idle    | only the command, or nothing | Output entry                                                               |
| `/color`, `/copy`                   | One or two lines of output                                                    | idle    | only the command, or nothing | Output entry                                                               |
| `/list-agents`                      | Output taller than the screen                                                 | idle    | nothing                      | Nothing: the command's line is off the screen (terminal)                   |
| `/doctor`                           | A prompt: Claude works on it (not run through here)                           | working | the conversation             | Unchanged                                                                  |
| `/model`                            | Numbered picker                                                               | blocked | menu card                    | Unchanged                                                                  |

| Codex                     | Terminal                                            | Chat now                                      |
| ------------------------- | --------------------------------------------------- | --------------------------------------------- |
| `/permissions`, `/skills` | Numbered menus ("enter select · esc back")          | Menu card after the command (was none)        |
| `/status`                 | Panel: tabs, "esc close"                            | Live copy with keys, after the command        |
| `/mcp`, `/pwd`, `/ps`     | Output in the history, not always under the command | Unchanged: Codex's lines carry no "⎿" to read |
| `/diff`                   | Side panel beside the composer, its own find box    | Unchanged (terminal)                          |

Not run, so not measured: commands that sign in or out, end the agent, install (`/install-github-app`, plugins'
installs, `/upgrade`, `/import`), change settings for good (`/fast`, `/autocompact`, `/advisor`, `/chrome`), send data
(`/feedback`, `/bug`), open an editor (`/keybindings`), or start a model turn or another session (`/init`, `/review`,
`/security-review`, `/compact`, `/recap`, `/btw`, `/background`, `/fork`, `/branch`, `/statusline`). Commands with
arguments stay in the composer as text; whatever they print or open is read the same way.

## Limits

- From a server without `caps.commandOutput`, output taller than the screen is not taken: its first line is gone.
- A view's selected tab is drawn in reverse video, which the screen's text does not carry: the card lists the tabs
  without marking one.
- Codex's outputs and its side panels stay in the terminal.

## Tests

`crates/term/fixtures/slash/` holds the screens as captured (connector names, paths, the account and IDs replaced
with sample values of the same shape), at normal and narrow width. `crates/term/src/screen_view.rs` tests the views,
their rows, groups and clickable rows, steps to a row, outputs, Codex's panel and negatives: output, a footer with
something under it, no frame or an indented one, a footer without Esc or with prose, a view whose footer is off the
screen, an output under a later message, rows the user wrote ("Show me…", "Back") in lists where Enter acts, and a key
checked against a moved pointer, another view with the same title, a closed view and changed live lines.
`chat_view/slash_screen.rs` tests that `/model` is not watched, that a repeated command waits for its own output and
that a view missing from one screen does not flash; `term/src/lib.rs` that the change counter moves with output, a
resize and scrolling, and that no two terminals share a number.

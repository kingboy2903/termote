# Termote desktop app (GPUI)

The desktop app for Windows and macOS. It is drawn natively with [GPUI](https://gpui.rs), Zed's GPU UI
framework, instead of showing the PWA in a webview. It stands apart from the rest of the repository: its own Cargo
workspace, no file of `server/` or `pwa/` changed, no CI job, not in the pnpm workspace.

It reaches the server with no web port: it runs `termote desktop-link` (natively, or
through `wsl.exe` for a Termote inside WSL) and speaks HTTP and WebSocket over the yamux session on its stdio. The
server needs no change; run it as usual, best without a TCP port:

```sh
termote start --web=false
```

## What it does

- Picks the Termote to reach: this computer, or a WSL distro. On a first run with no Termote on Windows, it tries
  the first WSL distro.
- Signs in on its own: on the first run it pairs itself as a full device (`termote pair --json --role=full
  --expires=never`, named `Desktop GPUI (<computer>)`). After a sign-out, "Pair automatically", a pairing code or the
  password. Cookies are kept per target in `%APPDATA%\Termote GPUI\cookies`.
- Looks like the PWA's desktop layout (neutral style): the sidebar with the workspaces (avatar, branch, status;
  worktrees folded under their checkout), the Agents panel and, under it, the host's load (RAM or CPU, whichever
  is higher) and the connection (in the header while the sidebar is hidden); the header with the tabs (agent
  logo, status, close); the pane strip of a split tab; the
  right-hand rail, whose bottom holds Settings (Devices is one of its pages) and Sign out (after asking). Right
  click a workspace or a tab, or use the pane button, for their actions. The terminal reconnects by itself, with a
  Reconnect button (or Ctrl+Shift+R) once it gives up. A
  worktree's menu has Close worktree (the checkout stays) and Remove worktree (after naming the checkout it
  deletes, and asking again when it has uncommitted changes). The sidebar's edge drags (208 to 560 px). The tree follows the server's desktop events, plus a poll (3 to 60 s).
- One terminal per session, as the PWA has: alacritty's terminal model, drawn cell by cell on the GPU. It supports
  256 and true colour, bold, italic, underline, wide characters, mouse reporting, and bracketed paste. Typed text
  goes through the IME, so Vietnamese Telex and other IMEs work.
- Copy and paste: select with the mouse (double click for a word, triple click for a line). Ctrl+C copies when there
  is a selection, Ctrl+V or Ctrl+Shift+V pastes, and a right click copies or pastes.
- The wheel scrolls tmux's history (as the PWA does). Full-screen programs get arrow keys, and programs that ask for
  the mouse get wheel events.
- Tabs: new, rename (double click), close, next and previous. New tab (the header's + or Ctrl+Shift+T) asks what the
  tab runs, Claude Code, Codex (where the server offers it), OpenCode or a terminal, in a list on the right (Up and
  Down move in it), with the name and an agent's first message on the left (a box that wraps and grows to six
  lines; Enter is OK, Shift+Enter a new line). The name is two fields with a `/` between them: an optional group
  (filled in for a group's own +, with the session's groups offered as you type) and the tab's name (required, the
  agent's name until you type your own); Tab and Shift+Tab move between the two, and a `/` typed in the group moves
  on to the name. Under the list of kinds, the dialog says the tab starts in its session's folder (the path on its own
  line, its start cut when long, in full as a tooltip); where the server takes a folder for a new tab (`caps.tabCwd`),
  Change… opens a picker across the dialog's width that browses any folder where the server lists them (`caps.folders`):
  Home, Up (also Alt+Up, or Backspace in an empty path field), the drives on Windows and a breadcrumb, sub-folders with
  the dot-named ones last and dimmed (double-click or Enter opens one, "Use <name>" picks it); an older server's picker
  browses only this session's folder and the server's Places, and says so for a path outside them. A full path typed
  into its field is gone to with Enter (the server checks the folder when the tab is made, and the dialog stays open
  with its refusal), and the picker offers the last five folders used. OK makes the tab, starts the agent in
  its shell as `termote agents start` does, and shows it in Chat (a terminal tab in Terminal). The last pick is
  remembered.
- Tab groups, as the PWA has them: a tab named `review/PR 1` shows under a coloured `review` chip (inline, or the
  groups in a row above the tab bar), which folds and unfolds; its menu adds a tab to the group, renames or ungroups
  it, and a tab's menu moves the tab between groups (a rename on the server, so every device shows the same groups):
  its one Add to tab group row opens, on hover or →, a submenu of the session's groups (the tab's own checked), New
  tab group… and Remove from tab group; it scrolls past 12 groups. A group's chip shows its tabs'
  heaviest agent status when folded, and a blocked agent's icon (a question waiting, in any tab or split pane of the
  group) folded or not, and in the row's entry too. Double-clicking a group's chip or row entry renames the group, as
  double-clicking a tab renames it: each of its tabs is renamed, shown under the new name at once.
- Tabs are sorted by one rule, with no dragging, when the app first reads a session: the tabs in no group and the
  groups together by name (a group by its group name), then a group's tabs by their label; names compare naturally
  with case ignored (`PR 2` before `PR 10`), and equal names keep the server's order. After that the order is kept
  until the next start: a new tab goes to the end of its group, a new group or a tab in no group to the end of the
  line, a closed tab leaves the others in place, a renamed tab or group keeps its place, and a tab renamed into
  another group (or a group renamed to another group's name) goes to that group's end. Each unfolded group has its
  own "+" after its last tab for a new tab in it; the "+" at the end of the line then opens a tab in no group (in the
  row layout it is the picked group's, after its tabs). The header and Ctrl+Tab use this order, and so does closing
  the tab on screen
  (by its ×, its menu, its shortcut, or its program ending): the next tab of its group shows (the previous one when it was
  the group's last, or with "Previous tab" in Settings), and after a group's only tab, the first tab of the next
  group, else of the previous one.
  "Sort tabs by name" in Settings (on by default) turns it off, for the order the tabs were made in.
- Panes: split right or down, zoom, rename, close, send tmux keys.
- Sessions: new (name and folder), rename, close.
- Reconnects a lost stream with backoff. It stops when another window took the session (4001) or the device was
  signed out.
- Keeps the computer awake while an agent of the server works (Settings → Sidebar & tabs, on by default; "Also on
  battery" off by default; saved as `keep_awake` and `keep_awake_on_battery`), as upstream's desktop app does: on
  Windows `SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED)`, on macOS a `PreventUserIdleSystemSleep`
  assertion. The display may still turn off; closing a laptop's lid still sleeps it. The count comes from the snapshot
  the app already reads. Once no agent works, the hold goes on while the server says more work is about to run
  (`GET /api/mux/pending-work`: a wakeup an agent set, a command in the background), at most an hour after the last
  agent worked (65 minutes for a wakeup's own time); an older server without the route: no pending work. Each hold
  and release is logged to `termote-gpui.log` beside the settings file (`awake: holding (2 working, on battery
  false)`, `awake: let go (noAgents)`). Code: `crates/app/src/awake.rs`.
- Settings, laid out as the PWA's (pages in a rail, rows with their hints): Appearance (accent;
  theme: Light, Dark, Soft dark (calm mid-dark grey surfaces, off-white text, muted colours, nothing bright or black)
  or Custom (from Dark, Soft dark or Light, a colour of your own for each part: the workspaces and agents panels, the
  tab bar, the Chat, your and the agent's messages, the typing area, code blocks, the right rail, the side panels,
  menus, text, borders, the terminal; a hex field and presets, the contrast shown, the text kept readable (a background
  brings a readable text colour along, a refusal names a step that works, the terminal's colours swap in one step);
  [docs/themes.md](docs/themes.md)); interface size 75 to 125%, interface font), Sidebar & tabs (the view new tabs open on, the
  host chip, the poll interval, keeping the computer awake), Chat (text size, width, send key), Terminal (font and
  size), Shortcuts (every key below can be changed: click it, press the new keys, Esc keeps the old ones, a reset button brings the default back;
  a key another shortcut has is refused, one the terminal would get, such as Ctrl+W, is taken with a warning; saved
  in the settings file as `shortcuts`; and whether the next or the previous tab shows after a close), Termote on
  this computer (the Termote to reach), Devices & sign-in (paired devices, revoke, log out) and About.

- Chat, for a pane running Claude Code, Codex or OpenCode when the server reads agent sessions
  (`caps.agentChat`). It opens on Chat, as the PWA does, and the rail switches between Terminal and Chat for each
  pane. It shows the conversation (answers as cards in Markdown, your messages as bubbles, tool steps folded into
  runs that open to each step's input and output), what the agent is doing now and its queued messages. It reads
  the transcript every 1.5 s and the agent's state every 1 or 4 s. While a turn works, a line under it says so with
  its time: the agent's own working line when the server reads it, else "Codex is working… 12s" from when the
  transcript turned to working (Codex writes each step only once it is done, and a reply with no step before it
  arrives whole). The composer sends with Ctrl+Enter, or Enter when Settings says so (Enter or Shift+Enter adds
  a line), asks again before a message starting with `!`, and has Stop while the agent works. What you type and do
  not send stays with its pane, images included, while you switch tabs, workspaces or the Terminal view, until the
  pane closes or the app does ([docs/chat-threads.md](docs/chat-threads.md)). A Codex with no
  conversation yet (Codex makes one only once it takes a first message) gets the first message as a starting one,
  text alone, as `termote agents send` does; the Chat then reads quickly again for 60 s until the conversation shows. A message that does not go says why over the
  composer until the next send, with Open terminal; when the terminal's input box already holds text it shows that
  text with Send it and Clear it and send, and a server that does not answer in time stops the message showing as
  sent. A paste of text with a picture beside it (Office, Teams) pastes the text. The message the agent
  proposes in its empty input box shows as the composer's grey text, and Tab, → or "Use the suggestion" takes it (one
  the agent cut short only shows). Typing `/` lists the agent's commands as the PWA does: its built-ins, then the
  custom commands and skills the server reads for the pane (`$` for a Codex skill, `@` for an OpenCode one), filtered
  as you type; ↑/↓ and Enter or Tab or a click pick one, and one that opens a screen of its own is sent at once. What
  a slash command shows in the terminal shows in the Chat ([docs/slash-screens.md](docs/slash-screens.md)): Claude
  Code's full-screen views (`/mcp`, `/hooks`, `/permissions`, `/config`, `/status`…) as a card with their title, lines
  and rows, where a row that only shows something (a server, its tools, a hook) is clicked, and key buttons (Esc, ↑, ↓,
  ←, →, Enter, Tab) send one key each; what a command prints (`/context`, `/agents`) as a card, the
  command over its output. A chip
  under the composer shows the model in use (Claude Code's last "Set model to …", typed in the terminal or picked here,
  until the next answer, then that answer's model; read from the conversation, so it stays after the terminal, another
  tab or a restart, and "Model" when neither is known); for Claude Code it opens a small dropdown over it: All models
  and effort… (Claude Code's own picker, the models your account has, shown as a card to click, with its effort line
  and ← / → to change the level before you pick a model; a model without effort levels says so), quick picks by full
  model ID (Fable 5.2, Opus 5.5, Sonnet 5.5, Haiku 5.5, Default, Opus Plan Mode) and Custom… for any ID or alias,
  beside your draft. A Claude Code switch
  is for this session only: the app opens Claude Code's picker and presses `s` on the model's row, since `/model <name>`
  would also save it as your default for new sessions. Meanwhile the chip says "Switching to <model>…" and no card shows,
  until the picker leaves; the picker's card appears only when the model is not on it (or Claude Code asks to confirm
  the switch). The chip shows the picked model at once and goes back if Claude Code refuses it; the menu checks the
  model in use and names what Default is when Claude Code said it. A `/model` that Claude Code answers shows as its
  note's line alone ("Set model to `Haiku 5.5` for this session only"), not a bubble above it. For Codex it opens Codex's own model menu, also shown as a card. "Show earlier
  messages" loads older entries and keeps your place. Ctrl+V of an image (a screenshot, say) in the composer or the
  "New agent" dialog attaches it as the PWA does: it uploads to the host at once (PNG, JPEG, GIF or WebP, a bitmap
  as PNG; at most 10 MB, 5 a message), an `[Image #n]` token marks where it goes in the text, and a chip above the
  text shows it with × to remove it. The list follows the newest message until you scroll up; a
  scroll bar sits on its right edge, and a round ↓ button (or Ctrl+End) jumps back to the latest message, with a
  dot when new ones came meanwhile. The messages' text can be selected (drag, also from one block into the next;
  double-click a word, triple-click a line; Shift+click extends) and copied with Ctrl+C, and each message has a copy
  button on hover. With Settings' "Copy on select" (on by default), the selection is copied as soon as the mouse
  button is released. An answer that starts with a `**Corrected message:**` paragraph shows it as a small muted note
  above the answer ("no changes" as a pill), with a line under it; Settings' "Show the corrected-message line" (on by
  default) hides it. An answer is cut into boxes where its subject changes, as the PWA's bubbles layout does: at a
  heading, at a short lead-in ending with ":" (the list or table under it going with it) and before a closing
  question, never inside a code block; the "Corrected message" note is then a dashed box of its own, and a cut that
  would change how the Markdown reads is not made, so a thread's mark stays on its block. The copy button still
  copies the whole answer. A dialog the agent has open (a permission, a question with its options, tabs and
  typed answer, a multi-select, a trust dialog, an OpenCode form or a question held for Claude Code's hook) shows
  as a card in the composer's place and is answered there; the card is at most 70% of the window's height, its
  middle scrolls, and a long question's text keeps its line breaks in a box that "Show all" opens. A question held for
  Claude Code's hook reads as prose in the Chat's font, with its line breaks and markdown; one dense line of the shape
  "intro: a; b; c. Question?" shows as the intro, a list of its items and the question on its own line. When the agent waits on a question the server has no
  dialog for (one it cannot answer or does not recognise, or one asked before the agent's conversation starts, such
  as Codex's "Update available"), the numbered menu on the pane's terminal screen is read off it and shown as the
  same card: its question, its options (the highlighted one marked), "Cancel (Esc)" and "Open terminal". A click
  sends the keys that pick the option to the pane's terminal (Up or Down to it, then Enter), and the card says
  "Answer sent…" until the menu goes. When the screen holds no menu to read, the card shows the view the agent has
  open, or else a live copy of the screen with the same key buttons (docs/slash-screens.md). Only when nothing of the
  screen can be read does the pane's terminal take the Chat's place, with a bar saying so, until it is answered; "Show
  Chat" keeps the Chat instead. It does so only
  once the question has lasted 1.5 s, and not for 8 s after an answer while the agent's status catches up, so
  answering a card never flashes the terminal. Codex's "Update
  now" picked there keeps the Chat, which says Codex is updating: once its installer reports success (or Codex has
  left the pane), the server starts Codex again in that pane's shell, resuming the session the Chat read
  (`agent/resume`, where "here") or else a new one (`agent/start`); a failed update starts nothing and shows the
  terminal. While the installer runs, the card's spinner turns and it shows the time so far and the installer's last
  line; once Codex runs again with no conversation, the Chat says it was updated and the composer takes the keys.
- Commands from Chat in a pane with no agent, as the PWA's: what you send is typed into the pane's shell (its
  terminal), and its output is read back from the pane's text once a second (`caps.paneText`, a device that may
  type) until the prompt returns. Each command shows with its output (the last 500 lines; the terminal has the rest);
  while it runs, a line goes to it as input and Ctrl+C stops it; Up and Down walk the commands sent before; a
  full-screen program (vim, less) says it needs the terminal. The rail offers Chat for any pane whose shell waits
  (or that runs a command sent from the Chat), so a plain terminal tab opens on Chat when Settings names Chat for new
  tabs; where it can't, the dimmed Chat button's tooltip says why.
- Orchestration on the Chat's header line: while the pane's agent has jobs it made or started (the job ledger) or
  Claude Code subagents running, an icon with their count opens a list of each one's status, read every 4 s; "New
  subagent job" asks the agent to start a new job for a task you type (as a Chat message, so the job is the agent's own). Its
  background commands (a build run in the background, a Monitor, a Workflow) are listed under Background tasks, the
  running ones (counted on the icon) then the last to end, each with its kind, state and how long it ran. A task the
  agent gave no description is named by a summary of its command ("Run tests (cargo) · in tyd", "Wait: Fetch
  127.0.0.1:7680"), the command itself, secrets masked, on hover. The header line is quiet
  ([`docs/chat-header.md`](docs/chat-header.md)): the agent's logo and status instead of its name (named by its
  tooltip), the threads icon beside the subagents one, each list under its icon, and "New subagent job" at the right.
- Copy link ([`docs/copy-link.md`](docs/copy-link.md)): Copy link to this pane (the pane's menu) and to this tab (a
  tab's menu), and a shortcut with no key until one is given, copy the pane's deep link on the server's web address
  for another device; with web access off nothing is copied and the error says why.
- Threads in the Chat ([`docs/chat-threads.md`](docs/chat-threads.md)): Reply in thread, on the block of an answer under
  the mouse or by the text selected in one, opens a panel beside the Chat where a second agent, which knows the
  conversation (or only that answer), takes your question; the main agent never sees it. A chip under the block shows
  the thread's state, with a dot for a reply not seen yet, and the Chat's header has a button with their count that
  lists them. A thread's tab stays out of the tab bar while the conversation is open, and closing that asks which of its
  threads end too, and says so when the workspace closes with them. End thread, Continue and Copy to main chat (the
  last reply, quoted in the main box, never sent, and refused where the box runs commands) are
  in the panel. A question the server has no card for (a plan's approval) is read off the agent's screen as a card, here
  and in the Chat, and Open terminal shows the thread's terminal inside the panel (Herdr, herdr-core). A question typed and not sent is kept until the app closes; "Started read-only" in the panel means that
  the agent was started so and that nothing approved there lets it edit.
- Git, from the rail's git icon: a panel beside the rail with the PWA's Changes for the current pane's repository
  (its branch; Conflicts, Staged, Changes, Untracked; a filter past 15 files), read every 5 s while it shows. A
  file opens its diff beside the list, drawn line by line only where on screen, with both line numbers and long
  lines scrolled sideways. A file or one hunk is staged, unstaged or discarded as in the PWA: a discard is asked
  first and Undo brings the file back from Termote's trash, a sensitive file is asked about before it is staged or
  shown, and a view-only device only reads. "Last commit" shows HEAD's message and files with their diffs.
- Files, from the rail's folder icon: a panel beside the rail (one of Files and Git at a time, maximizable) with the
  current pane's folder or a Place as a tree, read only. Folders load when opened, and the tree and a file's lines
  are drawn only where on screen, so large folders and files stay smooth; arrows move and open, the filter narrows
  what is loaded and Ctrl+P finds any file by name. A file shows with line numbers, colours for common languages,
  long lines scrolled sideways, Ctrl+F to find in it, and a drag that selects (copied as in the Chat, else Ctrl+C);
  Markdown shows rendered (Source shows its text), images as images, and a binary, too large (over 4 MB) or
  sensitive file says so (Show it reveals the last). Right-click a folder or file: Open in Zed (Settings → Sidebar &
  tabs → Default editor: Zed or VS Code) and Open with ▸ Zed, VS Code, on this computer pointed at the server's path
  (inside WSL: `zed --wsl <distro> <path>`, `code --remote wsl+<distro> <path>`); an editor not installed says so.
- The Files and Git panels are resized by dragging their left edge (double-click resets it); the width is kept in
  the settings, one while the panel shows its tree or list and one while it shows a file or a diff.

The default keys (Cmd instead of Ctrl on macOS, with Cmd+T, Cmd+W, Cmd+Shift+] and [ and Cmd+Q too), each changeable
in Settings → Shortcuts:

| Keys             | Action                                            |
| ---------------- | ------------------------------------------------- |
| Ctrl+Shift+T     | New tab                                           |
| Ctrl+Shift+W     | Close tab                                         |
| Ctrl+Tab         | Next tab (Shift: back)                            |
| Ctrl+Shift+D/E   | Split right / down                                |
| Ctrl+Shift+Z     | Zoom the pane                                     |
| Ctrl+Shift+X     | Close the pane                                    |
| Ctrl+Shift+B     | Show or hide sidebar                              |
| Ctrl+,           | Settings                                          |
| Ctrl+= / - / 0   | Font bigger / smaller / back                      |
| Ctrl+Shift+R     | Reconnect the terminal                            |
| F5               | Refresh                                           |
| Ctrl+Shift+C / V | Copy / paste in the terminal (and Ctrl+C, Ctrl+V) |
| Shift+PgUp/Dn    | Scroll the local screen                           |
| Alt+F4           | Quit                                              |

In the Files panel, VS Code's keys (Settings → Shortcuts lists them under Files, each changeable). They work only
while Files has focus, so the terminal and the Chat never lose a key to them, and there they come before the keys
above (Ctrl+Shift+E focuses the tree instead of splitting down):

| Keys                                | Action                                                                 |
| ----------------------------------- | ---------------------------------------------------------------------- |
| Ctrl+P                              | Go to file (by name, the server's search)                              |
| Ctrl+F                              | Find in the file                                                       |
| F3 / Shift+F3 (Enter / Shift+Enter) | Next / previous match (macOS: Cmd+G / Cmd+Shift+G too)                 |
| Esc                                 | Close find or Go to line                                               |
| Ctrl+G                              | Go to line (`42` or `42:7`)                                            |
| Ctrl+Shift+E                        | Focus the tree                                                         |
| Ctrl+B                              | Show or hide the tree while a file is open                             |
| Ctrl+Shift+V                        | Markdown preview or source                                             |
| Alt+Left / Alt+Right                | Back / forward through the files opened (macOS: Ctrl+- / Ctrl+Shift+-) |
| Shift+Alt+C (Linux: Ctrl+Alt+C)     | Copy path (the tree's row while it has focus, else the open file)      |
| Ctrl+Shift+Alt+C                    | Copy relative path                                                     |
| (none)                              | Open in the default editor                                             |
| Up/Down, Left/Right, Home/End       | Tree: move, close or go to the parent / open or go in, first/last      |
| Enter, Space                        | Tree: open the file or folder (Enter in the Filter opens too)          |

Not there: Ctrl+Tab between recent files (it is Next tab; Alt+Left/Right go through them), and F2 rename and
Delete (the desktop app does not change files yet).

## Not done yet

These are in the PWA but not drawn here. They need their own native screens, and some need GPUI widgets that do
not exist yet:

- Chat's pictures (shown as `[image]`), slash commands, file mentions, attachments, a Claude Code question's
  notes, and editing a queued message.
- In Files: editing, new files and folders, rename, delete and the trash, uploads, downloads, the content search,
  previews of HTML, PDF, Office files and tables. In Git: editing a file from its diff, images as images, the branch's changes since its
  base, blame and the "Changed by this session" filter.
- Tasks and jobs, the orchestrator's questions, and agent start.
- Machines (other Termotes over SSH).
- Making or opening a worktree (removing and closing one are there), uploads, settings proposals.
- Updating Termote or itself.
- The PWA's Tasks view (it has no button on the rail).
  The sidebar's search, the overview and the list of hidden workspaces are drawn dimmed.
- Driving a Herdr pane's size: a Herdr pane is drawn at the size Herdr gives it (the PWA's default), not fitted
  to the window.
- A tray, an icon badge, notifications and global shortcuts. Notifications are left out on purpose.

## Layout

| Crate           | What                                                                           | Tests                                |
| --------------- | ------------------------------------------------------------------------------ | ------------------------------------ |
| `crates/client` | The link, HTTP over its streams, cookies, the server's API and terminal stream | `cargo test`, smoke test             |
| `crates/term`   | The terminal model (alacritty), what to draw, key, mouse and paste encoding    | `cargo test`                         |
| `crates/app`    | The GPUI app (Windows, macOS): screens, terminal view, text fields, theme      | `cargo test`; runs on Windows, macOS |

`client` and `term` have no GPUI and build and test on Linux. `crates/client/examples/smoke.rs` runs the link,
pairing, the snapshot, a tab, its stream (an echo round trip), the pane text, a split and closing against a running
server. Use a throwaway server, started with its own `HOME` and XDG dirs, as CI's `e2e-machines` job does:

```sh
cargo build -p termote_client --example smoke
HOME=... XDG_CONFIG_HOME=... XDG_STATE_HOME=... ./target/debug/examples/smoke
```

## Build for Windows

From WSL or Linux, with nothing installed on Windows:

```sh
rustup update stable                      # GPUI tracks the newest stable Rust
rustup target add x86_64-pc-windows-gnullvm
# llvm-mingw links it: unpack a release from https://github.com/mstorsjo/llvm-mingw/releases
# (llvm-mingw-<date>-ucrt-ubuntu-22.04-x86_64.tar.xz) under ~/.local/toolchains, or set LLVM_MINGW
./build-windows.sh --out /mnt/c/Users/<you>/termote-gpui
```

GPUI's Direct3D 11 shaders need `fxc.exe` from the Windows SDK. Instead, `scripts/compile-shaders.ps1` compiles them
with `d3dcompiler_47.dll`, which every Windows 10 and 11 has, through `powershell.exe`. It uses the same entry
points, profile (`4_1`) and `/O3`. The build hands the result to GPUI as `GPUI_SHADERS_DIR`. Outside WSL, set
`GPUI_SHADERS_DIR` to `.cso` files built on Windows.

A Rust build fills the disk quickly, so after each build `build-windows.sh` deletes what the next build does not
need: the exe it replaced (a copy still running stays until the next build), `target/debug` and `target/release`
(`cargo test` and `cargo check` make them again), the older builds of this workspace's own crates and the
incremental cache. The newest build of each crate stays, so the next build takes a few minutes, not a full one.
`--no-prune` keeps everything.

`gpui` is pinned to an exact version (`=0.3.0`): it is before 1.0 and breaks between releases.

## Build for macOS

On a Mac, from a clone, one command:

```sh
./desktop-gpui/build-macos.sh        # or: make build-gpui-mac
open desktop-gpui/dist/Termote.app
```

It needs the Xcode Command Line Tools (`xcode-select --install`) and Rust (<https://rustup.rs>); it names the
install command and stops when one is missing. Full Xcode is not needed: GPUI's `runtime_shaders` feature has
Metal compile the shaders when the app starts, instead of Xcode's `metal` compiler at build time.

It builds a release for this Mac's architecture and packages `dist/Termote.app` (Info.plist with the bundle id
`app.ohnice.termote.gpui`, the version of `crates/app/Cargo.toml`, macOS 11 or later, the icon
`crates/app/assets/app-icon.icns` that `scripts/make-app-icon.mjs` makes), signs it ad hoc (`codesign -s -`, fine on
the Mac that built it), then deletes `target/`, since a Rust build takes several GB and the app is all that is
needed. Options (`make build-gpui-mac GPUI_MAC_ARGS="..."` passes them):

- `--universal`: one app for Apple silicon and Intel (both targets, joined with `lipo`).
- `--out <dir>`: also copy the app there, for example `--out /Applications`.
- `--keep-build`: keep `target/`, so the next build is quick.

The app reaches the Termote installed on the Mac (2.38.0 or later), which the script looks for and warns when it is
missing:

```sh
brew install lamngockhuong/tap/termote
termote start --web=false
```

Started from Finder, the app has no shell `PATH`, so it looks for `termote` on `PATH`, then in `~/.local/bin`, the
installer's `~/.local/share/termote/current/bin`, `/opt/homebrew/bin` and `/usr/local/bin`. On macOS the app's
shortcuts use Cmd where they use Ctrl on Windows (Cmd+Shift+T, Cmd+, ...), plus Cmd+T, Cmd+W, Cmd+Shift+] and [,
and Cmd+Q; every Ctrl key goes to the terminal, and Cmd+C and Cmd+V copy and paste in it. Settings and threads are
kept in `~/Library/Application Support/Termote GPUI`.

## Bundled assets

`crates/app/assets`, built into the exe: [Lucide](https://lucide.dev) icons (ISC, `icons/LICENSE-lucide`), made from
the `lucide-react` the PWA uses; the agent logos the PWA draws (lobe-icons, MIT); and
[Fira Code](https://github.com/tonsky/FiraCode) 6.2 (OFL, `fonts/LICENSE-fira-code.txt`), the interface font.

The app's icon, `app-icon.svg`, `app-icon.ico` and `app-icon.icns` (macOS), is Termote's owl inside a rust-coloured cog: a plain gear, not
the Rust project's logo. `node scripts/make-app-icon.mjs [preview-dir]` makes all three again (with sharp, from the
repository's `node_modules`); the sizes up to 32 px use broader teeth and a bigger owl. On Windows `crates/app/build.rs`
compiles it into the exe as icon 1, with its version, using the windres `build-windows.sh` names in
`RC_x86_64_pc_windows_gnullvm`; GPUI loads that same icon for its windows, so Explorer, the taskbar and the title
bar all show it.

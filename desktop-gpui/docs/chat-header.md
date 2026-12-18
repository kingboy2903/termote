# Chat header icons

Status: built (approved design; the open questions are decided, see Decisions). Scope: the GPUI desktop app only (`crates/app`); no server, PWA or Wails
change.

## Goal

Make the Chat's header line quieter and keep what runs in the background in sight:

- The agent's name ("Claude Code", "Chat") repeats what the tab already says. Keep only an icon.
- Threads sit at the far right, apart from the rest, and are easy to miss after scrolling or switching between threads.
  Put their icon beside the subagents icon, with the same look.
- The "+" reads as New tab or New agent. Replace it with an icon that says "a new job for this agent".

User stories:

- I see at a glance which agent the pane runs and whether it works, without a name taking room.
- While I read a thread or scroll the main Chat, I still see that a thread works or has a reply I have not read.
- I start a new subagent job without mistaking it for a new tab.

## What it looks like

Today (`ChatView::header`):

```text
┌─────────────────────────────────────────────────────────────────────┐
│ ◌ Claude Code  [⑂ 1] [+]                                     [▤ 2] │
└─────────────────────────────────────────────────────────────────────┘
```

After:

```text
┌─────────────────────────────────────────────────────────────────────┐
│ [◌ ✻] │ [⑂ 1] [▤ 2 ◌]                                        [⑂⁺] │
└─────────────────────────────────────────────────────────────────────┘
  │     │   │     │                                               └ 4. New subagent job
  │     │   │     └ 3. Threads: count, spinner while one works, dot for a new reply
  │     │   └ 2. Subagents and jobs: count, as today
  │     └ separator
  └ 1. Agent: status badge + the agent's logo
```

`⑂` is Lucide's `workflow`, `▤` its `messages-square`, `◌` the spinning `loader-circle` (`ui::spin`), `✻` the agent's
logo (`assets/logos`), `⁺` a small "+" badge. All of them are bundled already: no new asset.

The approved mockup: `strip-demo` (`index.html`, `scene.js`) and the video `termote-pane-strip-demo.mp4`. Its texts are
the ones below.

### Order and spacing

Left to right, sizes at 100% interface size (`ui::u`, so they scale with it):

| # | Item               | Shown                                                                                                      | Size and look                                                                                                                                                                                                            |
| - | ------------------ | ---------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| 1 | Agent identity     | Always                                                                                                     | 24 high, 6 px each side; status badge 12, then the logo 14, 4 apart. Not a button: no hover background, default cursor                                                                                                   |
| – | Separator          | When item 2 or 3 shows                                                                                     | 1 × 14 px, `t.border`, 4 px each side                                                                                                                                                                                    |
| 2 | Subagents and jobs | While the count is above 0, as today                                                                       | As today's `orch-btn`: 24 high, 6 px each side, `workflow` 14, count; accent while one runs, else muted                                                                                                                  |
| 3 | Threads            | While the list has rows, as today                                                                          | As item 2: `messages-square` 14 and count, muted; then the spinner (12, `status_color("working")`) or, while one waits on you, a red `circle-alert` 12 in its place; then the dot (`new_dot`, 6), each only in its state |
| – | "Reconnecting…"    | As today                                                                                                   | As today, `t.warn`; it truncates first when room runs out (`min_w_0`)                                                                                                                                                    |
| – | Spacer             | Always                                                                                                     | `flex_1`                                                                                                                                                                                                                 |
| 4 | New subagent job   | While the pane runs an agent with a session (as today's "+": `!self.agent.is_empty() && !self.no_session`) | 24 × 24, `workflow` 14 muted, with the "+" badge below                                                                                                                                                                   |

- Gap between items 2, 3 and 4 and their neighbours: 2 px, as today's group (`orchestra_buttons`). The header keeps its
  padding (12 px each side, 4 px top and bottom), its 32 px minimum height, its bottom border and 12 px text.
- Inside items 2 and 3 the gap is 4 px. The spinner comes before the dot when both show.
- The "+" badge: a filled circle 8 px across in `t.muted`, its centre on the glyph's bottom-right corner (5 px past the
  14 px box to the right and below), with a 1.5 px ring in the Chat's background (`t.chat_bg`, the header has none of its
  own; `t.raised` while the button is hovered, through `group_hover`) so it reads as cut out of the glyph. The "+" in
  it is two bars 4 × 1 px in `t.chat_bg`,
  drawn as divs (a 6 px Lucide `plus` would be too thin to see).

### Every state

| State                                        | 1. Identity                                                                 | Tooltip of 1                            |
| -------------------------------------------- | --------------------------------------------------------------------------- | --------------------------------------- |
| Agent with a session, working                | Spinning badge + logo                                                       | `Claude Code · working`                 |
| Agent waiting on a question (`blocked`)      | Red `circle-alert` + logo                                                   | `Claude Code · needs your answer`       |
| Agent idle, or no status yet                 | `circle-dot` + logo                                                         | `Claude Code · idle`                    |
| Agent `done` / `error`                       | Its badge + logo                                                            | `Codex · done`, `Codex · error`         |
| Codex updating itself                        | Spinning badge + logo                                                       | `Codex · updating`                      |
| Agent with no session yet                    | The snapshot's status and agent (`agent_status()`, `label()`): badge + logo | `Claude Code · working` (or its status) |
| This app starting it, snapshot naming none   | Spinning badge + the starting kind's logo                                   | `Claude Code · starting`                |
| Agent without a bundled logo (OpenCode)      | Badge + `bot` 14 muted                                                      | `OpenCode · working`                    |
| Shell mode (no agent; the box runs commands) | `square-terminal` 14 muted, no badge                                        | `Shell · commands run in this pane`     |

Today the header says "Chat" with no badge until the agent's session is read. The identity uses the snapshot's agent
and status meanwhile (the same values `agent_name()` already gives the workspace's bar), so the logo shows from the
start.

Which agent the identity names (`header_agent`), in order: the agent away updating (the workspace's `Updating.agent`,
passed with `set_update_note`; it has left the pane meanwhile, so it comes before the shell); the transcript's agent,
only while the transcript reads a session (after a 404 it is a stale name: the agent exited); the snapshot's agent;
the kind this app is starting in the pane (`set_starting`); else shell mode.

| State of the other items                                   | What shows                                                                                                                                                                        |
| ---------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| No jobs, subagents or running background tasks             | No item 2, as today                                                                                                                                                               |
| No threads (or the conversation is not read yet)           | No item 3, as today                                                                                                                                                               |
| Neither 2 nor 3                                            | No separator: `[◌ ✻]` then the spacer and item 4                                                                                                                                  |
| Shell mode                                                 | Item 1 only (and 2 or 3 if the pane still lists something), no item 4, as today's "+"                                                                                             |
| A thread starts or works (`Starting`, `Working`)           | Item 3's spinner                                                                                                                                                                  |
| A thread waits on you (`Asking`, `Failed`, `Unsure`)       | Item 3's red `circle-alert` in the spinner's place                                                                                                                                |
| A thread has a reply its panel has not shown (`Mark::dot`) | Item 3's dot                                                                                                                                                                      |
| The subagents list is open                                 | Item 2 has `t.raised` behind it, as today                                                                                                                                         |
| The thread list is open                                    | Item 3 has `t.raised` behind it, as today                                                                                                                                         |
| A thread panel is open beside the Chat                     | Unchanged header; item 3 stays, with its spinner and dot for the other threads and this one                                                                                       |
| A thread panel's own header                                | Unchanged (`ThreadView::header`: Back, "Thread", ⋯, ✕). Its `ChatView` draws no header, as today                                                                                  |
| Narrow window: the thread panel takes the Chat's place     | The main header is not on screen; Back returns to it, as today                                                                                                                    |
| A tab with several panes                                   | The pane strip still names each pane (status badge and label, `pane_strip`), unchanged. The header is the selected pane's: its agent, its counts. Picking another pane redraws it |
| View-only device                                           | As today: no thread rows to start, item 4 as today's "+"                                                                                                                          |

## Behaviour

1. **Identity.** Item 1 shows the badge and logo of the pane's agent, with the tooltip from the table above. A click
   does nothing. The agent's name is no longer drawn in the header; it stays on the tab, in the pane strip and in the
   tooltip.
2. **Subagents and jobs.** Item 2 keeps today's count (`count_text`: "3", or "2/3" while not all run), colour and
   list. Its tooltip: `Subagents and jobs · N running` while N > 0 run, else `Subagents and jobs · none running`. A
   click opens or closes the existing list (`orchestra_popover`), now anchored under the icon's left edge instead of
   12 px from the Chat's left.
3. **Threads.** Item 3 moves from the right end to beside item 2. Its count is today's (`list.rows.len()`: this
   conversation's threads and an earlier one's running threads). Its tooltip:
   - `Threads · 2` with nothing working and nothing new;
   - `Threads · 2 (1 working)`;
   - `Threads · 2 (1 new reply)`, `Threads · 3 (2 new replies)`;
   - `Threads · 3 (1 working, 1 new reply)` when both;
   - `Threads · 3 (1 needs your answer, 1 working)` while a thread waits on you (`Asking`, `Failed`, `Unsure`), first.

   A click opens or closes the existing list (`thread_list_popover`), with the same rows, End buttons and `SAME_PRESS`
   rule, now anchored under the icon's left edge instead of the Chat's right.
4. **New subagent job.** Item 4 replaces "+". Tooltip `New subagent job`. A click opens today's dialog (`open_new_agent`)
   with these texts:
   - Title `New subagent job` (was "New agent").
   - Line `<Agent> starts a new job (a new agent) for this task and tracks it with the others.` with `<Agent>` the
     identity's label (was "<Agent> gets the task and starts a new agent for it, tracked under the icon.").
   - Placeholder `What should the new agent do?`, footer `Ctrl+Enter to start`, Cancel: unchanged.
   - Primary button `Start job` (was "Start").

   What the agent is sent is unchanged: `new_agent_message` (`Start a new job (a new agent) for this task, and track it
   as you track the others:` and the task), with the images, the 16 KB limit, the error lines and the reopening on a
   failed send (`Restore::NewAgent`).
5. **One list at a time.** Opening item 2's list closes item 3's and the reverse. Opening the dialog closes both, as it
   closes item 2's today. Esc closes either list (unchanged), and a press outside closes it (unchanged).
6. **Lists' placement.** Each list hangs under its icon: top edge 4 px under the header's bottom, left edge at the icon's
   left edge, 380 wide (95% of the window at most), kept 8 px inside the window. Drawn with
   `deferred(anchored().snap_to_window())` from a `relative` wrapper around the icon, so layout places it and nothing
   is measured; the list carries 8 px of padding to its right and below, since gpui's snap margin
   (`snap_to_window_with_margin`) applies only once a list runs past the window's edge.

### Keyboard, tooltips and accessibility

- No new shortcut. Header items are not in a focus order today and stay so; Esc, Ctrl+Enter and the dialog's keys are
  unchanged.
- Every item has a tooltip (`ui::tip_text`, GPUI's usual delay); today only Threads has one. The tooltip texts are the
  items' names: GPUI 0.3 exposes no accessibility tree, so they are what a screen reader layer would use later. Each is
  made by one plain function (below), so tests and a future accessibility layer share them.
- Colour is never the only signal: working is the spinner, a new reply the dot, and the tooltip says both in words.
- Element ids stay (`orch-btn`, `threads-btn`, `orch-add`, `new-agent-*`), and so do the Rust names
  (`open_new_agent`, `NewAgent`, `Restore::NewAgent`); only user-facing text and doc comments change.

### What does not change

- The rows, sections, polling (every 4 s) and actions of both lists; the thread chips, panel and its header.
- What "New subagent job" sends, and when it may be sent.
- The tab bar, the pane strip, the rail, the model chip, the composer and the workspace's bar over the terminal.
- The server, the PWA and the Wails app.

### Narrow widths

The header never wraps. With every item at its widest ("12/15" and "12" with spinner and dot) it needs about 250 px
at 100%. Below the room it has, "Reconnecting…" truncates first, then the spacer shrinks to nothing; past that the
header clips at its right edge (`overflow_hidden`) rather than overlap. The Chat is at least 360 px whenever a thread
panel is beside it, so this only happens in a very narrow window with the sidebar open.

## Design

### Functions to add (no GPUI, unit-tested)

| Function                                                                        | In                         | Returns                                                                                                                                          |
| ------------------------------------------------------------------------------- | -------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------ |
| `header_agent(transcript, no_session, pane, update, starting) -> (&str, Phase)` | `chat_view.rs`             | The agent the identity names and its `Phase` (`Shell`, `Updating`, `Starting`, `Runs`), in the order above                                       |
| `identity_tip(label: &str, status: &str, phase: Phase)`                         | `chat_view.rs`             | `"Claude Code · working"` …, `"Codex · updating"`, `"Codex · starting"`, `"Shell · commands run in this pane"`                                   |
| `state_word(status: &str)`                                                      | `chat_view.rs`             | `working`, `needs your answer` (blocked), `done`, `error`, `idle` (idle, empty, anything else)                                                   |
| `orchestra_tip(running: usize)`                                                 | `chat_view/orchestra.rs`   | `"Subagents and jobs · 1 running"`, `"Subagents and jobs · none running"`                                                                        |
| `threads_tip(n, working, asking, unseen)`                                       | `chat_view/thread_list.rs` | The texts in Behaviour 3                                                                                                                         |
| `new_job_line(label: &str)`                                                     | `chat_view/orchestra.rs`   | The dialog's line                                                                                                                                |
| `header_items(subagents, threads, reconnecting, new_job) -> Vec<HeaderItem>`    | `chat_view.rs`             | The order: `Identity` (always), `Separator` (only with 2 or 3), `Subagents`, `Threads`, `Reconnecting`, `Spacer`, `NewJob`, each only when shown |

### Where the work happens

- `ThreadList` gains `working`, `asking` and `unseen` (`usize`), counted in `list_threads` (by `counts`) when the
  threads or the conversation change (`Starting | Working`; `Asking | Failed | Unsure`; `Mark::dot`), next to `rows`.
  Drawing reads them; it never walks the rows.
- `orchestra_buttons` splits in two: `subagents_button` (item 2) and `new_job_button` (item 4); `thread_list_button`
  becomes item 3. `ChatView::header` lays out the items in `header_items`' order.
- The identity's label and status come from `label()` and `agent_status()`, already on `ChatView`.

### No per-frame work

- The spinners are `ui::spin`: GPUI turns them in the scene already drawn, with no redraw of the window, as every
  spinner in the app does.
- Tooltip strings are made when the header is drawn, which happens on `cx.notify()` (a read, a hover change), never on a
  timer. The counts they use are worked out when the data changes (above).
- No new timer, poll, read or subscription. The mockup's pulse on the threads icon when a reply arrives and the dot's
  bounce are left out: each would redraw the window every frame while it runs. The dot appears without animation.
- The lists' placement is done by layout (`anchored`), with no measuring element.

### Modules

| File                               | Change                                                                                      |
| ---------------------------------- | ------------------------------------------------------------------------------------------- |
| `app/src/chat_view.rs`             | `header`: identity, separator, items in order; `identity_tip`, `state_word`, `header_items` |
| `app/src/chat_view/orchestra.rs`   | Item 2's tooltip and list anchor; item 4 with the badge; the dialog's texts; module doc     |
| `app/src/chat_view/thread_list.rs` | Item 3: spinner, dot, tooltip, counts, list anchor; module doc                              |
| `desktop-gpui/README.md`           | The orchestration and threads bullets describe the new header once it is built              |

## Edge cases

| Case                                                          | What happens                                                                                         |
| ------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------- |
| The pane's agent exits while a list is open                   | Shell mode: item 4 goes; a list whose icon went closes (its count reached 0, as today for threads)   |
| The agent exits, another agent starts in the same pane        | Its logo and name from the snapshot at once, not the exited agent's (the transcript's 404)           |
| A thread works and has a new reply from an earlier turn       | Spinner and dot both show; the dot only once that thread is idle again (`Mark::dot`), so usually one |
| Subagents end while their list is open                        | The icon hides when its count reaches 0, and its list closes with it (today it stays open, empty)    |
| Interface size 125%, window 1280 px                           | Everything scales with `u`; nothing truncates but "Reconnecting…"                                    |
| An unknown agent name the Chat reads                          | `label()`'s text in the tooltip, `bot` for its icon                                                  |
| A tab named after something else than its agent ("order api") | The agent shows only by its logo and tooltip; the pane strip and tab name it as today                |

## Not in this change

- A click action on the identity (a menu, the model picker).
- A shortcut for either list, or keyboard focus for header items.
- The same header in the PWA.

## Tests

Acceptance a unit test can check (beside the existing tests in `orchestra.rs` and `thread_list.rs`):

- `header_items`: an agent with jobs and threads gives `Identity, Separator, Subagents, Threads, Spacer, NewJob`;
  with neither, `Identity, Spacer, NewJob` (no separator); shell mode gives no `NewJob`; `Reconnecting` comes after
  `Threads` and before `Spacer`.
- `identity_tip("Claude Code", "working", Phase::Runs) == "Claude Code · working"`; `blocked` gives
  `needs your answer`; `""` gives `idle`; `Updating` gives `Codex · updating`; `Starting` gives `Codex · starting`;
  `Shell` gives `Shell · commands run in this pane`.
- `header_agent`: a session's agent; the snapshot's without one; after a 404 the transcript's agent no longer counts
  (shell, or the next agent the snapshot names); an update names its agent before anything, also with no agent in the
  pane; a start names its kind while nothing else names one.
- `orchestra_tip(1) == "Subagents and jobs · 1 running"`, `orchestra_tip(0) == "Subagents and jobs · none running"`.
- `threads_tip(2, 1, 0, 0) == "Threads · 2 (1 working)"`, `threads_tip(2, 0, 0, 1) == "Threads · 2 (1 new reply)"`,
  `threads_tip(3, 0, 0, 2) == "Threads · 3 (2 new replies)"`,
  `threads_tip(3, 1, 0, 1) == "Threads · 3 (1 working, 1 new reply)"`, `threads_tip(2, 0, 0, 0) == "Threads · 2"`,
  `threads_tip(3, 1, 1, 0) == "Threads · 3 (1 needs your answer, 1 working)"`.
- `list_threads` counts (its `counts`): a `Working` and a `Starting` mark give `working == 2`; an unseen `Idle` mark
  gives `unseen == 1`; an unseen `Working` mark gives `unseen == 0`; `Asking` and `Unsure` marks give `asking == 2`.
- `new_job_line("Claude Code") == "Claude Code starts a new job (a new agent) for this task and tracks it with the others."`
- The existing `new_agent_text` test passes unchanged (what is sent did not change).
- In the app crate's sources: no user-facing `"New agent"` string (code lines; a comment may still use the old name),
  and no `icon("plus"` in `orchestra.rs`.

By hand, on Windows against a throwaway server: the four tooltips; a working thread's spinner while the main Chat is
scrolled to the top; a reply in another thread gives the dot; both lists open under their icons and close each other;
the dialog's texts and a job started from it; a split tab switches the header with the selected pane; a window narrowed
to 320 px Chat width shows every icon whole.

## Decisions

The open questions of the approved design, as decided:

1. **Hover on the identity.** None: a click does nothing. The tooltip still shows.
2. **A thread waiting on you.** An `Asking`, `Failed` or `Unsure` thread adds `(1 needs your answer)` to the threads
   tooltip, first, and a red `circle-alert` 12 in place of the spinner.
3. **Item 2's name.** `Subagents and jobs · N running`, as approved.
4. **Shell mode's tooltip.** `Shell · commands run in this pane`.

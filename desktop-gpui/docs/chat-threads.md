# Threads in Chat

Status: all three phases are built (see [Delivery](#delivery)). Scope: the GPUI desktop app, plus one small server change.

## Goal

Ask about one line or item of an agent's answer without adding noise to the main conversation. A thread opens beside
the Chat, like in Slack. A second agent that knows the conversation answers there, and the main agent never sees it.

User stories:

- I don't understand item 2 of a long answer. I click its thread button, ask, and read the reply next to the answer.
- I keep asking in that thread while the main agent works on something else.
- I come back later and see which items have threads, and which have new replies.
- The thread settled something. I put its conclusion in the main message box and send it myself.

## What it looks like

```text
┌ Chat: main ──────────────────────────┬ Thread ───────────────────── ⋯  ✕ ┐
│ ✦ CLAUDE CODE · STEP 2               │ ▌ 2. pressed_at có thể NULL không? │
│ 1. Công thức S3 key                  │   Show in chat · Started read-only │
│ ...                                  │ ────────────────────────────────── │
│ 2. pressed_at có thể NULL không?  [💬]│ You: khi nào writer bị trễ?        │
│    └ 💬 2 replies · 3 min ago        │ ✦ CLAUDE CODE: Writer trễ khi ...  │
│ Có. Dòng trip_attempts được tạo ...  │                                    │
│ [ Message                     Send ] │ [ Reply in thread           Send ] │
└──────────────────────────────────────┴────────────────────────────────────┘
```

| State       | Panel                                              | Chip under the item   |
| ----------- | -------------------------------------------------- | --------------------- |
| New         | Quote, context choice, focused box. No agent runs. | None                  |
| Starting    | The question as a pending bubble, "Starting…"      | Starting…             |
| Working     | The normal Chat working line                       | Working…              |
| Needs you   | The agent's question or permission card            | Needs your answer     |
| Replied     | The conversation                                   | 2 replies · 3 min ago |
| New reply   | (panel closed, or on another thread)               | The same, with a dot  |
| Agent ended | The last state and a **Continue** button           | 2 replies · ended     |

## Behaviour

**Starting**

1. Each block of an agent's answer (heading, paragraph, list item, table row, code block, quote) shows a **Reply in
   thread** button at its right edge on hover, with a faint background behind the block. Neither takes room, so text
   never moves.
2. With text selected inside one answer, a **Reply in thread** button shows by the selection's end
   and quotes that text, without the "Corrected message" line if that is selected too. It never shows for a selection
   over two messages, and the hover button stays away while text
   is being selected.
3. The button opens the panel with the quote and puts the cursor in its box. Nothing starts yet: closing the panel
   now makes no server request and saves no thread. A question already typed stays in memory until the app closes, and
   the same block's button brings it back.
4. The first Send starts the agent and delivers the question. If either fails, the text returns to the box with the
   reason, and the chip says **Not sent**, with the panel closed too. If the question may have gone all the same, the
   panel says so and offers **Open terminal**; Enter doesn't send it again, only **Send again** does. The thread
   starts by itself if the question shows.
5. An item that has a thread opens that thread. Its chip does the same. Selected text opens a thread only when one
   quotes the same text.

**In the thread**

6. The panel shows only what was said in the thread, never the copied history.
7. Questions and permission cards work as in the main Chat. When the server sends no card that can be answered, the
   numbered menu on the agent's screen is read and shown as a card, with **Open terminal** beside it. A click sends its
   keys only if the screen, read again, still shows the same question: the arrows first, and Enter only once the screen
   shows that option highlighted. Otherwise the card says that the answer wasn't sent. For Claude Code's plan approval
   the card also shows the plan, and says so when only part of it is on the screen. No option looks picked already. An
   option that takes typed text opens the terminal, as does Codex's "Update now".

   A list counts as a menu only when the agent waits on it: exactly one option is highlighted, and only the dialog's own
   rows and its line of keys follow it. A list in a message, an answer or a quote doesn't, and neither does a question
   with rows to tick. Then, and whenever no menu can be read, a line with **Open terminal** takes the message box's place.

   **Open terminal** (there, on a card or in the ⋯ menu) shows the thread's terminal in the panel, in the
   conversation's place, until **Back to chat**. The parent's tab stays selected, and Esc goes to the terminal. It is
   drawn at the pane's own size, in a box that scrolls, so the agent's screen is never resized. Where a terminal can't
   be shown so (tmux, psmux and Zellij: its stream selects the tab or resizes the pane), the thread's tab opens instead.
8. **Show in chat** scrolls the main Chat to the item and highlights it briefly.
9. **Copy to main chat** (in the ⋯ menu) appends the last reply, as a quote in its own markdown, to the
   main message box, and puts the cursor on the line under it. It never sends. With no agent conversation in the main
   Chat (its box may run commands, where a quote's `>` writes to a file), or while a question card is in the box's
   place, it copies nothing and the panel says why.
10. Esc in an empty thread box, or ✕, closes the panel and returns the cursor to the main box. The agent keeps running.
11. **End thread** (in the ⋯ menu) closes the agent's tab. The thread and its chip stay, and **Continue** resumes it. A
    failure is said in the panel, or at the foot of the window when the panel isn't on screen.

**Around it**

12. A thread button in the Chat header, with a count, lists this conversation's threads: quote, state, last reply time
    and **End** for the running ones. After `/clear` it still has the earlier conversation's running threads.
13. A thread's tab is left out of the tab bar, the tab counts and Ctrl+Tab. The Agents list shows it, marked
    "Thread", and a click there opens the panel. If the tab is on screen all the same, switching it to Chat, or picking
    it while it would show as a Chat, goes to the parent's tab with the thread's panel open.
14. If the parent conversation is no longer open in that workspace, the thread's tab shows as a normal tab, and its
    Chat stays there. No agent ever runs where the user can't see it.
15. Closing the parent tab, or its pane, asks whether to end its running threads too: each is named, and ticked by
    default. They end only once the parent has closed. One left unticked keeps running and shows as a normal tab. A
    workspace closes with the threads' tabs in it, and its question says so. When the tab and its ticked threads are
    all that a workspace has, the question says that the workspace closes too, and it closes in one step. Unticking a
    thread keeps the workspace, with that thread's tab.
16. A view-only device sees no thread buttons.

Acceptance:

- A click on the button, then Esc, makes no server request.
- After the first Send, the parent's transcript and status are unchanged.
- The thread's first visible message is the user's question, for a 1-message and a 500-message parent.
- After an app restart the chips are back, and a click reopens the same conversation.
- A thread agent asked to edit a file asks first; nothing changes on disk without the user's approval.

## Design

### Giving the agent its context

| Option                                      | Context                  | Cost                                                    | Server change |
| ------------------------------------------- | ------------------------ | ------------------------------------------------------- | ------------- |
| **A. Fork the session** (default)           | The whole conversation   | Re-reads the history; cheap while the cache is warm     | None to fork  |
| **B. New agent with the answer** (fallback) | The answer and the quote | Small                                                   | None          |
| C. Ask in the same session                  | Whole                    | Small, but adds to the main chat and waits for its turn | None          |

A is the default because "why is this so?" usually depends on files and decisions from earlier in the conversation. C
is not what was asked for.

Forking works today: `POST /api/mux/panes/{id}/agent/resume` takes `fork: true` and `where: "tab"`, and returns the new
`tabId` and `paneId`. It accepts a session that is still running (`server/agent_resume.go`), and opens the tab without
focusing it. The parent's transcript is only read.

| Agent       | Fork                                                  | First question                                          | Read-only start          |
| ----------- | ----------------------------------------------------- | ------------------------------------------------------- | ------------------------ |
| Claude Code | `claude --resume <id> --fork-session`                 | `agent/message` with the cursor                         | `--permission-mode plan` |
| Codex       | `codex fork --no-daemon <id>`                         | `agent/message` with `starting` while it has no session | `--sandbox read-only`    |
| OpenCode    | Its service forks, then `opencode --session <new id>` | `agent/message` with the cursor                         | Not in v1                |

B is used when the user picks **Only this answer** in the new-thread panel, never by itself: a fork refused with
`session_not_found` or `unsupported` starts nothing and asks the user, with the question kept. With B the panel says "This
thread knows only this answer". B makes a tab in the parent's folder (`POST /api/mux/tabs`) and calls `agent/start` with
the prompt. OpenCode and Codex follow the New tab dialog's rules.

The first message, for A:

```text
> 2. pressed_at có thể NULL không?

khi nào writer bị trễ?

(Side question about the quoted part of your answer. Answer it here. Don't change files or continue earlier work.)
```

B puts the whole answer before the quote, cut to fit the server's 16 KB message limit. The bubble shows only the
question.

### Read-only by default

Two agents in one folder must not edit the same files by surprise, and a fork could otherwise start with the user's
auto-accept mode. The instruction above is not a guarantee, so the server gets one addition:

- `agent/resume` takes `readOnly: true`, only with `fork` and `where: "tab"`, for Claude Code and Codex. It adds the
  fixed argument from the table. Anything else is 400 `invalid_request`.
- `caps.resumeReadOnly` tells the app the server knows it. Never true for a view-only device.

The panel header says **Started read-only**, not "Read-only": the app can't see a mode changed in the terminal. It says
so only while the agent is the fork this app started. It says **Can edit files**, and the agent's own permission prompts
apply, in every other case:

- read-only isn't available (older server, OpenCode, option B);
- the user approved a permission or plan card in the thread;
- the agent left its pane, or the thread was ended and continued;
- the app restarted, as it can't tell then that the same process still runs.

### Showing only the thread's messages

A fork's transcript starts with the parent's messages, so the app has to find where the thread begins.

- **Claude Code** copies the messages into the fork with the **same ids** (checked on 2.1.348: all 17 parent rows were
  in the fork, unchanged). Forked in the middle of a turn, it may add a message of its own before the question.
- **Codex** stores only what follows the fork, and the server puts the parent's part in front
  (`server/agent_codex_fork.go`), with the parent's ids. They are the agent's own (UUIDs, `msg_…`), not positions.

Before its first question a fork already has a session of its own, with the parent's messages in it (checked with
Claude Code 2.1.348 and Codex 0.178.0): Claude Code from its start, about 3 s in, and Codex once it writes its own file,
also about 3 s in (404 until then). The session alone therefore doesn't say that the thread has begun.

The app therefore keeps the ids it holds **just before it asks for the fork**. The thread starts at the first user
message after the last of those ids. That message's id is saved as `first_id`, and everything before it is dropped. A
page with none of the old ids belongs to the thread, and "Show earlier" stops at `first_id`.

The parent may write more between that read and the fork, so "first" means the first message **this app wrote**: it has
the app's note, or the quote followed by the question. Any other message is the parent's, however long the wait. Until
the start is found the panel shows only the question and "Starting…".

Whether OpenCode keeps ids in a fork isn't known. If no old id is found on the first read, the thread starts at the
newest message with the quote and the question. An option B thread has nothing to cut: it starts at the message with the
question, or at the first message 10 s after the question went.

### Anchors

An anchor is `(entry id, block number, hash of the block's plain text, quote)`. Entry ids are stable for a session.
Blocks are numbered in drawing order within an entry. If the hash doesn't match, the app looks for the same hash in
that entry; failing that, the chip goes at the end of the answer. A selection anchors to its first block, and
its quote is the text selected.

### Data

`threads.json` in the app's config folder, beside `settings.json`, one list per server:

```text
Thread {
  id, agent, parent_session, parent_pane, anchor { entry, block, hash, quote }
  mode: fork | answer
  session, pane                 // the thread's own; pane is empty once ended
  first_id, replies, last_reply_at, seen_at, created_at
}
```

- No tab id is kept: in tmux it is a position that changes. The thread's tab is the one that holds only its pane,
  while that pane runs its session.
- `replies` counts the questions answered, not the agent's messages.
- A thread is saved once its first message shows in its own session.
- `seen_at` is the last reply the panel showed. A later one gives the chip, its row in the list and the header's button
  a dot, once the agent has stopped. A thread saved before `seen_at` existed gets no dot until it was opened once.

- The quote is at most 300 characters. Questions and answers are never stored; they stay in the agent's transcript.
- At most 300 threads per server. Past that, the oldest ended ones go first.
- It is written off the UI thread, after a change, through a temporary file and a rename, as settings are. The file is
  read again first: threads another copy of the app added or changed are kept, by thread id.
- It is local: another machine or the PWA sees the thread's tab as a normal tab, named "Thread: …".

To reopen a thread, the app uses its saved pane if that pane still runs the thread's session. If not, **Continue** calls
`agent/resume` without `fork`. A 409 `session_live` answer names the pane where it already runs. A continued thread says **Can edit files**: the server starts only a fork read-only.

A continued agent has the same session. It is readable after about 3 s. Until then Codex has no session the server can
read: the panel keeps showing what was said, and a message sent meanwhile goes as a starting Codex's first one
(`starting`).

### Modules

| File                                      | Change                                                                      |
| ----------------------------------------- | --------------------------------------------------------------------------- |
| `client/src/api.rs`, `types.rs`           | `agent_fork` returning tab and pane; `caps.resume_read_only`                |
| `app/src/threads.rs` (new)                | Data, file, anchor matching, the cut, the first message. No UI.             |
| `app/src/markdown.rs`                     | An optional per-block wrapper, called with the block's number               |
| `app/src/chat_view/thread_marks.rs` (new) | Hover button, selection button, chip, dot, highlight                        |
| `app/src/chat_view/thread_list.rs` (new)  | The header's button and list                                                |
| `app/src/selectable_text.rs`              | Which answer and block a selection is in                                    |
| `app/src/chat_view/thread_chat.rs` (new)  | The Chat's thread mode: the cut, the first question, pausing its reads      |
| `app/src/chat_view.rs`                    | Passes marks to answers; a thread mode (cut, no model chip, no agents list) |
| `app/src/thread_view.rs` (new)            | The panel: header, new-thread box, then a `ChatView` on the thread's pane   |
| `app/src/workspace/threads.rs` (new)      | Opens and closes the panel, starts and ends agents, hides tabs              |

- **Panel:** docked right through `side_panel_frame`, with its own saved width (default 440, minimum 320). Files, Git
  and the thread panel share one place: opening one closes the other, as Files and Git do now.
- **Narrow window:** if the main Chat would get less than 360, the panel takes the Chat's place, with a Back button.
- **Hiding tabs:** done once, in `Workspace::apply`, which takes thread tabs out of the snapshot before anything else
  reads it. The rule in 14 is decided there too. A tab that is on screen, or whose pane or parent isn't known to run
  the expected session, shows. A new thread's tab can therefore show for a moment before the server names its pane,
  and at the app's start until its session is read.

## Edge cases

| Case                                                                                                                   | What happens                                                                                                                                                                                         |
| ---------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| The main agent is mid-turn                                                                                             | The fork has what is written so far. The quoted answer is always in it.                                                                                                                              |
| Claude Code asks something on resume (trust, resume from a summary)                                                    | Shown as a card, or **Open terminal**. The question waits, then goes.                                                                                                                                |
| The agent isn't ready within 60 s                                                                                      | "The agent didn't start", with **Try again** and **Open terminal**                                                                                                                                   |
| A forked Codex takes no message for 60 s (the server can't tell that it is ready; its fork missed the starting window) | Another try would fail the same way, so the panel offers **Start again** (ends it, then asks a new agent, with either context) and **Open terminal**. Enter does neither.                            |
| The question may have gone (no answer, or pasted but not submitted)                                                    | "Check the terminal" on the chip, **Open terminal** and **Send again** in the panel. The pane is read up to 10 min more with the panel closed, and the thread starts where the question shows.       |
| Codex asks for an approval                                                                                             | Its status stays "working". The panel shows the card, to answer in the terminal. With the panel closed the chip still says "Needs your answer", within about 15 s (see [Performance](#performance)). |
| The agent asks something only its terminal shows                                                                       | A card read off its screen, or a line with **Open terminal**. Before the first question the line counts toward the 60 s, and so does the card while the panel is closed.                             |
| Two copies of the app run                                                                                              | Each keeps the other's threads in the file, and shows them after a restart. Two writes at the same instant can still lose one change.                                                                |
| The app closes between fork and question                                                                               | The tab shows as a normal tab; the thread wasn't saved as started                                                                                                                                    |
| Parent used `/clear` or another session                                                                                | Chips show only for the conversation on screen; the list still has the running ones                                                                                                                  |
| Parent compacted                                                                                                       | Old answers stay in the transcript, so chips stay                                                                                                                                                    |
| The pane moved to another folder                                                                                       | `session_not_found`: the panel asks: try again, or **Only this answer**                                                                                                                              |
| Tab limit reached                                                                                                      | The server's `too_many_tabs`, shown in the panel; nothing is lost                                                                                                                                    |
| Server without `caps.resumeReadOnly`                                                                                   | Works, marked **Can edit files**                                                                                                                                                                     |
| Thread on an item inside a thread                                                                                      | Not offered                                                                                                                                                                                          |

### Closing a thread's tab

Before a thread's tab closes, a snapshot and the pane's transcript are read again. The tab closes only if its pane still
runs the thread's agent and session. Otherwise it stays open and the app says why. This matters most with psmux, where
a pane is named by its tab's position, which may change when another tab closes.

- A thread that has no session of its own yet closes if its pane still runs its agent. With psmux it never closes
  this way: nothing there tells its tab from another.
- A thread's tab that is the last one of its workspace doesn't close, since the workspace would go with it. The user
  closes the workspace instead.
- A workspace that a tab's question said would close is closed as a workspace. Herdr refuses to close the last tab
  itself. Nothing closes if the workspace's tabs changed since the question, or a thread's tab fails the check. Herdr
  also refuses while linked worktrees of that repository are open, so no other workspace closes with it.

### A message typed for an agent that has left

When a pane's agent exits, the Chat's box runs commands in the shell. A message typed for the agent, a copied quote
included, is taken out of the box then, and comes back when an agent runs there again. So does one that fails to send
after the agent left. A line above the box says that it is kept, with **Copy it**. If the agent leaves just before
Enter, that Enter only takes the message out.

### A message typed and not sent

Each pane keeps its own box. What is typed there and not sent, with its pasted images, its caret and a message kept for
an agent that left, stays with that pane while the user goes to another tab, another workspace or the Terminal view, and
is back in the box when the pane's Chat shows again. Another pane's box never shows it, so it never goes to another
pane's agent, and nothing is sent by itself. A send or an image upload that ends after the user left its pane ends in the
box that shows the pane now, or in its draft: a message that did not go comes back after what was typed since, with why;
an image that went is not attached again; an upload that ends late shows as ready (or failed) on its chip. A thread's tab
hidden from the tabs keeps its draft. Drafts are kept in memory only: a pane that closes takes its draft with it, and so
does closing the app. A restart does not bring them back, since a pane id can name another pane by then; for the same
reason a pane id the server reuses at once (a multiplexer restarted between two reads) can show the old pane's draft,
still never sent by itself.

## Performance

The Chat draws every loaded answer on each redraw, so marks must cost almost nothing:

- A block's button and background are made only while the mouse is over the block. The Chat redraws when the mouse enters or leaves a
  block (any hover change in GPUI needs a frame, as the copy button's does), never while it moves within one.
- Block text is hashed only when a thread is made or an answer with threads changes, never while drawing.
- Answers without threads pay one map lookup each.
- The selection's button is placed only while text is selected, from the blocks the frame has just laid out.
- The header's list is worked out when the threads or the entries change, with the chips.
- An open thread polls as one Chat does. A closed one doesn't poll: its state comes from the snapshot the app already
  reads. The exception is a first question on its way, or that may have gone (10 min at most).
- A closed thread's Codex that works is also asked every 15 s whether it waits for an approval, since its status doesn't
  say so. The snapshots the app already reads set the pace: there is no timer, and it ends when the agent stops.
- The pane's text is read for a menu only while the open thread's agent asks with no card: once after each read of its
  activity (every second then), with no stream and no timer of its own. A click reads it again, every 120 ms until the
  option is highlighted, 3 s at most. The terminal's stream is open only while the
  panel shows it.
- Reply counts change only while the panel is open, plus one read when it closes and one when a closed thread's agent
  finishes. That last read is tried again with each snapshot until it works. The parent's pane gets the same read when its Chat isn't on screen, to notice another session there.

## Security and privacy

- The client still sends only a pane, an agent, a session id and flags. The command line is the server's.
- `readOnly` picks a fixed argument. It can only narrow what the agent may do.
- The quote goes to the same agent that wrote it. `threads.json` holds quotes in plain text on this machine, readable
  by this user only.
- `docs/security-invariants/agents.md` ("Agent session history and resume") is updated with the server change.

## Not in v1

- Threads in the PWA, or shared between machines.
- Threads on your own messages or on tool output, and threads inside threads.
- Images in the first question.
- Choosing another agent or model for a thread.
- Ending idle threads automatically.

## Tests

- **Unit:** anchor match and fallback; the cut (shared ids, no shared id, long thread, option B); what is seen; which threads a close asks about, and when it closes the
  workspace; which tab surely is a thread's, and which belongs in its panel; a plan approval read off the screen, lists that are no menu, and keys only for the menu clicked, Enter only on the option highlighted; a reply's read that failed; what a shell's box never keeps; the first message with
  quotes, code and 16 KB limits; the file's bounds and a broken file; which tabs are hidden.
- **Server:** `readOnly` argv for Claude Code and Codex; refused without `fork`, with `here`, and for OpenCode;
  view-only; `claudeForkOfArgs` still reads the fork with the extra argument.
- **By hand, real agents, in a throwaway server:** fork while the parent works; Claude Code and Codex first question;
  ask for a file edit; close and reopen the app; end and continue.

## Delivery

Each phase is one PR that can ship alone.

| Phase | PR                     | Contents                                                                                            | Files                                                                                               |
| ----- | ---------------------- | --------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------- |
| 1     | Server: read-only fork | `readOnly`, `caps.resumeReadOnly`, docs                                                             | `server/agent_resume.go`, `mux.go`, tests, docs                                                     |
| 2     | App: ask in a thread   | Hover button, panel, fork and fallback, chip, saved threads, hidden tabs, End and Continue          | All modules above                                                                                   |
| 3     | App: around threads    | Selection button, thread list, Copy to main chat, close-parent question, new-reply dot, Start again | `thread_marks.rs`, `thread_list.rs`, `thread_view.rs`, `selectable_text.rs`, `workspace/threads.rs` |

Phases 1 and 2 can be built at the same time. Phase 2 works without 1, marked **Can edit files**.

## Open questions

1. **Keep a closed thread's agent running?** Recommended: yes, until **End thread**. Follow-ups are then instant, but
   each one holds memory on the server. The alternative is to end it after 30 idle minutes.
2. **Whole conversation by default?** Recommended: yes. A very long conversation makes the first reply slower and
   costs more; **Only this answer** is one click away.

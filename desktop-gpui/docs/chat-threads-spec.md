---
title: "Threads in Chat: behaviour specification"
status: IN REVIEW
owner: rs_version_maintainer
approver: rs_version_maintainer
created: 2026-12-25
updated: 2026-12-25
---

# Threads in Chat: behaviour specification

What the feature does today, read from the code of `rs_version` at `60ab1098`, with the two changes decided by
rs_version_maintainer on 2026-12-25 and built after it: no buttons where no thread can start (section 2), and the user
chooses before the context gets smaller (section 4.2). Why it was designed this way, and the
options that were rejected, are in [chat-threads.md](chat-threads.md). Where the two disagree, see
[Differences from the design](#15-differences-from-the-design).

A thread lets the user ask about one part of an agent's answer without adding to the main conversation. A second agent
answers in a panel beside the Chat. The main agent is never told.

Scope: the GPUI desktop app (`desktop-gpui/`) and the server's `agent/resume` route. The PWA has no threads.

Sources are given as `file` › `function`. App paths are relative to `desktop-gpui/crates/app/src/`, client paths start
with `client/`, server paths with `server/`.

## 1. Terms

| Term            | Meaning                                                                                               |
| --------------- | ----------------------------------------------------------------------------------------------------- |
| Parent          | The conversation the thread is about: `parent_session`, last seen in the pane `parent_pane`           |
| Block           | One numbered part of an answer: a heading, paragraph, list item, table row, code block or whole quote |
| Anchor          | Where a thread hangs: answer, block, hash of the block's text, quote                                  |
| Quote           | The text asked about, at most 300 characters                                                          |
| Mode            | `fork` ("Whole conversation", the default) or `answer` ("Only this answer")                           |
| Started         | The first question was seen in a session of the thread's own: `session` and `first_id` are both set   |
| Running / ended | `pane` is set / empty                                                                                 |
| Fresh           | The server opened the thread's pane less than 60 s ago, or the first question was just tried again    |
| Chip            | The small button under a block that names its thread's state                                          |
| Panel           | The thread's view, right of the Chat                                                                  |
| Snapshot        | The server's list of workspaces, tabs and panes, which the app reads regularly                        |

## 2. When threads are available

The **Reply in thread** buttons show in a Chat only when all of these hold (`workspace/threads.rs` › `sync_threads`,
`chat_view/thread_marks.rs` › `threads_offered`, `block_tools`):

1. The device may write (its role is not `view`).
2. The saved threads have been read from disk.
3. The Chat's pane is not itself a thread's pane, and the Chat is not a thread's panel. There are no nested threads.
4. The Chat has read a session id, and the answer has an id.
5. The server can fork a session (`caps.tasks`), or can start a new agent of the parent's kind (`workspace/threads.rs` ›
   `can_start`). On psmux neither is possible. The check reads what the server says it can do, not the backend's name.

Threads already saved keep their chips and stay readable where condition 5 fails.

A view-only device gets no buttons and no chips, and every thread's tab shows as a normal tab (`hide_threads`,
`thread_marks`).

### By agent

| Agent       | Fork command typed by the server                                  | Read-only fork                                    |
| ----------- | ----------------------------------------------------------------- | ------------------------------------------------- |
| Claude Code | `claude --resume <id> --fork-session`                             | adds `--permission-mode plan`                     |
| Codex       | `codex fork --no-daemon <id>`                                     | `codex fork --no-daemon --sandbox read-only <id>` |
| OpenCode    | its service forks the session, then `opencode --session <new id>` | not available                                     |

Source: `server/agent_resume.go` › `resumeCommand`, `resumeSession`, `readOnlyFork`.

### By backend

| Backend      | Fork | Continue | "Only this answer"        | Open terminal shows       |
| ------------ | ---- | -------- | ------------------------- | ------------------------- |
| Herdr, hc    | Yes  | Yes      | Yes, if `caps.agentStart` | The terminal in the panel |
| tmux, Zellij | Yes  | Yes      | Yes, if `caps.agentStart` | The thread's own tab      |
| psmux        | No   | No       | No                        | -                         |

The panel's terminal needs `caps.driveSize`. Codex in "Only this answer" also needs `caps.agentStartCodex`. On psmux the
buttons don't show.
Sources: `server/mux_tmux_tasks.go` › `runsTasks`; `Caps` in `server/mux_*.go`; `workspace/new_tab.rs` › `new_tab_kinds`.

## 3. Starting a thread

### 3.1 From a block

- With the mouse over a block, a 26 px button shows at its right edge, with a light background behind the block. Neither
  changes the layout. The button is hidden while text is being selected, and when a dialog covers the Chat.
- A click looks for a thread already on that block: first one with the same quote as the whole block, then any other on
  the block. If there is one, it opens. Otherwise a new-thread panel opens.

Source: `chat_view/thread_marks.rs` › `BlockTools::wrap`, `reply_in_thread`.

### 3.2 From a selection

- Once the drag ends, a button labelled **Reply in thread** shows under the end of the selection, or above that line when
  there is no room below. It stays inside the message list, and hides when the selection's end is scrolled out.
- It shows only when all the selected text is in one answer. A selected "Corrected message" line is left out of the quote.
- The anchor is the first block selected. The quote is the selected text.
- A click clears the selection, then opens the thread with the same block **and** the same quote, or a new-thread panel.

Source: `selectable_text.rs` › `picked`; `thread_marks.rs` › `beside_selection`, `reply_to_selection`.

### 3.3 The new-thread panel

Opening the panel asks nothing of the server. It shows the quote, the choice of context, and an empty focused box.

| Choice             | Line under it                          | Mode     |
| ------------------ | -------------------------------------- | -------- |
| Whole conversation | Everything said so far                 | `fork`   |
| Only this answer   | Faster to start on a long conversation | `answer` |

Closing the panel before sending:

- Box empty: the thread is forgotten.
- Question typed: the thread and its text stay in memory until the app quits. The same block's button, or the same
  selection, brings them back. No chip shows and nothing is saved.

Source: `thread_view.rs` › `ask_box`; `workspace/threads.rs` › `new_thread`, `close_thread`, `is_draft`.

### 3.4 Sending the first question

1. An empty question does nothing. Only one start runs at a time.
2. If the quote, the question and the note together pass 16 KB of UTF-8, nothing is sent and the panel says "The question
   is too long (16 KB at most)."
3. The panel shows the question as a pending bubble, with "Starting…".
4. The app follows [Whole conversation](#4-whole-conversation-fork) or [Only this answer](#5-only-this-answer).

The box uses the Chat's send key setting: Ctrl+Enter by default, or Enter.

## 4. Whole conversation (fork)

Source: `workspace/threads.rs` › `fork_thread`; `chat_view/thread_chat.rs` › `thread_step`.

```mermaid
sequenceDiagram
    participant U as User
    participant A as App
    participant S as Server
    participant T as Thread's agent
    U->>A: Send
    A->>S: GET parent transcript (keep its message ids)
    A->>S: POST agent/resume, fork, where tab
    S->>T: new tab, types the fork command
    S-->>A: paneId
    loop until the agent takes a message (60 s)
        A->>S: GET thread transcript and prompt
    end
    A->>S: POST agent/message (first message)
    A->>S: GET thread transcript
    Note over A: first message found: the thread has started
```

1. **Read the parent.** The app reads the parent's transcript and keeps the ids of its messages. If the pane shows another
   session now, or none (404), it goes on with no ids. Any other error stops here: "Could not read this conversation: …".
2. **Fork.** `readOnly: true` is sent only when `caps.resumeReadOnly` is set and the agent is Claude Code or Codex.
3. **On success** the thread takes the pane, becomes fresh, and its tab is renamed (see [Tabs](#9-tabs-and-the-agents-list)).
4. **On failure:**

| Answer                               | What happens                                                                 |
| ------------------------------------ | ---------------------------------------------------------------------------- |
| `session_not_found` or `unsupported` | Nothing is started, and the user chooses: see [4.2](#42-the-fork-is-refused) |
| 401                                  | The app goes to sign-in                                                      |
| No answer (link lost)                | "No answer from the server. A new tab may have opened all the same."         |
| Anything else, `too_many_tabs` too   | "Not started: <server's message>"                                            |

5. **Deliver the question** once the agent is ready. The app checks after each read:

| Condition                                                                  | Action                          |
| -------------------------------------------------------------------------- | ------------------------------- |
| The agent asks something the open panel can show (a card, or its terminal) | Wait. The 60 s start again      |
| A send is under way                                                        | Wait, up to 60 s past the limit |
| 60 s have passed                                                           | Give up (section 7)             |
| The agent takes a message, its prompt was read, and it asks nothing        | Send                            |
| Anything else                                                              | Wait                            |

"Takes a message" means the pane has a transcript cursor or, for a Codex with no session yet, that it can take a
`starting` message. A refusal with `input_not_ready`, `input_busy` or `session_changed` is tried again at the next read.

### 4.1 The first message

```text
> <each line of the quote>

<question>

(Side question about the quoted part of your answer. Answer it here. Don't change files or continue earlier work.)
```

The bubble shows only the question. Source: `threads.rs` › `first_message`, `shown_question`.

### 4.2 Finding where the thread begins

A fork contains the parent's messages. Until the thread's first message is found, the panel shows none of the entries.
Source: `threads.rs` › `Cut::find`; `thread_chat.rs` › `cut_thread`.

| Known                                | The thread starts at                                                                                                          |
| ------------------------------------ | ----------------------------------------------------------------------------------------------------------------------------- |
| `first_id`                           | That message. If the page read doesn't hold it, every entry of the page is the thread's                                       |
| Parent ids, at least one in the page | The first user message after the last of them that has the note, or the quote followed by the question's first 200 characters |
| No parent id in the page             | The newest user message with the quote followed by the question                                                               |
| Mode `answer`                        | The first user message that has the question, or, 10 s after it went, the first user message                                  |

Texts are compared with white space evened out. Nothing is looked for before the question may have gone, nor while the
pane still reports the parent's session. Once found, the message's id is saved as `first_id`, the session as `session`, and
the thread has started. Earlier entries are dropped and can't be loaded.

### 4.2 The fork is refused

The context never gets smaller without the user picking it. No tab is opened and no agent is started. The panel returns
to the question's box with the question kept, shows the choice of section 3.3 again, and the chip says "Not sent".

| Answer              | Picked             | Panel says                                                                                 | Button        |
| ------------------- | ------------------ | ------------------------------------------------------------------------------------------ | ------------- |
| `session_not_found` | Whole conversation | "The whole conversation can't be used right now. Try again, or ask with only this answer." | **Try again** |
| `unsupported`       | Nothing            | "This server can't use the whole conversation. Pick Only this answer to go on."            | **Send**      |

- After `session_not_found`, sending again tries the fork again. That is enough when the server's list of sessions,
  cached for 10 s, was only out of date.
- After `unsupported`, **Whole conversation** is dimmed and can't be picked, and nothing is sent until the user picks
  **Only this answer**.

Source: `workspace/threads.rs` › `no_fork`, `fork_thread`; `thread_view.rs` › `picked`, `set_no_fork`.

## 5. Only this answer

Source: `workspace/threads.rs` › `start_answer_thread`, `start_answer_agent`.

1. If the server can't start this kind of agent: "This server can't start a new agent for this conversation." If the
   parent's tab is gone: "This conversation's tab is gone."
2. The app makes a tab in the parent's workspace, in the parent's folder where `caps.tabCwd` allows. If the folder is
   refused, it tries once more without one.
3. On a backend that keeps the selection itself, the app selects the user's pane again, unless the user picked another
   meanwhile.
4. It looks for the new pane in up to 10 snapshots, 300 ms apart. If it doesn't show: "Not started: the new tab did not
   show".
5. It starts the agent with the first message as its prompt. No answer, `starting` and `start_unknown` count as started.
   Any other error is shown with **Open terminal**.
6. The question has 60 s to show in the conversation (section 7).

The first message is the one in 4.1, with this in front:

```text
An answer from another conversation:

<the whole answer, without its "Corrected message" line>
```

The answer is cut at a character boundary, and ends in `[…]`, so that the whole message fits in 16 KB. This agent is never
read-only.

## 6. States

### 6.1 The panel

```mermaid
stateDiagram-v2
    [*] --> Asking: new thread
    Asking --> Starting: Send
    Starting --> Running: first message found
    Starting --> Asking: failed
    Asking --> Running: a question that may have gone shows after all
    Running --> Ended: agent gone, or End thread
    Ended --> Continuing: Continue
    Continuing --> Running: opened
    Continuing --> Ended: failed
    [*] --> Running: open a running thread
    [*] --> Ended: open an ended thread
```

| Stage        | Shows                                                                         | Focus goes to      |
| ------------ | ----------------------------------------------------------------------------- | ------------------ |
| `Asking`     | Context choice (not on a retry with the same agent), box, reason of a failure | The question's box |
| `Starting`   | Pending question, "Starting…"                                                 | The panel          |
| `Running`    | The conversation and a **Reply in thread** box                                | The reply box      |
| `Ended`      | The conversation, "This thread's agent has ended.", **Continue**              | The panel          |
| `Continuing` | The same, with "Continuing…"                                                  | The panel          |

Source: `thread_view.rs` › `Stage`, `focus_handle`, `render`.

### 6.2 The chip

The first row that matches wins (`workspace/threads.rs` › `thread_marks`; `thread_marks.rs` › `chip_text`, `color`).

| Condition                                            | Chip                                       | Colour |
| ---------------------------------------------------- | ------------------------------------------ | ------ |
| Never sent                                           | no chip                                    | -      |
| First question may have gone                         | Check the terminal                         | Danger |
| First question failed                                | Not sent                                   | Danger |
| Starting, and the agent asks something               | Needs your answer                          | Danger |
| Starting or continuing                               | Starting…                                  | Warn   |
| No pane                                              | `N replies · ended`                        | Muted  |
| Status `blocked`, or a working Codex with a question | Needs your answer                          | Danger |
| Status `working`                                     | Working…                                   | Warn   |
| Anything else                                        | `N replies · 3 min ago`, or "No reply yet" | Accent |

**Replies** counts the questions answered, not the agent's messages. A question is answered once an assistant message with
text follows it (`threads.rs` › `replies`).

**The dot** marks a reply later than the last one the panel showed. It shows only when the thread is idle or ended. A
thread with no known `seen_at` (saved by an older build) gets no dot until it is opened.

**Where the chip goes** (`Anchor::place`): the anchor's block if its hash still matches, else the first block of the same
answer with that hash, else the end of the answer.

## 7. When the first question does not go

The panel returns to `Asking` with the question still in its box, and the chip says so even with the panel closed.

| Case                | When                                                                                                                   | Panel says                                                                                | Button          | Send key works? |
| ------------------- | ---------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------- | --------------- | --------------- |
| Failed              | 60 s with nothing sent, or a refusal                                                                                   | "The agent didn't start.", or the refusal's reason                                        | **Try again**   | Yes             |
| Waiting on the user | 60 s, and the agent asks something only its terminal shows                                                             | "Not sent: the agent asks something only its terminal shows. Answer it there first."      | **Try again**   | Yes             |
| Unsure              | Sent but not seen within 60 s; the send never answered; a 5xx answer; `delivered_not_submitted`; `paste_not_confirmed` | "The question doesn't show in the conversation.", or the reason                           | **Send again**  | No              |
| Stuck               | A forked Codex whose last refusal was `input_not_ready` or `session_changed`, after 60 s                               | "Not sent: this Codex doesn't take the question. Start again ends it and asks a new one." | **Start again** | No              |

- **Try again** and **Send again** use the agent already there, if any. The context can't be changed then.
- **Open terminal** is offered when the terminal may say more and the thread has a pane.
- **Unsure:** the pane is read for 10 more minutes, even with the panel closed. If the question shows, the thread starts by
  itself. If the box holds another text by then, that text moves to the reply box.
- **Start again** closes the old agent's tab, then asks a new agent, with either context. If the old tab can't be closed
  safely, it stays as a normal tab and the foot of the window says "The agent that didn't take the question still runs, in
  a tab of its own: …".

Source: `thread_chat.rs` › `step`, `thread_step`, `stuck`, `unsure`; `thread_view.rs` › `ask`; `workspace/threads.rs` ›
`start_again`.

## 8. The panel

### 8.1 Header

- "Thread", the ⋯ menu (once running or replied) and ✕.
- The quote, at most 3 lines.
- **Show in chat**.
- **Started read-only** or **Can edit files**, once running or started.
- "This thread knows only this answer", in mode `answer`.

**Started read-only** means that the thread's agent is the read-only fork this app started, and nothing in the app has let
it edit since. It is not a live check of the agent's mode. It turns into **Can edit files** when:

- the user picks any option but a refusal on a permission card or plan approval, or on the same question read off the
  screen;
- the agent leaves its pane;
- the thread ends or is continued;
- the app restarts, since the flag is not saved.

Source: `threads.rs` › `Thread::read_only`; `chat_view/prompt.rs` › `lets_edit`; `chat_view/screen.rs` › `screen_lets_edit`.

### 8.2 Actions

| Action                    | Offered when | What it does                                                                                                    |
| ------------------------- | ------------ | --------------------------------------------------------------------------------------------------------------- |
| **Show in chat**          | Always       | Scrolls the main Chat to the block and lights it for 2 s. Reads up to 20 earlier pages to find it               |
| **Copy to main chat**     | Replied      | Adds the last reply, as a markdown quote, after the text in the main box, with the cursor under it. Never sends |
| **Open terminal**         | Running      | Shows the terminal in the panel, or the thread's own tab (section 2)                                            |
| **Back to chat**          | In terminal  | Shows the conversation again                                                                                    |
| **End thread**            | Running      | Closes the thread's tab (section 10)                                                                            |
| **Continue**              | Ended        | Opens the thread's session again (section 10)                                                                   |
| ✕, or Esc in an empty box | Always       | Closes the panel; the agent goes on; the main box takes the keys                                                |

Refusals:

- Show in chat: "The Chat shows another conversation now.", "That answer is no longer in this conversation.", "Could not
  read the earlier messages."
- Copy: "This thread's last reply is not read yet.", "Not copied: this tab shows no Chat now.", "Not copied: the main Chat
  has no agent conversation now.", "Not copied: the main Chat asks you something. Answer that first."

The copied reply leaves out its "Corrected message" line. Copying is refused where the main box would run commands,
because a quote's `>` would redirect to a file.

### 8.3 Conversation

- It works as the main Chat, without the header, model chip and agents list.
- A question from the agent takes the place of the reply box, as a card.
- If the server sends no card that can be answered, the app reads the last 120 lines of the pane's text and shows a
  numbered menu found there as a card. A click reads the screen again first. It sends arrows, waits up to 3 s for the option
  to be highlighted (a read every 120 ms), then sends the key that takes it. If the screen changed, nothing more is sent
  and the card says so.
- An option that needs typed text, and Codex's update option, open the terminal instead.
- If no menu can be read: "<Agent> asks something only its terminal shows.", with **Open terminal**.
- After **Continue**, a Codex has no readable session until its next message. The panel keeps the earlier conversation, or
  says "Codex shows this thread again after your next message."

Source: `thread_chat.rs` › `reads_screen`, `terminal_line`, `continued_anew`; `screen.rs` › `press`, `screen_choose`.

### 8.4 Place and size

| Rule                    | Value                                                                                |
| ----------------------- | ------------------------------------------------------------------------------------ |
| Default / minimum width | 440 / 320 px at 100% zoom                                                            |
| Maximum width           | The smaller of 80% of the room and the room less 360 px                              |
| Room                    | The window less the sidebar and the 40 px rail                                       |
| Room under 680 px       | The panel takes the Chat's place, with **Back**. Show in chat and Copy then close it |
| Resize                  | Drag the left edge; double-click for the default. Saved as `thread_panel_width`      |

- One panel shows at a time. Opening a thread closes Files and Git.
- The panel shows only while the parent's pane is the one on screen. It comes back when the user returns to that pane.

Source: `panel_resize.rs`; `workspace/side_panel.rs`; `workspace/threads.rs` › `open_thread`, `thread_panel`.

### 8.5 The threads list

A button in the Chat's header shows the number of threads. It is absent when there are none.

- It lists every thread of the session on screen, newest first, and the **running** threads of an earlier session of the
  same pane (after `/clear`).
- Each row has the quote, the state and the time of the last reply. Running ones have **End**. A click opens the thread.
- The button shows an alert if a thread needs the user (asking, failed or unsure), otherwise a spinner if one works, and a
  dot for new replies.

Source: `chat_view/thread_list.rs` › `listed`, `counts`, `threads_tip`.

## 9. Tabs and the Agents list

Each running thread has a real tab on the server. The app hides it from the tab bar, tab counts and Ctrl+Tab only when
**all** of these hold (`threads.rs` › `hidden_tabs`, `Known::thread_of`):

1. The tab has exactly one pane, the thread's.
2. That pane surely runs the thread's agent: it is fresh, or the agent's name matches and the session read there is the
   thread's. Past 60 s, a thread not started yet needs only the name.
3. A pane in the **same workspace** runs an agent with the parent's session.
4. The tab is not on screen, and was not just asked for (**Open terminal** keeps it for 10 s).

In every other case the tab shows, so no agent runs unseen.

- **Name:** `Thread:` and up to 28 characters of the quote, 64 bytes in all, on one line, with `/`, `;` and control
  characters as spaces. A fork's tab is renamed once listed, where `caps.renameTab` is set.
- **Agents list:** a hidden thread is listed with the prefix "Thread: ". A click goes to the parent's tab and opens the panel.
- **Switching to Chat** on a thread's visible tab goes to the parent's tab with the panel open, if conditions 1 to 3 hold.
- Other devices and the PWA see a normal tab.

## 10. Ending and continuing

### 10.1 End thread

The tab is closed only after new checks against the server (`workspace/threads.rs` › `close_thread_pane`, `sure_tab`;
`threads.rs` › `tab_to_close`):

| Found                              | Result                                                                                 |
| ---------------------------------- | -------------------------------------------------------------------------------------- |
| The pane is gone                   | The thread is ended                                                                    |
| Another agent, or none, runs there | Not closed: "its agent no longer runs in its tab."                                     |
| Another session runs there         | Not closed: "its tab shows another conversation now."                                  |
| The tab is the workspace's last    | Not closed: "its tab is the last one of its workspace. Close the workspace to end it." |
| The tab has other panes            | Only the thread's pane is closed                                                       |
| Otherwise                          | The tab is closed                                                                      |

A started thread stays, with its chip and **Continue**. One that never started is forgotten. A failure is shown in the
panel, or at the foot of the window if the panel is not on screen.

### 10.2 The agent leaves by itself

The thread ends when a snapshot has shown no agent in its pane for 10 s, or no pane for 3 s, and it is not fresh. It also
ends when its pane is read with another session. Source: `note_agents`, `note_session`.

An ended thread's conversation is read from the agent's history. Only the newest part is shown, with no "Show earlier
messages".

### 10.3 Continue

The app calls `agent/resume` without `fork`, for the thread's own session. If that session already runs somewhere (409
`session_live`), the thread takes that pane. The thread is then marked **Can edit files**. A failure says "Not
continued: …".

### 10.4 Closing the parent

- **Closing the parent's tab or pane** lists its running threads that would be left ("End its thread too:"), each ticked.
  Ticked ones end after the parent has closed. One left unticked goes on and shows as a normal tab.
- **When the tab and its ticked threads are all the workspace has,** the dialog says that the workspace closes too, and it
  closes in one step. The app checks again first. If the tabs changed, or a thread's tab fails the checks in 10.1, nothing
  is closed and the reason is shown.
- **Closing a workspace** closes its threads' tabs too, and the dialog counts them.

Source: `ask_about_threads`, `closes_workspace`, `close_whole`, `close_but_group`.

## 11. Data

### 11.1 The file

`threads.json`, beside `settings.json`:

| OS      | Folder                                                       |
| ------- | ------------------------------------------------------------ |
| Linux   | `$XDG_CONFIG_HOME/termote-gpui`, or `~/.config/termote-gpui` |
| macOS   | `~/Library/Application Support/Termote GPUI`                 |
| Windows | `%APPDATA%\Termote GPUI`                                     |

```json
{
  "version": 1,
  "servers": {
    "<server id>": [
      {
        "id": "1766640000-4242-1",
        "agent": "claude",
        "parent_session": "…",
        "parent_pane": "…",
        "anchor": { "entry": "…", "block": 2, "hash": 1234567890, "quote": "…" },
        "mode": "fork",
        "session": "…",
        "pane": "",
        "first_id": "…",
        "replies": 2,
        "last_reply_at": 1766640300,
        "seen_at": 1766640300,
        "created_at": 1766640000
      }
    ]
  }
}
```

| Field          | Meaning                                                                                  |
| -------------- | ---------------------------------------------------------------------------------------- |
| `id`           | `<Unix seconds>-<app process id>-<counter>`                                              |
| `parent_pane`  | Updated when the parent's session is seen in another pane                                |
| `anchor.entry` | The answer's message id                                                                  |
| `anchor.block` | The block's number, from 0, over the whole answer. A nested list item has its own number |
| `anchor.hash`  | 64-bit FNV-1a of the block's plain text, white space evened out                          |
| `pane`         | Empty once ended                                                                         |
| `seen_at`      | Time of the last reply the panel showed; 1: shown with no reply yet; 0: not known        |
| times          | Unix seconds                                                                             |

### 11.2 Rules

- Only started threads are saved. Questions and answers never are; the quote is.
- At most 300 threads per server. The oldest ended ones go first, then the oldest running ones.
- Writes happen off the UI thread, through a temporary file and a rename. On Unix the file's mode is 0600. A save still
  waiting is written at quit.
- The file is read again before each write and merged by `id`. A thread only the file has is kept. For one in both, the
  file's copy wins unless this app changed the thread since its last write.
- A file that is broken, of another version, or partly unreadable is first copied to `threads.broken-<time>.json`. If it
  can't be read or copied, it is left alone and nothing is saved in that run of the app.

Source: `threads.rs` › `store`, `bound`; `settings.rs` › `config_dir`.

## 12. Server API used

| Call                                                                | Used for                                              |
| ------------------------------------------------------------------- | ----------------------------------------------------- |
| `POST /api/mux/panes/{id}/agent/resume`                             | Fork, Continue                                        |
| `GET /api/mux/panes/{id}/agent/transcript`                          | Parent's ids, the conversation, checks before closing |
| `GET /api/mux/panes/{id}/agent/prompt`                              | The agent's questions                                 |
| `POST /api/mux/panes/{id}/agent/message`                            | First question of a fork, replies                     |
| `POST /api/mux/panes/{id}/agent/start`                              | The agent of "Only this answer"                       |
| `GET /api/mux/panes/{id}/agent/history/{session}/transcript?agent=` | An ended thread's conversation                        |
| `POST /api/mux/tabs`, `PATCH` and `DELETE /api/mux/tabs/{id}`       | Make, rename and close tabs                           |

`agent/resume`, the route added to for threads (`server/agent_resume.go` › `handleResume`):

```json
{ "agent": "claude", "session": "<id>", "where": "tab", "fork": true, "readOnly": true }
```

Success: `200 {"ok": true, "tabId": "…", "paneId": "…"}`. `{id}` is the parent's pane.

| Status | Code                              | When                                                                                              |
| ------ | --------------------------------- | ------------------------------------------------------------------------------------------------- |
| 400    | `invalid_request`                 | Bad agent, session or `where`; `readOnly` without `fork`, without `where: "tab"`, or for OpenCode |
| 403    | `view_only`                       | The device may only view                                                                          |
| 404    | `session_not_found`               | The session is not in the history of the pane's folder                                            |
| 409    | `session_live`                    | No `fork`, and the session runs already; the body has its `tabId` and `paneId`                    |
| 409    | `too_many_tabs`                   | The server's tab limit                                                                            |
| 409    | `shell_busy`, `unsupported_shell` | The new tab's shell is not ready, or not one the server can type into                             |
| 501    | `unsupported`                     | The backend can't resume (psmux)                                                                  |
| 502    | `agent_unavailable`               | OpenCode's service failed                                                                         |

`caps.resumeReadOnly` says that the server knows `readOnly`. An older server ignores the field and starts a fork that may
edit, so the app sends it only with that cap.

Security rules for this route: [agents.md](../../docs/security-invariants/agents.md), "Agent session history and resume".

## 13. Reads and timings

| What                                            | Value                                                |
| ----------------------------------------------- | ---------------------------------------------------- |
| Transcript of a thread being read               | Every 1.5 s; up to 12 s after failures               |
| Its agent's prompt                              | Every 1 s while it works, asks or is fresh; else 4 s |
| First question given up                         | 60 s                                                 |
| Question that may have gone is looked for       | 10 min                                               |
| Closed thread's working Codex asked if it waits | Every 15 s, at the pace of the snapshots             |
| Last read after an agent stops                  | 1.5 s after                                          |

A thread is read regularly only while its panel is on screen, its first question is on its way, or that question may have
gone. Otherwise its state comes from the snapshots, plus one read when its panel closes and one when its agent stops,
tried again until it works.

## 14. Known limits

- No threads on the user's own messages, on tool output, or inside a thread. No images in the first question, and no choice
  of another agent or model.
- A thread left alone is never ended automatically.
- "Read-only" limits how the agent starts. The user's own shell alias for `claude` or `codex` can undo it, and an agent in
  mode `answer` or OpenCode never has it.
- Threads are kept on this computer only.
- **psmux:** no thread can start, so the buttons don't show.
- A conversation that has just begun can be refused with `session_not_found`: the server caches its list of sessions for
  10 s. **Try again** then works.
- **No answer to a fork:** the tab may have opened. **Try again** then makes a second one, and the first stays as a normal tab.
- Two copies of the app that write at the same instant can lose one change.

## 15. Differences from the design

Found while writing this, by comparing [chat-threads.md](chat-threads.md) with the code:

1. It covers closing tabs on psmux in detail, but does not say that threads can't start there.
2. It gives a moved folder as the cause of `session_not_found`. The server's 10 s cache is another.

## 16. Tests

| Area                                                                                          | Where                                        |
| --------------------------------------------------------------------------------------------- | -------------------------------------------- |
| Anchors, quote, first message, cut, replies, tab names, hidden tabs, safe close, limit of 300 | `threads.rs`                                 |
| The file: save, merge of two copies, broken file, `read_only` not saved                       | `threads.rs` › `store`                       |
| What is picked after a refused fork                                                           | `thread_view.rs`                             |
| First question: wait, send once, give up, unsure, stuck; last reply                           | `chat_view/thread_chat.rs`                   |
| Chip text, dot, place of the selection's button                                               | `chat_view/thread_marks.rs`                  |
| The list: what it holds, counts, texts                                                        | `chat_view/thread_list.rs`                   |
| Which answers let the agent edit                                                              | `chat_view/prompt.rs`, `chat_view/screen.rs` |
| Where threads can start, which refusals ask the user, read retries, kept selection, drafts    | `workspace/threads.rs`                       |

No automated test covers a whole thread from the button to **Continue**.

### Acceptance checks

1. Click a block's button, then Esc: no request is made and no thread is kept.
2. Send a first question: the parent's transcript gets nothing new, and the panel's first message is the question alone.
3. Close the panel while the agent works: the chip goes from "Working…" to "1 reply · …" with a dot. Opening it clears the dot.
4. Restart the app: the chip is back, and a click shows the same conversation with **Can edit files**.
5. End the thread: the chip says "ended". **Continue** opens the same session.
6. Close the parent's tab with the thread unticked: the thread's tab shows in the tab bar.
7. Ask a read-only fork to edit a file: it asks first. Approving turns the label into **Can edit files**.
8. Sign in as a view-only device: no buttons, no chips.
9. On psmux, no button shows over a block or beside a selection; a saved thread's chip still does.
10. Fork refused with `session_not_found`: no new tab, the question is still in the box, both choices show. Send again
    without changing the choice: the fork is tried again.
11. Then pick **Only this answer** and send: the thread starts, and its header says "This thread knows only this answer".
12. Fork refused with `unsupported`: nothing is picked, **Whole conversation** can't be, and nothing is sent until **Only
    this answer** is picked.

## 17. Open questions

For rs_version_maintainer:

1. Should a closed thread's idle agent be ended after some time? The design recommends no.

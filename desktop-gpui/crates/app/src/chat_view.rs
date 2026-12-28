//! The Chat view of an agent pane, as the PWA draws it (chat-view.tsx,
//! chat-transcript-list.tsx, chat-message.tsx, chat-tool-run.tsx,
//! chat-composer.tsx): the agent's conversation read from the server's
//! transcript every 1.5 s, the agent's activity, and a composer that sends
//! to the agent. Every write carries the cursor of the latest read, which
//! ties it to the session the user saw.

mod attach;
mod card;
mod command_card;
mod corrected;
mod doc;
mod drafts;
mod images;
mod link_button;
mod model;
mod orchestra;
mod prompt;
mod question;
mod reply_parts;
mod rows;
mod screen;
mod scroll;
mod send_notice;
mod shell_chat;
mod slash;
mod slash_screen;
mod thread_chat;
mod thread_list;
mod thread_marks;
mod update;
pub use drafts::Drafts;
pub use screen::is_update_choice;
pub use thread_chat::FirstFailed;
pub use thread_marks::{Mark, Marks, ThreadState};
pub use update::UpdateNote;
use rows::{ListHandle, Plan, Rows, What};
use update::no_conversation_note;

use crate::markdown;
use crate::selectable_text::{ChatSelection, CopySelection, SelectAllText, SelectableText};
use crate::text_area::{TextArea, TextAreaEvent};
use crate::theme::{RADIUS_CONTROL, Theme};
use crate::ui::{Kind, agent_logo, button, icon, parse_time, status_badge, tip_text, u};
use gpui::{
    AnyElement, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight, ScrollHandle, SharedString, Task,
    Window, anchored, deferred, div, prelude::*, px, relative,
};
use std::collections::HashSet;
use std::rc::Rc;
use std::time::{Duration, Instant};
use termote_client::types::{AgentPrompt, Entry, Part, Prompt};
use termote_client::{ApiError, Client};

/// The PWA's limit on a message: 16 KB of UTF-8.
const TEXT_LIMIT: usize = 16 * 1024;

/// Where a message that did not go is put back.
enum Restore {
    Composer,
    /// Nowhere: only why (a command sent beside the draft, as /model).
    Nothing,
    /// The "New agent" dialog, with the task as typed.
    NewAgent(String),
}

pub enum ChatEvent {
    /// The device was signed out.
    Unauthorized,
    /// Show the pane's terminal (a dialog to answer there).
    ShowTerminal,
    /// Show another pane of this server (a job's, from the orchestrator list).
    OpenPane { pane: String },
    /// Pick option `i` (0-based) of the menu on the pane's terminal screen.
    ScreenChoose(usize),
    /// Pick row `i` of Claude Code's model picker with "s": that model for
    /// this session only, the saved default left alone.
    ScreenChooseSessionOnly(usize),
    /// Leave the menu on the pane's terminal screen (Esc).
    ScreenCancel,
    /// A key button of the slash card (chat_view/slash_screen.rs): `key`
    /// to the pane's terminal while it still shows the view titled `title`
    /// (any screen, for a live copy).
    ScreenKey { key: &'static str, check: termote_term::ScreenCheck },
    /// ← or → on the model picker card's effort line (chat_view/screen.rs):
    /// `key` to the pane's terminal while it still shows that picker.
    PickerKey { key: &'static str, check: termote_term::ScreenCheck },
    /// A row of the view on the pane's terminal screen: the pointer to it,
    /// then Enter.
    ScreenRow(termote_term::RowTarget),
    /// Reply in thread on a block without one (chat_view/thread_marks.rs).
    NewThread { agent: String, session: String, anchor: crate::threads::Anchor, answer: String },
    /// A block's thread, its chip, or its row in the header's list.
    OpenThread(String),
    /// End, on a row of that list.
    EndThread(String),
    /// A thread's Chat (chat_view/thread_chat.rs): its first message shows,
    /// in the thread's own session; or it did not go.
    ThreadStarted { session: String, first_id: String },
    FirstFailed(FirstFailed),
    /// A card answered in a thread may let its agent edit.
    ThreadMayEdit,
    /// A thread's entries or state were read anew.
    ThreadRead,
    /// Esc in a thread's empty box.
    CloseThread,
}

/// The agents the Chat reads, with their names (chat-agents.ts).
pub fn agent_label(agent: &str) -> Option<&'static str> {
    match agent {
        "claude" => Some("Claude Code"),
        "codex" => Some("Codex"),
        "opencode" => Some("OpenCode"),
        _ => None,
    }
}

/// A status in words, for the header's tooltip.
pub(crate) fn state_word(status: &str) -> &'static str {
    match status {
        "working" => "working",
        "blocked" => "needs your answer",
        "done" => "done",
        "error" => "error",
        _ => "idle",
    }
}

/// What the header's identity shows the pane running.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Phase {
    /// No agent: the box runs commands.
    Shell,
    /// The agent updates itself (it has left the pane meanwhile).
    Updating,
    /// This app starts the agent; the snapshot does not name it yet.
    Starting,
    /// The agent runs, with its status.
    Runs,
}

/// The agent the header names (its kind: claude, codex...) and its phase.
/// transcript: the agent the transcript names, which no_session (the
/// transcript reads none, 404) makes stale; pane: the snapshot's; update:
/// the agent away updating; starting: the kind this app starts in the pane.
/// An update comes first (the agent has left the pane), then a session's
/// agent, the snapshot's, the one starting; else the shell.
pub(crate) fn header_agent<'a>(
    transcript: &'a str,
    no_session: bool,
    pane: &'a str,
    update: Option<&'a str>,
    starting: Option<&'a str>,
) -> (&'a str, Phase) {
    if let Some(a) = update {
        (a, Phase::Updating)
    } else if !no_session && !transcript.is_empty() {
        (transcript, Phase::Runs)
    } else if !pane.is_empty() {
        (pane, Phase::Runs)
    } else if let Some(k) = starting.filter(|k| !k.is_empty()) {
        (k, Phase::Starting)
    } else {
        ("", Phase::Shell)
    }
}

/// The tooltip of the header's agent icon: "Claude Code · working".
pub(crate) fn identity_tip(label: &str, status: &str, phase: Phase) -> String {
    match phase {
        Phase::Shell => "Shell · commands run in this pane".into(),
        Phase::Updating => format!("{label} · updating"),
        Phase::Starting => format!("{label} · starting"),
        Phase::Runs => format!("{label} · {}", state_word(status)),
    }
}

/// An item of the Chat's header line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum HeaderItem {
    Identity,
    Separator,
    Subagents,
    Threads,
    Reconnecting,
    Spacer,
    NewJob,
}

/// The header's items, left to right, each only while it shows.
pub(crate) fn header_items(subagents: bool, threads: bool, reconnecting: bool, new_job: bool) -> Vec<HeaderItem> {
    use HeaderItem::*;
    [
        (Identity, true),
        (Separator, subagents || threads),
        (Subagents, subagents),
        (Threads, threads),
        (Reconnecting, reconnecting),
        (Spacer, true),
        (NewJob, new_job),
    ]
    .into_iter()
    .filter_map(|(item, shown)| shown.then_some(item))
    .collect()
}

/// A list that hangs under its icon in the header: 4 px under the header,
/// at the icon's left edge, kept 8 px inside the window. Layout places it.
/// The 8 px are padding the list carries to its right and below: gpui's
/// snap margin applies only once a list runs past the window's edge, so a
/// list ending 4 px from it would stay there.
fn under_icon(button: AnyElement, list: Option<AnyElement>) -> AnyElement {
    div()
        .relative()
        .flex_none()
        .child(button)
        .children(list.map(|list| {
            div()
                .absolute()
                .top_full()
                .left_0()
                .child(deferred(anchored().snap_to_window().child(div().pt(u(9.)).pr(px(8.)).pb(px(8.)).child(list))).with_priority(1))
        }))
        .into_any_element()
}

/// Whether a pane offers the Chat (app-views.ts chatAvailable): an agent
/// whose conversation the Chat reads, or no agent and a shell the Chat runs
/// commands in (shellChatOffered, canStartAgent's isShell): the server reads
/// the pane's text and the device may type. A pane that ran a command from
/// the Chat keeps it while that command's program runs. Err says why not,
/// for the rail's tooltip.
pub fn chat_offer(
    agent_chat: bool,
    pane_text: bool,
    can_write: bool,
    agent: Option<&str>,
    process: &str,
    ran_commands: bool,
) -> Result<(), &'static str> {
    if let Some(a) = agent {
        return if agent_chat && agent_label(&a.to_ascii_lowercase()).is_some() {
            Ok(())
        } else {
            Err("The Chat can't read this pane's program")
        };
    }
    if !shell_chat::is_shell(process) && !ran_commands {
        return Err("The Chat runs commands in a shell; this pane runs another program");
    }
    if !pane_text {
        return Err("This server can't read this pane's text");
    }
    if !can_write {
        return Err("This device is view-only");
    }
    Ok(())
}

/// Whether commands were sent to this pane from its Chat (and are kept).
pub fn ran_commands(pane: &str) -> bool {
    shell_chat::has_runs(pane)
}

/// Text from the agent shown on one line: controls and invisible marks as
/// ⟨U+XXXX⟩ (utils/unsafe-chars.ts visibleUnsafe), a line break as ↵.
pub fn visible_unsafe(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.replace("\r\n", "\n").chars() {
        let u = c as u32;
        let shown = matches!(u, 0x00..=0x08 | 0x0b..=0x1f | 0x7f..=0x9f | 0xad | 0x61c | 0x115f | 0x1160 | 0x180e
            | 0x200b | 0x200e | 0x200f | 0x2028..=0x202e | 0x2060..=0x2064 | 0x2066..=0x2069 | 0x3164 | 0xfeff | 0xffa0
            | 0xfff9..=0xfffb | 0xe0000..=0xe007f);
        if c == '\n' {
            out.push('↵');
        } else if shown {
            out.push_str(&format!("⟨U+{u:04X}⟩"));
        } else {
            out.push(c);
        }
    }
    out
}

/// The message the agent proposes in its empty input box: its text, and
/// whether Tab may take it. None while sending or while a dialog is open
/// (use-agent-prompt.ts, chat-composer.tsx). One the agent cut to fit a
/// narrow pane only shows: taking it would send its "…".
fn suggestion_of(p: Option<&AgentPrompt>, sending: bool) -> Option<(String, bool)> {
    let p = p?;
    if sending || p.prompt.is_some() || p.suggestion.trim().is_empty() {
        return None;
    }
    Some((p.suggestion.clone(), !p.suggestion_cut))
}

#[derive(Clone, Copy, PartialEq)]
enum Side {
    User,
    Agent,
    Note,
}

/// Whose an entry is: a user entry holding only tool results is the agent's.
fn side(e: &Entry) -> Side {
    match e.role.as_str() {
        "user" if !e.parts.is_empty() && e.parts.iter().all(|p| p.kind == "tool") => Side::Agent,
        "user" => Side::User,
        "assistant" => Side::Agent,
        _ => Side::Note,
    }
}

/// An agent entry made only of steps (tools, thinking).
fn is_steps(e: &Entry) -> bool {
    side(e) == Side::Agent && !e.parts.is_empty() && e.parts.iter().all(|p| p.kind == "tool" || p.kind == "thinking")
}

#[derive(Clone)]
enum Item {
    Entry(usize),
    Run(usize, usize),
}

/// The entries as single entries and runs of steps (chatItems).
fn items(entries: &[Entry]) -> Vec<Item> {
    let mut out = Vec::new();
    let mut start = 0;
    let flush = |out: &mut Vec<Item>, start: usize, end: usize| {
        let tools = entries[start..end].iter().flat_map(|e| &e.parts).any(|p| p.kind == "tool");
        if tools {
            out.push(Item::Run(start, end));
        } else {
            out.extend((start..end).map(Item::Entry));
        }
    };
    for (i, e) in entries.iter().enumerate() {
        if is_steps(e) {
            continue;
        }
        flush(&mut out, start, i);
        out.push(Item::Entry(i));
        start = i + 1;
    }
    flush(&mut out, start, entries.len());
    out
}

/// The name of the run that starts at an entry.
fn run_key(start: usize, e: &Entry) -> String {
    if e.id.is_empty() { format!("run{start}") } else { e.id.clone() }
}

/// An entry's row (rows::Plan::key), by its id: its place changes when
/// earlier messages load. 0 is no entry's.
fn entry_key(i: usize, e: &Entry) -> u64 {
    if e.id.is_empty() { rows::mix(1, i as u64 + 1) } else { rows::mix_str(2, &e.id) }
}

fn note_text(e: &Entry) -> String {
    if e.role == "summary" {
        return "Context compacted".into();
    }
    e.parts.iter().filter(|p| p.kind == "text").map(|p| p.text.as_str()).collect::<Vec<_>>().join(" ")
}

fn step_kind(p: &Part) -> &'static str {
    let tool = p.tool.as_str();
    if p.detail.as_ref().is_some_and(|d| !d.command.is_empty()) || tool == "Bash" {
        "command"
    } else if matches!(tool, "Edit" | "MultiEdit" | "Write") {
        "edit"
    } else if matches!(tool, "Read" | "ViewImage") {
        "read"
    } else {
        let l = tool.to_ascii_lowercase();
        if ["grep", "glob", "search", "fetch"].iter().any(|k| l.contains(k)) { "search" } else { "other" }
    }
}

/// "2 commands, 1 read" (chat.run.*).
fn summary(parts: &[&Part]) -> String {
    let mut out = Vec::new();
    for (kind, one, many) in [
        ("command", "command", "commands"),
        ("edit", "edit", "edits"),
        ("read", "read", "reads"),
        ("search", "search", "searches"),
        ("other", "other step", "other steps"),
    ] {
        let n = parts.iter().filter(|p| step_kind(p) == kind).count();
        if n > 0 {
            out.push(format!("{n} {}", if n == 1 { one } else { many }));
        }
    }
    out.join(", ")
}

/// A step in a few words (stepLine).
fn step_line(p: &Part) -> String {
    if let Some(d) = p.detail.as_ref() {
        if !d.description.is_empty() {
            return d.description.clone();
        }
        if !d.command.is_empty() {
            return format!("Ran {}", d.command.lines().next().unwrap_or(""));
        }
    }
    [if p.orphan { "Result" } else { p.tool.as_str() }, p.input.lines().next().unwrap_or("")]
        .iter()
        .filter(|s| !s.is_empty())
        .cloned()
        .collect::<Vec<_>>()
        .join(" ")
}

/// "5s", "1m 14s", "1h 2m".
/// The running line's label and its "·" parts: from the agent's activity
/// (its elapsed time counted on from when it was read, `read_ago`), else
/// "<agent> is working…" and how long the turn has worked (`working_for`).
fn running_parts(agent: &str, a: Option<&termote_client::types::Activity>, read_ago: Duration, working_for: Option<Duration>) -> (String, Vec<String>) {
    let mut parts: Vec<String> = Vec::new();
    // Claude Code 2.1.353 draws no working line under a reply it streams:
    // the server then sends only the reply being written, no line of its own.
    let a = a.filter(|a| !(a.label.is_empty() && a.elapsed == 0 && a.phase.is_empty() && a.detail.is_empty() && a.tokens.is_empty() && a.background.is_empty()));
    let Some(a) = a else {
        if let Some(w) = working_for {
            parts.push(duration(w.as_secs() as i64));
        }
        return (format!("{agent} is working…"), parts);
    };
    let phase = if a.phase == "thinking" { "Thinking".to_string() } else { visible_unsafe(&a.detail) };
    if !phase.is_empty() {
        parts.push(phase);
    }
    parts.push(duration(a.elapsed as i64 + read_ago.as_secs() as i64));
    if !a.tokens.is_empty() {
        parts.push(format!("↓ {} tokens", visible_unsafe(&a.tokens)));
    }
    let label = if a.label.is_empty() { format!("{agent} is working…") } else { format!("{}…", visible_unsafe(&a.label)) };
    (label, parts)
}

fn duration(secs: i64) -> String {
    let s = secs.max(0);
    if s < 60 {
        format!("{s}s")
    } else if s < 3600 {
        format!("{}m {}s", s / 60, s % 60)
    } else {
        format!("{}h {}m", s / 3600, (s % 3600) / 60)
    }
}

pub struct ChatView {
    client: Client,
    pane: String,
    entries: Vec<Entry>,
    cursor: String,
    before: String,
    status: String,
    agent: String,
    /// The pane runs no agent session the server can read.
    no_session: bool,
    /// The pane's agent and its status as the snapshot has them: what the
    /// Chat goes by while the agent has no session yet (it may ask a
    /// question before its first message, which the server cannot read).
    pane_agent: (String, String),
    /// Until when the Chat's reads stay quick while the pane has no session
    /// yet (FRESH): from each start, and again from a first message sent to
    /// a Codex that has none.
    fresh_until: Instant,
    error: Option<String>,
    prompt: Option<AgentPrompt>,
    prompt_at: Instant,
    composer: Entity<TextArea>,
    sending: bool,
    /// Messages sent but not in the transcript yet.
    pending: Vec<Pending>,
    /// Why the last message did not go, until the next send or a click.
    notice: Option<send_notice::SendNotice>,
    /// Counts the messages sent: a late answer or the wait's end knows
    /// whether a newer message went since.
    sends: u64,
    /// A message starting with ! waits for a second Send.
    confirm_shell: bool,
    stopping_until: Option<Instant>,
    /// When the transcript last turned to working: the running line's clock
    /// when the agent's own working line isn't read from its screen.
    working_since: Option<Instant>,
    /// When the user last answered or cancelled a question here (a card or
    /// the screen's menu): the terminal does not take the Chat's place
    /// while the agent's status still says it asks (terminal_takeover).
    answered_at: Option<Instant>,
    open_runs: HashSet<String>,
    open_steps: HashSet<String>,
    loading_older: bool,
    scroll: ListHandle,
    /// The list follows its newest message; only the reader changes it
    /// (chat_view/scroll.rs).
    stick: bool,
    list_scroll: scroll::ListScroll,
    generation: u64,
    focus: FocusHandle,
    mono: SharedString,
    text_size: f32,
    /// The agent being started in this pane (its kind), shown while no
    /// session reads.
    starting: Option<String>,
    width: String,
    enter_sends: bool,
    /// Text selected with the mouse goes to the clipboard on release.
    copy_on_select: bool,
    /// Answers' leading "Corrected message" line shows as a note above them.
    show_corrected: bool,
    /// Where each answer drawn is cut into boxes (reply_parts.rs).
    reply_parts: reply_parts::Cache,
    /// The card of the dialog the agent has open.
    ask: prompt::Ask,
    /// The numbered menu on the pane's terminal screen, while the agent
    /// asks a question the server reads no dialog of (chat_view/screen.rs).
    screen: screen::ScreenMenu,
    /// What a slash command shows in the terminal: its view, a live copy,
    /// its output (chat_view/slash_screen.rs).
    sv: slash_screen::SlashScreen,
    /// The server sends a slash command's output in the transcript
    /// (caps.commandOutput): it is not read off the screen.
    command_output: bool,
    /// The session read, and the agent's update after its own menu
    /// (chat_view/update.rs).
    update: update::Update,
    /// The jobs and subagents working for this pane's agent.
    orch: orchestra::Orchestra,
    /// The images pasted into the composer, for its next message.
    attach: attach::Attachments,
    /// The conversation's images read, by reference (chat_view/images.rs).
    pics: std::cell::RefCell<images::Store<images::Shown>>,
    /// A message's images full window.
    viewer: Option<images::Viewer>,
    /// A file a link names, open read only (chat_view/doc.rs), and the
    /// number of the last one opened.
    doc: Option<doc::DocViewer>,
    doc_seq: u64,
    /// What was typed in the other panes' boxes (chat_view/drafts.rs).
    drafts: Drafts,
    /// Commands run from the Chat of a pane with no agent
    /// (chat_view/shell_chat.rs).
    shell: shell_chat::Shell,
    /// The commands offered while one is typed (chat_view/slash.rs), and
    /// the list this frame shows.
    slash: slash::Slash,
    slash_now: Option<slash::Open>,
    slash_scroll: gpui::UniformListScrollHandle,
    /// The model of the agent's last answer (the overview's), and whether
    /// its menu is open (chat_view/model.rs).
    model: String,
    model_menu: bool,
    /// The menu's highlighted row (↑/↓/Enter), and when an outside press
    /// last closed it (so the chip's own click does not open it again).
    model_active: usize,
    model_closed_at: Option<Instant>,
    /// The menu's "Custom…" field, whether it shows, and why its text was
    /// refused.
    model_custom: Entity<crate::text_input::TextInput>,
    model_custom_on: bool,
    model_custom_err: Option<&'static str>,
    /// A switch picked from the chip, for this session only: the chip shows
    /// its model until the agent reports one (chat_view/model.rs).
    model_switch: Option<model::Switch>,
    /// What Claude Code's picker last said Default is ("Opus 5.5").
    model_default: Option<String>,
    /// The text the reader selected, over the messages' blocks.
    sel: Entity<ChatSelection>,
    /// The message whose copy button was just pressed ("Copied" for a moment).
    copied: Option<(SharedString, Instant)>,
    /// Threads on this Chat's answers (chat_view/thread_marks.rs).
    threads: thread_marks::Threads,
    /// The one thread this Chat shows (chat_view/thread_chat.rs).
    thread: Option<thread_chat::ThreadChat>,
    /// The composer's text box, when it holds more than it shows.
    composer_scroll: ScrollHandle,
    _sub: gpui::Subscription,
    _model_sub: gpui::Subscription,
    _tasks: Vec<Task<()>>,
}

impl EventEmitter<ChatEvent> for ChatView {}

impl Focusable for ChatView {
    fn focus_handle(&self, cx: &gpui::App) -> FocusHandle {
        self.composer.focus_handle(cx)
    }
}

impl ChatView {
    /// drafts: the workspace's; the pane's own comes back in the box.
    pub fn new(client: Client, pane: String, mono: SharedString, drafts: Drafts, cx: &mut Context<Self>) -> Self {
        let mut v = Self::build(client, pane, mono, None, cx);
        v.drafts = drafts;
        v.restore_draft(cx);
        v.start(cx);
        v
    }

    /// A Chat that reads nothing yet.
    fn build(client: Client, pane: String, mono: SharedString, thread: Option<thread_chat::ThreadChat>, cx: &mut Context<Self>) -> Self {
        let model_custom = cx.new(|cx| crate::text_input::TextInput::new(cx, "Model ID or alias, e.g. claude-fable-5-2", false));
        let model_sub = cx.subscribe(&model_custom, |this: &mut Self, _, ev: &crate::text_input::TextInputEvent, cx| match ev {
            crate::text_input::TextInputEvent::Submit => this.submit_custom_model(cx),
            crate::text_input::TextInputEvent::Cancel => {
                this.model_custom_on = false;
                this.model_custom_err = None;
                cx.notify();
            }
            crate::text_input::TextInputEvent::Changed => {
                if this.model_custom_err.take().is_some() {
                    cx.notify();
                }
            }
            _ => {}
        });
        let composer = cx.new(|cx| {
            let mut a = TextArea::new(cx, "Message");
            a.set_accepts_images(true);
            a
        });
        // The composer keeps its caret in view through this handle.
        let composer_scroll = composer.read(cx).scroll_handle();
        let sub = cx.subscribe(&composer, |this: &mut Self, _, ev: &TextAreaEvent, cx| match ev {
            TextAreaEvent::Submit => this.send(cx),
            TextAreaEvent::Changed => {
                this.confirm_shell = false;
                cx.notify();
            }
            TextAreaEvent::Cancel => {
                // Escape closes the innermost: the command list, the model
                // menu, then the orchestrator's.
                if this.slash_dismiss(cx) {
                } else if this.model_menu {
                    this.model_menu = false;
                    cx.notify();
                } else if this.close_thread_list(cx) {
                } else if !this.leave_thread(cx) {
                    this.close_orchestra(cx);
                }
            }
            TextAreaEvent::MenuUp if this.model_menu => this.model_move(false, cx),
            TextAreaEvent::MenuDown if this.model_menu => this.model_move(true, cx),
            TextAreaEvent::MenuPick if this.model_menu => this.model_pick_active(cx),
            TextAreaEvent::MenuUp => this.slash_move(false, cx),
            TextAreaEvent::MenuDown => this.slash_move(true, cx),
            TextAreaEvent::MenuPick => this.slash_pick_active(cx),
            TextAreaEvent::TabEmpty => this.take_suggestion(None, cx),
            TextAreaEvent::PasteImage(image) => this.paste_image(attach::Target::Composer, image.clone(), cx),
            TextAreaEvent::HistoryUp => this.shell_history(true, cx),
            TextAreaEvent::HistoryDown => this.shell_history(false, cx),
        });
        let focus = cx.focus_handle();
        let sel = cx.new(|_| ChatSelection::new(focus.clone()));
        ChatView {
            client,
            pane,
            entries: Vec::new(),
            cursor: String::new(),
            before: String::new(),
            status: String::new(),
            agent: String::new(),
            no_session: false,
            pane_agent: (String::new(), String::new()),
            fresh_until: Instant::now(),
            error: None,
            prompt: None,
            prompt_at: Instant::now(),
            composer,
            sending: false,
            pending: Vec::new(),
            notice: None,
            sends: 0,
            confirm_shell: false,
            stopping_until: None,
            working_since: None,
            answered_at: None,
            open_runs: HashSet::new(),
            open_steps: HashSet::new(),
            loading_older: false,
            scroll: ListHandle::default(),
            stick: true,
            list_scroll: scroll::ListScroll::default(),
            generation: 0,
            focus,
            mono,
            ask: prompt::Ask::default(),
            screen: screen::ScreenMenu::default(),
            sv: slash_screen::SlashScreen::default(),
            command_output: false,
            update: update::Update::default(),
            text_size: 16.,
            starting: None,
            width: "full".into(),
            enter_sends: false,
            copy_on_select: true,
            show_corrected: true,
            reply_parts: reply_parts::Cache::default(),
            orch: orchestra::Orchestra::default(),
            attach: attach::Attachments::default(),
            pics: Default::default(),
            viewer: None,
            doc: None,
            doc_seq: 0,
            drafts: Drafts::default(),
            shell: shell_chat::Shell::default(),
            slash: slash::Slash::default(),
            slash_now: None,
            slash_scroll: gpui::UniformListScrollHandle::new(),
            model: String::new(),
            model_menu: false,
            model_active: 0,
            model_closed_at: None,
            model_custom,
            model_custom_on: false,
            model_custom_err: None,
            model_switch: None,
            model_default: None,
            sel,
            copied: None,
            threads: Default::default(),
            thread,
            composer_scroll,
            _sub: sub,
            _model_sub: model_sub,
            _tasks: Vec::new(),
        }
    }

    pub fn pane(&self) -> &str {
        &self.pane
    }

    /// Shows another pane's conversation.
    pub fn set_pane(&mut self, pane: String, cx: &mut Context<Self>) {
        if pane != self.pane {
            // What was typed stays with its pane: this pane's box, not the
            // next one's agent.
            self.stash_draft(cx);
            self.pane = pane;
            self.restore_draft(cx);
            // Its images are another conversation's.
            self.viewer = None;
            self.doc = None;
            // The last pane's screen menu is not this one's.
            self.screen = screen::ScreenMenu::default();
            self.answered_at = None;
            // Another pane's agent has its own model.
            self.model = String::new();
            self.model_menu = false;
            self.model_custom_on = false;
            self.model_switch = None;
            self.model_default = None;
            self.start(cx);
            // A command still running in this pane is read again.
            self.shell_resume(cx);
        }
    }

    pub fn set_mono(&mut self, mono: SharedString, cx: &mut Context<Self>) {
        if self.mono != mono {
            self.mono = mono;
            cx.notify();
        }
    }

    /// The pane's agent (claude, codex...) and status from the snapshot.
    pub fn set_pane_agent(&mut self, name: String, status: String, cx: &mut Context<Self>) {
        if self.pane_agent != (name.clone(), status.clone()) {
            self.pane_agent = (name, status);
            self.forget_answer();
            self.thread_step(cx);
            cx.notify();
        }
    }

    /// The agent this app is starting in the pane (its kind: claude,
    /// codex...), or None once the start is over: the conversation is read
    /// again at once.
    pub fn set_starting(&mut self, kind: Option<String>, cx: &mut Context<Self>) {
        if self.starting == kind {
            return;
        }
        let was = self.starting.take();
        self.starting = kind;
        if was.is_some() && self.starting.is_none() {
            self.start(cx);
        }
        cx.notify();
    }

    /// The Chat settings: text size (px), column width (narrow, default,
    /// wide or full) and whether Enter sends.
    pub fn set_options(&mut self, text_size: u32, width: &str, enter_sends: bool, cx: &mut Context<Self>) {
        let size = text_size as f32;
        if self.text_size == size && self.width == width && self.enter_sends == enter_sends {
            return;
        }
        self.text_size = size;
        self.width = width.to_string();
        self.enter_sends = enter_sends;
        self.composer.update(cx, |c, _| c.set_enter_sends(enter_sends));
        cx.notify();
    }

    /// Settings' "Copy on select" for the Chat.
    pub fn set_copy_on_select(&mut self, on: bool) {
        self.copy_on_select = on;
    }

    /// Settings' "Show the corrected-message line" for the Chat.
    pub fn set_show_corrected(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.show_corrected != on {
            self.show_corrected = on;
            cx.notify();
        }
    }

    /// Wraps a part of the column: full width, or centred at the PWA's
    /// max-width for the chosen width (chat-width.ts).
    fn column(&self, child: impl IntoElement) -> gpui::Div {
        let max = column_max(&self.width);
        div().w_full().flex().justify_center().child(div().w_full().when_some(max, |d, m| d.max_w(u(m))).child(child))
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        self.entries.clear();
        self.cursor.clear();
        self.before.clear();
        self.status.clear();
        self.working_since = None;
        self.agent.clear();
        self.no_session = false;
        self.error = None;
        self.prompt = None;
        self.ask = prompt::Ask::default();
        self.sel.update(cx, |s, _| s.clear());
        self.pending.clear();
        self.sv = slash_screen::SlashScreen::default();
        self.notice = None;
        self.open_runs.clear();
        self.open_steps.clear();
        // Another conversation: its list starts at its newest message, not
        // where the last one was scrolled to.
        self.reset_scroll();
        self.orch = orchestra::Orchestra::default();
        self.stop_reveal();
        self.forget_thread_list();
        self._tasks.clear();
        self.fresh_until = Instant::now() + FRESH;
        self.poll(cx);
        cx.notify();
    }

    /// Reads the pane until `_tasks` are dropped.
    fn poll(&mut self, cx: &mut Context<Self>) {
        let generation = self.generation;
        if self.thread.is_none() {
            self.start_orchestra(generation, cx);
        }
        // The transcript, every 1.5 s; after failures 1.5 s · 2^(n-1), at
        // most 12 s (use-agent-transcript.ts). A pane with no session yet
        // (404) is not backed off for FRESH after this start: an agent just
        // started (Codex has no session before its first message is taken)
        // gets one within seconds, and backing off would show it up to 12 s
        // late.
        let (client, pane) = (self.client.clone(), self.pane.clone());
        self._tasks.push(cx.spawn(async move |this, cx| {
            let mut fails = 0u32;
            loop {
                let cursor = match this.update(cx, |this, _| (this.generation == generation).then(|| this.cursor.clone())) {
                    Ok(Some(c)) => c,
                    _ => break,
                };
                let r = client.transcript(&pane, Some(&cursor), None).await;
                let ok = r.is_ok();
                let r_status = r.as_ref().err().map(|e| e.status);
                let Ok(fresh_until) = this.update(cx, |this, cx| {
                    this.on_transcript(generation, r, cx);
                    this.fresh_until
                }) else {
                    break;
                };
                let fresh_404 = Instant::now() < fresh_until && matches!(&r_status, Some(404));
                fails = if ok || fresh_404 { 0 } else { fails + 1 };
                let wait = if fails == 0 { 1500 } else { (1500u64 << (fails - 1).min(3)).min(12_000) };
                cx.background_executor().timer(Duration::from_millis(wait)).await;
            }
        }));
        // The agent's activity: every second while it works, else every 4.
        let (client, pane) = (self.client.clone(), self.pane.clone());
        self._tasks.push(cx.spawn(async move |this, cx| {
            loop {
                let r = client.agent_prompt(&pane).await;
                let busy = match this.update(cx, |this, cx| {
                    if this.generation != generation {
                        return None;
                    }
                    if let Ok(p) = r {
                        this.prompt = Some(p);
                        this.prompt_at = Instant::now();
                        this.sync_prompt(cx);
                        this.note_asks(cx);
                        this.thread_step(cx);
                        cx.notify();
                    }
                    // Quick while the agent works or asks: a dialog shows
                    // within a second.
                    Some(
                        matches!(this.status.as_str(), "working" | "blocked")
                            || this.open_prompt().is_some()
                            || Instant::now() < this.fresh_until,
                    )
                }) {
                    Ok(Some(b)) => b,
                    _ => break,
                };
                // A thread's question with no card: its menu, off the text.
                if this.update(cx, |this, _| this.reads_screen()).unwrap_or(false) {
                    let r = client.pane_text(&pane, screen::SCREEN_LINES).await;
                    let _ = this.update(cx, |this, cx| {
                        if this.generation == generation {
                            this.screen_was_read(r, cx);
                        }
                    });
                }
                cx.background_executor().timer(Duration::from_millis(if busy { 1000 } else { 4000 })).await;
            }
        }));
        // The running line's clock.
        self._tasks.push(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let alive = this.update(cx, |this, cx| {
                    if this.status == "working" {
                        cx.notify();
                    }
                    this.generation == generation
                });
                if !matches!(alive, Ok(true)) {
                    break;
                }
            }
        }));
    }

    fn on_transcript(
        &mut self,
        generation: u64,
        r: Result<termote_client::types::Transcript, ApiError>,
        cx: &mut Context<Self>,
    ) {
        if generation != self.generation {
            return;
        }
        match r {
            Ok(t) => {
                self.error = None;
                self.no_session = false;
                self.update.updated = false;
                let before = self.entries.len();
                let was = (self.update.session.clone(), self.status.clone());
                if t.reset {
                    self.entries = t.entries;
                    self.before = t.before;
                } else {
                    self.merge(t.entries);
                }
                // A switch from the model chip: confirmed, refused or
                // answered on, by what came after it.
                if self.entries.len() > before {
                    let new: Vec<Entry> = self.entries[before..].to_vec();
                    self.model_switch_heard(&new);
                }
                if !t.cursor.is_empty() {
                    self.cursor = t.cursor;
                }
                if self.status != t.status {
                    self.stopping_until = None;
                    self.working_since = (t.status == "working").then(Instant::now);
                }
                self.status = t.status;
                self.forget_answer();
                self.agent = t.agent;
                self.update.session = t.session_id.clone();
                let grew = t.reset || self.entries.len() != before;
                self.cut_thread(&t.session_id, cx);
                let moved = was != (self.update.session.clone(), self.status.clone());
                if grew || moved {
                    self.place_threads();
                    cx.emit(ChatEvent::ThreadRead);
                }
                self.reveal_step(cx);
                self.thread_step(cx);
                // A message sent shows once the transcript has a user
                // message after the one that was last when it was sent,
                // whatever its text (/new comes back as /clear).
                if grew {
                    let said = said_ids(&self.entries);
                    let mut gone = arrived(&self.pending, &said);
                    // A command the transcript keeps no line of (/context):
                    // its card stands for its message.
                    if self.command_output {
                        let noted = command_card::noted(&self.pending, &self.entries);
                        gone.iter_mut().zip(noted).for_each(|(g, n)| *g |= n);
                    }
                    let mut i = 0;
                    self.pending.retain(|_| {
                        i += 1;
                        !gone[i - 1]
                    });
                    // A conversation read anew (another session, /clear):
                    // its newest message, not the old list's offset.
                    if t.reset {
                        self.stick = true;
                    }
                    if self.stick {
                        self.scroll.scroll_to_bottom();
                    } else {
                        self.list_scroll.unseen = true;
                    }
                    cx.notify();
                } else {
                    cx.notify();
                }
            }
            Err(e) if e.status == 404 => {
                self.no_session = true;
                // A thread keeps what was said when its agent leaves.
                if self.thread.is_none() || self.before_thread() {
                    self.entries.clear();
                }
                self.cursor.clear();
                self.status.clear();
                self.thread_step(cx);
                cx.notify();
            }
            Err(e) if e.unauthorized() => cx.emit(ChatEvent::Unauthorized),
            Err(_) => {
                self.error = Some("Reconnecting…".into());
                cx.notify();
            }
        }
    }

    /// Adds new entries; a result whose call came earlier joins that call.
    fn merge(&mut self, new: Vec<Entry>) {
        for mut e in new {
            e.parts.retain(|p| {
                if !(p.kind == "tool" && p.orphan && !p.tool_id.is_empty()) {
                    return true;
                }
                let call = self
                    .entries
                    .iter_mut()
                    .rev()
                    .flat_map(|e| e.parts.iter_mut())
                    .find(|c| c.kind == "tool" && c.tool_id == p.tool_id && !c.orphan);
                match call {
                    Some(c) => {
                        c.result = p.result.clone();
                        c.is_error = p.is_error;
                        false
                    }
                    None => true,
                }
            });
            if !e.parts.is_empty() {
                self.entries.push(e);
            }
        }
    }

    fn load_older(&mut self, cx: &mut Context<Self>) {
        if self.before.is_empty() || self.loading_older {
            return;
        }
        self.loading_older = true;
        let (client, pane, before, generation) = (self.client.clone(), self.pane.clone(), self.before.clone(), self.generation);
        cx.spawn(async move |this, cx| {
            let r = client.transcript(&pane, None, Some(&before)).await;
            let _ = this.update(cx, |this, cx| {
                this.loading_older = false;
                if this.generation != generation {
                    return;
                }
                let ok = r.is_ok();
                if let Ok(t) = r {
                    let mut older = t.entries;
                    older.append(&mut this.entries);
                    this.entries = older;
                    this.before = t.before;
                    let session = this.update.session.clone();
                    this.cut_thread(&session, cx);
                    this.place_threads();
                    // The list stays on the message being read (rows.rs).
                    this.stick = false;
                }
                if ok { this.reveal_step(cx) } else { this.reveal_failed() }
                cx.notify();
            });
        })
        .detach();
    }

    /// The card of the agent's question. While the model picker is driven or
    /// just closed, a lagging read-only card of it is no question: the
    /// composer stays.
    fn open_card(&self) -> Option<&Prompt> {
        self.open_prompt().filter(|q| !(self.picker_quiet() && read_only(q)))
    }

    /// The composer, or the question's card in its place, is drawn.
    fn foot_shown(&self) -> bool {
        (!self.screen_shown() || self.auto_picking()) && !self.updating()
    }

    /// The suggestion as the composer's grey text while it is empty.
    fn sync_suggestion(&mut self, cx: &mut Context<Self>) {
        self.sync_typed(cx);
        // A shell takes commands: Up/Down walk them, no images.
        let shell = self.shell_on();
        self.composer.update(cx, |c, _| {
            c.set_history_keys(shell);
            c.set_accepts_images(!shell);
        });
        let placeholder = match (self.shell_placeholder(), suggestion_of(self.prompt.as_ref(), self.sending)) {
            (Some(p), _) => p.to_string(),
            (None, Some((text, _))) => visible_unsafe(&text),
            (None, None) if self.thread.is_some() => "Reply in thread".to_string(),
            (None, None) => "Message".to_string(),
        };
        self.composer.update(cx, |c, cx| c.set_placeholder(placeholder, cx));
    }

    /// Tab in the empty composer, or its button: the suggestion fills it,
    /// to be edited or sent.
    fn take_suggestion(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        let Some((text, true)) = suggestion_of(self.prompt.as_ref(), self.sending) else { return };
        // Never an agent's suggestion in a shell's box.
        if self.shell_on() || !self.composer.read(cx).text().is_empty() {
            return;
        }
        self.composer.update(cx, |c, cx| c.set_text(text, cx));
        if let Some(window) = window {
            window.focus(&self.composer.focus_handle(cx), cx);
        }
    }

    fn send(&mut self, cx: &mut Context<Self>) {
        self.send_with(false, cx);
    }

    /// replace_draft: clear the terminal's draft first ("Clear it and send").
    fn send_with(&mut self, replace_draft: bool, cx: &mut Context<Self>) {
        // The agent came or went since the box was drawn: what Enter was
        // meant for is not what would take it.
        if self.sync_typed(cx) {
            cx.notify();
            return;
        }
        if self.shell_on() {
            self.shell_send(cx);
            return;
        }
        let text = self.composer.read(cx).text();
        let trimmed = text.trim().to_string();
        let how = send_as(&self.cursor, self.no_session, &self.pane_agent.0);
        if trimmed.is_empty() || self.sending || how == SendAs::Not || text.len() > TEXT_LIMIT {
            return;
        }
        if trimmed.starts_with('!') && !self.confirm_shell {
            self.confirm_shell = true;
            cx.notify();
            return;
        }
        if let Some(why) = self.attach.not_ready() {
            self.error = Some(why.into());
            cx.notify();
            return;
        }
        // The server takes a starting Codex's first message as text alone.
        if how == SendAs::Starting && !self.attach.ready().is_empty() {
            self.error = Some(format!("{}'s first message is text alone: remove the images, send them next.", self.label()));
            cx.notify();
            return;
        }
        self.confirm_shell = false;
        self.composer.update(cx, |c, cx| c.set_text("", cx));
        self.notice = None;
        let images = self.attach.ready();
        self.deliver_with(text, images, Restore::Composer, replace_draft, cx);
    }

    /// Sends text to the agent with the latest cursor, shown as a pending
    /// bubble until the transcript has it; if it does not go, it is put back
    /// where restore says, with why.
    /// images: the uploaded images (their token numbers and upload ids), each
    /// pasted where its "[Image #n]" token is.
    fn deliver(&mut self, text: String, images: Vec<(u32, String)>, restore: Restore, cx: &mut Context<Self>) {
        self.deliver_with(text, images, restore, false, cx);
    }

    fn deliver_with(&mut self, text: String, images: Vec<(u32, String)>, restore: Restore, replace_draft: bool, cx: &mut Context<Self>) {
        if images.is_empty() {
            self.watch_slash(&text, cx);
        }
        self.sending = true;
        self.sends += 1;
        let send = self.sends;
        let after = said_ids(&self.entries).pop();
        // The images go with their message until the transcript has it.
        let pics = self.attach.shown(&images);
        self.pending.push(Pending { text: text.clone(), after, pics });
        self.stick = true;
        self.scroll.scroll_to_bottom();
        let (client, pane, cursor, generation) = (self.client.clone(), self.pane.clone(), self.cursor.clone(), self.generation);
        let starting = send_as(&cursor, self.no_session, &self.pane_agent.0) == SendAs::Starting;
        if starting {
            // Codex makes its conversation only once it takes this message:
            // the reads stay quick until it shows.
            self.fresh_until = Instant::now() + FRESH;
        }
        // The server may never answer (a link that stalls): past the wait the
        // message stops showing as being sent, and the composer is free.
        let deadline = send_notice::send_deadline(&text);
        let watched = text.clone();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(deadline).await;
            let _ = this.update(cx, |this, cx| {
                if this.generation != generation || this.sends != send || !this.sending {
                    return;
                }
                this.sending = false;
                this.pending.retain(|p| p.text != watched);
                this.notice = Some(send_notice::SendNotice {
                    text: "No answer from the server: the message may or may not have gone. If the transcript does not show it, check the terminal.".into(),
                    warn: true,
                    terminal: true,
                    draft: None,
                    replace: false,
                });
                cx.notify();
            });
        })
        .detach();
        let agent = self.label().to_string();
        let (drafts, to_box) = (self.drafts.clone(), matches!(restore, Restore::Composer));
        cx.spawn(async move |this, cx| {
            let (message, ids, at) = crate::image_tokens::message_with_images(&text, &images);
            let r = if starting {
                client.agent_first_message(&pane, &message).await
            } else {
                client.agent_message_with_images(&pane, &message, &cursor, &ids, &at, replace_draft).await
            };
            let ok = r.is_ok();
            // Why it did not go, as the Chat says it.
            let failed = r.as_ref().err().map(|e| send_notice::notice_for(e.code.as_deref(), &e.message, e.draft.as_deref(), &agent, starting));
            let moved = this.update(cx, |this, cx| {
                // A newer message is being sent: it owns the flag.
                if this.sends == send {
                    this.sending = false;
                }
                // The Chat shows another pane now, or left this one to a
                // newer Chat (it goes): that one, or the draft, has the box.
                if to_box && (this.pane != pane || !this.holds_pane(cx)) {
                    return true;
                }
                if this.generation != generation {
                    if this.pane != pane {
                        return true;
                    }
                    // Its conversation was read anew (or the Chat came back
                    // to the pane): the box is still the pane's.
                    if to_box && ok {
                        this.attach.forget(&ids);
                    } else if to_box {
                        this.pending.retain(|p| p.text != text);
                        this.put_back(text.clone(), cx);
                        this.notice = failed.clone();
                    }
                    cx.notify();
                    return false;
                }
                if r.is_ok() {
                    // Sent: their chips go; a failed message keeps them.
                    this.attach.forget(&ids);
                    this.orch.images.forget(&ids);
                    // Submitted: what the screen prints for a slash command
                    // from now on is its output.
                    this.slash_submitted(&text);
                } else {
                    this.slash_not_sent(&text);
                }
                if let (Err(e), Some(notice)) = (&r, failed.clone()) {
                    this.pending.retain(|p| p.text != text);
                    // The screen is not the input box: it may wait for
                    // Enter only, which the Chat can offer.
                    if e.code.as_deref() == Some("input_not_ready") {
                        this.watch_confirm(slash_screen::REFUSED_WATCH, cx);
                    }
                    let why = notice.text.clone();
                    match restore {
                        Restore::Composer => {
                            // After what the user typed since (an answer
                            // that came after the wait ended), not over it.
                            this.put_back(text.clone(), cx);
                            this.notice = Some(notice);
                        }
                        Restore::NewAgent(task) => this.new_agent_failed(task, why, cx),
                        Restore::Nothing => {
                            // A notice: the error line goes at the next
                            // transcript read, a moment later.
                            this.notice = Some(send_notice::command_notice(notice));
                            this.model_send_failed(cx);
                        }
                    }
                    if e.unauthorized() {
                        cx.emit(ChatEvent::Unauthorized);
                    }
                }
                cx.notify();
                false
            });
            // The Chat shows another pane now, or is gone: the Chat that
            // shows the pane now, else its draft, has the images, and takes
            // the message back.
            if moved.unwrap_or(true) && to_box {
                let sent = match failed {
                    None => Ok(ids.as_slice()),
                    Some(notice) => Err((text.clone(), notice)),
                };
                drafts.ended(&pane, sent, cx);
            }
        })
        .detach();
        cx.notify();
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        if self.cursor.is_empty() || self.stopping_until.is_some_and(|t| t > Instant::now()) {
            return;
        }
        // The server refuses a second Esc within 3 s: it would open Claude
        // Code's rewind. The button stays "stopping" up to 10 s.
        self.stopping_until = Some(Instant::now() + Duration::from_secs(10));
        let (client, pane, cursor) = (self.client.clone(), self.pane.clone(), self.cursor.clone());
        cx.spawn(async move |this, cx| {
            let r = client.agent_interrupt(&pane, &cursor).await;
            let _ = this.update(cx, |this, cx| {
                if let Err(e) = r {
                    this.stopping_until = None;
                    if e.code.as_deref() != Some("interrupt_pending") {
                        this.error = Some(format!("Not stopped: {}", e.message));
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    // --- drawing ---------------------------------------------------------------

    fn md_style(&self, t: &Theme) -> markdown::Style {
        markdown::Style { theme: t.clone(), mono: self.mono.clone(), size: self.text_size, sel: self.sel.clone() }
    }

    /// Selectable text in the Chat; `key` names it from frame to frame.
    fn text(&self, key: impl Into<SharedString>, text: impl Into<SharedString>) -> SelectableText {
        SelectableText::new(key, text, &self.sel)
    }

    fn copy_selection(&mut self, _: &CopySelection, _: &mut Window, cx: &mut Context<Self>) {
        let text = self.sel.read(cx).selected_text();
        if !text.is_empty() {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
        }
    }

    /// The button is up: a link click opens it (an http(s) link on any
    /// click, a file on Ctrl+Click); a selection made by the gesture goes to
    /// the clipboard when copy-on-select is on.
    fn selection_mouse_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (link, selected) = self.sel.update(cx, |s, _| s.end_gesture());
        if let Some(click) = link {
            self.open_link(click, window, cx);
        }
        if let Some(text) = copy_on_release(self.copy_on_select, selected) {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
            self.copied = Some((SELECTION_COPIED.into(), Instant::now()));
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(1300)).await;
                let _ = this.update(cx, |_, cx| cx.notify());
            })
            .detach();
        }
        cx.notify();
    }

    /// "Copied" at the Chat's foot for a moment after a copy-on-select.
    fn copied_toast(&self, t: &Theme) -> Option<AnyElement> {
        let shown = self.copied.as_ref().is_some_and(|(k, at)| k.as_ref() == SELECTION_COPIED && at.elapsed() < Duration::from_millis(1200));
        shown.then(|| {
            div()
                .absolute()
                .bottom(u(96.))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(u(6.))
                        .px(u(10.))
                        .py(u(4.))
                        .rounded(u(RADIUS_CONTROL))
                        .border_1()
                        .border_color(t.border_strong)
                        .bg(t.raised)
                        .text_size(u(12.))
                        .text_color(t.text)
                        .child(icon("check", 14., t.ok))
                        .child("Copied"),
                )
                .into_any_element()
        })
    }

    fn select_all_text(&mut self, _: &SelectAllText, _: &mut Window, cx: &mut Context<Self>) {
        self.sel.update(cx, |s, _| s.select_all());
        cx.notify();
    }

    /// A message's copy button, shown while the message is hovered (its
    /// group), then "Copied" for a moment (chat-copy-button.tsx).
    fn copy_button(&self, key: SharedString, group: SharedString, text: String, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let done = self.copied.as_ref().is_some_and(|(k, at)| *k == key && at.elapsed() < Duration::from_millis(1500));
        div()
            .id(SharedString::from(format!("copy-{key}")))
            .flex_none()
            .flex()
            .items_center()
            .gap(u(4.))
            .h(u(24.))
            .px(u(6.))
            .rounded(u(RADIUS_CONTROL))
            .text_size(u(11.))
            .text_color(t.muted)
            .cursor_pointer()
            .hover(|s| s.bg(t.raised).text_color(t.text))
            .when(!done, |d| d.opacity(0.).group_hover(group, |s| s.opacity(1.)))
            .child(icon(if done { "check" } else { "copy" }, 14., if done { t.ok } else { t.muted }))
            .when(done, |d| d.child("Copied"))
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.clone()));
                this.copied = Some((key.clone(), Instant::now()));
                cx.notify();
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(Duration::from_millis(1600)).await;
                    let _ = this.update(cx, |_, cx| cx.notify());
                })
                .detach();
            }))
            .into_any_element()
    }

    /// The agent the header names and its phase (header_agent).
    fn header_agent(&self) -> (&str, Phase) {
        header_agent(&self.agent, self.no_session, &self.pane_agent.0, self.update_agent(), self.starting.as_deref())
    }

    fn label(&self) -> String {
        let agent = self.header_agent().0;
        agent_label(&agent.to_ascii_lowercase()).map(str::to_string).unwrap_or_else(|| visible_unsafe(agent))
    }

    /// The agent being started, by its name: "Starting Codex…".
    fn starting_label(&self) -> String {
        let kind = self.starting.as_deref().unwrap_or_default();
        agent_label(kind).map(str::to_string).unwrap_or_else(|| visible_unsafe(kind))
    }

    /// The agent waits on a question the Chat has no card for (no session
    /// yet, a dialog the server cannot answer or does not recognise): only
    /// the terminal shows it.
    pub fn needs_terminal(&self) -> bool {
        // An agent away updating asks nothing the Chat should hand over;
        // nor does one whose model picker the chip is driving, or that just
        // closed (its status lags the screen).
        !self.updating() && !self.picker_quiet() && asks_in_terminal(self.agent_status(), self.open_prompt())
    }

    /// The chip drives Claude Code's model picker, or it closed moments
    /// ago: the Chat shows no card and no terminal for it meanwhile.
    pub(super) fn picker_quiet(&self) -> bool {
        self.auto_picking() || self.picker_just_closed()
    }

    /// When the user last answered a question here, while the agent may
    /// still show as asking.
    pub fn answered_at(&self) -> Option<Instant> {
        self.answered_at
    }

    /// Answered or cancelled a question: see answered_at.
    pub(super) fn note_answer(&mut self) {
        self.answered_at = Some(Instant::now());
    }

    /// The agent asks no more: a later question is a new one.
    fn forget_answer(&mut self) {
        if self.agent_status() != "blocked" {
            self.answered_at = None;
            self.forget_picker_closed();
        }
    }

    /// An answer was sent moments ago and the agent has not moved on yet.
    pub(super) fn answer_pending(&self) -> bool {
        self.answered_at.is_some_and(|at| at.elapsed() < ANSWER_HOLD)
    }

    /// The agent's label, for the workspace's bar over the terminal.
    pub fn agent_name(&self) -> String {
        self.label()
    }

    /// The agent's status: the transcript's, or the snapshot's while there
    /// is no session.
    pub(super) fn agent_status(&self) -> &str {
        if self.status.is_empty() { &self.pane_agent.1 } else { &self.status }
    }

    /// The header line (docs/chat-header.md): the agent's icon, then what
    /// works for it and its threads, and the new job button at the right.
    /// list_max: the widest a list under an icon may be.
    fn header(&self, t: &Theme, list_max: gpui::Pixels, cx: &mut Context<Self>) -> impl IntoElement {
        let mut reconnecting = self.error.as_ref().filter(|e| e.as_str() == "Reconnecting…").cloned();
        let mut subagents = self.subagents_button(t, list_max, cx);
        let mut threads = self.thread_list_button(t, list_max, cx);
        let mut new_job = self.new_job_button(t, cx);
        let items = header_items(subagents.is_some(), threads.is_some(), reconnecting.is_some(), new_job.is_some());
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(u(2.))
            .px(u(12.))
            .py(u(4.))
            .min_h(u(32.))
            .overflow_hidden()
            .border_b_1()
            .border_color(t.border)
            .text_size(u(12.))
            .children(items.into_iter().filter_map(|item| match item {
                HeaderItem::Identity => Some(self.identity(t).into_any_element()),
                HeaderItem::Separator => Some(div().flex_none().w(u(1.)).h(u(14.)).mx(u(2.)).bg(t.border).into_any_element()),
                HeaderItem::Subagents => subagents.take(),
                HeaderItem::Threads => threads.take(),
                HeaderItem::Reconnecting => {
                    reconnecting.take().map(|e| div().min_w_0().ml(u(6.)).truncate().text_color(t.warn).child(e).into_any_element())
                }
                HeaderItem::Spacer => Some(div().flex_1().into_any_element()),
                HeaderItem::NewJob => new_job.take(),
            }))
    }

    /// The pane's agent: its status badge and logo, named by the tooltip;
    /// in shell mode a terminal icon.
    fn identity(&self, t: &Theme) -> impl IntoElement {
        let (agent, phase) = self.header_agent();
        let shell = phase == Phase::Shell;
        // Updating or starting: the agent is on its way, a spinning badge.
        let status = if matches!(phase, Phase::Updating | Phase::Starting) { "working" } else { self.agent_status() };
        div()
            .id("chat-identity")
            .h(u(24.))
            .px(u(6.))
            .flex()
            .flex_none()
            .items_center()
            .gap(u(4.))
            .tooltip(tip_text(identity_tip(&self.label(), self.agent_status(), phase)))
            .map(|d| {
                if shell {
                    return d.child(icon("square-terminal", 14., t.muted));
                }
                d.child(status_badge(status, 12., t)).map(|d| match agent_logo(agent, 14.) {
                    Some(logo) => d.child(logo),
                    None => d.child(icon("bot", 14., t.muted)),
                })
            })
    }

    fn user_bubble(&self, id: SharedString, text: String, pending: bool, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let body = vec![self.text(format!("{id}-t"), text.clone()).autolink(t).into_any_element()];
        self.user_bubble_with(id, text, body, pending, t, cx)
    }

    /// A user's message with images: each at its "[Image #n]" token, the
    /// others after the text (chat-message.tsx's userRuns).
    fn user_bubble_images(&self, id: SharedString, e: &Entry, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        use crate::image_tokens::{UserRun, image_numbers, user_runs};
        let text = e.parts.iter().filter(|p| p.kind == "text").map(|p| p.text.as_str()).collect::<Vec<_>>().join("\n");
        let numbers = image_numbers(&e.parts);
        let group = Rc::new(images::Group { pics: e.parts.iter().filter(|p| p.kind == "image").map(images::Pic::of).collect() });
        // Part index -> its place among the images.
        let image_index: Vec<usize> = e.parts.iter().enumerate().filter(|(_, p)| p.kind == "image").map(|(i, _)| i).collect();
        let nth = |pi: usize| image_index.iter().position(|&i| i == pi).unwrap_or(0);
        let numbers_by_image: Vec<Option<u32>> = image_index.iter().map(|&i| numbers[i]).collect();
        // A thread's first message shows only its question: the images after it.
        let shown = self.bubble_text(e, text.clone());
        let runs = if shown == text {
            user_runs(&e.parts, &numbers)
        } else {
            let mut runs = vec![UserRun::Text(shown)];
            runs.push(UserRun::Images(image_index.clone()));
            runs
        };
        let mut body = Vec::with_capacity(runs.len());
        for (k, run) in runs.into_iter().enumerate() {
            match run {
                UserRun::Text(s) => body.push(self.text(if k == 0 { format!("{id}-t") } else { format!("{id}-t{k}") }, s).autolink(t).into_any_element()),
                UserRun::Images(list) => {
                    let list: Vec<usize> = list.into_iter().map(nth).collect();
                    body.push(self.thumb_run(&id, &list, &numbers_by_image, &group, t, cx));
                }
            }
        }
        self.user_bubble_with(id, text, body, false, t, cx)
    }

    /// A message being sent with images pasted here, placed as the
    /// transcript will place them.
    fn pending_bubble(&self, id: SharedString, p: &Pending, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        use crate::image_tokens::{Segment, image_segments};
        let group = Rc::new(images::Group { pics: p.pics.iter().map(|(_, s)| images::Pic::Local(s.clone())).collect() });
        let numbers: Vec<Option<u32>> = p.pics.iter().map(|(n, _)| Some(*n)).collect();
        let of = |n: u32| p.pics.iter().position(|(m, _)| *m == n);
        let mut placed = Vec::new();
        let mut body = Vec::new();
        let mut run: Vec<usize> = Vec::new();
        let segs = image_segments(&p.text, |n| of(n).is_some());
        for (k, seg) in segs.into_iter().enumerate() {
            match seg {
                Segment::Image(n) => {
                    let i = of(n).unwrap_or(0);
                    placed.push(i);
                    run.push(i);
                }
                Segment::Text(s) => {
                    if !run.is_empty() {
                        body.push(self.thumb_run(&id, &std::mem::take(&mut run), &numbers, &group, t, cx));
                    }
                    body.push(self.text(if k == 0 { format!("{id}-t") } else { format!("{id}-t{k}") }, s.to_string()).autolink(t).into_any_element());
                }
            }
        }
        run.extend((0..p.pics.len()).filter(|i| !placed.contains(i)));
        if !run.is_empty() {
            body.push(self.thumb_run(&id, &run, &numbers, &group, t, cx));
        }
        self.user_bubble_with(id, p.text.clone(), body, true, t, cx)
    }

    fn user_bubble_with(&self, id: SharedString, text: String, body: Vec<AnyElement>, pending: bool, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let border = t.accent.opacity(0.45);
        let group = SharedString::from(format!("msg-{id}"));
        let copy = self.copy_button(id.clone(), group.clone(), text.clone(), t, cx);
        div()
            .id(id.clone())
            .group(group)
            .w_full()
            .flex()
            .justify_end()
            .items_end()
            .gap(u(4.))
            .pt(u(8.))
            .child(copy)
            .child(
                div()
                    .max_w(relative(0.85))
                    .px(u(14.))
                    .py(u(10.))
                    .border_1()
                    .border_color(border)
                    .when(pending, |d| d.border_dashed().opacity(0.7))
                    .bg(t.user_msg_bg)
                    .rounded_tl(u(14.))
                    .rounded_tr(u(14.))
                    .rounded_bl(u(14.))
                    .rounded_br(u(4.))
                    .text_color(t.text)
                    .flex()
                    .flex_col()
                    .gap(u(8.))
                    .children(body),
            )
            .into_any_element()
    }

    fn agent_card(&self, i: usize, e: &Entry, title: String, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let style = self.md_style(t);
        let tools = self.block_tools(e, t, cx);
        let wrap = |n: usize, el: AnyElement| match &tools {
            Some(tools) => tools.wrap(n, el),
            None => el,
        };
        // Numbered on across the parts as across the whole text: a thread's
        // mark stays on its block (reply_parts.rs keeps only such cuts).
        let mut blocks = tools.as_ref().map(|tools| markdown::Blocks { next: 0, wrap: &wrap, entry: tools.selectable() });
        // By the answer's id: earlier messages loaded above it move its
        // place in the list, not what is selected in it.
        let at = if e.id.is_empty() { format!("e{i}") } else { format!("e-{}-", e.id) };
        let first_text = e.parts.iter().position(|p| p.kind == "text");
        // The answer cut where its subject changes: each part a box of its
        // own (the PWA's bubbles layout), when any of its texts is cut.
        let mut note: Option<corrected::Corrected<'_>> = None;
        let mut parts: Vec<Vec<AnyElement>> = Vec::new();
        let mut cut = false;
        let numbers = crate::image_tokens::image_numbers(&e.parts);
        let group = Rc::new(images::Group { pics: e.parts.iter().filter(|p| p.kind == "image").map(images::Pic::of).collect() });
        let mut image_i = 0;
        for (pi, p) in e.parts.iter().enumerate() {
            match p.kind.as_str() {
                "text" => {
                    let rest = if first_text == Some(pi) {
                        let (corrected, rest) = corrected::split_corrected(&p.text);
                        note = corrected.filter(|_| self.show_corrected);
                        rest
                    } else {
                        &p.text
                    };
                    let ranges = self.reply_parts.get(rest);
                    cut |= ranges.len() > 1;
                    for (k, r) in ranges.iter().enumerate() {
                        let id = if k == 0 { format!("{at}p{pi}") } else { format!("{at}p{pi}s{k}") };
                        let els = markdown::render(&rest[r.clone()], &style, &id, blocks.as_mut());
                        if !els.is_empty() {
                            parts.push(els);
                        }
                    }
                }
                "image" => {
                    let el = self.thumb(&at, image_i, numbers[pi], &group, t, cx);
                    image_i += 1;
                    match parts.last_mut() {
                        Some(last) => last.push(el),
                        None => parts.push(vec![el]),
                    }
                }
                _ => {}
            }
        }
        if parts.is_empty() && note.is_none() {
            return div().into_any_element();
        }
        let entry = tools.as_ref().and_then(|tools| tools.selectable());
        let note = note.map(|c| self.corrected_note(format!("{at}p{}-c", first_text.unwrap_or(0)), &c, entry, cut, t));
        let chips = tools.as_ref().and_then(|tools| tools.last_chips());
        let key = SharedString::from(if e.id.is_empty() { format!("a{i}") } else { format!("a-{}", e.id) });
        let group = SharedString::from(format!("msg-{key}"));
        let raw = e.parts.iter().filter(|p| p.kind == "text").map(|p| p.text.as_str()).collect::<Vec<_>>().join("\n\n");
        let copy = self.copy_button(key, group.clone(), raw, t, cx);
        let label = div().min_w_0().text_size(u(11.)).font_weight(FontWeight::SEMIBOLD).text_color(t.accent_text_sel).child(title.to_uppercase());
        let card = if cut {
            // The answer's own box goes: its title over the first part, its
            // threads' chips in the last.
            let mut parts = parts;
            if let Some(last) = parts.last_mut() {
                last.extend(chips);
            }
            let count = parts.len();
            // Each box in a full-width row, as the uncut card's: under
            // items_start, Taffy measures a box's height with its content as
            // wide as the column, then draws it at its own, narrower width,
            // where table cells wrap to more lines, and the table (overflow
            // hidden, so free to shrink) lost its last rows. In a row the
            // box's width is settled before its height.
            let boxes = parts.into_iter().enumerate().map(|(k, els)| {
                let last = k + 1 == count;
                let part = div()
                    .max_w_full()
                    .min_w(u(288.))
                    .flex()
                    .flex_col()
                    .gap(u(8.))
                    .pt(u(10.))
                    .px(u(16.))
                    .pb(u(12.))
                    .border_1()
                    .border_color(t.border_strong)
                    .bg(t.ai_msg_bg)
                    .rounded(u(18.))
                    .when(last, |d| d.rounded_bl(u(4.)))
                    .children(els);
                div().w_full().flex().child(part)
            });
            div()
                .group(group)
                .flex()
                .flex_col()
                .items_start()
                .gap(u(8.))
                .line_height(relative(1.65))
                .child(div().max_w_full().flex().items_center().gap(u(8.)).px(u(4.)).child(label).child(copy))
                .children(note)
                .children(boxes)
                .into_any_element()
        } else {
            let mut body: Vec<AnyElement> = note.into_iter().collect();
            body.extend(parts.into_iter().flatten());
            body.extend(chips);
            div()
                .group(group)
                .flex()
                .child(
                    div()
                        .max_w_full()
                        .min_w(u(288.))
                        .flex()
                        .flex_col()
                        .gap(u(8.))
                        .pt(u(10.))
                        .px(u(16.))
                        .pb(u(12.))
                        .border_1()
                        .border_color(t.border_strong)
                        .bg(t.ai_msg_bg)
                        .rounded_tl(u(18.))
                        .rounded_tr(u(18.))
                        .rounded_br(u(18.))
                        .rounded_bl(u(4.))
                        .line_height(relative(1.65))
                        .child(div().flex().items_center().gap(u(8.)).child(label.flex_1()).child(copy))
                        .children(body),
                )
                .into_any_element()
        };
        match &tools {
            Some(tools) => tools.card(card),
            None => card,
        }
    }

    fn run_row(&self, start: usize, end: usize, live: bool, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.global::<Theme>().clone();
        let key = self.entries.get(start).map(|e| run_key(start, e)).unwrap_or_default();
        let open = live || self.open_runs.contains(&key);
        let parts: Vec<&Part> = self.entries[start..end].iter().flat_map(|e| &e.parts).filter(|p| p.kind == "tool").collect();
        let failed = parts.iter().filter(|p| p.is_error).count();
        let pending = parts.iter().any(|p| !p.orphan && p.result.is_empty() && !p.is_error && !p.declined);
        let first = self.entries.get(start).and_then(|e| parse_time(&e.ts));
        let next = self.entries.get(end).and_then(|e| parse_time(&e.ts));
        let title = if live {
            "Working…".to_string()
        } else {
            match (first, next) {
                (Some(a), Some(b)) => format!("Worked for {}", duration(b - a)),
                _ => "Worked".into(),
            }
        };
        let dot_color = if failed > 0 { Some(t.danger) } else if pending && live { None } else { Some(t.ok) };
        let sum = summary(&parts);
        let steps: Vec<AnyElement> = if open {
            let shown: Vec<(usize, &Part)> = parts.iter().copied().enumerate().collect();
            let skip = if live && shown.len() > 6 { shown.len() - 6 } else { 0 };
            let mut v: Vec<AnyElement> = Vec::new();
            if skip > 0 {
                v.push(
                    div()
                        .pl(u(20.))
                        .text_size(u(12.))
                        .text_color(t.subtle)
                        .child(format!("{skip} earlier step{} · {}", if skip == 1 { "" } else { "s" }, summary(&parts[..skip])))
                        .into_any_element(),
                );
            }
            for (si, p) in shown.into_iter().skip(skip) {
                let skey = format!("{key}/{si}");
                let step_open = self.open_steps.contains(&skey);
                let tool_dot = if p.is_error {
                    t.danger
                } else if p.declined {
                    t.subtle
                } else if !p.result.is_empty() || p.orphan {
                    t.ok
                } else {
                    gpui::transparent_black()
                };
                let mono_line = p.detail.as_ref().is_some_and(|d| d.description.is_empty() && !d.command.is_empty());
                let line = step_line(p);
                let skey2 = skey.clone();
                v.push(
                    div()
                        .id(SharedString::from(format!("step-{skey}")))
                        .min_h(u(28.))
                        .pl(u(20.))
                        .flex()
                        .items_center()
                        .gap(u(8.))
                        .text_size(u(12.))
                        .text_color(t.muted)
                        .cursor_pointer()
                        .hover(|s| s.text_color(t.text))
                        .child(div().size(u(7.)).flex_none().rounded_full().bg(tool_dot).border_1().border_color(if tool_dot == gpui::transparent_black() { t.subtle } else { tool_dot }))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .when(mono_line, |d| d.font_family(self.mono.clone()).text_size(u(11.)))
                                .child(visible_unsafe(&line)),
                        )
                        .when(p.is_error, |d| d.child(div().text_color(t.danger).child("failed")))
                        .when(p.declined, |d| d.child(div().text_color(t.subtle).child("declined")))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !this.open_steps.remove(&skey2) {
                                this.open_steps.insert(skey2.clone());
                            }
                            cx.notify();
                        }))
                        .into_any_element(),
                );
                if step_open {
                    v.push(self.tool_card(&skey, p, &t));
                }
            }
            v
        } else {
            Vec::new()
        };
        let key2 = key.clone();
        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .id(SharedString::from(format!("run-{key}")))
                    .h(u(28.))
                    .flex()
                    .items_center()
                    .gap(u(6.))
                    .text_size(u(12.))
                    .text_color(t.muted)
                    .cursor_pointer()
                    .hover(|s| s.text_color(t.text))
                    .child(
                        div()
                            .size(u(7.))
                            .flex_none()
                            .rounded_full()
                            .when_some(dot_color, |d, c| d.bg(c))
                            .when(dot_color.is_none(), |d| d.border_1().border_color(t.subtle)),
                    )
                    .child(div().w(u(7.)))
                    .child(icon(if open { "chevron-down" } else { "chevron-right" }, 14., t.muted))
                    .child(div().font_weight(FontWeight::MEDIUM).child(title))
                    .when(!sum.is_empty(), |d| d.child(div().text_color(t.subtle).child(format!("· {sum}"))))
                    .when(failed > 0, |d| d.child(div().text_color(t.danger).child(format!("· {failed} failed"))))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.open_runs.remove(&key2) {
                            this.open_runs.insert(key2.clone());
                        }
                        cx.notify();
                    })),
            )
            .children(steps)
            .into_any_element()
    }

    /// The rows of the conversation, in order. It runs for each frame over
    /// all entries: what it does for one stays small, and what a row shows is
    /// made only when it is drawn (build_row).
    fn plan_entries(&self) -> Vec<Plan> {
        let items = items(&self.entries);
        let threads = self.threads_offered();
        let seed = rows::mix_str((self.show_corrected as u64) | (threads as u64) << 1, &self.label());
        let find = self.threads_find();
        let (mut step, mut run) = (0, None);
        let n = items.len();
        let mut out = Vec::with_capacity(n + 8);
        // Command outputs read off the screen, each before the entry it goes before.
        let mut outputs = self.output_places();
        outputs.sort();
        let mut outputs = outputs.into_iter().peekable();
        let output_plan = |k: usize, this: &Self| {
            let o = &this.sv.outputs[k];
            Plan { key: rows::mix_str(3, &o.id.to_string()), hash: rows::mix(seed, o.text.len() as u64), what: What::Output(k), find: false }
        };
        for (ii, item) in items.into_iter().enumerate() {
            let start = match item {
                Item::Run(from, _) => from,
                Item::Entry(i) => i,
            };
            while let Some((_, k)) = outputs.next_if(|(place, _)| *place <= start) {
                out.push(output_plan(k, self));
            }
            match item {
                Item::Run(from, to) => {
                    let live = self.status == "working" && ii + 1 == n;
                    run = Some((from, to));
                    let e = &self.entries[from];
                    let key = rows::mix(entry_key(from, e), 1);
                    let parts = || self.entries[from..to].iter().flat_map(|e| &e.parts).filter(|p| p.kind == "tool");
                    let name = run_key(from, e);
                    let mut hash = rows::mix(seed, live as u64);
                    if live || self.open_runs.contains(&name) {
                        hash = rows::mix(hash, 1 + parts().count() as u64);
                        if !self.open_steps.is_empty() {
                            for (si, p) in parts().enumerate().filter(|(si, _)| self.open_steps.contains(&format!("{name}/{si}"))) {
                                hash = [si, p.input.len(), p.result.len()].iter().fold(hash, |h, x| rows::mix(h, *x as u64));
                            }
                        }
                    }
                    out.push(Plan { key, hash, what: What::Run { from, to, live }, find: false });
                }
                Item::Entry(i) => {
                    let e = &self.entries[i];
                    let what = What::Entry { i, step: step + 1, run };
                    let mut hash = e.parts.iter().fold(seed, |h, p| rows::mix(rows::mix(h, p.text.len() as u64), p.kind.len() as u64));
                    if e.parts.iter().any(|p| p.kind == "image") {
                        hash = self.images_hash(hash, &e.parts);
                    }
                    match side(e) {
                        Side::User => {
                            (step, run) = (0, None);
                            // The command card after it shows its line.
                            if command_card::hides_command_line(&self.entries, i) {
                                continue;
                            }
                            let said = |p: &Part| p.kind == "image" || (p.kind == "text" && !p.text.trim().is_empty());
                            // "/model" that Claude Code's note answers: the
                            // note's line tells the switch by itself.
                            if !e.parts.iter().any(said) || model::model_command_answered(&self.entries, i) {
                                continue;
                            }
                            // A thread's first message shows only a part.
                            if self.thread.is_some() {
                                let text = self.user_text(e);
                                if text.trim().is_empty() {
                                    continue;
                                }
                                hash = rows::mix(hash, text.len() as u64);
                            }
                        }
                        Side::Agent => {
                            if !e.parts.iter().any(|p| p.kind == "text" && !p.text.trim().is_empty()) {
                                continue;
                            }
                            step += 1;
                            let steps = run.take().map_or(0, |(a, b)| self.entries[a..b].iter().map(|e| e.parts.len()).sum());
                            hash = self.threads_hash(&e.id, rows::mix(rows::mix(hash, step as u64), steps as u64));
                        }
                        Side::Note => match command_card::command_of(e) {
                            Some(c) => hash = command_card::card_hash(hash, c, self.open_runs.contains(&command_card::open_key(i, e))),
                            None if note_text(e).trim().is_empty() => continue,
                            None => {}
                        },
                    }
                    out.push(Plan { key: entry_key(i, e), hash, what, find: find == Some(e.id.as_str()) });
                }
            }
        }
        out.extend(outputs.map(|(_, k)| output_plan(k, self)));
        out
    }

    /// The text of a user's message, as its bubble shows it.
    fn user_text(&self, e: &Entry) -> String {
        let text = e.parts.iter().filter(|p| p.kind == "text").map(|p| p.text.as_str()).collect::<Vec<_>>().join("\n");
        let images = e.parts.iter().filter(|p| p.kind == "image").count();
        let text = if images > 0 { format!("{}{text}", "[image] ".repeat(images)) } else { text };
        self.bubble_text(e, text)
    }

    /// A row of plan_entries, when it is laid out or drawn.
    fn build_row(&self, what: &What, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let (i, step, run) = match what {
            What::Run { from, to, live } => return self.run_row(*from, *to, *live, cx),
            What::Entry { i, step, run } => (*i, *step, *run),
            What::Made { .. } => return div().into_any_element(),
            What::Output(k) => return self.output_row(*k, t),
        };
        let Some(e) = self.entries.get(i) else { return div().into_any_element() };
        match side(e) {
            Side::User => {
                let id = if e.id.is_empty() { format!("u{i}") } else { format!("u-{}", e.id) };
                if e.parts.iter().any(|p| p.kind == "image") {
                    return self.user_bubble_images(SharedString::from(id), e, t, cx);
                }
                self.user_bubble(SharedString::from(id), self.user_text(e), false, t, cx)
            }
            Side::Agent => {
                let mut title = format!("✦ {}", self.label());
                if self.thread.is_none() {
                    title.push_str(&format!(" · Step {step}"));
                }
                if let Some((from, to)) = run {
                    let parts: Vec<&Part> = self.entries[from..to].iter().flat_map(|e| &e.parts).filter(|p| p.kind == "tool").collect();
                    let sum = summary(&parts);
                    if !sum.is_empty() {
                        title.push_str(&format!(" · {sum}"));
                    }
                }
                self.agent_card(i, e, title, t, cx)
            }
            Side::Note => {
                if let Some(c) = command_card::command_of(e) {
                    return self.command_card(i, e, c, t, cx);
                }
                let key = if e.id.is_empty() { format!("n{i}") } else { format!("n-{}", e.id) };
                div()
                    .flex()
                    .justify_center()
                    .text_size(u(12.))
                    .text_color(t.subtle)
                    .child(self.text(key, visible_unsafe(&note_text(e))))
                    .into_any_element()
            }
        }
    }

    /// What a step was asked and what came back, clipped.
    fn tool_card(&self, key: &str, p: &Part, t: &Theme) -> AnyElement {
        let clip = |s: &str| {
            let lines: Vec<&str> = s.lines().take(24).collect();
            let mut out = lines.join("\n");
            if s.lines().count() > 24 {
                out.push_str("\n…");
            }
            out
        };
        let input = p.detail.as_ref().map(|d| d.command.clone()).filter(|c| !c.is_empty()).unwrap_or_else(|| p.input.clone());
        div()
            .ml(u(40.))
            .mb(u(4.))
            .flex()
            .flex_col()
            .rounded(u(RADIUS_CONTROL))
            .border_1()
            .border_color(t.border)
            .bg(t.code_bg)
            .overflow_hidden()
            .font_family(self.mono.clone())
            .text_size(u(12.))
            .when(!input.is_empty(), |d| {
                d.child(
                    div()
                        .px(u(12.))
                        .py(u(8.))
                        .text_color(t.text)
                        .border_b_1()
                        .border_color(t.border)
                        .child(self.text(format!("tool-{key}-in"), clip(&input))),
                )
            })
            .child(
                div()
                    .px(u(12.))
                    .py(u(8.))
                    .text_color(if p.is_error { t.danger } else { t.muted })
                    .child(self.text(
                        format!("tool-{key}-out"),
                        if p.result.is_empty() { "(no output yet)".to_string() } else { clip(&p.result) },
                    )),
            )
            .into_any_element()
    }

    fn running_line(&self, t: &Theme) -> Option<AnyElement> {
        if self.status != "working" {
            return None;
        }
        let p = self.prompt.as_ref();
        if p.is_some_and(|p| p.prompt.is_some()) {
            return None;
        }
        // The agent's own working line when the server read it; else (a
        // screen it couldn't read, or not polled yet) how long the
        // transcript has said the turn works, so a turn with nothing to show
        // until its answer still shows it runs.
        let (label, parts) = running_parts(
            &self.label(),
            p.and_then(|p| p.activity.as_ref()),
            self.prompt_at.elapsed(),
            self.working_since.map(|w| w.elapsed()),
        );
        Some(
            div()
                .flex()
                .items_center()
                .gap(u(8.))
                .text_size(u(13.))
                .text_color(t.muted)
                .child(div().text_color(t.warn).child("✻"))
                .child(div().font_weight(FontWeight::MEDIUM).text_color(t.text).child(label))
                .when(!parts.is_empty(), |d| d.child(div().truncate().child(format!("· {}", parts.join(" · ")))))
                .into_any_element(),
        )
    }

    fn composer(&self, t: &Theme, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let text_len = self.composer.read(cx).text().len();
        let empty = self.composer.read(cx).text().trim().is_empty();
        let focused = self.composer.focus_handle(cx).contains_focused(window, cx);
        let working = self.status == "working" && self.prompt.as_ref().and_then(|p| p.activity.as_ref()).is_none_or(|a| a.background.is_empty());
        let stopping = self.stopping_until.is_some_and(|i| i > Instant::now());
        let can_send = (!empty || self.shell_running())
            && (send_as(&self.cursor, self.no_session, &self.pane_agent.0) != SendAs::Not || self.shell_on())
            && !self.sending
            && text_len <= TEXT_LIMIT;
        let thread = self.thread.is_some();
        let queued: Vec<String> = self.prompt.as_ref().map(|p| p.queued.clone()).unwrap_or_default();
        // Tab or the button takes the suggestion while the box is empty.
        let takeable = !self.shell_on() && self.composer.read(cx).text().is_empty() && suggestion_of(self.prompt.as_ref(), self.sending).is_some_and(|(_, take)| take);
        div()
            .flex()
            .flex_col()
            .flex_none()
            .children(queued.into_iter().enumerate().map(|(i, q)| {
                div()
                    .id(("queued", i))
                    .mx(u(16.))
                    .flex()
                    .justify_end()
                    .child(
                        div()
                            .max_w(relative(0.85))
                            .px(u(12.))
                            .py(u(6.))
                            .border_1()
                            .border_dashed()
                            .border_color(t.border_strong)
                            .rounded(u(10.))
                            .text_size(u(13.))
                            .text_color(t.muted)
                            .child(q),
                    )
            }))
            .when(self.confirm_shell, |d| {
                d.child(div().mx(u(16.)).text_size(u(12.)).text_color(t.warn).child(format!(
                    "Run this as a shell command in {}? Send again to run it.",
                    self.label()
                )))
            })
            .when(text_len > TEXT_LIMIT, |d| {
                d.child(div().mx(u(16.)).text_size(u(12.)).text_color(t.danger).child(format!("{} KB of 16 KB: too long to send.", text_len / 1024)))
            })
            .children(self.kept_note(t, cx))
            .children(self.send_notice_view(t, cx))
            .children(self.error.as_ref().filter(|e| e.as_str() != "Reconnecting…").map(|e| {
                div()
                    .id("chat-error")
                    .mx(u(16.))
                    .text_size(u(12.))
                    .text_color(t.danger)
                    .cursor_pointer()
                    .child(e.clone())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.error = None;
                        cx.notify();
                    }))
            }))
            .children(self.slash_now.as_ref().map(|o| self.slash_list(o, t, cx)))
            .child(
                div()
                    .mx(u(16.))
                    .my(u(8.))
                    .flex()
                    .flex_col()
                    .rounded(u(10.))
                    .border_1()
                    .border_color(if focused { t.accent } else { t.border_strong })
                    .bg(t.composer_bg)
                    // A thread's box is one row: the text, then its buttons.
                    .when(thread, |d| d.flex_row().flex_wrap().items_end())
                    .children(self.attachment_chips(attach::Target::Composer, t, cx).map(|c| div().w_full().child(c)))
                    .child(
                        div()
                            .id("composer-text")
                            .when(thread, |d| d.flex_1().min_w(u(120.)).pb(u(8.)))
                            .px(u(12.))
                            .pt(u(12.))
                            .when(!thread, |d| d.pb(u(4.)))
                            .max_h(u(15. * 1.5 * 6. + 16.))
                            .overflow_y_scroll()
                            .track_scroll(&self.composer_scroll)
                            .text_size(u(15.))
                            .line_height(relative(1.5))
                            .text_color(t.text)
                            .child(self.composer.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(u(4.))
                            .px(u(4.))
                            .pb(u(4.))
                            .when(takeable && !thread, |d| {
                                d.child(
                                    div()
                                        .id("use-suggestion")
                                        .h(u(32.))
                                        .px(u(8.))
                                        .flex()
                                        .items_center()
                                        .gap(u(4.))
                                        .rounded(u(RADIUS_CONTROL))
                                        .text_size(u(12.))
                                        .text_color(t.muted)
                                        .cursor_pointer()
                                        .hover(|s| s.bg(t.surface).text_color(t.text))
                                        .child(icon("chevron-right", 14., t.muted))
                                        .child("Use the suggestion")
                                        .on_click(cx.listener(|this, _, window, cx| this.take_suggestion(Some(window), cx))),
                                )
                            })
                            .children(self.thread.is_none().then(|| self.model_chip(t, cx)).flatten())
                            .when(!thread, |d| {
                                d.child(div().flex_1()).child(div().text_size(u(12.)).text_color(t.subtle).mr(u(4.)).child(if takeable {
                                    "Tab or → to use the suggestion"
                                } else if self.enter_sends {
                                    "Enter to send, Shift+Enter for a new line"
                                } else {
                                    "Ctrl+Enter to send"
                                }))
                            })
                            .when(working, |d| {
                                d.child(
                                    div()
                                        .id("stop")
                                        .size(u(40.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(u(RADIUS_CONTROL))
                                        .bg(t.danger)
                                        .when(stopping, |d| d.opacity(0.5))
                                        .cursor_pointer()
                                        .child(div().size(u(12.)).rounded(px(2.)).bg(t.bg))
                                        .on_click(cx.listener(|this, _, _, cx| this.stop(cx))),
                                )
                            })
                            .children(self.shell_stop_button(t, cx))
                            .child(
                                div()
                                    .id("send")
                                    .size(u(40.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(u(RADIUS_CONTROL))
                                    .bg(t.accent)
                                    .when(!can_send, |d| d.opacity(0.5))
                                    .when(can_send, |d| d.cursor_pointer())
                                    .child(icon("send-horizontal", 18., t.accent_fg))
                                    .on_click(cx.listener(|this, _, _, cx| this.send(cx))),
                            ),
                    ),
            )
    }
}

impl Render for ChatView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.take_update_focus() {
            window.focus(&self.composer.focus_handle(cx), cx);
        }
        self.sync_suggestion(cx);
        // The command list for the word typed, once per frame; while it
        // shows, ↑/↓/Enter/Tab move in it.
        self.slash_now = self.slash_open(cx);
        let menu = self.slash_now.as_ref().is_some_and(|o| !o.rows.is_empty()) || (self.model_menu && !self.model_custom_on);
        self.composer.update(cx, |c, _| c.set_menu_keys(menu));
        // The text blocks register again as this frame draws them.
        self.sel.update(cx, |s, _| s.begin_frame());
        let t = cx.global::<Theme>().clone();
        // A question card is at most most of the window (the PWA's 70dvh).
        let card_max = window.viewport_size().height * 0.7;
        // Follow the newest message unless the reader scrolled away.
        self.settle_scroll();
        // A thread's start not found yet: the entries are another's.
        let unread = self.before_thread();
        let mut first: Vec<AnyElement> = self.first_rows(&t, cx);
        if !self.before.is_empty() && !unread && !self.thread_ended() {
            first.push(
                div()
                    .id("older")
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .id("older-btn")
                            .px(u(10.))
                            .h(u(28.))
                            .flex()
                            .items_center()
                            .rounded(u(RADIUS_CONTROL))
                            .text_size(u(12.))
                            .text_color(t.muted)
                            .cursor_pointer()
                            .hover(|s| s.bg(t.surface).text_color(t.text))
                            .child(if self.loading_older { "Loading…" } else { "Show earlier messages" })
                            .on_click(cx.listener(|this, _, _, cx| this.load_older(cx))),
                    )
                    .into_any_element(),
            );
        }
        let mut plans = if unread { Vec::new() } else { self.plan_entries() };
        let mut last: Vec<AnyElement> = Vec::new();
        // A bare "/model" opens the agent's picker: the chip, or the picker's
        // card, stands for it meanwhile, and the note its line once it is done.
        for (pi, p) in self.pending.iter().enumerate().filter(|(_, p)| p.text.trim() != "/model") {
            let id = SharedString::from(format!("pending{pi}"));
            let el = if p.pics.is_empty() {
                self.user_bubble(id, p.text.clone(), true, &t, cx)
            } else {
                self.pending_bubble(id, p, &t, cx)
            };
            last.push(el);
        }
        if let Some(line) = self.running_line(&t).filter(|_| !unread) {
            last.push(line);
        }
        let shell = self.shell_list(&t, cx);
        let empty_note: Option<SharedString> = if self.thread.is_some() && !(first.is_empty() && plans.is_empty() && last.is_empty() && shell.is_empty()) {
            None
        } else if unread {
            (!self.thread_ended()).then(|| "Loading…".into())
        } else if self.continued_anew() && self.entries.is_empty() {
            Some(format!("{} shows this thread again after your next message.", self.label()).into())
        } else if let Some(n) = self.update_empty_note().filter(|_| self.entries.is_empty()) {
            Some(n)
        } else if self.starting.is_some() && self.entries.is_empty() {
            Some(format!("Starting {}…", self.starting_label()).into())
        } else if self.no_session && agent_label(&self.pane_agent.0).is_some() {
            // The agent runs but has no conversation yet: a first message
            // starts one, or it waits on a question in the terminal.
            Some(no_conversation_note(&self.label(), self.update.updated).into())
        } else if let Some(note) = self.shell_empty_note() {
            Some(note.into())
        } else if self.no_session && self.shell_on() {
            None
        } else if self.no_session {
            Some("This pane runs no agent the Chat can read.".into())
        } else if self.entries.is_empty() && self.cursor.is_empty() {
            Some("Loading…".into())
        } else if self.entries.is_empty() {
            Some("No messages yet.".into())
        } else {
            None
        };
        let note = empty_note.map(|n| div().pt(u(24.)).flex().justify_center().text_size(u(13.)).text_color(t.muted).child(n).into_any_element());
        let made = |el: AnyElement, always: bool| Plan { key: 0, hash: 0, what: What::Made { el: Some(el), always }, find: false };
        plans.splice(0..0, note.into_iter().chain(first).map(|el| made(el, false)));
        // A run command's output scrolls in a box of its own.
        plans.extend(last.into_iter().map(|el| made(el, false)).chain(shell.into_iter().map(|el| made(el, true))));
        let rows = Rows {
            view: cx.entity(),
            handle: self.scroll.clone(),
            sel: self.sel.clone(),
            plans,
            max_width: column_max(&self.width),
            look: rows::mix_str(self.text_size.to_bits() as u64, &self.mono),
        };
        let modal = self.new_agent_modal(&t, cx);
        div()
            .track_focus(&self.focus)
            .key_context("ChatView")
            .on_action(cx.listener(Self::copy_selection))
            .on_action(cx.listener(Self::select_all_text))
            // A drag that started in a message's text runs on over the
            // whole Chat; the button's release ends it (or opens a link).
            .on_mouse_move(cx.listener(|this, ev: &gpui::MouseMoveEvent, _, cx| {
                if ev.pressed_button != Some(gpui::MouseButton::Left) {
                    this.end_bar_drag();
                    return;
                }
                if this.bar_drag_to(ev.position.y, cx) {
                    return;
                }
                if this.sel.update(cx, |s, _| s.drag_to(ev.position)) {
                    cx.notify();
                }
            }))
            .on_mouse_up(gpui::MouseButton::Left, cx.listener(|this, _, window, cx| {
                if this.end_bar_drag() {
                    cx.notify();
                    return;
                }
                this.selection_mouse_up(window, cx)
            }))
            .on_mouse_up_out(gpui::MouseButton::Left, cx.listener(|this, _, window, cx| {
                if this.end_bar_drag() {
                    cx.notify();
                    return;
                }
                this.selection_mouse_up(window, cx)
            }))
            // Ctrl (Cmd) held or let go: a file link's pointer follows it.
            .on_modifiers_changed(cx.listener(|_, _, _, cx| cx.notify()))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(t.chat_bg)
            .text_color(t.text)
            .text_size(u(self.text_size))
            .on_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, _, cx| {
                if ev.keystroke.key == "escape" {
                    this.close_orchestra(cx);
                    this.close_thread_list(cx);
                }
                // Ctrl+End: back to the newest message, wherever the focus is.
                if ev.keystroke.key == "end" && ev.keystroke.modifiers.control {
                    this.jump_to_latest(cx);
                    cx.stop_propagation();
                }
            }))
            .when(self.thread.is_none(), |d| d.child(self.header(&t, window.viewport_size().width * 0.95, cx)))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(
                div()
                    .id("chat-list")
                    // The reader scrolled: whether the list still follows
                    // the newest message is read from where it lands.
                    .on_scroll(cx.listener(|this, ev: &gpui::ScrollEvent, _, cx| {
                        this.scroll.wheel(ev.delta);
                        this.list_scroll.user_moved = true;
                        // The text moves from under the mouse: so does its link.
                        this.sel.update(cx, |s, _| s.hover(None));
                        cx.notify();
                    }))
                    // A press outside the text (its blocks stop the press)
                    // drops the selection.
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, window, cx| {
                        this.sel.update(cx, |s, _| s.clear());
                        window.focus(&this.focus, cx);
                        cx.notify();
                    }))
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .overflow_hidden()
                    .child(rows),
                    )
                    .children(self.selection_button(cx))
                    .child(self.link_button(cx))
                    .children(self.scrollbar(&t, cx))
                    .children(self.jump_button(&t, cx)),
            )
            .children(self.screen_card(card_max, &t, cx).map(|c| self.column(c)))
            .children(self.slash_card(card_max, &t, cx).map(|c| self.column(c)))
            .children(self.update_card(&t, cx).map(|c| self.column(c)))
            .children((!self.screen_shown() && !self.updating()).then(|| self.waiting_card(&t, cx)).flatten().map(|c| self.column(c)))
            .when(self.foot_shown(), |d| {
                d.child(self.column(match self.open_card().cloned() {
                    // The agent asks: its card takes the composer's place.
                    Some(q) => self.prompt_card(&q, card_max, &t, cx),
                    // A thread stays here: that only its terminal shows the
                    // question is said in the composer's place.
                    None if self.asks_elsewhere() => self.terminal_line(&t, cx),
                    None if unread || self.thread_ended() => div().into_any_element(),
                    None => self.composer(&t, window, cx).into_any_element(),
                }))
            })
            .children(self.copied_toast(&t))
            .children(modal)
            .children(self.image_viewer(window, &t, cx))
            .children(self.doc_viewer(window, &t, cx))
    }
}

/// The `copied` key of a copy-on-select (a message's copy button uses its
/// message's key).
const SELECTION_COPIED: &str = "\u{0}selection";

/// What a released mouse gesture copies: its selection, when copy-on-select
/// is on and the gesture selected something.
fn copy_on_release(enabled: bool, selected: Option<String>) -> Option<String> {
    selected.filter(|t| enabled && !t.is_empty())
}

/// After an answer, how long the terminal stays out of the Chat's place
/// while the agent's status still says it asks (the server's status lags
/// the dialog closing).
/// How a message goes to the pane's agent.
#[derive(Debug, PartialEq)]
pub enum SendAs {
    /// With the conversation's cursor.
    Cursor,
    /// As the first message of a Codex that has no session yet, without a
    /// cursor: the server's startingSend (agent_input_starting.go), what
    /// `termote agents send` does. Codex makes its session only once it
    /// takes a first message; the server refuses any other agent.
    Starting,
    /// Not at all: no conversation read yet, or no agent that takes one.
    Not,
}

/// cursor: the conversation's; no_session: the transcript reads none
/// (404); pane_agent: the agent the snapshot names in the pane.
pub fn send_as(cursor: &str, no_session: bool, pane_agent: &str) -> SendAs {
    if !cursor.is_empty() {
        SendAs::Cursor
    } else if no_session && pane_agent == "codex" {
        SendAs::Starting
    } else {
        SendAs::Not
    }
}

/// How long after the Chat starts following a pane (a new tab, an agent
/// just started) its reads stay quick while the pane has no session yet.
const FRESH: Duration = Duration::from_secs(60);

pub const ANSWER_HOLD: Duration = Duration::from_secs(8);
/// How long a question only the terminal shows must last before the
/// terminal takes the Chat's place: a card closing and the next one
/// opening, or a dialog still being read, shows no terminal in between.
pub const TAKEOVER_DELAY: Duration = Duration::from_millis(1500);

/// What the Chat's place shows while its agent may ask only in the terminal.
#[derive(Debug, PartialEq)]
pub enum Takeover {
    Chat,
    /// The Chat, for now: ask again after this long.
    Wait(Duration),
    Terminal,
}

/// `asking`: the agent asks something only the terminal shows (it is
/// blocked and the Chat has no card for it), since `since`; `answered`:
/// when the user last answered a question in this Chat.
pub fn terminal_takeover(asking: bool, since: Option<Instant>, answered: Option<Instant>, now: Instant) -> Takeover {
    if !asking {
        return Takeover::Chat;
    }
    let mut until = since.unwrap_or(now) + TAKEOVER_DELAY;
    if let Some(at) = answered.filter(|at| now.saturating_duration_since(*at) < ANSWER_HOLD) {
        until = until.max(at + ANSWER_HOLD);
    }
    if now >= until { Takeover::Terminal } else { Takeover::Wait(until - now) }
}

/// Whether a blocked agent's question is only in the terminal: no card
/// for it, or one the Chat cannot answer.
fn asks_in_terminal(status: &str, prompt: Option<&Prompt>) -> bool {
    status == "blocked" && prompt.is_none_or(read_only)
}

/// A card nothing in the Chat can answer: one the server cannot read
/// ("unsupported"), or one with no id and nothing to pick or fill (the
/// read-only card of a menu an agent shows while it starts, before its
/// conversation: its title and body only). Its menu is taken from the
/// terminal's screen instead (chat_view/screen.rs).
pub(super) fn read_only(q: &Prompt) -> bool {
    q.kind == "unsupported"
        || (q.prompt_id.is_empty() && q.options.is_empty() && q.steps.is_empty() && q.fields.is_none() && q.free_text.is_none())
}

/// A message sent that the transcript does not show yet, and the user
/// message that was last when it was sent.
struct Pending {
    text: String,
    after: Option<String>,
    /// Its images pasted here, by token number.
    pics: Vec<(u32, images::Shown)>,
}

/// The ids of the user's own messages, in order (a user entry of tool
/// results only is the agent's). An entry without an id goes by its time.
fn said_ids(entries: &[Entry]) -> Vec<String> {
    entries
        .iter()
        .filter(|e| e.role == "user" && e.parts.iter().any(|p| p.kind != "tool"))
        .map(|e| if e.id.is_empty() { format!("ts:{}", e.ts) } else { e.id.clone() })
        .collect()
}

/// Which pending messages the transcript shows now (chat-outgoing.ts
/// matchOutgoing): each is the first user message after the one that was
/// last when it was sent, not already another's. One sent after a message
/// the transcript no longer has (a new session) starts from the first.
fn arrived(pending: &[Pending], said: &[String]) -> Vec<bool> {
    let mut next = 0;
    pending
        .iter()
        .map(|p| {
            let from = p.after.as_ref().and_then(|a| said.iter().position(|s| s == a)).map_or(0, |i| i + 1);
            let start = next.max(from);
            if start < said.len() {
                next = start + 1;
                true
            } else {
                false
            }
        })
        .collect()
}

/// The column's max-width in px; None for full (chat-width.ts CHAT_WIDTH_PX).
fn column_max(width: &str) -> Option<f32> {
    match width {
        "narrow" => Some(640.),
        "default" => Some(768.),
        "wide" => Some(960.),
        _ => None,
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn send_as_starting_only_for_a_codex_without_a_session() {
        // A conversation read: its cursor, whatever the agent.
        assert_eq!(send_as("c1", false, "codex"), SendAs::Cursor);
        assert_eq!(send_as("c1", false, "claude"), SendAs::Cursor);
        // A Codex before its first message: sent as a starting one.
        assert_eq!(send_as("", true, "codex"), SendAs::Starting);
        // Any other agent with no session: the server refuses a starting
        // send, so nothing goes.
        assert_eq!(send_as("", true, "claude"), SendAs::Not);
        assert_eq!(send_as("", true, "opencode"), SendAs::Not);
        assert_eq!(send_as("", true, ""), SendAs::Not);
        // Still loading (no 404 yet): wait for the transcript.
        assert_eq!(send_as("", false, "codex"), SendAs::Not);
    }
    use super::*;

    #[test]
    fn running_line_without_the_agents_own_line() {
        let s = Duration::from_secs;
        // A Codex whose working line wasn't read: the turn's own clock
        assert_eq!(running_parts("Codex", None, s(0), Some(s(12))), ("Codex is working…".to_string(), vec!["12s".to_string()]));
        // Not timed yet: the label alone
        assert_eq!(running_parts("Codex", None, s(0), None), ("Codex is working…".to_string(), Vec::<String>::new()));
        // The agent's line wins, its time counted on from when it was read
        let a = termote_client::types::Activity {
            label: "Working".into(),
            elapsed: 30,
            phase: "thinking".into(),
            tokens: "1.2k".into(),
            ..Default::default()
        };
        assert_eq!(
            running_parts("Codex", Some(&a), s(2), Some(s(99))),
            ("Working…".to_string(), vec!["Thinking".to_string(), "32s".to_string(), "↓ 1.2k tokens".to_string()])
        );
        // A reply streaming with no working line (the activity has no line of
        // its own): the turn's own clock, as with none read
        let lineless = termote_client::types::Activity::default();
        assert_eq!(running_parts("Claude Code", Some(&lineless), s(2), Some(s(40))), ("Claude Code is working…".to_string(), vec!["40s".to_string()]));
    }

    #[test]
    fn chat_offered_for_agents_and_shells() {
        // An agent the Chat reads, on a server that reads agents' sessions.
        assert!(chat_offer(true, true, true, Some("claude"), "node", false).is_ok());
        assert!(chat_offer(true, false, false, Some("Codex"), "codex", false).is_ok());
        assert!(chat_offer(false, true, true, Some("claude"), "node", false).is_err());
        // An agent the Chat doesn't know: no Chat, even in a shell.
        assert!(chat_offer(true, true, true, Some("aider"), "bash", false).is_err());
        // A plain shell: commands from the Chat, with pane text and a device that types.
        assert_eq!(chat_offer(true, true, true, None, "bash", false), Ok(()));
        assert_eq!(chat_offer(false, true, true, None, "pwsh.exe", false), Ok(()));
        assert_eq!(chat_offer(true, false, true, None, "bash", false), Err("This server can't read this pane's text"));
        assert_eq!(chat_offer(true, true, false, None, "zsh", false), Err("This device is view-only"));
        // Another program: no Chat, unless it runs a command sent from the Chat.
        assert!(chat_offer(true, true, true, None, "vim", false).is_err());
        assert_eq!(chat_offer(true, true, true, None, "make", true), Ok(()));
        assert!(chat_offer(true, true, true, None, "", false).is_err());
    }

    #[test]
    fn copy_on_release_rules() {
        assert_eq!(copy_on_release(true, Some("abc".into())), Some("abc".into()));
        // Off in Settings, or a gesture that selected nothing: no copy.
        assert_eq!(copy_on_release(false, Some("abc".into())), None);
        assert_eq!(copy_on_release(true, None), None);
        assert_eq!(copy_on_release(true, Some(String::new())), None);
    }

    #[test]
    fn terminal_for_unreadable_questions() {
        let card = |json: &str| serde_json::from_str::<Prompt>(json).unwrap();
        // An old server: no card while the agent waits.
        assert!(asks_in_terminal("blocked", None));
        // A dialog the server cannot read.
        assert!(asks_in_terminal("blocked", Some(&card(r#"{"kind":"unsupported","title":"Allow?"}"#))));
        // A newer server, while an agent it starts shows a menu before its
        // conversation (Codex's update offer): a read-only card.
        let update = card(r#"{"kind":"unsupported","title":"Update available · 0.175.0 → 0.177.4","body":"Release notes: https://github.com/openai/codex/releases/latest"}"#);
        assert!(read_only(&update));
        assert!(asks_in_terminal("blocked", Some(&update)));
        // Nothing to pick, whatever its kind.
        assert!(asks_in_terminal("blocked", Some(&card(r#"{"kind":"select","title":"Pick"}"#))));
        // A question with options is the Chat's card.
        let select = card(r#"{"promptId":"p1","kind":"select","title":"Pick","options":[{"label":"A"},{"label":"B"}]}"#);
        assert!(!read_only(&select));
        assert!(!asks_in_terminal("blocked", Some(&select)));
        assert!(!asks_in_terminal("working", None));
    }

    #[test]
    fn terminal_waits_after_an_answer_and_for_a_short_gap() {
        let t0 = Instant::now();
        let s = Duration::from_secs;
        // Answered (or cancelled), the agent still shows blocked 2 s later.
        assert!(matches!(terminal_takeover(true, Some(t0), Some(t0), t0 + s(2)), Takeover::Wait(_)));
        // ...until the hold is over.
        assert_eq!(terminal_takeover(true, Some(t0), Some(t0), t0 + s(9)), Takeover::Terminal);
        // Blocked with nothing to show for 2 s, nothing answered: the terminal.
        assert_eq!(terminal_takeover(true, Some(t0), None, t0 + s(2)), Takeover::Terminal);
        // A card closed and none yet 1 s later: still the Chat, asked again in 0.5 s.
        assert_eq!(terminal_takeover(true, Some(t0), None, t0 + s(1)), Takeover::Wait(Duration::from_millis(500)));
        // The next card arrived: the Chat.
        assert_eq!(terminal_takeover(false, None, None, t0 + s(1)), Takeover::Chat);
        // An old answer does not hold a new question back.
        assert_eq!(terminal_takeover(true, Some(t0 + s(20)), Some(t0), t0 + s(22)), Takeover::Terminal);
    }

    #[test]
    fn pending_matches_by_position() {
        let p = |t: &str, a: Option<&str>| Pending { text: t.into(), after: a.map(str::to_string), pics: Vec::new() };
        let said: Vec<String> = ["u1", "u2"].iter().map(|s| s.to_string()).collect();
        // /new sent after u1 comes back as "/clear" (u2): it has arrived.
        assert_eq!(arrived(&[p("/new", Some("u1"))], &said), [true]);
        // Sent after u2: nothing after it yet.
        assert_eq!(arrived(&[p("hi", Some("u2"))], &said), [false]);
        // Two sent after u1: only one message came.
        assert_eq!(arrived(&[p("a", Some("u1")), p("b", Some("u1"))], &said), [true, false]);
        // After /clear the old ids are gone: the first message of the new session.
        assert_eq!(arrived(&[p("x", Some("old"))], &["n1".to_string()]), [true]);
        assert_eq!(arrived(&[p("x", None)], &[]), [false]);
    }

    #[test]
    fn column_widths() {
        assert_eq!(column_max("narrow"), Some(640.));
        assert_eq!(column_max("wide"), Some(960.));
        assert_eq!(column_max("full"), None);
    }

    fn part(kind: &str, tool: &str) -> Part {
        Part { kind: kind.into(), tool: tool.into(), text: "x".into(), ..Default::default() }
    }
    fn entry(role: &str, parts: Vec<Part>) -> Entry {
        Entry { role: role.into(), parts, ..Default::default() }
    }

    #[test]
    fn steps_group_into_runs() {
        let e = vec![
            entry("user", vec![part("text", "")]),
            entry("assistant", vec![part("thinking", "")]),
            entry("assistant", vec![part("tool", "Bash")]),
            // Tool results come back in a user entry: still the agent's.
            entry("user", vec![part("tool", "")]),
            entry("assistant", vec![part("text", "")]),
            entry("assistant", vec![part("thinking", "")]),
        ];
        let got: Vec<String> = items(&e)
            .iter()
            .map(|i| match i {
                Item::Entry(n) => format!("e{n}"),
                Item::Run(a, b) => format!("r{a}-{b}"),
            })
            .collect();
        // Thinking alone, with no tool, stays as entries.
        assert_eq!(got, ["e0", "r1-4", "e4", "e5"]);
        assert!(side(&e[3]) == Side::Agent);
    }

    #[test]
    fn kinds_and_summary() {
        let (bash, edit, grep, other) = (part("tool", "Bash"), part("tool", "Write"), part("tool", "WebFetch"), part("tool", "Task"));
        assert_eq!(summary(&[&bash, &bash, &edit, &grep, &other]), "2 commands, 1 edit, 1 search, 1 other step");
    }

    #[test]
    fn suggestion_rules() {
        let p = |s: &str, cut: bool, dialog: bool| AgentPrompt {
            suggestion: s.into(),
            suggestion_cut: cut,
            prompt: dialog.then(Default::default),
            ..Default::default()
        };
        assert_eq!(suggestion_of(Some(&p("Run the tests", false, false)), false), Some(("Run the tests".into(), true)));
        // Cut by the agent: shown, never taken
        assert_eq!(suggestion_of(Some(&p("Check the l…", true, false)), false), Some(("Check the l…".into(), false)));
        // Hidden while sending, with a dialog open, or when there is none
        assert_eq!(suggestion_of(Some(&p("Run", false, false)), true), None);
        assert_eq!(suggestion_of(Some(&p("Run", false, true)), false), None);
        assert_eq!(suggestion_of(Some(&p("  ", false, false)), false), None);
        assert_eq!(suggestion_of(None, false), None);
    }

    #[test]
    fn unsafe_chars_are_shown() {
        assert_eq!(visible_unsafe("a\u{202e}b\u{1b}c\nd"), "a⟨U+202E⟩b⟨U+001B⟩c↵d");
        assert_eq!(duration(74), "1m 14s");
    }

    #[test]
    fn header_items_in_order() {
        use HeaderItem::*;
        assert_eq!(header_items(true, true, false, true), [Identity, Separator, Subagents, Threads, Spacer, NewJob]);
        assert_eq!(header_items(false, false, false, true), [Identity, Spacer, NewJob]);
        assert_eq!(header_items(false, true, false, true), [Identity, Separator, Threads, Spacer, NewJob]);
        // Shell mode: no new job.
        assert_eq!(header_items(true, false, false, false), [Identity, Separator, Subagents, Spacer]);
        assert_eq!(header_items(true, true, true, true), [Identity, Separator, Subagents, Threads, Reconnecting, Spacer, NewJob]);
        assert_eq!(header_items(false, false, true, true), [Identity, Reconnecting, Spacer, NewJob]);
    }

    #[test]
    fn identity_tips() {
        use Phase::*;
        assert_eq!(identity_tip("Claude Code", "working", Runs), "Claude Code · working");
        assert_eq!(identity_tip("Claude Code", "blocked", Runs), "Claude Code · needs your answer");
        assert_eq!(identity_tip("Claude Code", "", Runs), "Claude Code · idle");
        assert_eq!(identity_tip("Claude Code", "idle", Runs), "Claude Code · idle");
        assert_eq!(identity_tip("Codex", "done", Runs), "Codex · done");
        assert_eq!(identity_tip("Codex", "error", Runs), "Codex · error");
        assert_eq!(identity_tip("Codex", "idle", Updating), "Codex · updating");
        assert_eq!(identity_tip("Codex", "", Starting), "Codex · starting");
        assert_eq!(identity_tip("", "", Shell), "Shell · commands run in this pane");
        assert_eq!(state_word("something else"), "idle");
    }

    /// The agent the header names: the transcript's only while it reads a
    /// session, an update before anything, a start while nothing else
    /// names one.
    #[test]
    fn header_agents() {
        use Phase::*;
        // A session: the transcript's agent.
        assert_eq!(header_agent("claude", false, "claude", None, None), ("claude", Runs));
        // No session read yet: the snapshot's.
        assert_eq!(header_agent("", false, "codex", None, None), ("codex", Runs));
        // 1. Claude exited (404): the old transcript's agent no longer counts.
        assert_eq!(header_agent("claude", true, "", None, None), ("", Shell));
        assert_eq!(identity_tip("", "", header_agent("claude", true, "", None, None).1), "Shell · commands run in this pane");
        // ... and Codex started next in the pane, before its first session.
        assert_eq!(header_agent("claude", true, "codex", None, None), ("codex", Runs));
        // 2. Codex away updating: the update names it, not the shell.
        assert_eq!(header_agent("", true, "", Some("codex"), None), ("codex", Updating));
        assert_eq!(header_agent("codex", false, "codex", Some("codex"), None), ("codex", Updating));
        // 3. Starting, the snapshot naming no agent yet: not the shell.
        assert_eq!(header_agent("", false, "", None, Some("claude")), ("claude", Starting));
        assert_eq!(header_agent("claude", true, "", None, Some("codex")), ("codex", Starting));
        // Once the snapshot names it, its status shows.
        assert_eq!(header_agent("", true, "codex", None, Some("codex")), ("codex", Runs));
        // An update still comes first.
        assert_eq!(header_agent("", true, "", Some("codex"), Some("claude")), ("codex", Updating));
        // Nothing: the shell.
        assert_eq!(header_agent("", false, "", None, None), ("", Shell));
        assert_eq!(header_agent("", false, "", None, Some("")), ("", Shell));
    }

    /// The dialog is "New subagent job" now: its old name is gone from the
    /// app's texts, and so is the "+" glyph of its button.
    #[test]
    fn no_new_agent_text_left() {
        fn sources(dir: &std::path::Path, out: &mut Vec<(std::path::PathBuf, String)>) {
            for e in std::fs::read_dir(dir).unwrap() {
                let p = e.unwrap().path();
                if p.is_dir() {
                    sources(&p, out);
                } else if p.extension().is_some_and(|x| x == "rs") {
                    out.push((p.clone(), std::fs::read_to_string(&p).unwrap()));
                }
            }
        }
        let mut files = Vec::new();
        sources(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
        assert!(files.len() > 10);
        let old = ["\"New", " agent\""].concat();
        // Code only: a comment may still name the dialog by its old name.
        let code = |text: &str| text.lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n");
        for (p, text) in &files {
            assert!(!code(text).contains(&old), "{} still says {old}", p.display());
        }
        let (_, orchestra) = files.iter().find(|(p, _)| p.ends_with("chat_view/orchestra.rs")).unwrap();
        assert!(!orchestra.contains(&["icon(\"", "plus\""].concat()));
    }
}

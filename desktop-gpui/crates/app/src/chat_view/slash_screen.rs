//! What a slash command shows in the agent's terminal, in the Chat
//! (docs/slash-screens.md): Claude Code's full-screen views (/mcp, /hooks,
//! /permissions…) as a card with their title, lines and rows, a click on a
//! row that only shows something moving the pointer there and pressing
//! Enter; anything else the agent waits on there as a live copy of the
//! screen with key buttons; and the output a command prints under its own
//! line (/context, /agents…) as an entry of the conversation, unless the
//! server sends that output in the transcript (caps.commandOutput,
//! command_card.rs): then it is never read off the screen, so it shows once.
//!
//! The screen is read only while it matters: for a while after a slash
//! command was sent, and while such a view or question is open and the
//! Chat shows it (the workspace reads the pane's terminal, a thread its
//! pane's text). Each key a button sends goes to this pane only, and only
//! while the screen still shows what the card shows.

use super::*;
use crate::terminal_view::{LiveRun, NOT_MOVED, SCREEN_CHANGED, ScreenRead};
use termote_term::{Confirm, LIVE_MAX, LineKind, RowTarget, ScreenCheck, ScreenView, Step, ViewLine, command_echoes, command_output, live_fingerprint, live_lines, panel_footer, screen_view, view_step};

/// How long the screen is read after a slash command was sent, for what it
/// opens or prints.
const WATCH: Duration = Duration::from_secs(12);

/// After a view the command opened closed: how long more for what it
/// prints then (/skills' "No changes").
const AFTER_VIEW: Duration = Duration::from_secs(3);

/// A view no longer read on screen: it stays this long, or until another
/// screen still shows none, so a half-drawn frame does not make it flash.
const VIEW_GONE: Duration = Duration::from_millis(400);

/// A key button's key went: the buttons wait until the screen changes, or
/// this long, so a double click sends one key.
const KEY_SETTLE: Duration = Duration::from_millis(1200);

/// How long a thread's agent has to move its pointer, and between reads.
const STEP_WAIT: Duration = Duration::from_secs(3);
const STEP_TICK: Duration = Duration::from_millis(120);
const STEP_LIMIT: usize = 120;

/// After "/login": how long the screen is read for its last step, a screen
/// waiting for Enter ("✓ Login successful. Press Enter to continue"), which
/// the agent's status may not show as a question. Signing in in a browser
/// takes a while.
const LOGIN_WATCH: Duration = Duration::from_secs(10 * 60);

/// After a message was refused because the screen is not the input box: how
/// long the screen is read for one waiting for Enter.
pub(super) const REFUSED_WATCH: Duration = Duration::from_secs(2 * 60);

/// A command's output read off the screen.
pub(super) struct SlashOutput {
    pub command: String,
    pub text: String,
    /// The user message that was last when it was sent (said_ids).
    pub after: Option<String>,
    pub id: u64,
}

#[derive(Default)]
pub(super) struct SlashScreen {
    /// The slash command sent last, while the screen is read for it.
    command: Option<String>,
    after: Option<String>,
    until: Option<Instant>,
    /// The server said the command was submitted: output under its line is
    /// its own, not an earlier run's.
    submitted: bool,
    /// The view on screen, as last read.
    view: Option<ScreenView>,
    /// A view was shown: it stays until it leaves the screen.
    view_held: bool,
    /// A numbered menu came up after the command (Codex's /permissions):
    /// its card stays until it leaves the screen.
    pub menu_held: bool,
    /// The screen's lines, for a live copy.
    live: Vec<Vec<LiveRun>>,
    /// The screen is another agent's panel (Codex's /status).
    panel: bool,
    /// A key or a click's keys are on their way, or went and the screen
    /// has not changed since.
    pressing: bool,
    /// The screen read when the last key went (its rev): another frees the
    /// buttons.
    pressed_rev: Option<u64>,
    /// Counts the keys sent: a settle timer frees only its own.
    press_no: u64,
    /// The screen when the command was sent: how many lines were the
    /// command already, and the output under the last of them. Output is
    /// this run's only when the screen shows more of them, or other output.
    baseline: Option<(usize, Option<String>)>,
    /// The last screen parsed (its rev) and what was read of it.
    parsed_rev: Option<u64>,
    parsed: Parsed,
    /// The live copy's lines, as one number (ScreenCheck::Live).
    live_fp: u64,
    /// The screen waits for Enter only (term::confirm_screen): a card with
    /// one button for it.
    confirm: Option<Confirm>,
    /// Until then the screen is read for such a screen, though the agent's
    /// status says it asks nothing (after "/login", or a refused message).
    confirm_until: Option<Instant>,
    /// The view was first missing at this screen, then.
    missing: Option<(u64, Instant)>,
    notice: Option<SharedString>,
    pub outputs: Vec<SlashOutput>,
    next_id: u64,
}

/// What one screen shows, parsed once.
#[derive(Default)]
struct Parsed {
    view: Option<ScreenView>,
    panel: bool,
    live: Vec<Vec<LiveRun>>,
    live_fp: u64,
    confirm: Option<Confirm>,
}

impl Parsed {
    fn of(read: &ScreenRead) -> Parsed {
        let lines: Vec<String> = read.text.lines().map(str::to_string).collect();
        let r = live_lines(&lines, LIVE_MAX);
        Parsed { view: screen_view(&read.text), panel: panel_footer(&read.text), live: read.rows.get(r).map(<[_]>::to_vec).unwrap_or_default(), live_fp: live_fingerprint(&read.text), confirm: termote_term::confirm_screen(&read.text) }
    }
}

/// A thread's pane text, as a screen's rev.
fn text_rev(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

/// The rows of plain text, in the theme's terminal colours.
fn plain_rows(text: &str, fg: u32) -> Vec<Vec<LiveRun>> {
    text.lines().map(|l| if l.trim().is_empty() { Vec::new() } else { vec![LiveRun { text: l.trim_end().to_string(), fg, bg: None, bold: false }] }).collect()
}

/// A run's colour.
fn rgb(c: u32) -> gpui::Hsla {
    crate::theme::color(c)
}

impl ChatView {
    /// A message was sent: a slash command's screen and output are read
    /// for a while. One timer ends the wait (and draws once more).
    pub(super) fn watch_slash(&mut self, text: &str, cx: &mut Context<Self>) {
        let Some(command) = watched_command(text).filter(|_| matches!(self.model_agent().as_str(), "claude" | "codex")) else { return };
        self.sv.command = Some(command.to_string());
        self.sv.after = said_ids(&self.entries).pop();
        self.sv.until = Some(Instant::now() + WATCH);
        self.sv.submitted = false;
        self.sv.baseline = None;
        self.sv.notice = None;
        // A new message: an answer sent before is not what the agent shows
        // next.
        self.answered_at = None;
        self.slash_timer(WATCH, cx);
        if command.split_whitespace().next() == Some("/login") {
            self.watch_confirm(LOGIN_WATCH, cx);
        }
    }

    /// The screen is read for one waiting for Enter for `wait`, whatever
    /// the agent's status says.
    pub(super) fn watch_confirm(&mut self, wait: Duration, cx: &mut Context<Self>) {
        let until = Instant::now() + wait;
        if self.sv.confirm_until.is_some_and(|u| u >= until) {
            return;
        }
        self.sv.confirm_until = Some(until);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |this, cx| {
                if this.sv.confirm_until.is_some_and(|u| Instant::now() >= u) {
                    this.sv.confirm_until = None;
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn confirm_watching(&self) -> bool {
        self.sv.confirm_until.is_some_and(|u| Instant::now() < u)
    }

    /// The server submitted the message: if it is the command waited for,
    /// its output is read from now on.
    pub(super) fn slash_submitted(&mut self, text: &str) {
        if self.sv.command.as_deref() == Some(text.trim()) {
            self.sv.submitted = true;
        }
    }

    /// The message did not go: nothing is waited for.
    pub(super) fn slash_not_sent(&mut self, text: &str) {
        if self.sv.command.as_deref() == Some(text.trim()) {
            self.sv.command = None;
            self.sv.until = None;
        }
    }

    fn slash_timer(&self, wait: Duration, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |this, cx| {
                // A view it opened keeps the command until it closes, for
                // what it prints then.
                if this.sv.until.is_some_and(|u| Instant::now() >= u) && !this.sv.view_held {
                    this.sv.until = None;
                    this.sv.command = None;
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The screen is read for a slash command sent moments ago.
    pub(super) fn slash_watching(&self) -> bool {
        self.sv.until.is_some_and(|u| Instant::now() < u)
    }

    /// The screen is read for the slash card: a command's wait, or a view
    /// or menu it opened, still open.
    pub(super) fn wants_slash_screen(&self) -> bool {
        self.slash_watching() || self.sv.view_held || self.sv.menu_held || self.sv.panel || self.confirm_watching() || self.sv.confirm.is_some()
    }

    /// The card shows the view read off the screen.
    fn slash_view_shown(&self) -> bool {
        self.sv.view.is_some() && (self.sv.view_held || self.needs_terminal()) && self.slash_may_show()
    }

    /// The server has a card for what the agent asks: it comes first.
    pub(super) fn answerable_card(&self) -> bool {
        self.open_prompt().is_some_and(|q| !super::read_only(q))
    }

    /// Nothing else holds the composer's place: no card of the server's,
    /// and no answer just sent, which the agent's status and screen lag.
    fn slash_may_show(&self) -> bool {
        !self.answerable_card() && !self.answer_pending() && !self.screen_sent()
    }

    /// The card shows a live copy: the agent waits on something only its
    /// terminal shows and nothing else reads it, or a panel opened after a
    /// command.
    fn slash_live_shown(&self) -> bool {
        !self.sv.live.is_empty() && self.sv.view.is_none() && (self.needs_terminal() || self.sv.panel) && self.slash_may_show() && !self.confirm_shown()
    }

    /// The card asks for Enter only: the screen waits for it (Claude Code's
    /// "✓ Login successful. Press Enter to continue").
    fn confirm_shown(&self) -> bool {
        self.sv.confirm.is_some() && self.sv.view.is_none() && self.agent_status() != "working" && self.slash_may_show()
    }

    /// The slash card is drawn, in the composer's place.
    pub fn slash_shown(&self) -> bool {
        !self.menu_shown() && !self.picker_quiet() && !self.updating() && (self.slash_view_shown() || self.slash_live_shown() || self.confirm_shown())
    }

    /// The pane's screen was read (the workspace's terminal; a thread's
    /// pane text, with no colours), or it is read no more (None). A screen
    /// read again with the same rev is not parsed again.
    pub fn slash_screen_read(&mut self, read: Option<&ScreenRead>, cx: &mut Context<Self>) {
        // Scrolled back, the terminal shows what was, not what is.
        let Some(read) = read.filter(|r| !r.scrolled) else {
            self.sv.parsed_rev = None;
            self.sv.missing = None;
            if self.sv.view.is_some() || !self.sv.live.is_empty() || self.sv.confirm.is_some() {
                self.sv.view = None;
                self.sv.view_held = false;
                self.sv.confirm = None;
                self.sv.live.clear();
                self.sv.panel = false;
                cx.notify();
            }
            return;
        };
        let fresh = self.sv.parsed_rev != Some(read.rev);
        if fresh {
            self.sv.parsed_rev = Some(read.rev);
            self.sv.parsed = Parsed::of(read);
            // The key that went shows: the buttons are free again.
            if self.sv.pressing && self.sv.pressed_rev.is_some_and(|r| r != read.rev) {
                self.sv.pressing = false;
                self.sv.pressed_rev = None;
                cx.notify();
            }
        }
        // What the screen showed of the command before it ran (output is
        // read off the screen only from a server that does not send it).
        let read_output = !self.command_output;
        if let Some(cmd) = self.sv.command.as_deref().filter(|_| read_output && self.sv.baseline.is_none() && !self.sv.submitted) {
            self.sv.baseline = Some((command_echoes(&read.text, cmd), command_output(&read.text, cmd)));
        }
        let mut view = self.sv.parsed.view.clone();
        // A view gone from one screen only (half drawn) stays: it goes once
        // another screen shows none either, or after a moment.
        let kept = view.is_none() && self.sv.view.is_some() && view_kept(self.sv.missing, read.rev, Instant::now());
        if kept && self.sv.missing.is_none() {
            self.sv.missing = Some((read.rev, Instant::now()));
            self.view_gone_timer(cx);
        }
        if kept {
            view = self.sv.view.clone();
        } else {
            self.sv.missing = None;
        }
        let watching = self.slash_watching();
        if view.is_some() && (watching || self.needs_terminal()) && self.slash_may_show() {
            self.sv.view_held = true;
            // The command ran: its pending bubble is the view now.
            self.slash_ran(cx);
        }
        if view.is_none() && self.sv.view_held {
            self.sv.view_held = false;
            if self.sv.command.is_some() {
                // What it prints when it closes.
                self.sv.until = Some(Instant::now() + AFTER_VIEW);
                self.slash_timer(AFTER_VIEW, cx);
            }
        }
        if let Some(cmd) = self.sv.command.clone().filter(|_| read_output && watching && self.sv.submitted && view.is_none()) {
            let text = command_output(&read.text, &cmd).filter(|text| output_is_new(self.sv.baseline.as_ref(), command_echoes(&read.text, &cmd), text));
            if let Some(text) = text {
                self.sv.next_id += 1;
                let id = self.sv.next_id;
                let after = self.sv.after.clone();
                self.sv.outputs.retain(|o| !(o.command == cmd && o.after == after));
                self.sv.outputs.push(SlashOutput { command: cmd, text, after, id });
                self.slash_ran(cx);
                self.sv.command = None;
                self.sv.until = None;
                self.stick = true;
                self.scroll.scroll_to_bottom();
            }
        }
        let panel = (watching || self.sv.panel) && self.model_agent() == "codex" && self.sv.parsed.panel;
        let (live, live_fp) = if view.is_none() && (self.needs_terminal() || panel) { (self.sv.parsed.live.clone(), self.sv.parsed.live_fp) } else { (Vec::new(), 0) };
        // A screen waiting for Enter: read while the agent asks, while one
        // is waited for, and while one is shown (until it goes).
        let confirm = self.sv.parsed.confirm.clone().filter(|_| view.is_none() && (self.needs_terminal() || self.confirm_watching() || self.sv.confirm.is_some()));
        if confirm != self.sv.confirm {
            if !self.sv.pressing {
                self.sv.notice = None;
            }
            self.sv.confirm = confirm;
            cx.notify();
        }
        if view != self.sv.view || live != self.sv.live || panel != self.sv.panel {
            if !view.as_ref().zip(self.sv.view.as_ref()).is_some_and(|(a, b)| a.same_view(b)) && !self.sv.pressing {
                self.sv.notice = None;
            }
            self.sv.view = view;
            self.sv.live = live;
            self.sv.panel = panel;
            cx.notify();
        }
        self.sv.live_fp = live_fp;
    }

    /// A view first missing from the screen: in a moment it goes, unless a
    /// screen read since showed it again (a thread's pane text may not be
    /// read again by then: nothing else would close it).
    fn view_gone_timer(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(VIEW_GONE).await;
            let _ = this.update(cx, |this, cx| {
                if this.sv.missing.take().is_none() {
                    return;
                }
                this.sv.view = None;
                if this.sv.view_held {
                    this.sv.view_held = false;
                    if this.sv.command.is_some() {
                        this.sv.until = Some(Instant::now() + AFTER_VIEW);
                        this.slash_timer(AFTER_VIEW, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The slash command sent shows on the screen: its bubble, which the
    /// transcript may never show (a view, or output Claude Code keeps out
    /// of the conversation), goes.
    fn slash_ran(&mut self, cx: &mut Context<Self>) {
        let Some(cmd) = self.sv.command.as_deref() else { return };
        let before = self.pending.len();
        self.pending.retain(|p| p.text.trim() != cmd);
        if self.pending.len() != before {
            cx.notify();
        }
    }

    /// A thread's pane text was read: what the slash card reads of it.
    pub(super) fn slash_text_read(&mut self, text: Option<&str>, cx: &mut Context<Self>) {
        let fg = cx.global::<Theme>().term.fg;
        let read = text.map(|t| ScreenRead { text: t.to_string(), rows: plain_rows(t, fg), scrolled: false, rev: text_rev(t) });
        self.slash_screen_read(read.as_ref(), cx);
    }

    /// The pane is another now: nothing of its screen is known.
    pub(super) fn forget_slash(&mut self) {
        let outputs = std::mem::take(&mut self.sv.outputs);
        let next_id = self.sv.next_id;
        self.sv = SlashScreen { outputs, next_id, ..SlashScreen::default() };
    }

    // --- keys ------------------------------------------------------------------

    /// A key button: the key goes to this pane's terminal while the Chat
    /// still shows the card and the screen still shows what it shows (the
    /// same view with the pointer on the same row; for a live copy, the
    /// same lines).
    fn slash_key(&mut self, key: &'static str, cx: &mut Context<Self>) {
        if self.sv.pressing || !self.slash_shown() {
            return;
        }
        let check = match (self.sv.view.as_ref().filter(|_| self.slash_view_shown()), self.sv.confirm.as_ref().filter(|_| self.confirm_shown())) {
            (Some(v), _) => ScreenCheck::of_view(v),
            (None, Some(c)) => ScreenCheck::Confirm(c.clone()),
            (None, None) => ScreenCheck::Live(self.sv.live_fp),
        };
        self.sv.pressing = true;
        self.sv.notice = None;
        if !self.is_thread() {
            cx.emit(ChatEvent::ScreenKey { key, check });
            cx.notify();
            return;
        }
        let (client, pane, generation) = (self.client.clone(), self.pane.clone(), self.generation);
        cx.spawn(async move |this, cx| {
            let r = async {
                let text = client.pane_text(&pane, super::screen::SCREEN_LINES).await.map_err(|e| format!("Not sent: {}", e.message))?;
                let still = this
                    .read_with(cx, |this, _| this.generation == generation && this.slash_shown())
                    .unwrap_or(false);
                if !still || !check.matches(&text.text) {
                    return Err(SCREEN_CHANGED.to_string());
                }
                let bytes = termote_term::key_bytes(&termote_term::Key { key, ..Default::default() }, false).ok_or_else(|| SCREEN_CHANGED.to_string())?;
                client.send_keys(&pane, &String::from_utf8_lossy(&bytes)).await.map_err(|e| format!("Not sent: {}", e.message))
            }
            .await;
            let _ = this.update(cx, |this, cx| this.slash_pressed(r.map_err(Into::into), cx));
        })
        .detach();
        cx.notify();
    }

    /// A row of the view clicked: the pointer to it, then Enter.
    fn slash_row(&mut self, i: usize, cx: &mut Context<Self>) {
        if self.sv.pressing || !self.slash_view_shown() {
            return;
        }
        let Some(target) = self.sv.view.as_ref().filter(|v| v.opens(i)).and_then(|v| v.target(i)) else { return };
        self.sv.pressing = true;
        self.sv.notice = None;
        if !self.is_thread() {
            cx.emit(ChatEvent::ScreenRow(target));
            cx.notify();
            return;
        }
        let (client, pane, generation) = (self.client.clone(), self.pane.clone(), self.generation);
        cx.spawn(async move |this, cx| {
            let r = thread_step(&client, &pane, &target, &this, generation, cx).await;
            let _ = this.update(cx, |this, cx| this.slash_pressed(r.map_err(Into::into), cx));
        })
        .detach();
        cx.notify();
    }

    /// How a key or a click went: Err says why nothing (more) went. Once
    /// it went, the buttons wait for the screen to change (or a moment), so
    /// a second click is not a second key on the screen the first left.
    pub fn slash_pressed(&mut self, r: Result<(), SharedString>, cx: &mut Context<Self>) {
        self.sv.press_no += 1;
        match r {
            Ok(()) => {
                self.sv.pressed_rev = self.sv.parsed_rev;
                self.sv.notice = None;
                let no = self.sv.press_no;
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(KEY_SETTLE).await;
                    let _ = this.update(cx, |this, cx| {
                        if this.sv.press_no == no && this.sv.pressing {
                            this.sv.pressing = false;
                            this.sv.pressed_rev = None;
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
            Err(why) => {
                self.sv.pressing = false;
                self.sv.pressed_rev = None;
                self.sv.notice = Some(why);
            }
        }
        cx.notify();
    }

    // --- drawing ---------------------------------------------------------------

    /// The card for the view or the live copy, in the composer's place.
    pub(super) fn slash_card(&self, max_h: gpui::Pixels, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.slash_shown() {
            return None;
        }
        if let Some(c) = self.sv.confirm.as_ref().filter(|_| self.confirm_shown()) {
            return Some(self.confirm_card(c, max_h, t, cx));
        }
        let agent = self.label();
        let pressing = self.sv.pressing;
        let mut middle: Vec<AnyElement> = Vec::new();
        let (head_text, view) = match self.sv.view.as_ref().filter(|_| self.slash_view_shown()) {
            Some(v) => (format!("{agent} shows"), Some(v)),
            None => (format!("{agent} shows this in its terminal"), None),
        };
        if let Some(v) = view {
            let title = div().text_size(u(15.)).font_weight(FontWeight::MEDIUM).child(visible_unsafe(&v.title));
            let tabs = (!v.tabs.is_empty()).then(|| {
                div().flex().flex_wrap().gap(u(6.)).children(v.tabs.iter().map(|tab| {
                    div().px(u(8.)).py(u(2.)).rounded(u(RADIUS_CONTROL)).border_1().border_color(t.border).text_size(u(12.)).text_color(t.muted).child(visible_unsafe(tab))
                }))
            });
            middle.push(div().flex().flex_col().gap(u(6.)).child(title).children(tabs).into_any_element());
            let lines: Vec<AnyElement> = v.lines.iter().enumerate().map(|(i, l)| self.view_line(v, i, l, pressing, t, cx)).collect();
            middle.push(div().flex().flex_col().gap(u(2.)).children(lines).into_any_element());
            let mut notes: Vec<&str> = Vec::new();
            if v.more {
                notes.push("More is off the screen: ↑/↓ move through it, or open the terminal.");
            }
            if v.search {
                notes.push("Searching takes typing: open the terminal for it.");
            }
            if v.rows().iter().any(|&r| !v.opens(r)) && v.selected.is_some() {
                notes.push("Rows that change something are picked in the terminal, or with the keys below.");
            }
            for n in notes {
                middle.push(div().text_size(u(12.)).text_color(t.muted).child(n).into_any_element());
            }
        } else {
            middle.push(self.live_copy(t));
        }
        if let Some(why) = self.sv.notice.clone() {
            middle.push(div().text_size(u(12.)).text_color(t.danger).child(why).into_any_element());
        }
        let header = div()
            .flex()
            .items_center()
            .gap(u(8.))
            .text_size(u(13.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(t.accent_text_sel)
            .child(icon("square-terminal", 16., t.accent))
            .child(head_text)
            .into_any_element();
        let esc_label = match view.map(|v| v.esc().to_ascii_lowercase()) {
            Some(a) if a.contains("back") => "Back (Esc)",
            Some(a) if a.contains("cancel") => "Cancel (Esc)",
            Some(_) => "Close (Esc)",
            None => "Esc",
        };
        let key = |id: &'static str, label: &'static str, key: &'static str, kind: Kind, cx: &mut Context<Self>| {
            button(id, label, kind, cx).when(pressing, |d| d.opacity(0.6)).on_click(cx.listener(move |this, _, _, cx| this.slash_key(key, cx)))
        };
        let actions = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(u(6.))
            .pt(u(10.))
            .border_t_1()
            .border_color(t.border)
            .child(key("slash-esc", esc_label, "escape", Kind::Plain, cx))
            .child(key("slash-up", "↑", "up", Kind::Ghost, cx))
            .child(key("slash-down", "↓", "down", Kind::Ghost, cx))
            .child(key("slash-left", "←", "left", Kind::Ghost, cx))
            .child(key("slash-right", "→", "right", Kind::Ghost, cx))
            .child(key("slash-enter", "Enter", "enter", Kind::Ghost, cx))
            .child(key("slash-tab", "Tab", "tab", Kind::Ghost, cx))
            .when(pressing, |d| d.child(div().text_size(u(12.)).text_color(t.muted).child("Sending…")))
            .child(div().flex_1())
            .child(
                button("slash-open-terminal", "Open terminal", Kind::Plain, cx)
                    .child(icon("square-terminal", 14., t.muted))
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::ShowTerminal))),
            );
        Some(self.card_frame("slash-card", max_h, vec![header], middle, actions.into_any_element(), t, cx))
    }

    /// The card of a screen waiting for Enter: its lines, and one button
    /// that presses Enter while the screen still shows them.
    fn confirm_card(&self, c: &Confirm, max_h: gpui::Pixels, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let pressing = self.sv.pressing;
        let header = div()
            .flex()
            .items_center()
            .gap(u(8.))
            .text_size(u(13.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(t.accent_text_sel)
            .child(icon("square-terminal", 16., t.accent))
            .child(format!("{} waits for Enter in its terminal", self.label()))
            .into_any_element();
        let mut middle: Vec<AnyElement> = Vec::new();
        if let Some(title) = &c.title {
            middle.push(div().text_size(u(15.)).font_weight(FontWeight::MEDIUM).child(visible_unsafe(title)).into_any_element());
        }
        middle.push(
            div()
                .flex()
                .flex_col()
                .gap(u(2.))
                .text_size(u(13.))
                .children(c.lines.iter().map(|l| if l.is_empty() { div().h(u(6.)) } else { div().text_color(t.text).child(visible_unsafe(l)) }))
                .child(div().pt(u(4.)).font_weight(FontWeight::MEDIUM).text_color(t.text).child(visible_unsafe(&c.prompt)))
                .into_any_element(),
        );
        if let Some(why) = self.sv.notice.clone() {
            middle.push(div().text_size(u(12.)).text_color(t.danger).child(why).into_any_element());
        }
        let actions = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(u(6.))
            .pt(u(10.))
            .border_t_1()
            .border_color(t.border)
            .child(
                button("confirm-enter", "Continue (Enter)", Kind::Primary, cx)
                    .when(pressing, |d| d.opacity(0.6))
                    .on_click(cx.listener(|this, _, _, cx| this.slash_key("enter", cx))),
            )
            .when(pressing, |d| d.child(div().text_size(u(12.)).text_color(t.muted).child("Sending…")))
            .child(div().flex_1())
            .child(
                button("confirm-open-terminal", "Open terminal", Kind::Plain, cx)
                    .child(icon("square-terminal", 14., t.muted))
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::ShowTerminal))),
            );
        self.card_frame("confirm-card", max_h, vec![header], middle, actions.into_any_element(), t, cx)
    }

    /// One line of a view: a row as a choice (clicked when it only shows
    /// something), a group's name, or text in its columns.
    fn view_line(&self, v: &ScreenView, i: usize, l: &ViewLine, pressing: bool, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let cells = |l: &ViewLine, first: gpui::Hsla| {
            let mut it = l.cells.iter();
            let name = it.next().map(|c| visible_unsafe(c)).unwrap_or_default();
            let rest: Vec<String> = it.map(|c| visible_unsafe(c)).collect();
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .gap(u(12.))
                .child(div().flex_1().min_w_0().text_color(first).child(name))
                .when(!rest.is_empty(), |d| d.child(div().flex_none().text_color(t.muted).child(rest.join(" · "))))
        };
        match l.kind {
            LineKind::Blank => div().h(u(6.)).into_any_element(),
            LineKind::Header => div().pt(u(4.)).text_size(u(12.)).font_weight(FontWeight::SEMIBOLD).text_color(t.muted).child(visible_unsafe(&l.text())).into_any_element(),
            LineKind::Detail => div().pl(u(28.)).text_size(u(12.)).text_color(t.muted).child(visible_unsafe(&l.text())).into_any_element(),
            LineKind::Text => div().flex().text_size(u(13.)).child(cells(l, t.text)).into_any_element(),
            LineKind::Row => {
                let on = v.selected == Some(i);
                let opens = v.opens(i);
                let (mark, mark_color) = match l.mark {
                    Some(m @ ('✔' | '✓')) => (m.to_string(), t.ok),
                    Some(m @ ('✘' | '✗' | '×' | '⚠')) => (m.to_string(), t.danger),
                    Some(m) => (m.to_string(), t.accent),
                    None if l.checkbox => ("☐".into(), t.muted),
                    None => (String::new(), t.muted),
                };
                div()
                    .id(SharedString::from(format!("slash-row-{i}")))
                    .flex()
                    .items_center()
                    .gap(u(8.))
                    .px(u(8.))
                    .py(u(5.))
                    .rounded(u(RADIUS_CONTROL))
                    .border_1()
                    .text_size(u(13.))
                    .map(|d| if on { d.border_color(t.accent.opacity(0.5)).bg(t.accent_soft) } else { d.border_color(gpui::transparent_black()) })
                    .child(div().w(u(14.)).flex_none().text_color(mark_color).child(mark))
                    .child(cells(l, t.text))
                    .when(opens && !pressing, |d| {
                        d.cursor_pointer().hover(|s| s.bg(t.surface)).on_click(cx.listener(move |this, _, _, cx| this.slash_row(i, cx)))
                    })
                    .when(opens, |d| d.child(icon("chevron-right", 14., t.muted)))
                    .into_any_element()
            }
        }
    }

    /// The screen's lines as the terminal draws them, read only.
    fn live_copy(&self, t: &Theme) -> AnyElement {
        let rows = self.sv.live.iter().map(|runs| {
            div().flex().h(u(17.)).children(runs.iter().map(|r| {
                div()
                    .flex_none()
                    .text_color(rgb(r.fg))
                    .when_some(r.bg, |d, bg| d.bg(rgb(bg)))
                    .when(r.bold, |d| d.font_weight(FontWeight::BOLD))
                    .child(SharedString::from(r.text.clone()))
            }))
        });
        div()
            .id("slash-live")
            .overflow_x_scroll()
            .px(u(10.))
            .py(u(8.))
            .rounded(u(RADIUS_CONTROL))
            .bg(rgb(t.term.bg))
            .font_family(self.mono.clone())
            .text_size(u(12.))
            .child(div().flex().flex_col().children(rows))
            .into_any_element()
    }

    /// Where each command output goes in the list: before the entry at the
    /// index given (entries.len(): at the end). Right after the command's own
    /// message when the transcript has it, else before the next message the
    /// user sent, else at the end; not at all when the message it follows is
    /// no longer read (another conversation).
    pub(super) fn output_places(&self) -> Vec<(usize, usize)> {
        self.sv.outputs.iter().enumerate().filter_map(|(k, o)| output_place(&self.entries, o.after.as_deref(), &o.command).map(|p| (p, k))).collect()
    }

    /// A command's output, as an entry.
    pub(super) fn output_row(&self, k: usize, t: &Theme) -> AnyElement {
        let Some(o) = self.sv.outputs.get(k) else { return div().into_any_element() };
        div()
            .flex()
            .flex_col()
            .gap(u(4.))
            .child(div().flex().items_center().gap(u(6.)).text_size(u(12.)).text_color(t.muted).child(icon("square-terminal", 13., t.muted)).child(format!("{} printed for {}", self.label(), visible_unsafe(&o.command))))
            .child(
                div()
                    .id(SharedString::from(format!("slash-out-{}", o.id)))
                    .overflow_x_scroll()
                    .px(u(10.))
                    .py(u(8.))
                    .rounded(u(RADIUS_CONTROL))
                    .border_1()
                    .border_color(t.border)
                    .bg(t.code_bg)
                    .font_family(self.mono.clone())
                    .text_size(u(12.))
                    .child(self.text(format!("slash-out-text-{}", o.id), super::prompt::visible_lines(&o.text))),
            )
            .into_any_element()
    }
}

/// The slash command a message is, when its screen and output are read
/// for: not "/model" (the chip's, or one typed): its picker has its own
/// card, and what it prints (Claude Code's "Set model to …") is in the
/// conversation already.
fn watched_command(text: &str) -> Option<&str> {
    let command = text.trim();
    (command.starts_with('/') && !command.contains('\n') && command.split_whitespace().next() != Some("/model")).then_some(command)
}

/// Output read under the command's line is this run's: the screen shows
/// more lines that are the command than when it was sent, or other output
/// under the last of them. (Before a read when it was sent, any is.)
fn output_is_new(baseline: Option<&(usize, Option<String>)>, echoes: usize, text: &str) -> bool {
    match baseline {
        Some((before, old)) => echoes > *before || old.as_deref() != Some(text),
        None => true,
    }
}

/// A view missing from the screen read now (`rev`) stays drawn: the first
/// time (`missing` None), or while it is the same screen as then and only
/// moments later.
fn view_kept(missing: Option<(u64, Instant)>, rev: u64, now: Instant) -> bool {
    match missing {
        None => true,
        Some((first, at)) => first == rev && now.saturating_duration_since(at) < VIEW_GONE,
    }
}

/// Where an output goes among `entries` (see output_places).
fn output_place(entries: &[Entry], after: Option<&str>, command: &str) -> Option<usize> {
    let start = match after {
        None => 0,
        Some(id) => entries.iter().position(|e| (if e.id.is_empty() { format!("ts:{}", e.ts) } else { e.id.clone() }) == id)? + 1,
    };
    let said = |e: &Entry| e.role == "user" && e.parts.iter().any(|p| p.kind != "tool");
    let Some((i, e)) = entries.iter().enumerate().skip(start).find(|(_, e)| said(e)) else { return Some(entries.len()) };
    let text: String = e.parts.iter().filter(|p| p.kind == "text").map(|p| p.text.as_str()).collect::<Vec<_>>().join("\n");
    Some(if text.trim() == command { i + 1 } else { i })
}

/// A thread's click on a row: the same steps as the terminal's
/// (TerminalView::step_to_row), each after reading the pane's text again.
async fn thread_step(client: &Client, pane: &str, want: &RowTarget, this: &gpui::WeakEntity<ChatView>, generation: u64, cx: &mut gpui::AsyncApp) -> Result<(), String> {
    let read = |text: &str| match screen_view(text) {
        Some(v) => (view_step(&v, want), v.selected.map(|i| (i, v.lines[i].text()))),
        None => (Step::Lost, None),
    };
    let mut last: Option<Step> = None;
    for _ in 0..STEP_LIMIT {
        let text = client.pane_text(pane, super::screen::SCREEN_LINES).await.map_err(|e| format!("Not sent: {}", e.message))?;
        if !this.read_with(cx, |this, _| this.generation == generation).unwrap_or(false) {
            return Err(SCREEN_CHANGED.into());
        }
        let (step, at) = read(&text.text);
        let key = match step {
            Step::Lost => return Err(SCREEN_CHANGED.into()),
            Step::Arrived => return client.send_keys(pane, "\r").await.map_err(|e| format!("Not sent: {}", e.message)),
            _ if last.is_some_and(|l| l != step) => return Err(NOT_MOVED.into()),
            Step::Up => "\x1b[A",
            Step::Down => "\x1b[B",
        };
        last = Some(step);
        client.send_keys(pane, key).await.map_err(|e| format!("Not sent: {}", e.message))?;
        let until = Instant::now() + STEP_WAIT;
        loop {
            cx.background_executor().timer(STEP_TICK).await;
            let now = client.pane_text(pane, super::screen::SCREEN_LINES).await.map_err(|e| format!("Not sent: {}", e.message))?;
            if read(&now.text).1 != at {
                break;
            }
            if Instant::now() >= until {
                return Err(NOT_MOVED.into());
            }
        }
    }
    Err(NOT_MOVED.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, role: &str, text: &str) -> Entry {
        Entry { id: id.into(), role: role.into(), parts: vec![Part { kind: "text".into(), text: text.into(), ..Default::default() }], ..Default::default() }
    }

    #[test]
    fn outputs_follow_their_command() {
        let mut entries = vec![entry("u1", "user", "hi"), entry("a1", "assistant", "hello")];
        // Not in the transcript (yet): at the end.
        assert_eq!(output_place(&entries, Some("u1"), "/context"), Some(2));
        // The command's own message: right after it.
        entries.push(entry("u2", "user", "/agents"));
        assert_eq!(output_place(&entries, Some("u1"), "/agents"), Some(3));
        // A later message, the command not shown: before it.
        assert_eq!(output_place(&entries, Some("u1"), "/context"), Some(2));
        entries.push(entry("a2", "assistant", "ok"));
        assert_eq!(output_place(&entries, Some("u1"), "/agents"), Some(3));
        // Another conversation: not shown.
        assert_eq!(output_place(&entries, Some("gone"), "/agents"), None);
        assert_eq!(output_place(&[], None, "/agents"), Some(0));
    }

    #[test]
    fn model_is_not_watched() {
        assert_eq!(watched_command(" /context \n".trim_end()), Some("/context"));
        assert_eq!(watched_command("/mcp"), Some("/mcp"));
        // The chip's "/model" and one typed with a model: their own card and
        // note, no output entry.
        assert_eq!(watched_command("/model"), None);
        assert_eq!(watched_command("/model sonnet"), None);
        assert_eq!(watched_command("/models"), Some("/models"));
        assert_eq!(watched_command("hello /context"), None);
        assert_eq!(watched_command("/context\nmore"), None);
    }

    #[test]
    fn a_repeated_command_waits_for_its_own_output() {
        let old = "Context usage\n 40% used".to_string();
        let before = (1, Some(old.clone()));
        // Sent again: the earlier run's output, still the last, is not taken.
        assert!(!output_is_new(Some(&before), 1, &old));
        // Its own line drawn under the old one, or other output: it is.
        assert!(output_is_new(Some(&before), 2, &old));
        assert!(output_is_new(Some(&before), 1, "Context usage\n 41% used"));
        // Nothing of it on screen when sent: what comes is its own.
        assert!(output_is_new(Some(&(0, None)), 1, &old));
        assert!(output_is_new(None, 1, &old));
    }

    #[test]
    fn a_view_missing_once_does_not_flash() {
        let t = Instant::now();
        // First missing: kept.
        assert!(view_kept(None, 7, t));
        // The same screen, moments later: still kept; later, gone.
        assert!(view_kept(Some((7, t)), 7, t + Duration::from_millis(100)));
        assert!(!view_kept(Some((7, t)), 7, t + VIEW_GONE));
        // Another screen still without it: gone.
        assert!(!view_kept(Some((7, t)), 8, t + Duration::from_millis(10)));
    }

    #[test]
    fn plain_text_rows_keep_blank_lines() {
        let rows = plain_rows("a\n\n  b  ", 7);
        assert_eq!(rows.len(), 3);
        assert!(rows[1].is_empty());
        assert_eq!(rows[2][0].text, "  b");
    }
}

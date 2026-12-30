//! A Chat that shows one thread (docs/chat-threads.md), in the thread's
//! panel: its agent's conversation from the thread's first message on, never
//! the copied history before it; its first question, sent once the agent
//! takes it; no header, model chip or agents list. It reads the pane only
//! while the panel shows it or its first question is on its way.

use super::*;
use crate::threads::{Cut, Mode, Start, Thread, even, shown_question, text_of, with_quote};
use termote_client::types::{PaneText, Transcript};

/// How long after the first question went a new agent's thread starts at its
/// first message even if it reads otherwise.
const SETTLE: Duration = Duration::from_secs(10);
/// How long a question that may have gone is looked for with the panel closed.
const WATCH: Duration = Duration::from_secs(600);

/// The thread a Chat shows.
pub(super) struct ThreadChat {
    cut: Cut,
    quote: String,
    /// Not the thread's session: the conversation it was forked from.
    parent_session: String,
    /// Its own, once known: any other's entries are not shown.
    session: String,
    /// The entries are the thread's: they can be shown.
    cut_done: bool,
    /// The first question, until the conversation has it.
    first: Option<First>,
    /// When the first question may last have gone, if it did: the thread
    /// starts where it shows.
    asked: Option<Instant>,
    polling: bool,
    /// The agent has a question open, as last told (None: not told since the
    /// pane was last read).
    asks: Option<bool>,
    ended: bool,
    /// The pane's text was read since it is polled: what its screen shows is
    /// known, or that it can't be read.
    screen_read: bool,
    /// This server has no pane text.
    no_text: bool,
    /// The thread's terminal is in the conversation's place.
    covered: bool,
    /// The panel shows the thread: a question on its screen can be answered.
    shown: bool,
}

/// A thread's first question on its way.
struct First {
    /// What is sent; None: the agent was started with it.
    message: Option<String>,
    /// Given up at.
    until: Instant,
    sending: bool,
    /// Taken by the agent, or it may have been: never sent again.
    sent: bool,
    /// The agent's input did not take the last try.
    refused: bool,
}

/// Why a thread's first question did not go.
#[derive(Clone, Debug, PartialEq)]
pub struct FirstFailed {
    pub why: String,
    /// The terminal may show why.
    pub terminal: bool,
    /// It may have gone all the same, or wait in the agent's input box.
    pub unsure: bool,
    /// Another try in the same pane would end the same way.
    pub stuck: bool,
}

/// What to do with the first question now.
#[derive(Debug, PartialEq)]
enum Step {
    Wait,
    Send,
    /// The time is up.
    GiveUp,
}

/// `ready`: the agent takes a message; `asks`: it has a card open here, which
/// the user answers first.
fn step(f: &First, ready: bool, asks: bool, now: Instant) -> Step {
    if f.sending {
        // A link that stalls never answers.
        if now >= f.until + FRESH { Step::GiveUp } else { Step::Wait }
    } else if asks {
        Step::Wait
    } else if now >= f.until {
        Step::GiveUp
    } else if ready && !f.sent && f.message.is_some() {
        Step::Send
    } else {
        Step::Wait
    }
}

/// The agent was not ready: the question goes again at the next read.
fn passing(code: Option<&str>) -> bool {
    matches!(code, Some("input_not_ready" | "input_busy" | "session_changed"))
}

/// A refused send after which the text may be in the agent's input box, or
/// sent.
fn unsure(status: u16, code: Option<&str>) -> bool {
    status >= 500 || matches!(code, Some("delivered_not_submitted" | "paste_not_confirmed"))
}

/// A Codex forked whose input took no message all this time: the server has no
/// way to tell that it is ready before its first message (docs/chat-threads.md).
fn stuck(f: &First, agent: &str, fork: bool) -> bool {
    f.refused && fork && agent == "codex"
}

/// The last answer's text, without its "Corrected message" line.
fn last_reply(entries: &[Entry]) -> Option<String> {
    entries.iter().rev().filter(|e| side(e) == Side::Agent).find_map(|e| {
        let texts = e.parts.iter().filter(|p| p.kind == "text").enumerate();
        let text = texts.map(|(i, p)| if i == 0 { corrected::split_corrected(&p.text).1 } else { &p.text }).collect::<Vec<_>>().join("\n\n");
        (!text.trim().is_empty()).then_some(text)
    })
}

impl ChatView {
    /// The Chat of a thread; it reads nothing until attached.
    pub fn for_thread(client: Client, mono: SharedString, thread: &Thread, cx: &mut Context<Self>) -> Self {
        let cut = Cut {
            first_id: thread.first_id.clone(),
            whole: thread.mode == Mode::Answer,
            quote: thread.anchor.quote.clone(),
            ..Cut::default()
        };
        let (quote, parent_session, session) = (thread.anchor.quote.clone(), thread.parent_session.clone(), thread.session.clone());
        let thread = ThreadChat { cut, quote, parent_session, session, cut_done: false, first: None, asked: None, polling: false, asks: None, ended: false, screen_read: false, no_text: false, covered: false, shown: false };
        Self::build(client, String::new(), mono, Some(thread), cx)
    }

    /// The thread's pane: its conversation is read from there. What is shown
    /// of it stays until then: a Codex continued has no conversation to read
    /// before its next message.
    pub fn attach(&mut self, pane: String, cx: &mut Context<Self>) {
        self.pane = pane;
        let Some(th) = self.thread.as_mut() else { return };
        th.polling = true;
        th.screen_read = false;
        th.asks = None;
        th.ended = false;
        // What went to another pane's agent is not looked for here.
        th.asked = None;
        let shown = if th.cut_done { std::mem::take(&mut self.entries) } else { Vec::new() };
        th.cut_done = !shown.is_empty();
        self.forget_screen();
        self.start(cx);
        self.entries = shown;
    }

    /// Whether the pane is read; what is shown and typed stays.
    pub fn set_polling(&mut self, on: bool, cx: &mut Context<Self>) {
        let Some(th) = self.thread.as_mut().filter(|th| th.polling != on) else { return };
        th.polling = on;
        th.asks = None;
        th.screen_read = false;
        self.forget_screen();
        self._tasks.clear();
        if on {
            self.poll(cx);
        }
    }

    /// The thread's terminal shows in this Chat's place, or no longer: its
    /// screen is not read for a card meanwhile.
    pub fn set_covered(&mut self, on: bool, cx: &mut Context<Self>) {
        if let Some(th) = self.thread.as_mut().filter(|th| th.covered != on) {
            th.covered = on;
            th.screen_read = false;
            self.forget_screen();
            cx.notify();
        }
    }

    /// Whether the panel with the thread is on screen.
    pub fn set_shown(&mut self, on: bool) {
        if let Some(th) = self.thread.as_mut() {
            th.shown = on;
        }
    }

    pub(super) fn is_thread(&self) -> bool {
        self.thread.is_some()
    }

    /// A thread's agent asks something there is no card for: its menu is
    /// read off the pane's text. What was read before is forgotten once it
    /// asks nothing: a later question is another one.
    pub(super) fn reads_screen(&mut self) -> bool {
        let wants = self.wants_screen_menu() && self.thread.as_ref().is_some_and(|th| th.shown);
        let Some(th) = self.thread.as_mut() else { return false };
        if !wants && th.screen_read {
            th.screen_read = false;
            self.forget_screen();
            return false;
        }
        wants && th.polling && !th.covered && !(th.no_text && th.screen_read)
    }

    /// What that read gave.
    pub(super) fn screen_was_read(&mut self, r: Result<PaneText, ApiError>, cx: &mut Context<Self>) {
        if !self.reads_screen() {
            return;
        }
        if let Some(th) = self.thread.as_mut().filter(|th| !th.screen_read) {
            th.screen_read = true;
            cx.notify();
        }
        match r {
            Ok(t) => self.on_screen_text(Some(&t.text), cx),
            Err(e) if e.status == 501 => {
                if let Some(th) = self.thread.as_mut() {
                    th.no_text = true;
                }
                self.on_screen_text(None, cx);
            }
            // A read that failed says nothing of the screen.
            Err(_) => {}
        }
    }

    /// The thread's agent is gone: the conversation stays, without a box to
    /// type in.
    pub fn set_ended(&mut self, cx: &mut Context<Self>) {
        self.set_polling(false, cx);
        if let Some(th) = self.thread.as_mut().filter(|th| !th.ended) {
            th.ended = true;
            self.status.clear();
            self.prompt = None;
            self.pane_agent = Default::default();
            cx.notify();
        }
    }

    /// The conversation of an ended thread, from the agent's history.
    pub fn show_history(&mut self, t: Transcript, cx: &mut Context<Self>) {
        self.agent = t.agent;
        self.entries = t.entries;
        self.before = t.before;
        self.error = None;
        self.cut_thread(&t.session_id, cx);
        self.stick = true;
        cx.notify();
    }

    /// Shows the first question as on its way, before its agent runs.
    pub fn expect_first(&mut self, question: &str, cx: &mut Context<Self>) {
        let Some(th) = self.thread.as_mut() else { return };
        th.cut.question = question.trim().to_string();
        th.first = Some(First { message: None, until: Instant::now() + FRESH, sending: false, sent: false, refused: false });
        cx.notify();
    }

    /// How the first question goes, once the agent's pane is known: sent as
    /// `message`, or (None) given to the agent as it started. None of `old`
    /// is the thread's; `whole`: nothing before it is in the conversation.
    pub fn deliver_first(&mut self, message: Option<String>, old: Option<HashSet<String>>, whole: bool, cx: &mut Context<Self>) {
        let Some(th) = self.thread.as_mut() else { return };
        // An earlier try that may have gone still starts the thread.
        let sent = message.is_none();
        if sent {
            th.asked = Some(Instant::now());
        }
        th.first = Some(First { message, until: Instant::now() + FRESH, sending: false, sent, refused: false });
        th.cut.whole = whole;
        if let Some(old) = old {
            th.cut.old = old;
        }
        self.fresh_until = Instant::now() + FRESH;
        self.thread_step(cx);
        cx.notify();
    }

    /// The first question did not go: the panel's box has it again. A
    /// question that went after all still starts the thread when it shows.
    pub fn drop_first(&mut self, cx: &mut Context<Self>) {
        if let Some(th) = self.thread.as_mut() {
            th.first = None;
            cx.notify();
        }
    }

    /// The first question may have gone and does not show yet: the pane is
    /// read even with the panel closed, for a while.
    pub fn seeks_first(&self) -> bool {
        self.thread.as_ref().is_some_and(|th| th.cut.first_id.is_empty() && th.asked.is_some_and(|at| at.elapsed() < WATCH))
    }

    /// `text` is not the question the thread starts with.
    pub fn asks_otherwise(&self, text: &str) -> bool {
        let Some((first, th)) = self.entries.first().zip(self.thread.as_ref()) else { return false };
        even(&shown_question(&text_of(first), &th.quote)) != even(text)
    }

    /// Puts a text typed elsewhere in the box, unless it holds one.
    pub fn keep_draft(&mut self, text: String, cx: &mut Context<Self>) {
        if self.composer.read(cx).text().is_empty() {
            self.composer.update(cx, |c, cx| c.set_text(text, cx));
        }
    }

    /// The agent takes messages (a retry asks it, rather than starting it).
    pub fn takes_messages(&self) -> bool {
        send_as(&self.cursor, self.no_session, &self.pane_agent.0) != SendAs::Not
    }

    /// The thread's entries, and whether they are all of them.
    pub fn thread_entries(&self) -> Option<(&[Entry], bool)> {
        self.thread.as_ref().filter(|th| th.cut_done).map(|_| (self.entries.as_slice(), self.before.is_empty()))
    }

    /// The thread's last reply, for the main Chat.
    pub fn last_reply(&self) -> Option<String> {
        self.thread_entries().and_then(|(entries, _)| last_reply(entries))
    }

    /// Why a thread's reply can't go into this Chat's box now: the box runs
    /// commands, or no conversation would take it, or it is not on screen.
    pub fn no_quote(&self) -> Option<&'static str> {
        if self.shell_on() || self.no_session || self.updating() || (self.cursor.is_empty() && self.pane_agent.0.is_empty()) {
            Some("Not copied: the main Chat has no agent conversation now.")
        } else if !self.foot_shown() || self.open_card().is_some() {
            Some("Not copied: the main Chat asks you something. Answer that first.")
        } else {
            None
        }
    }

    /// Adds a thread's reply to this Chat's box as a quote, after what is
    /// typed there. Nothing is sent.
    pub fn add_quote(&mut self, reply: &str, cx: &mut Context<Self>) {
        self.composer.update(cx, |c, cx| c.set_text(with_quote(&c.text(), reply), cx));
        // The caret, under a long quote.
        self.composer_scroll.scroll_to_bottom();
        cx.notify();
    }

    /// Whether the thread's agent has a question open, as the pane was last
    /// read here.
    pub fn asks(&self) -> Option<bool> {
        self.thread.as_ref().and_then(|th| th.asks)
    }

    /// The agent's activity was read: its chip may have to say that it asks.
    pub(super) fn note_asks(&mut self, cx: &mut Context<Self>) {
        let asks = Some(self.open_prompt().is_some());
        if let Some(th) = self.thread.as_mut().filter(|th| th.polling && th.asks != asks) {
            th.asks = asks;
            cx.emit(ChatEvent::ThreadRead);
        }
    }

    /// The kind of its agent, empty until it is known.
    pub fn agent(&self) -> &str {
        &self.agent
    }

    /// The session read from the pane, once it was read.
    pub fn read_session(&self) -> Option<&str> {
        (!self.cursor.is_empty() && !self.no_session && !self.update.session.is_empty()).then_some(self.update.session.as_str())
    }

    pub fn polling(&self) -> bool {
        self.thread.as_ref().is_some_and(|th| th.polling)
    }

    /// Something is typed and not sent, or not surely: a message that fails
    /// comes back to the box.
    pub fn has_draft(&self, cx: &gpui::App) -> bool {
        self.sending || !self.composer.read(cx).text().is_empty()
    }

    /// Esc in the thread's empty box.
    pub(super) fn leave_thread(&mut self, cx: &mut Context<Self>) -> bool {
        let empty = self.thread.is_some() && self.composer.read(cx).text().is_empty();
        if empty {
            cx.emit(ChatEvent::CloseThread);
        }
        empty
    }

    /// The entries are not known to be the thread's yet: none is drawn.
    pub(super) fn before_thread(&self) -> bool {
        self.thread.as_ref().is_some_and(|th| !th.cut_done) && !self.continued_anew()
    }

    /// A Codex continued and not read: the server has no session of it until
    /// it takes a message, which goes as a starting one's (startingSend).
    pub(super) fn continued_anew(&self) -> bool {
        self.thread.as_ref().is_some_and(|th| !th.ended && !th.cut.first_id.is_empty())
            && send_as(&self.cursor, self.no_session, &self.pane_agent.0) == SendAs::Starting
    }

    /// The thread's agent asks something this Chat has no card for.
    pub(super) fn asks_elsewhere(&self) -> bool {
        self.thread.is_some() && self.needs_terminal() && !self.answer_pending()
    }

    pub(super) fn terminal_line(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        // Not before its screen was read: a card may come instead.
        if !self.thread.as_ref().is_some_and(|th| th.screen_read) {
            return div().into_any_element();
        }
        div()
            .px(u(16.))
            .py(u(10.))
            .flex()
            .flex_wrap()
            .items_center()
            .gap(u(8.))
            .text_size(u(13.))
            .text_color(t.warn)
            .child(div().flex_1().min_w(u(160.)).child(format!("{} asks something only its terminal shows.", self.label())))
            .child(button("thread-asks-terminal", "Open terminal", Kind::Plain, cx).h(u(28.)).on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::ShowTerminal))))
            .into_any_element()
    }

    pub(super) fn thread_ended(&self) -> bool {
        self.thread.as_ref().is_some_and(|th| th.ended)
    }

    /// The question on its way, and what the agent does.
    pub(super) fn first_rows(&self, t: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(th) = self.thread.as_ref().filter(|th| !th.cut_done && th.first.is_some()) else { return Vec::new() };
        vec![
            self.user_bubble("first".into(), th.cut.question.clone(), true, t, cx),
            div().text_size(u(13.)).text_color(t.muted).child("Starting…").into_any_element(),
        ]
    }

    /// What a user entry's bubble shows: of the first message, the question.
    pub(super) fn bubble_text(&self, e: &Entry, text: String) -> String {
        match self.thread.as_ref() {
            Some(th) if !e.id.is_empty() && e.id == th.cut.first_id => shown_question(&text, &th.quote),
            _ => text,
        }
    }

    /// Drops what came before the thread, once its start is found.
    pub(super) fn cut_thread(&mut self, session: &str, cx: &mut Context<Self>) {
        let Some(th) = self.thread.as_mut() else { return };
        let new = th.cut.first_id.is_empty();
        if new && (th.asked.is_none() || session == th.parent_session) {
            return;
        }
        if !new && session != th.session {
            th.cut_done = false;
            return;
        }
        th.cut.settled = th.asked.is_some_and(|at| at.elapsed() >= SETTLE);
        match th.cut.find(&self.entries) {
            Start::NotYet => return,
            Start::All => {}
            Start::At(i) => {
                self.entries.drain(..i);
                self.before.clear();
            }
        }
        if !th.cut_done {
            th.cut_done = true;
            th.first = None;
            self.stick = true;
            self.scroll.scroll_to_bottom();
        }
        if new {
            th.cut.first_id = self.entries.first().map(|e| e.id.clone()).unwrap_or_default();
            let first_id = th.cut.first_id.clone();
            if !first_id.is_empty() {
                th.session = session.to_string();
                cx.emit(ChatEvent::ThreadStarted { session: session.to_string(), first_id });
            }
        }
    }

    /// Moves the first question on, after each read.
    pub(super) fn thread_step(&mut self, cx: &mut Context<Self>) {
        // A card here waits for the user, however long, and so does the
        // terminal in its place; a question that only a terminal not shown
        // has counts toward the time, as does one read off the screen while
        // the panel is closed.
        let (shown, covered) = self.thread.as_ref().map_or((false, false), |th| (th.shown, th.covered));
        let on_screen = shown && (self.screen_shown() || (covered && self.agent_status() == "blocked"));
        let asks = self.open_prompt().is_some_and(|q| !read_only(q)) || on_screen;
        let blocked = !asks && (self.open_prompt().is_some() || self.agent_status() == "blocked");
        // The screen was read too: a dialog of the agent's start comes first.
        let ready = self.prompt.is_some() && self.takes_messages() && !blocked;
        let starting = send_as(&self.cursor, self.no_session, &self.pane_agent.0) == SendAs::Starting;
        let (cursor, generation) = (self.cursor.clone(), self.generation);
        let polling = self.thread.as_ref().is_some_and(|th| th.polling);
        let label = self.label();
        let Some(th) = self.thread.as_mut().filter(|_| polling) else { return };
        let Some(f) = th.first.as_mut() else { return };
        if asks {
            f.until = Instant::now() + FRESH;
        }
        match step(f, ready, asks, Instant::now()) {
            Step::Wait => {}
            Step::GiveUp => {
                // No answer to the send: it may have gone.
                let unsure = f.sent || f.sending;
                let stuck = !unsure && !blocked && stuck(f, &self.pane_agent.0, !th.cut.whole);
                let why = if unsure {
                    "The question doesn't show in the conversation.".into()
                } else if blocked {
                    "Not sent: the agent asks something only its terminal shows. Answer it there first.".into()
                } else if stuck {
                    format!("Not sent: this {label} doesn't take the question. Start again ends it and asks a new one.")
                } else {
                    "The agent didn't start: its terminal may say why.".into()
                };
                th.first = None;
                if unsure {
                    th.asked.get_or_insert_with(Instant::now);
                }
                cx.emit(ChatEvent::FirstFailed(FirstFailed { why, terminal: true, unsure, stuck }));
                cx.notify();
            }
            Step::Send => {
                let Some(message) = f.message.clone() else { return };
                f.sending = true;
                let (client, pane, agent) = (self.client.clone(), self.pane.clone(), label);
                cx.spawn(async move |this, cx| {
                    let r = if starting {
                        client.agent_first_message(&pane, &message).await
                    } else {
                        client.agent_message_with_images(&pane, &message, &cursor, &[], &[], false).await
                    };
                    let _ = this.update(cx, |this, cx| {
                        let Some(th) = this.thread.as_mut().filter(|_| this.generation == generation) else { return };
                        let Some(f) = th.first.as_mut() else { return };
                        f.sending = false;
                        match r {
                            // No answer (0): it may have gone; the
                            // conversation says.
                            Err(e) if e.status != 0 => {
                                if e.unauthorized() {
                                    cx.emit(ChatEvent::Unauthorized);
                                }
                                let code = e.code.as_deref();
                                f.refused = matches!(code, Some("input_not_ready" | "session_changed"));
                                if !passing(code) {
                                    let n = send_notice::notice_for(code, &e.message, e.draft.as_deref(), &agent, starting);
                                    let unsure = unsure(e.status, code);
                                    if unsure {
                                        th.asked = Some(Instant::now());
                                    }
                                    // Any other error of the server's says
                                    // "Not sent", which is not known.
                                    let why = if unsure && !n.terminal { "The server could not say whether the question went.".into() } else { n.text };
                                    th.first = None;
                                    cx.emit(ChatEvent::FirstFailed(FirstFailed { why, terminal: n.terminal || unsure, unsure, stuck: false }));
                                }
                            }
                            _ => {
                                th.asked = Some(Instant::now());
                                f.sent = true;
                                f.until = Instant::now() + FRESH;
                                this.fresh_until = Instant::now() + FRESH;
                            }
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_question_waits_for_the_agent_then_goes_once() {
        let now = Instant::now();
        let mut f = First { message: Some("q".into()), until: now + FRESH, sending: false, sent: false, refused: false };
        assert_eq!(step(&f, false, false, now), Step::Wait);
        // A card of the agent's comes first, however long it takes.
        assert_eq!(step(&f, true, true, now + FRESH), Step::Wait);
        // Without one (a question only the terminal shows) the time runs.
        assert_eq!(step(&f, false, false, now + FRESH), Step::GiveUp);
        assert_eq!(step(&f, true, false, now), Step::Send);
        f.sending = true;
        assert_eq!(step(&f, true, false, now), Step::Wait);
        assert_eq!(step(&f, true, false, now + FRESH), Step::Wait);
        assert_eq!(step(&f, true, false, now + FRESH * 2), Step::GiveUp);
        // Gone: never again, and given up when it never shows.
        (f.sending, f.sent) = (false, true);
        assert_eq!(step(&f, true, false, now), Step::Wait);
        assert_eq!(step(&f, true, false, now + FRESH), Step::GiveUp);
        assert!(passing(Some("input_not_ready")) && !passing(Some("input_has_draft")) && !passing(None));
    }

    #[test]
    fn only_a_forked_codex_that_took_nothing_is_stuck() {
        let f = |refused| First { message: Some("q".into()), until: Instant::now(), sending: false, sent: false, refused };
        assert!(stuck(&f(true), "codex", true));
        assert!(!stuck(&f(false), "codex", true) && !stuck(&f(true), "claude", true) && !stuck(&f(true), "codex", false));
    }

    #[test]
    fn the_last_reply_is_the_agents_last_words() {
        let entry = |role: &str, parts: &[(&str, &str)]| Entry {
            role: role.into(),
            parts: parts.iter().map(|(kind, text)| Part { kind: (*kind).into(), text: (*text).into(), ..Default::default() }).collect(),
            ..Default::default()
        };
        let e = [
            entry("user", &[("text", "why?")]),
            entry("assistant", &[("text", "I'll look.")]),
            entry("assistant", &[("text", "**Corrected message:** (no changes)\n\nYes."), ("text", "Wait 5 s.")]),
            entry("assistant", &[("tool", "x")]),
            entry("user", &[("text", "and then?")]),
        ];
        assert_eq!(last_reply(&e).as_deref(), Some("Yes.\n\nWait 5 s."));
        assert_eq!(last_reply(&e[..1]), None);
    }

    #[test]
    fn a_question_that_may_have_gone_is_not_called_unsent() {
        assert!(unsure(502, Some("delivered_not_submitted")) && unsure(409, Some("paste_not_confirmed")) && unsure(500, None));
        assert!(!unsure(409, Some("input_has_draft")) && !unsure(403, Some("view_only")));
    }
}

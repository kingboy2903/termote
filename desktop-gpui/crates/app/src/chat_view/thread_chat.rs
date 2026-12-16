//! A Chat that shows one thread (docs/chat-threads.md), in the thread's
//! panel: its agent's conversation from the thread's first message on, never
//! the copied history before it; its first question, sent once the agent
//! takes it; no header, model chip or agents list. It reads the pane only
//! while the panel shows it or its first question is on its way.

use super::*;
use crate::threads::{Cut, Mode, Start, Thread, shown_question};
use termote_client::types::Transcript;

/// How long after the first question went the thread starts at the user's
/// first new message even if it reads otherwise.
const SETTLE: Duration = Duration::from_secs(10);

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
    /// When the first question may have gone, if it did.
    asked: Option<Instant>,
    polling: bool,
    ended: bool,
}

/// A thread's first question on its way.
struct First {
    /// What is sent; None: the agent was started with it.
    message: Option<String>,
    /// Given up at.
    until: Instant,
    sending: bool,
}

/// Why a thread's first question did not go.
#[derive(Clone, Debug, PartialEq)]
pub struct FirstFailed {
    pub why: String,
    /// The terminal may show why.
    pub terminal: bool,
}

/// What to do with the first question now.
#[derive(Debug, PartialEq)]
enum Step {
    Wait,
    Send,
    /// The time is up.
    GiveUp,
}

/// `ready`: the agent takes a message; `asks`: it has a question open, which
/// the user answers first.
fn step(f: &First, asked: bool, ready: bool, asks: bool, now: Instant) -> Step {
    if f.sending {
        // A link that stalls never answers.
        if now >= f.until + FRESH { Step::GiveUp } else { Step::Wait }
    } else if asks {
        Step::Wait
    } else if now >= f.until {
        Step::GiveUp
    } else if ready && !asked && f.message.is_some() {
        Step::Send
    } else {
        Step::Wait
    }
}

/// The agent was not ready: the question goes again at the next read.
fn passing(code: Option<&str>) -> bool {
    matches!(code, Some("input_not_ready" | "input_busy" | "session_changed"))
}

impl ChatView {
    /// The Chat of a thread; it reads nothing until attached.
    pub fn for_thread(client: Client, mono: SharedString, thread: &Thread, cx: &mut Context<Self>) -> Self {
        let cut = Cut { first_id: thread.first_id.clone(), whole: thread.mode == Mode::Answer, ..Cut::default() };
        let (quote, parent_session, session) = (thread.anchor.quote.clone(), thread.parent_session.clone(), thread.session.clone());
        let thread = ThreadChat { cut, quote, parent_session, session, cut_done: false, first: None, asked: None, polling: false, ended: false };
        Self::build(client, String::new(), mono, Some(thread), cx)
    }

    /// The thread's pane: its conversation is read from there.
    pub fn attach(&mut self, pane: String, cx: &mut Context<Self>) {
        self.pane = pane;
        if let Some(th) = self.thread.as_mut() {
            th.polling = true;
            th.ended = false;
            th.cut_done = false;
        }
        self.start(cx);
    }

    /// Whether the pane is read; what is shown and typed stays.
    pub fn set_polling(&mut self, on: bool, cx: &mut Context<Self>) {
        let Some(th) = self.thread.as_mut().filter(|th| th.polling != on) else { return };
        th.polling = on;
        self._tasks.clear();
        if on {
            self.poll(cx);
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
        th.first = Some(First { message: None, until: Instant::now() + FRESH, sending: false });
        cx.notify();
    }

    /// How the first question goes, once the agent's pane is known: sent as
    /// `message`, or (None) given to the agent as it started. None of `old`
    /// is the thread's; `whole`: nothing before it is in the conversation.
    pub fn deliver_first(&mut self, message: Option<String>, old: Option<HashSet<String>>, whole: bool, cx: &mut Context<Self>) {
        let Some(th) = self.thread.as_mut() else { return };
        th.asked = message.is_none().then(Instant::now);
        th.first = Some(First { message, until: Instant::now() + FRESH, sending: false });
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

    /// The agent takes messages (a retry asks it, rather than starting it).
    pub fn takes_messages(&self) -> bool {
        send_as(&self.cursor, self.no_session, &self.pane_agent.0) != SendAs::Not
    }

    /// The thread's entries, and whether they are all of them.
    pub fn thread_entries(&self) -> Option<(&[Entry], bool)> {
        self.thread.as_ref().filter(|th| th.cut_done).map(|_| (self.entries.as_slice(), self.before.is_empty()))
    }

    /// The session read from the pane, once it was read.
    pub fn read_session(&self) -> Option<&str> {
        (!self.cursor.is_empty() && !self.no_session && !self.update.session.is_empty()).then_some(self.update.session.as_str())
    }

    pub fn polling(&self) -> bool {
        self.thread.as_ref().is_some_and(|th| th.polling)
    }

    /// Something is typed and not sent.
    pub fn has_draft(&self, cx: &gpui::App) -> bool {
        !self.composer.read(cx).text().is_empty()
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
        self.thread.as_ref().is_some_and(|th| !th.cut_done)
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
        let asks = self.open_prompt().is_some() || self.agent_status() == "blocked";
        // The screen was read too: a dialog of the agent's start comes first.
        let ready = self.prompt.is_some() && self.takes_messages();
        let starting = send_as(&self.cursor, self.no_session, &self.pane_agent.0) == SendAs::Starting;
        let (cursor, generation) = (self.cursor.clone(), self.generation);
        let polling = self.thread.as_ref().is_some_and(|th| th.polling);
        let Some(th) = self.thread.as_mut().filter(|_| polling) else { return };
        let asked = th.asked.is_some();
        let Some(f) = th.first.as_mut() else { return };
        if asks {
            f.until = Instant::now() + FRESH;
        }
        match step(f, asked, ready, asks, Instant::now()) {
            Step::Wait => {}
            Step::GiveUp => {
                // No answer to the send: it may have gone.
                let asked = asked || f.sending;
                let why = if asked {
                    "The question doesn't show in the conversation. Check the terminal before you send it again."
                } else {
                    "The agent didn't start."
                };
                th.first = None;
                if asked {
                    th.asked.get_or_insert_with(Instant::now);
                }
                cx.emit(ChatEvent::FirstFailed(FirstFailed { why: why.into(), terminal: true }));
                cx.notify();
            }
            Step::Send => {
                let Some(message) = f.message.clone() else { return };
                f.sending = true;
                let (client, pane, agent) = (self.client.clone(), self.pane.clone(), self.label());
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
                                if !passing(e.code.as_deref()) {
                                    let n = send_notice::notice_for(e.code.as_deref(), &e.message, e.draft.as_deref(), &agent, starting);
                                    th.first = None;
                                    cx.emit(ChatEvent::FirstFailed(FirstFailed { why: n.text, terminal: n.terminal }));
                                }
                            }
                            _ => {
                                th.asked = Some(Instant::now());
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
        let mut f = First { message: Some("q".into()), until: now + FRESH, sending: false };
        assert_eq!(step(&f, false, false, false, now), Step::Wait);
        // A dialog of the agent's comes first, however long it takes.
        assert_eq!(step(&f, false, true, true, now + FRESH), Step::Wait);
        assert_eq!(step(&f, false, true, false, now), Step::Send);
        f.sending = true;
        assert_eq!(step(&f, false, true, false, now), Step::Wait);
        assert_eq!(step(&f, false, true, false, now + FRESH), Step::Wait);
        assert_eq!(step(&f, false, true, false, now + FRESH * 2), Step::GiveUp);
        // Gone: never again, and given up when it never shows.
        f.sending = false;
        assert_eq!(step(&f, true, true, false, now), Step::Wait);
        assert_eq!(step(&f, true, true, false, now + FRESH), Step::GiveUp);
        // The agent was started with it: nothing to send.
        f.message = None;
        assert_eq!(step(&f, true, true, false, now), Step::Wait);
        assert!(passing(Some("input_not_ready")) && !passing(Some("input_has_draft")) && !passing(None));
    }
}

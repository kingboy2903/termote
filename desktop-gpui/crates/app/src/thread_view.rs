//! A thread's panel beside the Chat (docs/chat-threads.md): what it is
//! about, the box for its first question, then its conversation (a ChatView
//! in thread mode). It asks nothing of the server itself: the workspace
//! starts, ends and continues the thread (workspace/threads.rs).

use crate::chat_view::ChatView;
use crate::terminal_view::TerminalView;
use crate::text_area::{TextArea, TextAreaEvent};
use crate::theme::{RADIUS_CONTROL, Theme};
use crate::threads::{Mode, Thread, first_message};
use crate::ui::{Kind, button, icon, icon_btn, tip, u};
use gpui::{AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Focusable, Pixels, ScrollHandle, SharedString, Window, div, prelude::*, relative};

pub enum ThreadViewEvent {
    Close,
    /// The first question, to send in the mode picked.
    Send { question: String, mode: Mode },
    /// The same, to a new agent: the one there takes no message.
    StartAgain { question: String, mode: Mode },
    ShowInChat,
    /// The last reply, quoted in the main message box.
    CopyToChat,
    Terminal,
    /// From the terminal back to the conversation.
    Chat,
    End,
    Continue,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stage {
    /// The first question is being written (again, after a failure).
    Asking,
    /// On its way: the conversation shows it as pending.
    Starting,
    Running,
    Ended,
    /// Ended, and being opened again.
    Continuing,
}

pub struct ThreadView {
    thread: Thread,
    chat: Entity<ChatView>,
    /// The first question, kept until the conversation has it.
    input: Entity<TextArea>,
    mode: Mode,
    /// The server can't fork: Whole conversation can't be picked.
    no_fork: bool,
    stage: Stage,
    /// Why the last thing asked for failed, and whether the terminal may say
    /// more.
    note: Option<(SharedString, bool)>,
    /// What else did not work (End, Show in chat, Copy): it says nothing of
    /// the first question.
    said: Option<SharedString>,
    /// The first question may have gone: sent again only by its button.
    unsure: bool,
    /// Its agent takes no message: only a new one, by the button, helps.
    stuck: bool,
    /// Once unsure: the thread may start with an earlier try than the box's.
    tried: bool,
    menu: bool,
    /// In the Chat's place rather than beside it.
    alone: bool,
    focus: FocusHandle,
    /// Open terminal was picked: it shows in the conversation's place until
    /// the user goes back.
    in_terminal: bool,
    /// That terminal, while the panel is on screen.
    terminal: Option<Inline>,
    _sub: gpui::Subscription,
}

/// The thread's terminal: drawn at the pane's own size, never resizing it, in
/// a box that scrolls over it.
struct Inline {
    view: Entity<TerminalView>,
    scroll: ScrollHandle,
    /// The size last drawn: a new one starts at its end, where agents ask.
    size: Option<gpui::Size<Pixels>>,
    _sub: gpui::Subscription,
}

/// What the first question goes with: nothing while the mode is a fork that
/// the server can't make.
fn picked(mode: Mode, no_fork: bool) -> Option<Mode> {
    (mode != Mode::Fork || !no_fork).then_some(mode)
}

impl EventEmitter<ThreadViewEvent> for ThreadView {}

impl Focusable for ThreadView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        if let Some(t) = &self.terminal {
            return t.view.focus_handle(cx);
        }
        match self.stage {
            Stage::Asking => self.input.focus_handle(cx),
            Stage::Running => self.chat.focus_handle(cx),
            _ => self.focus.clone(),
        }
    }
}

impl ThreadView {
    pub fn new(thread: Thread, chat: Entity<ChatView>, stage: Stage, cx: &mut Context<Self>) -> ThreadView {
        let input = cx.new(|cx| TextArea::new(cx, "Ask about this"));
        let sub = cx.subscribe(&input, |this: &mut Self, input, ev: &TextAreaEvent, cx| match ev {
            TextAreaEvent::Submit => this.send(cx),
            TextAreaEvent::Cancel if input.read(cx).text().is_empty() => cx.emit(ThreadViewEvent::Close),
            TextAreaEvent::Changed => cx.notify(),
            _ => {}
        });
        ThreadView { mode: thread.mode, no_fork: false, thread, chat, input, stage, note: None, said: None, unsure: false, stuck: false, tried: false, menu: false, alone: false, focus: cx.focus_handle(), in_terminal: false, terminal: None, _sub: sub }
    }

    pub fn chat(&self) -> &Entity<ChatView> {
        &self.chat
    }

    pub fn focused(&self, window: &Window, cx: &App) -> bool {
        self.focus.contains_focused(window, cx)
    }

    pub fn alone(&self) -> bool {
        self.alone
    }

    pub fn in_terminal(&self) -> bool {
        self.in_terminal
    }

    /// Open terminal, or back to the conversation. The terminal itself comes
    /// with `set_terminal`.
    pub fn set_in_terminal(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.in_terminal != on {
            self.in_terminal = on;
            self.menu = false;
            self.chat.update(cx, |c, cx| c.set_covered(on, cx));
            if !on {
                self.terminal = None;
            }
            cx.notify();
        }
    }

    pub fn terminal(&self) -> Option<&Entity<TerminalView>> {
        self.terminal.as_ref().map(|t| &t.view)
    }

    /// The terminal to show, or None to end its stream.
    pub fn set_terminal(&mut self, term: Option<(Entity<TerminalView>, gpui::Subscription)>, cx: &mut Context<Self>) {
        self.terminal = term.map(|(view, sub)| {
            let scroll = ScrollHandle::new();
            view.update(cx, |t, _| t.set_scroller(scroll.clone()));
            Inline { view, scroll, size: None, _sub: sub }
        });
        cx.notify();
    }

    pub fn stage(&self) -> Stage {
        self.stage
    }

    /// The first question is typed and not known to be sent.
    pub fn has_question(&self, cx: &App) -> bool {
        self.stage == Stage::Asking && !self.input.read(cx).text().trim().is_empty()
    }

    /// Why the first question did not go, as its chip says it: None when it
    /// was not tried.
    pub fn failure(&self) -> Option<bool> {
        self.note.as_ref().map(|_| self.unsure)
    }

    pub fn set_stage(&mut self, stage: Stage, cx: &mut Context<Self>) {
        if self.stage != stage {
            self.stage = stage;
            self.note = None;
            self.said = None;
            self.unsure = false;
            self.stuck = false;
            self.menu = false;
            if stage == Stage::Running {
                // An earlier try went after all: what was typed since stays.
                let text = self.input.read(cx).text();
                if std::mem::take(&mut self.tried) && !text.trim().is_empty() && self.chat.read(cx).asks_otherwise(&text) {
                    self.chat.update(cx, |c, cx| c.keep_draft(text, cx));
                }
                self.input.update(cx, |i, cx| i.set_text("", cx));
            }
            cx.notify();
        }
    }

    /// The thread as the workspace has it now.
    pub fn set_thread(&mut self, t: &Thread, cx: &mut Context<Self>) {
        if self.thread != *t {
            self.thread = t.clone();
            self.mode = t.mode;
            cx.notify();
        }
    }

    pub fn set_options(&mut self, alone: bool, enter_sends: bool, cx: &mut Context<Self>) {
        self.alone = alone;
        self.input.update(cx, |i, _| i.set_enter_sends(enter_sends));
    }

    /// What was asked for failed. A first question that did not go is in
    /// its box again.
    pub fn failed(&mut self, why: impl Into<SharedString>, terminal: bool, cx: &mut Context<Self>) {
        if self.stage == Stage::Starting {
            self.stage = Stage::Asking;
            self.chat.update(cx, |c, cx| c.drop_first(cx));
        }
        if self.stage == Stage::Continuing {
            self.stage = Stage::Ended;
        }
        self.note = Some((why.into(), terminal));
        self.unsure = false;
        self.stuck = false;
        cx.notify();
    }

    /// Something asked of the thread did not work; where its first question
    /// stands does not change.
    pub fn say(&mut self, why: String, cx: &mut Context<Self>) {
        self.said = Some(why.into());
        cx.notify();
    }

    /// After `failed`: the question may have gone all the same.
    pub fn set_unsure(&mut self) {
        (self.unsure, self.tried) = (true, true);
    }

    /// After `failed`: the same agent would not take it again.
    pub fn set_stuck(&mut self) {
        self.stuck = true;
    }

    /// After `failed`: this server can't fork, so nothing is picked until the
    /// user takes Only this answer.
    pub fn set_no_fork(&mut self, cx: &mut Context<Self>) {
        self.no_fork = true;
        cx.notify();
    }

    /// Enter: one that may have gone goes again, and an agent that takes
    /// nothing is replaced, only by the button.
    fn send(&mut self, cx: &mut Context<Self>) {
        if !self.unsure && !self.stuck {
            self.ask(cx);
        }
    }

    fn ask(&mut self, cx: &mut Context<Self>) {
        // One start at a time: a second Enter or click finds it Starting.
        if self.stage != Stage::Asking {
            return;
        }
        let question = self.input.read(cx).text().trim().to_string();
        let Some(mode) = picked(self.mode, self.no_fork).filter(|_| !question.is_empty()) else { return };
        if first_message(None, &self.thread.anchor.quote, &question).is_none() {
            self.note = Some(("The question is too long (16 KB at most).".into(), false));
            cx.notify();
            return;
        }
        self.stage = Stage::Starting;
        self.note = None;
        self.said = None;
        self.unsure = false;
        self.chat.update(cx, |c, cx| c.expect_first(&question, cx));
        cx.emit(if std::mem::take(&mut self.stuck) { ThreadViewEvent::StartAgain { question, mode } } else { ThreadViewEvent::Send { question, mode } });
        cx.notify();
    }

    fn pick(&mut self, ev: ThreadViewEvent, cx: &mut Context<Self>) {
        self.menu = false;
        self.said = None;
        cx.emit(ev);
        cx.notify();
    }

    fn header(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let running = !self.thread.pane.is_empty();
        let replied = self.thread.replies > 0;
        let dot = || div().text_color(t.subtle).child("·");
        div()
            .relative()
            .flex_none()
            .flex()
            .flex_col()
            .gap(u(6.))
            .px(u(12.))
            .py(u(8.))
            .border_b_1()
            .border_color(t.border)
            .bg(t.surface)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(4.))
                    .when(self.alone, |d| {
                        d.child(button("thread-back", "Back", Kind::Ghost, cx).h(u(28.)).px(u(8.)).on_click(cx.listener(|_, _, _, cx| cx.emit(ThreadViewEvent::Close))))
                    })
                    .child(div().flex_1().text_size(u(15.)).font_weight(gpui::FontWeight::SEMIBOLD).child("Thread"))
                    .when(running || replied, |d| {
                        d.child(icon_btn("thread-menu", "ellipsis", 28., 16., cx).tooltip(tip("More")).on_click(cx.listener(|this, _, _, cx| {
                            this.menu = !this.menu;
                            cx.notify();
                        })))
                    })
                    .when(!self.alone, |d| {
                        d.child(icon_btn("thread-close", "x", 28., 14., cx).tooltip(tip("Close")).on_click(cx.listener(|_, _, _, cx| cx.emit(ThreadViewEvent::Close))))
                    }),
            )
            .child(
                div()
                    .pl(u(8.))
                    .border_l_2()
                    .border_color(t.accent)
                    .text_size(u(14.))
                    .line_clamp(3)
                    .child(crate::chat_view::visible_unsafe(&self.thread.anchor.quote).replace('↵', " ")),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(6.))
                    .text_size(u(12.))
                    .text_color(t.muted)
                    .child(
                        div()
                            .id("thread-show")
                            .cursor_pointer()
                            .text_color(t.accent_text_sel)
                            .hover(|s| s.underline())
                            .child("Show in chat")
                            .on_click(cx.listener(|this, _, _, cx| this.pick(ThreadViewEvent::ShowInChat, cx))),
                    )
                    .when(running || self.thread.started(), |d| {
                        d.child(dot()).child(if self.thread.read_only { "Started read-only" } else { "Can edit files" })
                    })
                    .when(self.mode == Mode::Answer && (running || self.thread.started()), |d| d.child(dot()).child("This thread knows only this answer")),
            )
            .when(self.menu, |d| {
                let row = |id: &'static str, name: &str, label: &'static str, color: gpui::Hsla| {
                    let hover = t.surface;
                    div()
                        .id(id)
                        .h(u(32.))
                        .px(u(10.))
                        .flex()
                        .items_center()
                        .gap(u(8.))
                        .rounded(u(RADIUS_CONTROL))
                        .text_size(u(13.))
                        .text_color(color)
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover))
                        .child(icon(name, 14., color))
                        .child(label)
                };
                d.child(gpui::deferred(
                    div()
                        .id("thread-menu-list")
                        .absolute()
                        .top(u(38.))
                        .right(u(12.))
                        .w(u(180.))
                        .p(u(4.))
                        .occlude()
                        .rounded(u(10.))
                        .border_1()
                        .border_color(t.border_strong)
                        .bg(t.raised)
                        .shadow_lg()
                        .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                            this.menu = false;
                            cx.notify();
                        }))
                        .when(replied, |d| {
                            d.child(row("thread-copy", "copy", "Copy to main chat", t.text).on_click(cx.listener(|this, _, _, cx| this.pick(ThreadViewEvent::CopyToChat, cx))))
                        })
                        .when(running, |d| {
                            let to_chat = self.in_terminal;
                            let (name, label) = if to_chat { ("messages-square", "Back to chat") } else { ("square-terminal", "Open terminal") };
                            d.child(row("thread-terminal", name, label, t.text).on_click(cx.listener(move |this, _, _, cx| this.pick(if to_chat { ThreadViewEvent::Chat } else { ThreadViewEvent::Terminal }, cx))))
                                .child(row("thread-end", "x", "End thread", t.danger).on_click(cx.listener(|this, _, _, cx| this.pick(ThreadViewEvent::End, cx))))
                        }),
                ))
            })
            .into_any_element()
    }

    /// The terminal in the conversation's place, under its way back.
    fn terminal_box(&mut self, t: &Theme, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.in_terminal {
            return None;
        }
        let bar = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(u(8.))
            .px(u(12.))
            .py(u(6.))
            .bg(t.raised)
            .border_b_1()
            .border_color(t.border)
            .text_size(u(13.))
            .child(icon("square-terminal", 14., t.muted))
            .child(div().flex_1().text_color(t.muted).child("This thread's terminal"))
            .child(button("thread-to-chat", "Back to chat", Kind::Plain, cx).h(u(28.)).on_click(cx.listener(|this, _, _, cx| this.pick(ThreadViewEvent::Chat, cx))));
        let screen = self.terminal.as_mut().map(|term| {
            let size = term.view.update(cx, |v, _| v.screen_size(window));
            if size != term.size {
                term.size = size;
                term.scroll.scroll_to_bottom();
            }
            div()
                .id("thread-terminal-box")
                .size_full()
                .overflow_scroll()
                .track_scroll(&term.scroll)
                .child(div().min_w_full().min_h_full().map(|d| match size {
                    Some(s) => d.w(s.width).h(s.height),
                    None => d.size_full(),
                }).child(term.view.clone()))
        });
        Some(
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(bar)
                .child(div().flex_1().min_h_0().bg(t.term_bg).children(screen))
                .children(self.said_view(t).map(|n| div().px(u(12.)).py(u(6.)).child(n)))
                .into_any_element(),
        )
    }

    fn said_view(&self, t: &Theme) -> Option<AnyElement> {
        let why = self.said.clone()?;
        Some(div().flex_none().text_size(u(12.)).text_color(t.danger).child(why).into_any_element())
    }

    fn note_view(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (why, terminal) = self.note.clone()?;
        let terminal = terminal && !self.thread.pane.is_empty();
        Some(
            div()
                .flex()
                .flex_none()
                .flex_wrap()
                .items_center()
                .gap(u(8.))
                .text_size(u(12.))
                .text_color(t.danger)
                .child(div().flex_1().min_w(u(160.)).child(why))
                .when(terminal, |d| {
                    d.child(button("thread-note-terminal", "Open terminal", Kind::Plain, cx).h(u(28.)).on_click(cx.listener(|_, _, _, cx| cx.emit(ThreadViewEvent::Terminal))))
                })
                .into_any_element(),
        )
    }

    /// The first question: what the agent will know, and the box.
    fn ask_box(&self, t: &Theme, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        // A fork already made is asked again: its context is settled. One
        // that takes nothing is replaced, by either kind.
        let retry = !self.thread.pane.is_empty() && !self.stuck;
        let choice = |id: &'static str, mode: Mode, label: &'static str, detail: &'static str, cx: &mut Context<Self>| {
            let on = picked(self.mode, self.no_fork) == Some(mode);
            let off = picked(mode, self.no_fork).is_none();
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(u(8.))
                .px(u(10.))
                .py(u(6.))
                .rounded(u(RADIUS_CONTROL))
                .border_1()
                .border_color(if on { t.accent } else { t.border })
                .when(on, |d| d.bg(t.accent_soft))
                .map(|d| if off { d.opacity(0.5) } else { d.cursor_pointer() })
                .child(div().size(u(10.)).flex_none().rounded_full().border_1().border_color(if on { t.accent } else { t.border_strong }).when(on, |d| d.bg(t.accent)))
                .child(div().flex_1().min_w_0().child(div().text_size(u(13.)).child(label)).child(div().text_size(u(12.)).text_color(t.muted).child(detail)))
                .on_click(cx.listener(move |this, _, window, cx| {
                    if !off {
                        this.mode = mode;
                    }
                    window.focus(&this.input.focus_handle(cx), cx);
                    cx.notify();
                }))
        };
        let idle = self.input.read(cx).text().trim().is_empty() || picked(self.mode, self.no_fork).is_none();
        let label = match (&self.note, self.unsure) {
            (_, true) => "Send again",
            _ if self.stuck => "Start again",
            (Some(_), _) if !self.no_fork => "Try again",
            _ => "Send",
        };
        let focused = self.input.focus_handle(cx).contains_focused(window, cx);
        div()
            .id("thread-ask")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p(u(12.))
            .flex()
            .flex_col()
            .gap(u(10.))
            .when(!retry, |d| {
                d.child(div().text_size(u(12.)).text_color(t.muted).child("The new agent knows"))
                    .child(choice("thread-fork", Mode::Fork, "Whole conversation", "Everything said so far", cx))
                    .child(choice("thread-answer", Mode::Answer, "Only this answer", "Faster to start on a long conversation", cx))
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .rounded(u(10.))
                    .border_1()
                    .border_color(if focused { t.accent } else { t.border_strong })
                    .bg(t.raised)
                    .child(
                        div()
                            .id("thread-question")
                            .px(u(12.))
                            .pt(u(10.))
                            .pb(u(4.))
                            .max_h(u(200.))
                            .overflow_y_scroll()
                            // The question keeps its caret in view.
                            .track_scroll(&self.input.read(cx).scroll_handle())
                            .text_size(u(15.))
                            .line_height(relative(1.5))
                            .child(self.input.clone()),
                    )
                    .child(
                        div().flex().justify_end().p(u(6.)).child(
                            button("thread-send", label, if self.unsure { Kind::Plain } else { Kind::Primary }, cx)
                                .h(u(32.))
                                .when(idle, |d| d.opacity(0.5))
                                .on_click(cx.listener(|this, _, _, cx| this.ask(cx))),
                        ),
                    ),
            )
            .children(self.note_view(t, cx))
            .children(self.said_view(t))
            .when(self.unsure, |d| {
                d.child(div().text_size(u(12.)).text_color(t.muted).child("If it went, it shows here by itself. Send it again only if the terminal doesn't have it."))
            })
            .into_any_element()
    }
}

impl Render for ThreadView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.global::<Theme>().clone();
        // The first question went: its reply box takes the keys.
        if self.stage == Stage::Running && !self.in_terminal && self.input.focus_handle(cx).is_focused(window) {
            window.focus(&self.chat.focus_handle(cx), cx);
        }
        let terminal = self.terminal_box(&t, window, cx);
        div()
            .track_focus(&self.focus)
            .size_full()
            .min_w_0()
            .flex()
            .flex_col()
            .bg(t.chat_bg)
            .text_color(t.text)
            .when(!self.alone, |d| d.border_l_1().border_color(t.border))
            .child(self.header(&t, cx))
            .map(|d| match self.stage {
                _ if terminal.is_some() => d.children(terminal),
                Stage::Asking => d.child(self.ask_box(&t, window, cx)),
                _ => d
                    .child(div().flex_1().min_h_0().child(self.chat.clone()))
                    .children(self.note_view(&t, cx).into_iter().chain(self.said_view(&t)).map(|n| div().px(u(12.)).py(u(6.)).child(n)))
                    .when(matches!(self.stage, Stage::Ended | Stage::Continuing), |d| {
                        let busy = self.stage == Stage::Continuing;
                        d.child(
                            div()
                                .flex_none()
                                .flex()
                                .items_center()
                                .gap(u(8.))
                                .px(u(12.))
                                .py(u(8.))
                                .border_t_1()
                                .border_color(t.border)
                                .text_size(u(13.))
                                .text_color(t.muted)
                                .child(div().flex_1().child("This thread's agent has ended."))
                                .child(
                                    button("thread-continue", if busy { "Continuing…" } else { "Continue" }, Kind::Primary, cx)
                                        .h(u(32.))
                                        .when(busy, |d| d.opacity(0.5))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if this.stage == Stage::Ended {
                                                this.set_stage(Stage::Continuing, cx);
                                                cx.emit(ThreadViewEvent::Continue);
                                            }
                                        })),
                                ),
                        )
                    }),
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_this_answer_is_never_picked_for_the_user() {
        assert_eq!(picked(Mode::Fork, false), Some(Mode::Fork));
        assert_eq!(picked(Mode::Fork, true), None);
        assert_eq!(picked(Mode::Answer, true), Some(Mode::Answer));
    }
}

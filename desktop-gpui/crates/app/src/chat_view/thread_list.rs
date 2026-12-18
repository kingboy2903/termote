//! The list of a conversation's threads, on the Chat's header line
//! (docs/chat-threads.md, docs/chat-header.md): a button beside the
//! subagents one with their count, a spinner while one works (an alert while
//! one waits on the user) and a dot for a new reply, and under it each one's
//! quote, state and last reply, with End for those running. What it lists
//! and counts is worked out with the chips (place_threads), never while
//! drawing.

use super::thread_marks::{Mark, Marks, ThreadState, chip_text, new_dot};
use super::*;
use crate::ui::{ago, spin, status_color, tip, tip_text};

/// A press that closed the list is also the button's click: it does not open
/// it again.
pub(super) const SAME_PRESS: Duration = Duration::from_millis(400);

#[derive(Default)]
pub(super) struct ThreadList {
    rows: Vec<Mark>,
    /// Of the rows: those starting or working, those waiting on the user,
    /// those with a reply not shown yet (Mark::dot).
    working: usize,
    asking: usize,
    unseen: usize,
    pub(super) open: bool,
    closed_at: Option<Instant>,
}

/// The threads of the conversation on screen, the newest first, and those of
/// an earlier one of this pane (before a /clear) that still run.
fn listed(marks: &Marks, session: &str, pane: &str) -> Vec<Mark> {
    let mut rows: Vec<Mark> = marks
        .iter()
        .flat_map(|(s, list)| list.iter().filter(move |m| s == session || (m.running && m.parent_pane == pane)))
        .cloned()
        .collect();
    rows.sort_by(|a, b| (b.created_at, &b.thread).cmp(&(a.created_at, &a.thread)));
    rows
}

/// How many rows work, wait on the user, and have a new reply.
fn counts(rows: &[Mark]) -> (usize, usize, usize) {
    let working = rows.iter().filter(|m| matches!(m.state, ThreadState::Starting | ThreadState::Working)).count();
    let asking = rows.iter().filter(|m| matches!(m.state, ThreadState::Asking | ThreadState::Failed | ThreadState::Unsure)).count();
    (working, asking, rows.iter().filter(|m| m.dot()).count())
}

/// The threads button's tooltip: "Threads · 3 (1 working, 1 new reply)".
pub(super) fn threads_tip(n: usize, working: usize, asking: usize, unseen: usize) -> String {
    let mut parts = Vec::new();
    if asking > 0 {
        parts.push(format!("{asking} needs your answer"));
    }
    if working > 0 {
        parts.push(format!("{working} working"));
    }
    match unseen {
        0 => {}
        1 => parts.push("1 new reply".into()),
        u => parts.push(format!("{u} new replies")),
    }
    if parts.is_empty() { format!("Threads · {n}") } else { format!("Threads · {n} ({})", parts.join(", ")) }
}

/// A row's second line: the chip's text, and when the last reply came where
/// that does not say it.
fn row_text(m: &Mark, now: i64) -> String {
    let text = chip_text(m, now);
    if m.state == ThreadState::Idle || m.last_reply_at == 0 {
        return text;
    }
    format!("{text} · last reply {}", ago(now - m.last_reply_at))
}

impl ChatView {
    /// The threads changed, or the conversation did.
    pub(super) fn list_threads(&mut self) {
        // The session is this pane's only once it was read.
        let read = !self.cursor.is_empty() && self.thread.is_none();
        let list = &mut self.threads.list;
        list.rows = if read { listed(&self.threads.marks, &self.update.session, &self.pane) } else { Vec::new() };
        (list.working, list.asking, list.unseen) = counts(&list.rows);
        list.open &= !list.rows.is_empty();
    }

    /// Another pane's conversation is read: no list until it was.
    pub(super) fn forget_thread_list(&mut self) {
        self.threads.list = ThreadList::default();
    }

    pub(super) fn close_thread_list(&mut self, cx: &mut Context<Self>) -> bool {
        let was = std::mem::take(&mut self.threads.list.open);
        if was {
            cx.notify();
        }
        was
    }

    /// The button beside the subagents one, while there are threads, with
    /// its list under it.
    pub(super) fn thread_list_button(&self, t: &Theme, list_max: gpui::Pixels, cx: &mut Context<Self>) -> Option<AnyElement> {
        let list = &self.threads.list;
        if list.rows.is_empty() {
            return None;
        }
        let button = div()
            .id("threads-btn")
            .h(u(24.))
            .px(u(6.))
            .flex()
            .flex_none()
            .items_center()
            .gap(u(4.))
            .rounded(u(RADIUS_CONTROL))
            .cursor_pointer()
            .text_color(t.muted)
            .when(list.open, |d| d.bg(t.raised))
            .hover(|s| s.bg(t.raised))
            .tooltip(tip_text(threads_tip(list.rows.len(), list.working, list.asking, list.unseen)))
            .child(icon("messages-square", 14., t.muted))
            .child(list.rows.len().to_string())
            // One waiting on the user shows in the spinner's place.
            .when(list.asking > 0, |d| d.child(icon("circle-alert", 12., t.danger)))
            .when(list.asking == 0 && list.working > 0, |d| d.child(spin(icon("loader-circle", 12., status_color("working", t)))))
            .when(list.unseen > 0, |d| d.child(new_dot(t)))
            .on_click(cx.listener(|this, _, _, cx| {
                let list = &mut this.threads.list;
                list.open = !list.open && list.closed_at.take().is_none_or(|at| at.elapsed() > SAME_PRESS);
                if list.open {
                    this.orch.open = false;
                }
                cx.notify();
            }));
        Some(super::under_icon(button.into_any_element(), self.thread_list_popover(t, list_max, cx)))
    }

    /// The list under the button.
    fn thread_list_popover(&self, t: &Theme, list_max: gpui::Pixels, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.threads.list.open {
            return None;
        }
        let now = crate::threads::now();
        let rows: Vec<AnyElement> = self
            .threads
            .list
            .rows
            .iter()
            .map(|m| {
                let (open, end) = (m.thread.clone(), m.thread.clone());
                let hover = t.surface;
                div()
                    .px(u(4.))
                    .flex()
                    .items_center()
                    .gap(u(4.))
                    .child(
                        div()
                            .id(SharedString::from(format!("thread-row-{}", m.thread)))
                            .flex_1()
                            .min_w_0()
                            .px(u(8.))
                            .py(u(6.))
                            .rounded(u(RADIUS_CONTROL))
                            .cursor_pointer()
                            .hover(move |s| s.bg(hover))
                            .child(div().truncate().text_size(u(13.)).child(visible_unsafe(&m.anchor.quote).replace('↵', " ")))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(u(6.))
                                    .text_size(u(12.))
                                    .text_color(m.color(t))
                                    .child(div().min_w_0().truncate().child(row_text(m, now)))
                                    .when(m.dot(), |d| d.child(new_dot(t))),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.close_thread_list(cx);
                                cx.emit(ChatEvent::OpenThread(open.clone()));
                            })),
                    )
                    .when(m.running, |d| {
                        d.child(
                            button(SharedString::from(format!("thread-end-{}", m.thread)), "End", Kind::Plain, cx)
                                .h(u(28.))
                                .px(u(10.))
                                .text_size(u(12.))
                                .tooltip(tip("End this thread's agent"))
                                .on_click(cx.listener(move |_, _, _, cx| cx.emit(ChatEvent::EndThread(end.clone())))),
                        )
                    })
                    .into_any_element()
            })
            .collect();
        Some(
            div()
                .id("threads-pop")
                .w(u(380.))
                .max_w(list_max)
                .max_h(u(360.))
                .overflow_y_scroll()
                .py(u(4.))
                .rounded(u(10.))
                .border_1()
                .border_color(t.border_strong)
                .bg(t.raised)
                .shadow_lg()
                .occlude()
                .children(rows)
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    if this.close_thread_list(cx) {
                        this.threads.list.closed_at = Some(Instant::now());
                    }
                }))
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mark(thread: &str, created_at: i64, running: bool) -> Mark {
        Mark {
            thread: thread.into(),
            anchor: Default::default(),
            state: if running { ThreadState::Working } else { ThreadState::Ended },
            replies: 1,
            last_reply_at: 1000,
            created_at,
            unseen: false,
            parent_pane: "p1".into(),
            running,
        }
    }

    #[test]
    fn lists_this_conversation_and_what_still_runs_of_the_panes_last() {
        let marks = Marks::from([
            ("now".to_string(), vec![mark("a", 1, false), mark("b", 3, true)]),
            ("cleared".to_string(), vec![mark("c", 2, true), mark("d", 4, false)]),
        ]);
        let ids = |session: &str, pane: &str| listed(&marks, session, pane).into_iter().map(|m| m.thread).collect::<Vec<_>>();
        assert_eq!(ids("now", "p1"), ["b", "c", "a"]);
        assert_eq!(ids("now", "p9"), ["b", "a"]);
        assert!(ids("other", "p9").is_empty());
    }

    #[test]
    fn counts_working_asking_and_new_replies() {
        let with = |state: ThreadState, unseen: bool| Mark { state, unseen, ..mark("a", 1, true) };
        assert_eq!(counts(&[with(ThreadState::Working, false), with(ThreadState::Starting, false)]).0, 2);
        assert_eq!(counts(&[with(ThreadState::Idle, true)]).2, 1);
        assert_eq!(counts(&[with(ThreadState::Working, true)]).2, 0);
        assert_eq!(counts(&[with(ThreadState::Asking, false), with(ThreadState::Unsure, false), with(ThreadState::Ended, true)]), (0, 2, 1));
    }

    #[test]
    fn threads_tips() {
        assert_eq!(threads_tip(2, 1, 0, 0), "Threads · 2 (1 working)");
        assert_eq!(threads_tip(2, 0, 0, 1), "Threads · 2 (1 new reply)");
        assert_eq!(threads_tip(3, 0, 0, 2), "Threads · 3 (2 new replies)");
        assert_eq!(threads_tip(3, 1, 0, 1), "Threads · 3 (1 working, 1 new reply)");
        assert_eq!(threads_tip(2, 0, 0, 0), "Threads · 2");
        assert_eq!(threads_tip(3, 1, 1, 0), "Threads · 3 (1 needs your answer, 1 working)");
    }

    #[test]
    fn rows_say_the_state_and_the_last_reply() {
        assert_eq!(row_text(&mark("a", 1, true), 1180), "Working… · last reply 3 min ago");
        assert_eq!(row_text(&mark("a", 1, false), 1180), "1 reply · ended · last reply 3 min ago");
        assert_eq!(row_text(&Mark { state: ThreadState::Idle, ..mark("a", 1, true) }, 1180), "1 reply · 3 min ago");
        assert_eq!(row_text(&Mark { last_reply_at: 0, ..mark("a", 1, true) }, 1180), "Working…");
    }
}

//! The list of a conversation's threads, on the Chat's header line
//! (docs/chat-threads.md): a button with their count, and under it each one's
//! quote, state and last reply, with End for those running. What it lists is
//! worked out with the chips (place_threads), never while drawing.

use super::thread_marks::{Mark, Marks, ThreadState, chip_text, new_dot};
use super::*;
use crate::ui::{ago, tip};

/// A press that closed the list is also the button's click: it does not open
/// it again.
const SAME_PRESS: Duration = Duration::from_millis(400);

#[derive(Default)]
pub(super) struct ThreadList {
    rows: Vec<Mark>,
    open: bool,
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
        self.threads.list.rows = if read { listed(&self.threads.marks, &self.update.session, &self.pane) } else { Vec::new() };
        self.threads.list.open &= !self.threads.list.rows.is_empty();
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

    /// The button at the header's right end, while there are threads.
    pub(super) fn thread_list_button(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let list = &self.threads.list;
        if list.rows.is_empty() {
            return None;
        }
        Some(
            div()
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
                .tooltip(tip("Threads"))
                .child(icon("messages-square", 14., t.muted))
                .child(list.rows.len().to_string())
                .when(list.rows.iter().any(Mark::dot), |d| d.child(new_dot(t)))
                .on_click(cx.listener(|this, _, _, cx| {
                    let list = &mut this.threads.list;
                    list.open = !list.open && list.closed_at.take().is_none_or(|at| at.elapsed() > SAME_PRESS);
                    cx.notify();
                }))
                .into_any_element(),
        )
    }

    /// The list under the button.
    pub(super) fn thread_list_popover(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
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
                .absolute()
                .top(u(34.))
                .right(u(12.))
                .w(u(380.))
                .max_w(relative(0.95))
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
    fn rows_say_the_state_and_the_last_reply() {
        assert_eq!(row_text(&mark("a", 1, true), 1180), "Working… · last reply 3 min ago");
        assert_eq!(row_text(&mark("a", 1, false), 1180), "1 reply · ended · last reply 3 min ago");
        assert_eq!(row_text(&Mark { state: ThreadState::Idle, ..mark("a", 1, true) }, 1180), "1 reply · 3 min ago");
        assert_eq!(row_text(&Mark { last_reply_at: 0, ..mark("a", 1, true) }, 1180), "Working…");
    }
}

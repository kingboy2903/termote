//! A numbered menu read off the pane's terminal screen (Codex's "Update
//! available", a trust or sign-in screen before the conversation starts):
//! the questions the server reads no dialog of. The workspace reads the
//! screen and hands the menu here; the card takes the composer's place, and
//! a click goes back to the workspace, which sends the keys that pick the
//! option (Up or Down to it, then Enter) to the pane's terminal.

use super::*;
use super::prompt::visible_lines;
use termote_term::Choices;

#[derive(Default)]
pub(super) struct ScreenMenu {
    menu: Option<Choices>,
    /// An option was picked: wait for the menu to go or change.
    sent: bool,
    sent_at: Option<Instant>,
}

/// How long an answered menu's card stays once the menu has left the
/// screen, while the agent's status may still say it asks: the terminal
/// does not flash up in the Chat's place in between.
const SENT_GRACE: Duration = Duration::from_secs(3);

/// The same question: the cursor moving over it is no new menu.
fn same_question(a: &Choices, b: &Choices) -> bool {
    a.title == b.title && a.body == b.body && a.options == b.options
}

impl ChatView {
    /// The menu on the pane's terminal screen, or None when it shows none.
    pub fn set_screen_menu(&mut self, menu: Option<Choices>, cx: &mut Context<Self>) {
        if menu == self.screen.menu {
            return;
        }
        if menu.is_none() && self.screen.sent && self.screen.sent_at.is_some_and(|at| at.elapsed() < SENT_GRACE) {
            return;
        }
        let same = matches!((&menu, &self.screen.menu), (Some(a), Some(b)) if same_question(a, b));
        if !same {
            self.screen.sent = false;
            self.screen.sent_at = None;
        }
        self.screen.menu = menu;
        cx.notify();
    }

    /// The agent waits on a question only the terminal shows, and its
    /// screen holds a menu the Chat can offer.
    pub fn screen_shown(&self) -> bool {
        self.needs_terminal() && self.screen.menu.is_some()
    }

    /// Answered: once the grace is over, the card goes unless the screen
    /// still shows a menu (the workspace hands it over again).
    fn mark_sent(&mut self, cx: &mut Context<Self>) {
        self.screen.sent = true;
        self.screen.sent_at = Some(Instant::now());
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SENT_GRACE).await;
            let _ = this.update(cx, |this, cx| {
                if this.screen.sent && this.screen.sent_at.is_some_and(|at| at.elapsed() >= SENT_GRACE) {
                    this.screen.menu = None;
                    this.screen.sent = false;
                    this.screen.sent_at = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn screen_choose(&mut self, i: usize, cx: &mut Context<Self>) {
        if self.screen.sent {
            return;
        }
        self.mark_sent(cx);
        cx.emit(ChatEvent::ScreenChoose(i));
        cx.notify();
    }

    fn screen_cancel(&mut self, cx: &mut Context<Self>) {
        if self.screen.sent {
            return;
        }
        self.mark_sent(cx);
        cx.emit(ChatEvent::ScreenCancel);
        cx.notify();
    }

    /// The card for the screen's menu, in the composer's place.
    pub(super) fn screen_card(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.needs_terminal() {
            return None;
        }
        let c = self.screen.menu.as_ref()?;
        let agent = self.label();
        let sent = self.screen.sent;
        let title = visible_unsafe(&c.title);
        let rows: Vec<AnyElement> = c
            .options
            .iter()
            .enumerate()
            .map(|(i, label)| {
                let on = c.selected == Some(i);
                self.choice_row(SharedString::from(format!("screen-opt-{i}")), Some(i as u32 + 1), visible_unsafe(label), String::new(), on, None, false, t)
                    .when(sent, |d| d.opacity(0.6))
                    .when(!sent, |d| d.on_click(cx.listener(move |this, _, _, cx| this.screen_choose(i, cx))))
                    .into_any_element()
            })
            .collect();
        let open_terminal = button("screen-open-terminal", "Open terminal", Kind::Plain, cx)
            .child(icon("square-terminal", 14., t.muted))
            .on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::ShowTerminal)));
        let actions = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(u(8.))
            .pt(u(10.))
            .border_t_1()
            .border_color(t.border)
            .map(|d| {
                if sent {
                    d.child(div().text_size(u(13.)).text_color(t.muted).child("Answer sent…"))
                } else {
                    d.child(button("screen-cancel", "Cancel (Esc)", Kind::Ghost, cx).on_click(cx.listener(|this, _, _, cx| this.screen_cancel(cx))))
                }
            })
            .child(div().flex_1())
            .child(open_terminal);
        Some(
            div()
                .id("screen-card")
                .mx(u(16.))
                .my(u(8.))
                .p(u(12.))
                .flex()
                .flex_col()
                .gap(u(10.))
                .max_h(u(560.))
                .overflow_y_scroll()
                .rounded(u(10.))
                .border_1()
                .border_color(t.accent.opacity(0.6))
                .bg(t.raised)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(u(8.))
                        .text_size(u(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.accent_text_sel)
                        .child(div().size(u(18.)).flex().items_center().justify_center().rounded_full().bg(t.accent).text_color(t.accent_fg).text_size(u(12.)).child("?"))
                        .child(format!("{agent} is asking")),
                )
                .child(div().text_size(u(15.)).font_weight(FontWeight::MEDIUM).child(if title.is_empty() { format!("{agent} is asking") } else { title }))
                .when(!c.body.is_empty(), |d| {
                    d.child(div().text_size(u(13.)).text_color(t.muted).child(self.text("screen-body", visible_lines(&c.body))))
                })
                .child(div().flex().flex_col().gap(u(6.)).children(rows))
                .child(actions)
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn menu(selected: usize) -> Choices {
        Choices { title: "Update available".into(), body: String::new(), options: vec!["Update now".into(), "Skip".into()], selected: Some(selected) }
    }

    #[test]
    fn the_cursor_moving_is_the_same_question() {
        assert!(same_question(&menu(0), &menu(1)));
        let mut other = menu(0);
        other.title = "Trust this folder?".into();
        assert!(!same_question(&menu(0), &other));
    }
}

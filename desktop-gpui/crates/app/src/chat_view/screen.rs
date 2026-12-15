//! A numbered menu read off the pane's terminal screen (Codex's "Update
//! available", a trust or sign-in screen before the conversation starts):
//! the questions the server reads no dialog of. The workspace reads the
//! screen and hands the menu here; the card takes the composer's place, and
//! a click goes back to the workspace, which sends the keys that pick the
//! option (Up or Down to it, then Enter) to the pane's terminal.

use super::*;
use termote_term::Choices;

#[derive(Default)]
pub(super) struct ScreenMenu {
    menu: Option<Choices>,
    /// An option was picked: wait for the menu to go or change.
    sent: bool,
    sent_at: Option<Instant>,
    /// A bare "/model" was sent until then: the agent's own model picker
    /// is expected on screen, though its status may not say it asks.
    picker_until: Option<Instant>,
    /// That picker is on screen: its card shows until it goes.
    picker: bool,
    /// A row of the model picker was picked and the picker left the
    /// screen: the agent's status may still say it asks for a moment.
    closed_at: Option<Instant>,
}

/// How long a model picker is waited for after "/model" was sent.
pub(super) const PICKER_WAIT: Duration = Duration::from_secs(15);

/// A menu that is a model picker ("Select model", Codex's "Select Model and
/// Effort"): only such a menu is taken while one is expected, so a
/// numbered list in the agent's answer is not.
pub(super) fn is_model_picker(c: &Choices) -> bool {
    let t = format!("{}\n{}", c.title, c.body).to_ascii_lowercase();
    t.contains("model") || is_claude_model_picker(c)
}

/// Claude Code's model picker, where "s" picks a row for this session only.
/// Read off the screen, its question is the text block right above the
/// rows: "Select model" with its description (2.1.2xx), or, when a blank
/// line or the search box parts them, the description alone (2.1.347:
/// "Your pick is the default for new sessions. For other models, use
/// --model."). With neither read, its rows tell it: a Default row and
/// others naming Claude models. Its other model questions ("Confirm
/// switching the model", Yes / No) take Enter.
pub(super) fn is_claude_model_picker(c: &Choices) -> bool {
    let t = format!("{}\n{}", c.title, c.body).to_ascii_lowercase();
    if t.trim_start().starts_with("select model")
        || t.contains("default for new sessions")
        || t.contains("use --model")
        || t.contains("specify with --model")
    {
        return true;
    }
    let names = |o: &String| {
        let o = o.to_ascii_lowercase();
        ["opus", "sonnet", "haiku", "fable"].iter().any(|f| o.contains(f))
    };
    let default = c.options.iter().any(|o| o.trim_start().to_ascii_lowercase().starts_with("default"));
    default && c.options.iter().filter(|o| names(o)).count() >= 2
}

/// How long an answered menu's card stays once the menu has left the
/// screen, while the agent's status may still say it asks: the terminal
/// does not flash up in the Chat's place in between.
const SENT_GRACE: Duration = Duration::from_secs(3);

/// After a pick on the model picker, once it left the screen: how long a
/// status still saying the agent asks is taken for the server's lag (the
/// transcript is read every 1.5 s), not a question.
const PICKER_CLOSE_HOLD: Duration = Duration::from_secs(5);

/// The same question: the cursor moving over it is no new menu.
fn same_question(a: &Choices, b: &Choices) -> bool {
    a.title == b.title && a.body == b.body && a.options == b.options
}

impl ChatView {
    /// The menu on the pane's terminal screen, or None when it shows none.
    pub fn set_screen_menu(&mut self, menu: Option<Choices>, cx: &mut Context<Self>) {
        // While only a model picker is expected, any other menu is none.
        let menu = if self.needs_terminal() { menu } else { menu.filter(|c| self.screen.picker || (self.picker_waited() && is_model_picker(c))) };
        // A model picker, even while the status says the agent asks (the
        // server may read it as a dialog): its rows take "s".
        let picker = menu.as_ref().is_some_and(|c| !self.needs_terminal() || (self.model_agent() == "claude" && is_claude_model_picker(c)));
        if picker && !self.screen.picker {
            self.screen.picker = true;
            self.screen.picker_until = None;
        }
        if menu == self.screen.menu {
            return;
        }
        let claude_picker = self.model_agent() == "claude" && self.screen.menu.as_ref().is_some_and(is_claude_model_picker);
        if menu.is_none() && self.screen.sent && self.screen.picker && claude_picker {
            // The model picker left the screen after a pick: done, at once.
            // No grace: the screen says so, and the status's lag is held off
            // for a moment (picker_just_closed).
            self.picker_closed(cx);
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
        if menu.is_none() {
            self.screen.picker = false;
        }
        self.screen.menu = menu;
        // A model picked from the chip: its row, once the picker shows it.
        self.model_auto_pick(false, cx);
        cx.notify();
    }

    fn picker_closed(&mut self, cx: &mut Context<Self>) {
        self.screen.menu = None;
        self.screen.picker = false;
        self.screen.sent = false;
        self.screen.sent_at = None;
        self.screen.closed_at = Some(Instant::now());
        // A follow-up about the model ("Confirm switching the model") is
        // still taken for a moment.
        self.screen.picker_until = Some(Instant::now() + SENT_GRACE);
        // The hold ends by itself: drawn once more then.
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PICKER_CLOSE_HOLD).await;
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
        cx.notify();
    }

    /// A model picker was answered and left the screen moments ago: a
    /// status still saying the agent asks is the server's lag.
    pub(super) fn picker_just_closed(&self) -> bool {
        self.screen.closed_at.is_some_and(|at| at.elapsed() < PICKER_CLOSE_HOLD)
    }

    /// The agent moved on: the hold is over.
    pub(super) fn forget_picker_closed(&mut self) {
        self.screen.closed_at = None;
    }

    /// "/model" was sent: its picker is read off the screen for a while.
    pub(super) fn expect_picker(&mut self) {
        self.screen.picker_until = Some(Instant::now() + PICKER_WAIT);
    }

    /// The menu read off the screen, and whether a pick was just sent.
    pub(super) fn screen_menu(&self) -> Option<&Choices> {
        self.screen.menu.as_ref()
    }

    pub(super) fn screen_sent(&self) -> bool {
        self.screen.sent
    }

    fn picker_waited(&self) -> bool {
        self.screen.picker_until.is_some_and(|t| Instant::now() < t)
    }

    /// The workspace reads the pane's screen for a menu: the agent asks
    /// something only the terminal shows, or a model picker is expected or
    /// shown.
    pub fn wants_screen_menu(&self) -> bool {
        self.needs_terminal() || self.screen.picker || self.picker_waited()
    }

    /// The screen's menu is offered as a card.
    fn screen_asks(&self) -> bool {
        self.needs_terminal() || self.screen.picker
    }

    /// The agent waits on a question only the terminal shows, and its
    /// screen holds a menu the Chat can offer.
    pub fn screen_shown(&self) -> bool {
        self.screen_asks() && self.screen.menu.is_some()
    }

    /// Answered: once the grace is over, the card goes unless the screen
    /// still shows a menu (the workspace hands it over again).
    fn mark_sent(&mut self, cx: &mut Context<Self>) {
        self.note_answer();
        self.screen.sent = true;
        self.screen.sent_at = Some(Instant::now());
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SENT_GRACE).await;
            let _ = this.update(cx, |this, cx| {
                if this.screen.sent && this.screen.sent_at.is_some_and(|at| at.elapsed() >= SENT_GRACE) {
                    this.screen.menu = None;
                    this.screen.picker = false;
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
        // Claude Code's own model picker: "s" on the row, this session only
        // (Enter would also save it as the default for new sessions).
        if self.session_only_picker() {
            let name = self.screen.menu.as_ref().and_then(|c| c.options.get(i)).map(|o| super::model::option_name(o));
            self.choose_session_only(i, name, cx);
            return;
        }
        self.mark_sent(cx);
        cx.emit(ChatEvent::ScreenChoose(i));
        cx.notify();
    }

    /// The card shows Claude Code's model picker (opened by the chip's
    /// "All models…" or a quick pick), not some other question.
    pub(super) fn session_only_picker(&self) -> bool {
        self.screen.picker && self.model_agent() == "claude" && self.screen.menu.as_ref().is_some_and(is_claude_model_picker)
    }

    /// Picks row i of the model picker with "s"; the chip shows the model
    /// at once, when its name is known.
    pub(super) fn choose_session_only(&mut self, i: usize, name: Option<String>, cx: &mut Context<Self>) {
        self.mark_sent(cx);
        self.model_switch_picked(name, cx);
        cx.emit(ChatEvent::ScreenChooseSessionOnly(i));
        cx.notify();
    }

    fn screen_cancel(&mut self, cx: &mut Context<Self>) {
        if self.screen.sent {
            return;
        }
        // The picker left: a quick pick waiting on it is off.
        self.model_switch_failed(None, cx);
        self.mark_sent(cx);
        cx.emit(ChatEvent::ScreenCancel);
        cx.notify();
    }

    /// The card for the screen's menu, in the composer's place.
    pub(super) fn screen_card(&self, max_h: gpui::Pixels, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        // The chip picks its row by itself: no card meanwhile.
        if !self.screen_asks() || self.auto_picking() {
            return None;
        }
        let c = self.screen.menu.as_ref()?;
        let agent = self.label();
        let sent = self.screen.sent;
        // The screen's own text first; else the server's read-only card of
        // the same dialog (its title and body), when it sent one.
        let server = self.open_prompt().filter(|q| super::read_only(q));
        let title = visible_unsafe(if c.title.is_empty() { server.map_or("", |q| q.title.as_str()) } else { &c.title });
        let body = if c.body.is_empty() && c.title.is_empty() { server.map_or("", |q| q.body.as_str()).to_string() } else { c.body.clone() };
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
            .when(!sent && self.session_only_picker(), |d| d.child(div().text_size(u(12.)).text_color(t.muted).child("For this session only")))
            .child(div().flex_1())
            .child(open_terminal);
        let header = div()
            .flex()
            .items_center()
            .gap(u(8.))
            .text_size(u(13.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(t.accent_text_sel)
            .child(div().size(u(18.)).flex().items_center().justify_center().rounded_full().bg(t.accent).text_color(t.accent_fg).text_size(u(12.)).child("?"))
            .child(format!("{agent} is asking"))
            .into_any_element();
        let mut middle: Vec<AnyElement> = vec![div().text_size(u(15.)).font_weight(FontWeight::MEDIUM).child(if title.is_empty() { format!("{agent} is asking") } else { title }).into_any_element()];
        if !body.is_empty() {
            middle.push(self.body_box("screen-body".into(), &body, false, t, cx));
        }
        middle.push(div().flex().flex_col().gap(u(6.)).children(rows).into_any_element());
        Some(self.card_frame("screen-card", max_h, vec![header], middle, actions.into_any_element(), t, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn menu(selected: usize) -> Choices {
        Choices { title: "Update available".into(), body: String::new(), options: vec!["Update now".into(), "Skip".into()], selected: Some(selected) }
    }

    #[test]
    fn only_claude_codes_select_model_takes_s() {
        let mut c = menu(0);
        c.title = "Select model".into();
        assert!(is_claude_model_picker(&c));
        c.title = "Confirm switching the model".into();
        assert!(!is_claude_model_picker(&c));
        assert!(is_model_picker(&c));
    }

    /// Claude Code 2.1.347's /model picker as the screen shows it: the
    /// description, parted from "Select model" by the search box, is the
    /// question read; the current row is ticked.
    const PICKER_2_1_347: &str = "> /model\n\n Select model\n ╭──────────────────────────────╮\n │ ⌕ Search models…             │\n ╰──────────────────────────────╯\n Your pick is the default for new sessions. For other models, use --model.\n\n   1. Default (recommended)  Opus 5.5 · For complex work and everyday tasks\n ❯ 2. Opus 5.5 ✔             For complex work and everyday tasks\n   3. Fable 5.2              For your toughest challenges\n   4. Sonnet 5.5             Most efficient for simpler tasks\n   5. Haiku 5.5              Fastest for quick answers\n\n Enter to set as default · s this session only · Esc to exit\n";

    #[test]
    fn claude_code_2_1_347_picker_takes_s() {
        let c = termote_term::screen_choices(PICKER_2_1_347).unwrap();
        assert_eq!(c.title, "Your pick is the default for new sessions. For other models, use --model.");
        assert_eq!(c.options.len(), 5);
        assert_eq!(c.selected, Some(1));
        assert!(is_claude_model_picker(&c));
        assert!(is_model_picker(&c));
        // "Select model" right above the rows, after a blank line, or no
        // question read at all: still the picker.
        let rows = &PICKER_2_1_347[PICKER_2_1_347.find("   1.").unwrap()..];
        let titled = format!("> /model\n\n Select model\n\n{rows}");
        assert!(is_claude_model_picker(&termote_term::screen_choices(&titled).unwrap()));
        let mut bare = c.clone();
        bare.title.clear();
        assert!(is_claude_model_picker(&bare));
        // Claude Code's yes/no about the model takes Enter.
        let confirm = Choices { title: "Confirm switching the model".into(), body: String::new(), options: vec!["Yes".into(), "No".into()], selected: Some(0) };
        assert!(!is_claude_model_picker(&confirm));
        // Its rows are picked with "s", the default left alone.
        assert_eq!(crate::terminal_view::SESSION_ONLY_KEY, b"s");
    }

    #[test]
    fn the_cursor_moving_is_the_same_question() {
        assert!(same_question(&menu(0), &menu(1)));
        let mut other = menu(0);
        other.title = "Trust this folder?".into();
        assert!(!same_question(&menu(0), &other));
    }
}

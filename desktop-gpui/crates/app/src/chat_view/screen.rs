//! A numbered menu read off the pane's terminal screen (Codex's "Update
//! available", a trust or sign-in screen before the conversation starts):
//! the questions the server reads no dialog of. The workspace reads the
//! screen and hands the menu here; the card takes the composer's place, and
//! a click goes back to the workspace, which sends the keys that pick the
//! option (Up or Down to it, then Enter once it is highlighted) to the pane's
//! terminal.

use super::*;
use crate::terminal_view::{NOT_MOVED, PICK_KEY, SCREEN_CHANGED, SESSION_ONLY_KEY, arrows_to};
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
    /// A pick's keys are on their way: no other click sends any.
    pressing: bool,
    /// That pick is a row of the model picker: the chip names it already.
    switching: bool,
    /// A card of the server's was just answered: while its agent may still
    /// show as asking, the menu first read is taken for the one answered.
    answered: bool,
    old: Option<Choices>,
    /// Why the last pick was not sent.
    notice: Option<SharedString>,
}

impl ScreenMenu {
    /// `menu`, unless a card was just answered and this is the first menu
    /// seen since, or still that one.
    fn new_question(&mut self, menu: Option<Choices>) -> Option<Choices> {
        if !self.answered {
            return menu;
        }
        let menu = menu?;
        match &self.old {
            None => self.old = Some(menu),
            Some(old) if old.same_question(&menu) => {}
            Some(_) => {
                (self.answered, self.old) = (false, None);
                return Some(menu);
            }
        }
        None
    }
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

/// How many of the pane's last lines a thread reads its menu off: enough for
/// a tall pane's whole screen.
pub(super) const SCREEN_LINES: u32 = 120;

/// How long a thread's agent has to highlight the option the arrows go to,
/// and how long between two reads of its screen meanwhile.
const MOVE_WAIT: Duration = Duration::from_secs(3);
const MOVE_TICK: Duration = Duration::from_millis(120);

/// What a click on a thread's screen card sends.
#[derive(Clone, Copy)]
enum Press {
    Pick(usize),
    /// The row with "s": Claude Code's model picker, this session only.
    PickForSession(usize),
    Cancel,
}

/// The keys to send now for a press.
#[derive(Debug, PartialEq)]
enum Keys {
    /// To highlight the option: what takes it goes once it is.
    Move(String),
    Last(&'static [u8]),
}

/// The keys for `press` on the screen as it was just read; None when it no
/// longer shows `menu`.
fn press_keys(screen: &str, menu: &Choices, press: Press) -> Option<Keys> {
    let now = termote_term::screen_choices(screen).filter(|c| c.same_question(menu))?;
    let (i, last) = match press {
        Press::Pick(i) => (i, PICK_KEY),
        Press::PickForSession(i) => (i, SESSION_ONLY_KEY),
        Press::Cancel => return Some(Keys::Last(b"\x1b")),
    };
    let arrows = arrows_to(&now, i, false)?;
    Some(if arrows.is_empty() { Keys::Last(last) } else { Keys::Move(String::from_utf8(arrows).ok()?) })
}

/// Why keys did not go, or may not have.
fn send_failed(e: ApiError) -> String {
    if e.status == 0 { "No answer from the server: it may have been sent. Check the question again.".into() } else { format!("Not sent: {}", e.message) }
}

/// The option picked updates the agent: Codex's "Update available" menu
/// answered "Update now" (its installer runs codex/install.sh).
pub fn is_update_choice(agent: &str, title: &str, option: &str) -> bool {
    let codex = agent == "codex" || option.contains("codex");
    codex && title.trim_start().starts_with("Update available") && option.trim_start().starts_with("Update now")
}

/// A pick that lets a read-only agent do more than read, or may: what is not
/// a refusal, of a plan's approval or of a permission (Claude Code's "Do you
/// want to…", Codex's "Would you like to…"). `title`: the question as the
/// server has it, where more than the screen's last words.
fn screen_lets_edit(c: &Choices, title: Option<&str>, i: usize) -> bool {
    let permission = |t: &str| {
        let t = t.trim_start().to_ascii_lowercase();
        t.starts_with("do you want to") || t.starts_with("would you like to")
    };
    let asks = c.plan || permission(&c.title) || title.is_some_and(permission);
    asks && !c.typed.contains(&i) && c.options.get(i).is_some_and(|o| !super::prompt::refusing(o))
}

impl ChatView {
    /// The menu on the pane's terminal screen, or None when it shows none.
    pub fn set_screen_menu(&mut self, menu: Option<Choices>, cx: &mut Context<Self>) {
        // While only a model picker is expected, any other menu is none;
        // after a slash command (Codex's /permissions) any menu is taken,
        // and kept until it leaves the screen: unless the server has a card
        // for it, which comes first (a permission the command's turn asks).
        let held = (self.slash_watching() || self.sv.menu_held) && !self.answerable_card();
        let menu = if self.needs_terminal() { menu } else { menu.filter(|c| self.screen.picker || held || (self.picker_waited() && is_model_picker(c))) };
        let menu = self.not_answered(menu);
        if menu.is_none() && !self.screen.pressing && !self.screen.sent {
            self.sv.menu_held = false;
        }
        if menu.is_some() && self.slash_watching() && !self.needs_terminal() && !self.answerable_card() {
            self.sv.menu_held = true;
        }
        // A model picker, even while the status says the agent asks (the
        // server may read it as a dialog): its rows take "s".
        let picker = menu.as_ref().is_some_and(|c| {
            (!self.needs_terminal() && (self.screen.picker || (self.picker_waited() && is_model_picker(c)))) || (self.model_agent() == "claude" && is_claude_model_picker(c))
        });
        if picker && !self.screen.picker {
            self.screen.picker = true;
            self.screen.picker_until = None;
        }
        // While a pick's keys go, a screen with no menu may be half drawn.
        if menu == self.screen.menu || (menu.is_none() && self.screen.pressing) {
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
        let same = matches!((&menu, &self.screen.menu), (Some(a), Some(b)) if a.same_question(b));
        if !same {
            // Said of the menu before: the one that came instead keeps it.
            if menu.is_none() || self.screen.menu.is_none() {
                self.screen.notice = None;
            }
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

    /// Not the menu of a card just answered, which may show a moment longer:
    /// another one is a new question.
    fn not_answered(&mut self, menu: Option<Choices>) -> Option<Choices> {
        if self.screen.answered && (!self.answer_pending() || self.screen.picker || self.picker_waited()) {
            self.card_answered(false);
        }
        self.screen.new_question(menu)
    }

    /// A card of the server's was answered, or that is over.
    pub(super) fn card_answered(&mut self, on: bool) {
        self.screen.answered = on;
        self.screen.old = None;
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
    pub fn screen_menu(&self) -> Option<&Choices> {
        self.screen.menu.as_ref()
    }

    pub(super) fn screen_sent(&self) -> bool {
        self.screen.sent || self.screen.pressing
    }

    /// How the keys of a pick went: Err says why they did not.
    pub fn screen_pressed(&mut self, r: Result<(), SharedString>, cx: &mut Context<Self>) {
        self.screen.pressing = false;
        match r {
            // Unless another question came since.
            Ok(()) if self.screen.sent => self.mark_sent(cx),
            Ok(()) => {}
            Err(why) => self.screen_not_sent(why, cx),
        }
        self.screen.switching = false;
        cx.notify();
    }

    /// A pick did not go: the card takes another, and says why.
    fn screen_not_sent(&mut self, why: SharedString, cx: &mut Context<Self>) {
        if self.screen.switching {
            self.model_switch_failed(None, cx);
        }
        self.screen.sent = false;
        self.screen.sent_at = None;
        self.screen.notice = Some(why);
        self.answered_at = None;
        cx.notify();
    }

    /// The pane is read no more: what its screen showed is not known now.
    pub(super) fn forget_screen(&mut self) {
        self.forget_slash();
        let s = std::mem::take(&mut self.screen);
        self.screen = ScreenMenu { pressing: s.pressing, switching: s.switching, answered: s.answered, old: s.old, ..ScreenMenu::default() };
    }

    /// A thread has no terminal on its pane: its menu is in the pane's text,
    /// read along with the agent's activity while it asks. The keys for a
    /// click go to that pane by its id, each time only once the text, read
    /// again, still shows the same menu: the arrows first, then what takes the
    /// option, once it is highlighted.
    fn press(&mut self, press: Press, cx: &mut Context<Self>) {
        let Some(menu) = self.screen.menu.clone() else { return };
        let title = self.open_prompt().map(|q| q.title.clone());
        let (client, pane, generation) = (self.client.clone(), self.pane.clone(), self.generation);
        cx.spawn(async move |this, cx| {
            let mut moved: Option<Instant> = None;
            let mut text = None;
            let r = loop {
                let over = moved.is_some_and(|at| at.elapsed() >= MOVE_WAIT);
                let read = match client.pane_text(&pane, SCREEN_LINES).await {
                    Ok(t) => text.insert(t.text),
                    Err(e) => break Err(format!("Not sent: {}", e.message)),
                };
                // Another pane meanwhile.
                match this.read_with(cx, |this, _| this.generation == generation) {
                    Ok(true) => {}
                    Ok(false) => break Err(SCREEN_CHANGED.to_string()),
                    Err(_) => return,
                }
                match press_keys(read, &menu, press) {
                    None => break Err(SCREEN_CHANGED.to_string()),
                    Some(Keys::Last(key)) => {
                        if matches!(press, Press::Pick(i) if screen_lets_edit(&menu, title.as_deref(), i)) {
                            let _ = this.update(cx, |_, cx| cx.emit(ChatEvent::ThreadMayEdit));
                        }
                        let key = String::from_utf8_lossy(key);
                        break client.send_keys(&pane, &key).await.map_err(send_failed);
                    }
                    Some(Keys::Move(_)) if over => break Err(NOT_MOVED.to_string()),
                    // Sent once: what is read next may be older than them.
                    Some(Keys::Move(arrows)) if moved.is_none() => {
                        if let Err(e) = client.send_keys(&pane, &arrows).await {
                            break Err(format!("Not sent: {}", e.message));
                        }
                        moved = Some(Instant::now());
                    }
                    Some(Keys::Move(_)) => {}
                }
                cx.background_executor().timer(MOVE_TICK).await;
            };
            let _ = this.update(cx, |this, cx| {
                if this.generation != generation {
                    this.screen.pressing = false;
                    return;
                }
                let failed = r.is_err();
                this.screen_pressed(r.map_err(Into::into), cx);
                if let Some(text) = text.filter(|_| failed) {
                    this.set_screen_menu(termote_term::screen_choices(&text), cx);
                }
            });
        })
        .detach();
    }

    /// A thread's screen was read (None: it could not be).
    pub(super) fn on_screen_text(&mut self, text: Option<&str>, cx: &mut Context<Self>) {
        // Before the click's own read: what it shows is older.
        if self.screen.pressing {
            return;
        }
        self.set_screen_menu(text.and_then(termote_term::screen_choices), cx);
        self.slash_text_read(text, cx);
    }

    fn picker_waited(&self) -> bool {
        self.screen.picker_until.is_some_and(|t| Instant::now() < t)
    }

    /// The workspace reads the pane's screen for a menu: the agent asks
    /// something only the terminal shows, or a model picker is expected or
    /// shown.
    pub fn wants_screen_menu(&self) -> bool {
        self.needs_terminal() || self.screen.picker || self.picker_waited() || self.wants_slash_screen()
    }

    /// The screen's menu is offered as a card.
    fn screen_asks(&self) -> bool {
        self.needs_terminal() || self.screen.picker || (self.sv.menu_held && !self.answerable_card())
    }

    /// The card of the screen's numbered menu is drawn.
    pub(super) fn menu_shown(&self) -> bool {
        self.screen_asks() && self.screen.menu.is_some()
    }

    /// A card read off the screen takes the composer's place: the menu's,
    /// or the slash card (a view, a live copy; chat_view/slash_screen.rs).
    pub fn screen_shown(&self) -> bool {
        self.menu_shown() || self.slash_shown()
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

    /// A pick's keys are about to go: the card takes no other until
    /// `screen_pressed`.
    fn start_press(&mut self, cx: &mut Context<Self>) {
        self.note_answer();
        self.screen.sent = true;
        self.screen.sent_at = Some(Instant::now());
        self.screen.pressing = true;
        cx.notify();
    }

    /// An option that is finished in the terminal: one that takes typed text,
    /// and, for a thread, Codex's update, which nothing follows there to start
    /// Codex again after.
    fn in_terminal_only(&self, c: &Choices, i: usize) -> bool {
        c.typed.contains(&i) || (self.is_thread() && c.options.get(i).is_some_and(|o| is_update_choice(&self.model_agent(), &c.title, o)))
    }

    fn screen_choose(&mut self, i: usize, cx: &mut Context<Self>) {
        if self.screen_sent() {
            return;
        }
        self.screen.notice = None;
        if self.screen.menu.as_ref().is_some_and(|c| self.in_terminal_only(c, i)) {
            cx.emit(ChatEvent::ShowTerminal);
            return;
        }
        // Claude Code's own model picker: "s" on the row, this session only
        // (Enter would also save it as the default for new sessions).
        if self.session_only_picker() {
            let name = self.screen.menu.as_ref().and_then(|c| c.options.get(i)).map(|o| super::model::option_name(o));
            self.choose_session_only(i, name, cx);
            return;
        }
        self.start_press(cx);
        if self.is_thread() {
            self.press(Press::Pick(i), cx);
        } else {
            cx.emit(ChatEvent::ScreenChoose(i));
        }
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
        self.start_press(cx);
        self.screen.switching = true;
        self.model_switch_picked(name, cx);
        if self.is_thread() {
            self.press(Press::PickForSession(i), cx);
        } else {
            cx.emit(ChatEvent::ScreenChooseSessionOnly(i));
        }
        cx.notify();
    }

    /// The card shows Claude Code's model picker with an effort line ←/→
    /// adjust ("◐ Medium effort (default)"), and no pick went yet.
    pub fn effort_shown(&self) -> bool {
        self.session_only_picker() && !self.screen_sent() && !self.auto_picking() && self.screen.menu.as_ref().is_some_and(|c| c.effort_adjusts)
    }

    /// ← or → on the effort line: the key goes to the pane's terminal while
    /// it still shows the same picker; the row picked next ("s") takes the
    /// model with that effort, as in the terminal.
    fn effort_key(&mut self, key: &'static str, cx: &mut Context<Self>) {
        let Some(menu) = self.screen.menu.clone().filter(|_| self.effort_shown()) else { return };
        self.screen.notice = None;
        let check = termote_term::ScreenCheck::Menu(menu);
        if !self.is_thread() {
            cx.emit(ChatEvent::PickerKey { key, check });
            cx.notify();
            return;
        }
        let (client, pane, generation) = (self.client.clone(), self.pane.clone(), self.generation);
        cx.spawn(async move |this, cx| {
            let r = async {
                let text = client.pane_text(&pane, SCREEN_LINES).await.map_err(|e| format!("Not sent: {}", e.message))?;
                let still = this.read_with(cx, |this, _| this.generation == generation && this.effort_shown()).unwrap_or(false);
                if !still || !check.matches(&text.text) {
                    return Err(SCREEN_CHANGED.to_string());
                }
                let bytes = termote_term::key_bytes(&termote_term::Key { key, ..Default::default() }, false).ok_or_else(|| SCREEN_CHANGED.to_string())?;
                client.send_keys(&pane, &String::from_utf8_lossy(&bytes)).await.map_err(send_failed)
            }
            .await;
            let _ = this.update(cx, |this, cx| this.effort_pressed(r.map_err(Into::into), cx));
        })
        .detach();
    }

    /// How an effort key went: Err says why it did not. The new level shows
    /// once the screen is read again.
    pub fn effort_pressed(&mut self, r: Result<(), SharedString>, cx: &mut Context<Self>) {
        if let Err(why) = r {
            self.screen.notice = Some(why);
            cx.notify();
        }
    }

    fn screen_cancel(&mut self, cx: &mut Context<Self>) {
        if self.screen_sent() {
            return;
        }
        self.screen.notice = None;
        // The picker left: a quick pick waiting on it is off.
        self.model_switch_failed(None, cx);
        self.start_press(cx);
        if self.is_thread() {
            self.press(Press::Cancel, cx);
        } else {
            cx.emit(ChatEvent::ScreenCancel);
        }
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
        let sent = self.screen_sent();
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
                // A plan's approval never looks picked already.
                let on = c.selected == Some(i) && !c.plan;
                let detail = match () {
                    _ if c.typed.contains(&i) => "Opens the terminal, to type it there",
                    _ if self.in_terminal_only(c, i) => "Opens the terminal, to update it there",
                    _ => "",
                };
                self.choice_row(SharedString::from(format!("screen-opt-{i}")), Some(i as u32 + 1), visible_unsafe(label), detail.into(), on, None, false, t)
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
            middle.push(self.body_box("screen-body".into(), &body, c.plan, t, cx));
        }
        if c.partial {
            middle.push(div().text_size(u(12.)).text_color(t.warn).child("Only a part of the plan is on the screen. Open the terminal to read the rest.").into_any_element());
        }
        middle.push(div().flex().flex_col().gap(u(6.)).children(rows).into_any_element());
        if let Some(effort) = c.effort.as_deref().filter(|_| self.session_only_picker()) {
            middle.push(self.effort_row(effort, t, cx));
        }
        if let Some(why) = self.screen.notice.clone() {
            middle.push(div().text_size(u(12.)).text_color(t.danger).child(why).into_any_element());
        }
        Some(self.card_frame("screen-card", max_h, vec![header], middle, actions.into_any_element(), t, cx))
    }
}

impl ChatView {
    /// The model picker's effort line under its rows: the level as Claude
    /// Code shows it, with ← and → while it takes them.
    fn effort_row(&self, effort: &str, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let on = self.effort_shown();
        let key = |id: &'static str, label: &'static str, key: &'static str, cx: &mut Context<Self>| {
            button(id, label, Kind::Ghost, cx).when(!on, |d| d.opacity(0.6)).when(on, |d| d.on_click(cx.listener(move |this, _, _, cx| this.effort_key(key, cx))))
        };
        let adjusts = self.screen.menu.as_ref().is_some_and(|c| c.effort_adjusts);
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(u(8.))
            .text_size(u(13.))
            .child(div().text_color(t.muted).child("Effort"))
            .when(adjusts, |d| d.child(key("screen-effort-less", "←", "left", cx)))
            .child(div().text_color(t.text).child(visible_unsafe(effort)))
            .when(adjusts, |d| d.child(key("screen-effort-more", "→", "right", cx)))
            .when(adjusts, |d| d.child(div().text_size(u(12.)).text_color(t.muted).child("Then pick a model: it takes this effort")))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn menu(selected: usize) -> Choices {
        Choices { title: "Update available".into(), body: String::new(), options: vec!["Update now".into(), "Skip".into()], selected: Some(selected), ..Default::default() }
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
        let confirm = Choices { title: "Confirm switching the model".into(), body: String::new(), options: vec!["Yes".into(), "No".into()], selected: Some(0), ..Default::default() };
        assert!(!is_claude_model_picker(&confirm));
        // Its rows are picked with "s", the default left alone.
        assert_eq!(crate::terminal_view::SESSION_ONLY_KEY, b"s");
    }

    /// Claude Code 2.1.352's picker with its effort line, after a model
    /// switch: the current row ticked.
    const PICKER_2_1_352: &str = "▔▔▔▔▔▔▔▔\n  Select model\n  Your pick is the default for new sessions. For other models, use --model.\n\n    1.  Default (recommended)  Opus 5.5\n  ❯ 2.  Haiku 5.5 ✔            Fastest for quick answers\n    3.  Sonnet 5.5             Most efficient for simpler tasks\n\n  ◐ Medium effort (default) ←/→ to adjust\n\n  ↑/↓ to navigate · s to use this session only · enter to save · esc to cancel\n";

    #[test]
    fn effort_keys_go_while_the_picker_shows() {
        let c = termote_term::screen_choices(PICKER_2_1_352).unwrap();
        assert!(is_claude_model_picker(&c));
        assert_eq!((c.effort.as_deref(), c.effort_adjusts), (Some("◐ Medium effort (default)"), true));
        let check = termote_term::ScreenCheck::Menu(c.clone());
        // A key went: another level, the cursor elsewhere, still the picker.
        let high = PICKER_2_1_352.replace("◐ Medium effort (default)", "● High effort");
        assert!(check.matches(PICKER_2_1_352) && check.matches(&high));
        assert!(check.matches(&high.replace("❯ 2.", "  2.").replace("  3.  Sonnet", "❯ 3.  Sonnet")));
        // The picker gone, or another question: no key.
        assert!(!check.matches("● Set model to Haiku 5.5\n\n❯ \n"));
        assert!(!check.matches(PLAN));
        // The level picked is kept by the row's "s": the same question.
        let after = termote_term::screen_choices(&high).unwrap();
        assert_eq!(press_keys(&high, &c, Press::PickForSession(1)), Some(Keys::Last(b"s")));
        assert!(after.same_question(&c) && after.effort.as_deref() == Some("● High effort"));
    }

    #[test]
    fn the_cursor_moving_is_the_same_question() {
        assert!(menu(0).same_question(&menu(1)));
        let mut other = menu(0);
        other.title = "Trust this folder?".into();
        assert!(!menu(0).same_question(&other));
    }

    #[test]
    fn a_card_just_answered_is_not_asked_again() {
        let mut s = ScreenMenu { answered: true, ..Default::default() };
        assert_eq!(s.new_question(None), None);
        assert_eq!(s.new_question(Some(menu(0))), None);
        assert_eq!(s.new_question(Some(menu(1))), None);
        let mut other = menu(0);
        other.title = "Trust this folder?".into();
        assert_eq!(s.new_question(Some(other.clone())), Some(other));
        // From then on every menu is the agent's.
        assert!(s.new_question(Some(menu(0))).is_some());
    }

    const PLAN: &str = "▔▔▔▔▔▔▔▔\n   Ready to code?\n\n  ╌╌╌╌╌╌\n   Rename the button\n  ──────\n   Would you like to proceed?\n\n   ❯ 1. Yes, and use auto mode\n     2. Yes, manually approve edits\n     3. Tell Claude what to change\n        shift+tab to approve with this feedback\n\n   ctrl+g to edit in VS Code · ~/.claude/plans/x.md · esc to cancel\n";

    #[test]
    fn keys_go_only_to_the_menu_that_was_clicked() {
        let c = termote_term::screen_choices(PLAN).unwrap();
        assert_eq!(press_keys(PLAN, &c, Press::Pick(0)), Some(Keys::Last(b"\r")));
        // Not highlighted yet: the arrow alone, and Enter once it is.
        assert_eq!(press_keys(PLAN, &c, Press::Pick(1)), Some(Keys::Move("\x1b[B".into())));
        assert_eq!(press_keys(PLAN, &c, Press::PickForSession(0)), Some(Keys::Last(b"s")));
        assert_eq!(press_keys(PLAN, &c, Press::Cancel), Some(Keys::Last(b"\x1b")));
        // The cursor was moved in the terminal meanwhile.
        let moved = PLAN.replace("❯ 1.", "  1.").replace("  2.", "❯ 2.");
        assert_eq!(press_keys(&moved, &c, Press::Pick(1)), Some(Keys::Last(b"\r")));
        assert_eq!(press_keys(&moved, &c, Press::Pick(0)), Some(Keys::Move("\x1b[A".into())));
        // Another plan, another question, or none: no key, not even Esc.
        for screen in [PLAN.replace("button", "table"), PLAN.replace("Would you like", "Do you want"), "done\n\n> \n".into()] {
            assert_eq!(press_keys(&screen, &c, Press::Pick(0)), None);
            assert_eq!(press_keys(&screen, &c, Press::Cancel), None);
        }
        // No option highlighted: no menu.
        assert_eq!(press_keys(&PLAN.replace('❯', " "), &c, Press::Pick(0)), None);
    }

    #[test]
    fn only_an_approval_on_the_screen_lets_a_thread_edit() {
        let c = termote_term::screen_choices(PLAN).unwrap();
        assert!(screen_lets_edit(&c, None, 0) && screen_lets_edit(&c, None, 1) && !screen_lets_edit(&c, None, 2) && !screen_lets_edit(&c, None, 9));
        assert!(!screen_lets_edit(&menu(0), None, 0));
        let mut ask = Choices { title: "Do you want to make this edit?".into(), options: vec!["Yes".into(), "No".into()], selected: Some(0), ..Default::default() };
        assert!(screen_lets_edit(&ask, None, 0) && !screen_lets_edit(&ask, None, 1));
        // Codex's: the screen's last words over the options are the command.
        ask.title = "$ touch a.txt".into();
        assert!(!screen_lets_edit(&ask, None, 0));
        assert!(screen_lets_edit(&ask, Some("Would you like to run the following command?"), 0));
        assert!(!screen_lets_edit(&ask, Some("Would you like to run the following command?"), 1));
    }
}

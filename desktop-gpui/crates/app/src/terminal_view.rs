//! One session's terminal: a stream to the server (a tmux client attached
//! to the whole session, as the PWA's), fed into alacritty's grid and drawn
//! cell by cell. Keys that send sequences are handled on key down; text
//! comes through the input handler, so an IME (Vietnamese Telex too) works.

use crate::theme::{Theme, color};
use gpui::{
    App, Bounds, ClipboardItem, Context, ElementInputHandler, EntityInputHandler, EventEmitter, FocusHandle,
    Focusable, Font, FontStyle, FontWeight, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    Pixels, Point, ScrollEvent, ScrollHandle, SharedString, StrikethroughStyle, Task, TextAlign, TextRun, UTF16Selection,
    UnderlineStyle, Window, canvas, div, fill, point, prelude::*, px, size,
};
use std::ops::Range;
use std::time::{Duration, Instant};
use termote_client::Client;
use termote_client::stream::{self, StreamEvent, StreamInput};
use termote_term::{Choices, CursorView, Frame, Key, Palette, RowTarget, ScreenCheck, Step, Terminal, key_bytes, mouse_report, paste_bytes, screen_choices, screen_view, view_step};

/// What a terminal tells its workspace.
pub enum TerminalEvent {
    /// The program set the title.
    Title(String),
    /// The stream ended for good: another window took it, or this device
    /// was signed out.
    Ended(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum StreamState {
    Connecting,
    Live,
    /// Lost: trying again.
    Retrying(String),
    /// Ended; the user may reconnect.
    Ended(String),
}

#[derive(Clone, Copy, PartialEq)]
struct Metrics {
    cell_w: Pixels,
    line_h: Pixels,
    font_size: Pixels,
}

pub struct TerminalView {
    client: Client,
    pane_id: String,
    term: Terminal,
    input: Option<async_channel::Sender<StreamInput>>,
    pub state: StreamState,
    focus: FocusHandle,
    metrics: Option<Metrics>,
    origin: Point<Pixels>,
    font_family: SharedString,
    font_size: f32,
    selecting: bool,
    /// A left press was sent to the program (mouse mode): its release goes
    /// too, wherever the button is let go.
    program_press: bool,
    /// Bumped on each (re)connect, so a stale stream's events are dropped.
    generation: u64,
    retries: u32,
    marked: Option<String>,
    /// The pane's own size while the server draws it at that size (herdr,
    /// not driving): the grid keeps it whatever the window's size.
    server_size: Option<(u16, u16)>,
    /// While the workspace drags a divider, the grid keeps its size (drawn
    /// clipped): the pane is resized once, when the drag ends, instead of
    /// at every column the drag crosses.
    resize_frozen: bool,
    scroller: Option<ScrollHandle>,
    _task: Option<Task<()>>,
}

impl EventEmitter<TerminalEvent> for TerminalView {}

impl Focusable for TerminalView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

const PAD: f32 = 6.0;

/// The key Claude Code's model picker takes a row with for this session
/// only (modelPicker:thisSessionOnly; Enter also saves it as the default
/// for new sessions).
pub const SESSION_ONLY_KEY: &[u8] = b"s";

/// What ends the pick of an option that is highlighted, but for the model
/// picker's "s".
pub const PICK_KEY: &[u8] = b"\r";

/// The menu changed before the keys went: none did.
pub const SCREEN_CHANGED: &str = "Not sent: the screen changed. Check the question again.";

/// The arrows went and the option was not seen highlighted: no Enter did.
pub const NOT_MOVED: &str = "Not sent: the agent's menu did not move to that option. Try again, or answer in the terminal.";

/// How long the program has to highlight the option the arrows go to, and how
/// often its screen is looked at meanwhile.
const MOVE_WAIT: Duration = Duration::from_secs(2);
const MOVE_TICK: Duration = Duration::from_millis(40);

/// Up or Down from a menu's highlighted option to option `index`: the first
/// half of a pick. The key that takes it goes only once the screen shows it
/// highlighted. None for an option it does not have.
pub fn arrows_to(c: &Choices, index: usize, app_cursor: bool) -> Option<Vec<u8>> {
    let from = c.selected.filter(|_| index < c.options.len())?;
    let name = if index > from { "down" } else { "up" };
    let key = key_bytes(&Key { key: name, ..Default::default() }, app_cursor)?;
    Some(key.repeat(index.abs_diff(from)))
}

/// A run of one look in a line of the Chat's live copy of the screen.
#[derive(Clone, Debug, PartialEq)]
pub struct LiveRun {
    pub text: String,
    pub fg: u32,
    pub bg: Option<u32>,
    pub bold: bool,
}

/// The screen as the Chat reads it: its text, and its lines in colour.
#[derive(Clone, Debug, Default)]
pub struct ScreenRead {
    pub text: String,
    pub rows: Vec<Vec<LiveRun>>,
    /// The terminal is scrolled back: this is not what the program draws now.
    pub scrolled: bool,
    /// Which screen this is: a read with the same number shows the same.
    pub rev: u64,
}

/// The keys the Chat's key buttons send, by the names key_bytes takes.
pub const SCREEN_KEYS: [&str; 7] = ["up", "down", "left", "right", "enter", "escape", "tab"];

/// How many arrows a click on a view's row may take.
const STEP_LIMIT: usize = 120;

/// The text and the coloured runs of a frame's rows.
pub fn read_frame(frame: &Frame) -> ScreenRead {
    let mut text = Vec::with_capacity(frame.rows.len());
    let mut rows = Vec::with_capacity(frame.rows.len());
    for row in &frame.rows {
        let mut runs: Vec<LiveRun> = Vec::new();
        let mut line = String::new();
        for c in row.iter().filter(|c| !c.spacer) {
            line.push(c.c);
            match runs.last_mut() {
                Some(r) if r.fg == c.fg && r.bg == c.bg && r.bold == c.bold => r.text.push(c.c),
                _ => runs.push(LiveRun { text: c.c.to_string(), fg: c.fg, bg: c.bg, bold: c.bold }),
            }
        }
        // Trailing blanks on the terminal's own background are dropped.
        while let Some(r) = runs.last_mut() {
            if r.bg.is_some() {
                break;
            }
            let kept = r.text.trim_end().len();
            r.text.truncate(kept);
            if !r.text.is_empty() {
                break;
            }
            runs.pop();
        }
        text.push(line.trim_end().to_string());
        rows.push(runs);
    }
    ScreenRead { text: text.join("\n"), rows, scrolled: frame.scrolled, rev: 0 }
}

impl TerminalView {
    pub fn new(client: Client, pane_id: String, font_family: SharedString, font_size: f32, cx: &mut Context<Self>) -> Self {
        let mut view = TerminalView {
            client,
            pane_id,
            term: Terminal::new(80, 24),
            input: None,
            state: StreamState::Connecting,
            focus: cx.focus_handle(),
            metrics: None,
            origin: Point::default(),
            font_family,
            font_size,
            selecting: false,
            program_press: false,
            generation: 0,
            retries: 0,
            marked: None,
            server_size: None,
            resize_frozen: false,
            scroller: None,
            _task: None,
        };
        view.connect(cx);
        view
    }

    pub fn set_font(&mut self, family: SharedString, size: f32, cx: &mut Context<Self>) {
        self.font_family = family;
        self.font_size = size;
        self.metrics = None;
        cx.notify();
    }

    /// The pane the stream opens on (the server shows that pane's window).
    /// Shows another pane: a new stream for it (a Herdr or Zellij stream is
    /// one pane's; tmux's follows the session, so it gets the same).
    pub fn set_pane(&mut self, pane_id: String, cx: &mut Context<Self>) {
        if self.pane_id != pane_id {
            self.pane_id = pane_id;
            // The old pane's screen goes; the new stream draws its own.
            self.term = Terminal::new(self.term.cols(), self.term.rows());
            self.retries = 0;
            self.connect(cx);
        }
    }

    /// Keeps the grid's size while a divider is dragged; unfreezing lays it
    /// out (and resizes the pane) once.
    pub fn set_resize_frozen(&mut self, frozen: bool, cx: &mut Context<Self>) {
        if self.resize_frozen != frozen {
            self.resize_frozen = frozen;
            if !frozen {
                cx.notify();
            }
        }
    }

    pub fn pane_id(&self) -> &str {
        &self.pane_id
    }

    /// Opens the stream again, now.
    pub fn reconnect(&mut self, cx: &mut Context<Self>) {
        self.retries = 0;
        self.connect(cx);
    }

    fn connect(&mut self, cx: &mut Context<Self>) {
        if let Some(tx) = self.input.take() {
            let _ = tx.try_send(StreamInput::Close);
        }
        self.generation += 1;
        self.server_size = None;
        let generation = self.generation;
        self.state = StreamState::Connecting;
        let client = self.client.clone();
        let pane = self.pane_id.clone();
        let (cols, rows) = (self.term.cols(), self.term.rows());
        cx.notify();
        self._task = Some(cx.spawn(async move |this, cx| {
            let opened = stream::open(&client, &pane, cols, rows).await;
            let (tx, rx, pump) = match opened {
                Ok(s) => s,
                Err(e) => {
                    let fatal = e.unauthorized() || e.code.as_deref() == Some("view_only") || e.status == 400;
                    let _ = this.update(cx, |this, cx| this.lost(generation, e.to_string(), fatal, cx));
                    return;
                }
            };
            cx.background_executor().spawn(pump).detach();
            let ok = this.update(cx, |this, cx| {
                if this.generation != generation {
                    let _ = tx.try_send(StreamInput::Close);
                    return false;
                }
                this.input = Some(tx.clone());
                this.state = StreamState::Live;
                this.retries = 0;
                // The server sizes the stream from its query; say it again in
                // case the view was laid out meanwhile.
                let _ = tx.try_send(StreamInput::Resize(this.term.cols(), this.term.rows()));
                cx.notify();
                true
            });
            if !matches!(ok, Ok(true)) {
                return;
            }
            loop {
                let Ok(first) = rx.recv().await else { break };
                let mut batch = vec![first];
                while let Ok(more) = rx.try_recv() {
                    batch.push(more);
                    if batch.len() >= 256 {
                        break;
                    }
                }
                let keep = this.update(cx, |this, cx| this.on_events(generation, batch, cx));
                if !matches!(keep, Ok(true)) {
                    break;
                }
            }
        }));
    }

    /// Takes the stream's events; false once the stream ended.
    fn on_events(&mut self, generation: u64, events: Vec<StreamEvent>, cx: &mut Context<Self>) -> bool {
        if generation != self.generation {
            return false;
        }
        let mut live = true;
        for ev in events {
            match ev {
                StreamEvent::Output(bytes) => self.term.feed(&bytes),
                StreamEvent::Size { cols, rows, driving } => {
                    if driving {
                        self.server_size = None;
                        if let Some(tx) = &self.input {
                            let _ = tx.try_send(StreamInput::Resize(self.term.cols(), self.term.rows()));
                        }
                    } else {
                        self.server_size = Some((cols, rows));
                        self.term.resize(cols, rows);
                    }
                }
                StreamEvent::Error(msg) => {
                    self.lost(generation, msg, false, cx);
                    live = false;
                }
                ev @ (StreamEvent::Exit(_) | StreamEvent::Closed(..)) => {
                    let fatal = ev.is_final();
                    let msg = match &ev {
                        StreamEvent::Closed(4001, _) => "This session is open in another window.".to_string(),
                        StreamEvent::Closed(1008, r) => format!("Signed out: {r}"),
                        StreamEvent::Closed(_, r) if !r.is_empty() => r.clone(),
                        StreamEvent::Exit(code) => format!("The session ended (exit {code})."),
                        _ => "The connection was lost.".to_string(),
                    };
                    self.lost(generation, msg, fatal, cx);
                    live = false;
                }
            }
            if !live {
                break;
            }
        }
        let writes = self.term.take_writes();
        if !writes.is_empty() {
            self.send(writes);
        }
        if let Some(title) = self.term.take_title() {
            cx.emit(TerminalEvent::Title(title));
        }
        cx.notify();
        live
    }

    fn lost(&mut self, generation: u64, msg: String, fatal: bool, cx: &mut Context<Self>) {
        if generation != self.generation {
            return;
        }
        self.input = None;
        if fatal {
            self.state = StreamState::Ended(msg.clone());
            cx.emit(TerminalEvent::Ended(msg));
            cx.notify();
            return;
        }
        self.retries += 1;
        if self.retries > 8 {
            self.state = StreamState::Ended(msg);
            cx.notify();
            return;
        }
        self.state = StreamState::Retrying(msg);
        cx.notify();
        let delay = Duration::from_millis(500 * (1 << self.retries.min(5)) as u64).min(Duration::from_secs(10));
        self._task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let _ = this.update(cx, |this, cx| {
                if this.generation == generation {
                    this.connect(cx);
                }
            });
        }));
    }

    fn send(&self, bytes: Vec<u8>) {
        if let Some(tx) = &self.input {
            let _ = tx.try_send(StreamInput::Bytes(bytes));
        }
    }

    /// Sends typed input: the view follows the prompt again.
    fn type_bytes(&mut self, bytes: Vec<u8>, cx: &mut Context<Self>) {
        self.term.scroll_to_bottom();
        self.term.select_clear();
        self.send(bytes);
        cx.notify();
    }

    /// Types text as keys (no bracketed paste): a command from the Chat and
    /// its Enter. false when the stream is not open, so nothing was typed.
    pub fn type_text(&mut self, text: &str, cx: &mut Context<Self>) -> bool {
        if self.input.is_none() {
            return false;
        }
        self.type_bytes(text.as_bytes().to_vec(), cx);
        true
    }

    /// A full-screen program (vim, less, top) has the terminal.
    pub fn alt_screen(&self) -> bool {
        self.term.alt_screen()
    }

    pub fn paste_text(&mut self, text: &str, cx: &mut Context<Self>) {
        let bytes = paste_bytes(text, self.term.bracketed_paste());
        self.type_bytes(bytes, cx);
    }

    pub fn copy_selection(&mut self, cx: &mut Context<Self>) -> bool {
        if let Some(text) = self.term.selected_text() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            true
        } else {
            false
        }
    }

    pub fn screen_text(&self) -> String {
        self.term.screen_text()
    }

    /// The numbered menu on screen, if any (an agent's question).
    pub fn choices(&self) -> Option<Choices> {
        screen_choices(&self.term.screen_text())
    }

    /// The screen for the Chat: its text and its lines in the theme's
    /// terminal colours.
    pub fn screen_read(&self, palette: &Palette) -> ScreenRead {
        ScreenRead { rev: self.term.changes(), ..read_frame(&self.term.frame(palette)) }
    }

    /// Changes whenever what the screen shows may have (screen_read's rev).
    pub fn screen_changes(&self) -> u64 {
        self.term.changes()
    }

    /// One key from the Chat's key buttons, while the screen still shows
    /// what the card showed (`check`: the same view with the pointer on the
    /// same row, or the same lines). false when it did not go.
    pub fn press_screen_key(&mut self, key: &str, check: &ScreenCheck, cx: &mut Context<Self>) -> bool {
        if self.input.is_none() || !SCREEN_KEYS.contains(&key) || !check.matches(&self.term.screen_text()) {
            return false;
        }
        let Some(b) = key_bytes(&Key { key, ..Default::default() }, self.term.app_cursor()) else { return false };
        self.type_bytes(b, cx);
        true
    }

    /// The row of a view the pointer is on, as (line, text), and the step
    /// towards `want`.
    fn view_now(&self, want: &RowTarget) -> (Step, Option<(usize, String)>) {
        if self.input.is_none() {
            return (Step::Lost, None);
        }
        match screen_view(&self.term.screen_text()) {
            Some(v) => {
                let at = v.selected.map(|i| (i, v.lines[i].text()));
                (view_step(&v, want), at)
            }
            None => (Step::Lost, None),
        }
    }

    /// Brings the pointer of the view on screen to the row `want`, one
    /// arrow at a time, each only once the screen shows the one before
    /// moved it, then Enter once the row is the one marked. Nothing more
    /// goes once the view or the row is gone, the pointer does not move, or
    /// it passes the row (a group's name, which it skips).
    pub fn step_to_row(&mut self, want: RowTarget, cx: &mut Context<Self>) -> Task<Result<(), &'static str>> {
        let (pane, generation) = (self.pane_id.clone(), self.generation);
        cx.spawn(async move |this, cx| {
            let mut last: Option<Step> = None;
            for _ in 0..STEP_LIMIT {
                let read = this.update(cx, |t, _| (t.pane_id == pane && t.generation == generation).then(|| t.view_now(&want)));
                let Ok(Some((step, at))) = read else { return Err(SCREEN_CHANGED) };
                let key = match step {
                    Step::Lost => return Err(SCREEN_CHANGED),
                    Step::Arrived => {
                        let _ = this.update(cx, |t, cx| t.type_bytes(PICK_KEY.to_vec(), cx));
                        return Ok(());
                    }
                    _ if last.is_some_and(|l| l != step) => return Err(NOT_MOVED),
                    Step::Up => "up",
                    Step::Down => "down",
                };
                last = Some(step);
                let sent = this.update(cx, |t, cx| match key_bytes(&Key { key, ..Default::default() }, t.term.app_cursor()) {
                    Some(b) if t.input.is_some() => {
                        t.type_bytes(b, cx);
                        true
                    }
                    _ => false,
                });
                if !matches!(sent, Ok(true)) {
                    return Err(SCREEN_CHANGED);
                }
                // The pointer moves before the next arrow goes.
                let until = Instant::now() + MOVE_WAIT;
                loop {
                    if Instant::now() >= until {
                        return Err(NOT_MOVED);
                    }
                    cx.background_executor().timer(MOVE_TICK).await;
                    let now = this.update(cx, |t, _| (t.pane_id == pane && t.generation == generation).then(|| t.view_now(&want).1));
                    match now {
                        Ok(Some(now)) if now != at => break,
                        Ok(Some(_)) => {}
                        _ => return Err(SCREEN_CHANGED),
                    }
                }
            }
            Err(NOT_MOVED)
        })
    }

    /// `menu`, as the screen shows it now, while its keys can go.
    fn menu_now(&self, menu: &Choices) -> Option<Choices> {
        self.choices().filter(|c| self.input.is_some() && c.same_question(menu))
    }

    /// Picks option `index` of `menu`: the arrows to it, then `last` once the
    /// screen shows it highlighted. No key goes unless the screen still shows
    /// that menu. Err says why the pick did not go.
    pub fn choose(&mut self, index: usize, menu: &Choices, last: &'static [u8], cx: &mut Context<Self>) -> Task<Result<(), &'static str>> {
        let Some(arrows) = self.menu_now(menu).and_then(|c| arrows_to(&c, index, self.term.app_cursor())) else {
            return Task::ready(Err(SCREEN_CHANGED));
        };
        if arrows.is_empty() {
            self.type_bytes(last.to_vec(), cx);
            return Task::ready(Ok(()));
        }
        self.type_bytes(arrows, cx);
        let (menu, pane, generation) = (menu.clone(), self.pane_id.clone(), self.generation);
        let until = Instant::now() + MOVE_WAIT;
        cx.spawn(async move |this, cx| {
            while Instant::now() < until {
                cx.background_executor().timer(MOVE_TICK).await;
                let gone = this.update(cx, |t, cx| {
                    if t.pane_id != pane || t.generation != generation {
                        return Some(Err(SCREEN_CHANGED));
                    }
                    // Half drawn, or not there yet: looked at again.
                    if t.menu_now(&menu)?.selected != Some(index) {
                        return None;
                    }
                    t.type_bytes(last.to_vec(), cx);
                    Some(Ok(()))
                });
                match gone {
                    Ok(Some(r)) => return r,
                    Ok(None) => {}
                    Err(_) => return Err(SCREEN_CHANGED),
                }
            }
            Err(NOT_MOVED)
        })
    }

    /// Esc, as the menu's cancel, under the same check.
    pub fn cancel_menu(&mut self, menu: &Choices, cx: &mut Context<Self>) -> bool {
        if self.menu_now(menu).is_none() {
            return false;
        }
        let b = key_bytes(&Key { key: "escape", ..Default::default() }, self.term.app_cursor()).unwrap_or_else(|| vec![0x1b]);
        self.type_bytes(b, cx);
        true
    }

    // The terminal's shortcuts (shortcuts.rs: copy, paste, a page of
    // scrollback).
    fn on_copy(&mut self, _: &crate::actions::TerminalCopy, _: &mut Window, cx: &mut Context<Self>) {
        self.copy_selection(cx);
    }
    fn on_paste(&mut self, _: &crate::actions::TerminalPaste, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|i| i.text()) {
            self.paste_text(&text, cx);
        }
    }
    fn on_page_up(&mut self, _: &crate::actions::ScrollPageUp, _: &mut Window, cx: &mut Context<Self>) {
        self.scroll_page(1, cx);
    }
    fn on_page_down(&mut self, _: &crate::actions::ScrollPageDown, _: &mut Window, cx: &mut Context<Self>) {
        self.scroll_page(-1, cx);
    }
    /// A page of scrollback; a full-screen program has none, so the key
    /// goes on to it (on_key_down sends it).
    fn scroll_page(&mut self, dir: i32, cx: &mut Context<Self>) {
        if self.term.alt_screen() {
            cx.propagate();
            return;
        }
        self.term.scroll(dir * (self.term.rows() as i32 - 1));
        cx.notify();
    }

    fn on_key_down(&mut self, ev: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let ks = &ev.keystroke;
        let m = &ks.modifiers;
        // Windows Terminal's habits, besides the copy and paste shortcuts
        // (Ctrl+Shift+C, Ctrl+Shift+V by default; actions in shortcuts.rs):
        // Ctrl+C copies when there is a selection, Ctrl+V pastes.
        if !cfg!(target_os = "macos") && m.control && !m.alt && !m.shift {
            match ks.key.as_str() {
                "c" if self.term.has_selection() => {
                    self.copy_selection(cx);
                    self.term.select_clear();
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                "v" => {
                    if let Some(text) = cx.read_from_clipboard().and_then(|i| i.text()) {
                        self.paste_text(&text, cx);
                    }
                    cx.stop_propagation();
                    return;
                }
                _ => {}
            }
        }
        if m.platform {
            return; // the Windows key (Cmd on macOS) belongs to the system and the app
        }
        let key = Key {
            key: &ks.key,
            key_char: ks.key_char.as_deref(),
            ctrl: m.control,
            alt: m.alt,
            shift: m.shift,
        };
        if let Some(bytes) = key_bytes(&key, self.term.app_cursor()) {
            self.type_bytes(bytes, cx);
            cx.stop_propagation();
        }
        // Otherwise the text input gets the character.
    }

    fn cell_at(&self, pos: Point<Pixels>) -> Option<(usize, usize, bool)> {
        let m = self.metrics?;
        let x = f32::from(pos.x - self.origin.x - px(PAD)).max(0.0);
        let y = f32::from(pos.y - self.origin.y - px(PAD)).max(0.0);
        let cw = f32::from(m.cell_w);
        let col = ((x / cw) as usize).min(self.term.cols().saturating_sub(1) as usize);
        let row = ((y / f32::from(m.line_h)) as usize).min(self.term.rows().saturating_sub(1) as usize);
        let right = (x % cw) > cw / 2.0;
        Some((col, row, right))
    }

    fn mouse_to_program(&self, shift: bool) -> bool {
        self.term.mouse_mode() && !shift
    }

    fn on_mouse_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        let Some((col, row, right)) = self.cell_at(ev.position) else { return };
        if self.mouse_to_program(ev.modifiers.shift) {
            let button = match ev.button {
                MouseButton::Left => 0,
                MouseButton::Middle => 1,
                MouseButton::Right => 2,
                _ => return,
            };
            if let Some(b) = mouse_report(self.term.sgr_mouse(), button, col, row, true) {
                self.send(b);
                self.program_press |= button == 0;
            }
            return;
        }
        match ev.button {
            MouseButton::Left => {
                self.term.select_start(col, row, right, ev.click_count);
                self.selecting = true;
                cx.notify();
            }
            MouseButton::Right => {
                // Right click: copy a selection, else paste.
                if !self.copy_selection(cx) {
                    if let Some(text) = cx.read_from_clipboard().and_then(|i| i.text()) {
                        self.paste_text(&text, cx);
                    }
                }
                self.term.select_clear();
                cx.notify();
            }
            _ => {}
        }
    }

    fn on_mouse_move(&mut self, ev: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selecting || ev.pressed_button != Some(MouseButton::Left) {
            return;
        }
        if let Some((col, row, right)) = self.cell_at(ev.position) {
            self.term.select_update(col, row, right);
            cx.notify();
        }
    }

    fn on_mouse_up(&mut self, ev: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        // Only the release of a press the program was sent: a click
        // elsewhere (Settings or a dialog over the terminal, the sidebar)
        // reaches this through on_mouse_up_out and is not the program's.
        if std::mem::take(&mut self.program_press) {
            if let Some((col, row, _)) = self.cell_at(ev.position) {
                if let Some(b) = mouse_report(self.term.sgr_mouse(), 0, col, row, false) {
                    self.send(b);
                }
            }
            return;
        }
        if self.selecting {
            self.selecting = false;
            if !self.term.has_selection() {
                self.term.select_clear();
            }
            cx.notify();
        }
    }

    fn on_scroll(&mut self, ev: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(m) = self.metrics else { return };
        let dy = f32::from(ev.delta.pixel_delta(m.line_h).y);
        if self.scroller.as_ref().is_some_and(|s| can_scroll(f32::from(s.offset().y), f32::from(s.max_offset().y), dy)) {
            return;
        }
        let lines = (dy / f32::from(m.line_h)).round() as i32;
        if lines == 0 {
            return;
        }
        if self.term.mouse_mode() && !ev.modifiers.shift {
            if let Some((col, row, _)) = self.cell_at(ev.position) {
                let button = if lines > 0 { 64 } else { 65 };
                for _ in 0..lines.unsigned_abs().min(10) {
                    if let Some(b) = mouse_report(self.term.sgr_mouse(), button, col, row, true) {
                        self.send(b);
                    }
                }
            }
            return;
        }
        if self.term.alt_screen() {
            // A full-screen program without mouse: arrow keys, as terminals do.
            let key = if lines > 0 { "up" } else { "down" };
            for _ in 0..lines.unsigned_abs().min(10) {
                if let Some(b) = key_bytes(&Key { key, ..Default::default() }, self.term.app_cursor()) {
                    self.send(b);
                }
            }
            return;
        }
        // tmux keeps the history: scroll the pane there (copy mode), as the
        // PWA does.
        let client = self.client.clone();
        let pane = self.pane_id.clone();
        cx.spawn(async move |_, _| {
            let _ = client.scroll(&pane, lines).await;
        })
        .detach();
    }

    /// Lays the grid out for bounds; resizes the terminal and the stream when
    /// the size changed.
    fn layout(&mut self, bounds: Bounds<Pixels>, window: &mut Window) -> Metrics {
        let metrics = self.measure(window);
        self.origin = bounds.origin;
        let w = f32::from(bounds.size.width) - 2.0 * PAD;
        let h = f32::from(bounds.size.height) - 2.0 * PAD;
        if self.server_size.is_some() || self.resize_frozen {
            return metrics;
        }
        let cols = (w / f32::from(metrics.cell_w)).floor().clamp(2.0, 500.0) as u16;
        let rows = (h / f32::from(metrics.line_h)).floor().clamp(1.0, 500.0) as u16;
        if self.term.resize(cols, rows) {
            if let Some(tx) = &self.input {
                let _ = tx.try_send(StreamInput::Resize(cols, rows));
            }
        }
        metrics
    }

    /// The room the whole screen takes, while the server draws it at the
    /// pane's own size: what a view smaller than that scrolls over.
    pub fn screen_size(&mut self, window: &Window) -> Option<gpui::Size<Pixels>> {
        let (cols, rows) = self.server_size?;
        let m = self.measure(window);
        Some(size(m.cell_w * cols as f32 + px(2. * PAD), m.line_h * rows as f32 + px(2. * PAD)))
    }

    /// The box that scrolls over this terminal: the wheel moves that first.
    pub fn set_scroller(&mut self, scroller: ScrollHandle) {
        self.scroller = Some(scroller);
    }

    /// A cell's size at the font's.
    fn measure(&mut self, window: &Window) -> Metrics {
        let font_size = px(self.font_size);
        match self.metrics {
            Some(m) if m.font_size == font_size => m,
            _ => {
                let font = self.font(false, false);
                let ts = window.text_system();
                let id = ts.resolve_font(&font);
                let cell_w = ts.advance(id, font_size, 'm').map(|s| s.width).unwrap_or(font_size * 0.6);
                let m = Metrics { cell_w, line_h: (font_size * 1.25).round(), font_size };
                self.metrics = Some(m);
                m
            }
        }
    }

    fn font(&self, bold: bool, italic: bool) -> Font {
        let mut f = gpui::font(self.font_family.clone());
        f.fallbacks = Some(gpui::FontFallbacks::from_fonts(vec![
            "Cascadia Mono".to_string(),
            "Consolas".to_string(),
            "Segoe UI Symbol".to_string(),
            "Segoe UI Emoji".to_string(),
        ]));
        if bold {
            f.weight = FontWeight::BOLD;
        }
        if italic {
            f.style = FontStyle::Italic;
        }
        f
    }
}

/// A box scrolled to `offset` (0 to -`max`) still moves by a wheel's `dy`.
fn can_scroll(offset: f32, max: f32, dy: f32) -> bool {
    if dy > 0. { offset < -0.5 } else { dy < 0. && offset > 0.5 - max }
}

/// One run of cells drawn with the same style.
struct Run {
    col: usize,
    cells: usize,
    text: String,
    fg: u32,
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
}

fn runs_of(row: &[termote_term::CellView]) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();
    for (col, c) in row.iter().enumerate() {
        if c.spacer {
            if let Some(r) = runs.last_mut() {
                r.cells += 1;
            }
            continue;
        }
        let same = runs.last().is_some_and(|r| {
            r.fg == c.fg && r.bold == c.bold && r.italic == c.italic && r.underline == c.underline && r.strike == c.strike && !c.wide
        });
        // A wide character gets a run of its own, so the grid stays aligned.
        if same && !runs.last().is_some_and(|r| r.text.chars().any(|ch| ch.len_utf8() > 2)) {
            let r = runs.last_mut().unwrap();
            r.text.push(c.c);
            r.cells += 1;
        } else {
            runs.push(Run {
                col,
                cells: 1,
                text: c.c.to_string(),
                fg: c.fg,
                bold: c.bold,
                italic: c.italic,
                underline: c.underline,
                strike: c.strike,
            });
        }
    }
    runs.retain(|r| r.text.chars().any(|c| c != ' ') || r.underline || r.strike);
    runs
}

impl Render for TerminalView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let view = cx.entity();
        let focused = self.focus.is_focused(window);
        self.term.set_focused(focused);
        let banner = match &self.state {
            StreamState::Live => None,
            StreamState::Connecting => Some(("Connecting…".to_string(), false)),
            StreamState::Retrying(m) => Some((format!("{m} Reconnecting…"), false)),
            StreamState::Ended(m) => Some((m.clone(), true)),
        };
        let marked = self.marked.clone();
        div()
            .id("terminal")
            .key_context("Terminal")
            .track_focus(&self.focus)
            .size_full()
            .relative()
            .overflow_hidden()
            .bg(color(theme.term.bg))
            .on_key_down(cx.listener(Self::on_key_down))
            .on_action(cx.listener(Self::on_copy))
            .on_action(cx.listener(Self::on_paste))
            .on_action(cx.listener(Self::on_page_up))
            .on_action(cx.listener(Self::on_page_down))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::on_mouse_down))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_scroll(cx.listener(Self::on_scroll))
            .child(
                canvas(
                    {
                        let view = view.clone();
                        let theme = theme.clone();
                        move |bounds, window, cx| {
                            view.update(cx, |this, _| {
                                let m = this.layout(bounds, window);
                                let frame = this.term.frame(&theme.term);
                                let fonts = [
                                    this.font(false, false),
                                    this.font(true, false),
                                    this.font(false, true),
                                    this.font(true, true),
                                ];
                                (m, frame, fonts)
                            })
                        }
                    },
                    {
                        let view = view.clone();
                        let theme = theme.clone();
                        move |bounds, (m, frame, fonts): (Metrics, Frame, [Font; 4]), window, cx| {
                            paint_frame(bounds, m, &frame, &fonts, &theme, focused, marked.as_deref(), window, cx);
                            let focus = view.read(cx).focus.clone();
                            window.handle_input(&focus, ElementInputHandler::new(bounds, view.clone()), cx);
                        }
                    },
                )
                .size_full(),
            )
            .children(banner.map(|(text, ended)| {
                div()
                    .absolute()
                    .top_2()
                    .right_2()
                    .px_3()
                    .py_1()
                    .rounded_md()
                    .text_sm()
                    .bg(theme.panel_bg)
                    .border_1()
                    .border_color(if ended { theme.danger } else { theme.border })
                    .text_color(theme.text)
                    .flex()
                    .gap_2()
                    .items_center()
                    .child(text)
                    .when(ended, |d| {
                        d.child(
                            div()
                                .id("reconnect")
                                .px_2()
                                .rounded_sm()
                                .bg(theme.accent)
                                .text_color(theme.accent_text)
                                .cursor_pointer()
                                .child("Reconnect")
                                .on_click(cx.listener(|this, _, _, cx| this.reconnect(cx))),
                        )
                    })
            }))
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_frame(
    bounds: Bounds<Pixels>,
    m: Metrics,
    frame: &Frame,
    fonts: &[Font; 4],
    theme: &Theme,
    focused: bool,
    marked: Option<&str>,
    window: &mut Window,
    cx: &mut App,
) {
    let origin = point(bounds.origin.x + px(PAD), bounds.origin.y + px(PAD));
    let cell = |col: usize, row: usize| point(origin.x + m.cell_w * col as f32, origin.y + m.line_h * row as f32);
    // Backgrounds, merged along each row.
    for (r, row) in frame.rows.iter().enumerate() {
        let mut c = 0;
        while c < row.len() {
            let bg = row[c].bg;
            let sel = row[c].selected;
            let start = c;
            while c < row.len() && row[c].bg == bg && row[c].selected == sel {
                c += 1;
            }
            if let Some(bg) = bg {
                window.paint_quad(fill(Bounds::new(cell(start, r), size(m.cell_w * (c - start) as f32, m.line_h)), color(bg)));
            }
            if sel {
                window.paint_quad(fill(Bounds::new(cell(start, r), size(m.cell_w * (c - start) as f32, m.line_h)), theme.term_selection));
            }
        }
    }
    // Text.
    for (r, row) in frame.rows.iter().enumerate() {
        for run in runs_of(row) {
            let font = fonts[run.bold as usize + 2 * run.italic as usize].clone();
            let fg = color(run.fg);
            let text_run = TextRun {
                len: run.text.len(),
                font,
                color: fg,
                background_color: None,
                underline: run.underline.then(|| UnderlineStyle { thickness: px(1.), color: Some(fg), wavy: false }),
                strikethrough: run.strike.then(|| StrikethroughStyle { thickness: px(1.), color: Some(fg) }),
            };
            let line = window.text_system().shape_line(run.text.into(), m.font_size, &[text_run], Some(m.cell_w));
            let _ = line.paint(cell(run.col, r), m.line_h, TextAlign::Left, None, window, cx);
        }
    }
    // Cursor and the IME's composition.
    if let Some((col, row, shape)) = frame.cursor {
        let at = cell(col, row);
        let cursor_color = color(theme.term.cursor);
        if let Some(text) = marked.filter(|t| !t.is_empty()) {
            let run = TextRun {
                len: text.len(),
                font: fonts[0].clone(),
                color: color(theme.term.fg),
                background_color: Some(color(theme.term.bg)),
                underline: Some(UnderlineStyle { thickness: px(1.), color: Some(cursor_color), wavy: false }),
                strikethrough: None,
            };
            let line = window.text_system().shape_line(text.to_string().into(), m.font_size, &[run], None);
            let _ = line.paint(at, m.line_h, TextAlign::Left, None, window, cx);
            return;
        }
        let b = |w: Pixels, h: Pixels, y: Pixels| Bounds::new(point(at.x, at.y + y), size(w, h));
        match (shape, focused) {
            (_, false) | (CursorView::Hollow, _) => {
                window.paint_quad(gpui::outline(b(m.cell_w, m.line_h, px(0.)), cursor_color, gpui::BorderStyle::Solid));
            }
            (CursorView::Block, true) => {
                window.paint_quad(fill(b(m.cell_w, m.line_h, px(0.)), cursor_color));
                // The character under it, in the background colour.
                if let Some(c) = frame.rows.get(row).and_then(|r| r.get(col)).filter(|c| c.c != ' ') {
                    let run = TextRun {
                        len: c.c.len_utf8(),
                        font: fonts[c.bold as usize + 2 * c.italic as usize].clone(),
                        color: color(theme.term.bg),
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    };
                    let line = window.text_system().shape_line(c.c.to_string().into(), m.font_size, &[run], None);
                    let _ = line.paint(at, m.line_h, TextAlign::Left, None, window, cx);
                }
            }
            (CursorView::Beam, true) => window.paint_quad(fill(b(px(2.), m.line_h, px(0.)), cursor_color)),
            (CursorView::Underline, true) => window.paint_quad(fill(b(m.cell_w, px(2.), m.line_h - px(2.)), cursor_color)),
        }
    }
}

impl EntityInputHandler for TerminalView {
    fn text_for_range(&mut self, _: Range<usize>, _: &mut Option<Range<usize>>, _: &mut Window, _: &mut Context<Self>) -> Option<String> {
        None
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: 0..0, reversed: false })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|t| 0..t.encode_utf16().count())
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        cx.notify();
    }

    fn replace_text_in_range(&mut self, _: Option<Range<usize>>, text: &str, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        if !text.is_empty() {
            // A typed line break is Enter.
            let text = text.replace("\r\n", "\r").replace('\n', "\r");
            self.type_bytes(text.into_bytes(), cx);
        }
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        new_text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked = (!new_text.is_empty()).then(|| new_text.to_string());
        cx.notify();
    }

    fn bounds_for_range(&mut self, _: Range<usize>, element_bounds: Bounds<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        // Where the IME shows its candidates: at the cursor.
        let m = self.metrics?;
        let frame_cursor = self.term.frame(&termote_term::Palette { fg: 0, bg: 0, cursor: 0, ansi: [0; 16] }).cursor;
        let (col, row) = frame_cursor.map(|(c, r, _)| (c, r)).unwrap_or((0, 0));
        Some(Bounds::new(
            point(
                element_bounds.origin.x + px(PAD) + m.cell_w * col as f32,
                element_bounds.origin.y + px(PAD) + m.line_h * row as f32,
            ),
            size(m.cell_w, m.line_h),
        ))
    }

    fn character_index_for_point(&mut self, _: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_read_for_the_chat() {
        let mut term = Terminal::new(20, 3);
        term.feed(b"\x1b[31mred\x1b[0m plain\r\n\x1b[1mbold\x1b[0m");
        let palette = Palette { fg: 0xffffff, bg: 0, cursor: 0, ansi: [0x111111; 16] };
        let read = read_frame(&term.frame(&palette));
        assert_eq!(read.text, "red plain\nbold\n");
        assert_eq!(read.rows[0].len(), 2);
        assert_eq!(read.rows[0][0].text, "red");
        assert_eq!(read.rows[0][1].text, " plain");
        assert!(read.rows[1][0].bold && read.rows[2].is_empty());
        assert!(!read.scrolled);
    }

    #[test]
    fn a_menus_keys_start_at_its_cursor() {
        let mut c = Choices { options: vec!["a".into(), "b".into(), "c".into()], selected: Some(1), ..Default::default() };
        assert_eq!(arrows_to(&c, 2, false).unwrap(), b"\x1b[B");
        assert_eq!(arrows_to(&c, 0, true).unwrap(), b"\x1bOA");
        assert_eq!(arrows_to(&c, 1, false).unwrap(), b"");
        assert_eq!(arrows_to(&c, 3, false), None);
        // Where they would start is not known.
        c.selected = None;
        assert_eq!(arrows_to(&c, 0, false), None);
    }

    #[test]
    fn the_wheel_moves_the_box_until_its_end() {
        // At the bottom of 100: up moves it, down is the program's.
        assert!(can_scroll(-100., 100., 20.) && !can_scroll(-100., 100., -20.));
        assert!(can_scroll(0., 100., -20.) && !can_scroll(0., 100., 20.));
        assert!(!can_scroll(0., 0., 20.) && !can_scroll(0., 0., -20.));
    }
}

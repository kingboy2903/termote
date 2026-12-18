//! The dialog the agent has open, answered from the Chat (prompt-card.tsx,
//! prompt-choice.tsx, prompt-form.tsx): a permission, a question with its
//! options, tabs and typed answer, a multiSelect, a trust dialog, an
//! OpenCode form or a Claude Code question held for its hook. A dialog the
//! server cannot answer, and an agent waiting while the server reads no
//! dialog, are still shown, with the terminal one click away: no question
//! the agent waits on goes unseen.

use super::*;
use gpui::Subscription;
use serde_json::{Value, json};
use std::collections::HashMap;
use termote_client::types::{Prompt, PromptField, PromptOption};

/// The server's limit on a typed answer, in UTF-8 bytes.
const MAX_FREE_TEXT: usize = 1024;

/// The state of the card for one dialog; a new dialog starts afresh.
#[derive(Default)]
pub(super) struct Ask {
    key: String,
    busy: bool,
    sent: bool,
    pub(super) notice: Option<String>,
    /// A trusting option pressed once, asked again before it is sent.
    confirming: Option<u32>,
    /// The question's typed answer, once "Other…" is opened.
    free: Option<Entity<TextArea>>,
    /// A form's answers so far (options, ticks, yes or no).
    values: HashMap<String, Value>,
    /// A form's typed fields, and the option fields whose "Other…" is chosen.
    inputs: HashMap<String, Entity<TextArea>>,
    other: HashSet<String>,
    /// The card's scrolling middle, and its body opened with "Show all".
    pub(super) card_scroll: gpui::ScrollHandle,
    pub(super) body_open: bool,
    /// A Claude Code question's words and their markdown
    /// (question::question_markdown), laid out once per text.
    question_md: std::cell::RefCell<Option<(String, String)>>,
    _subs: Vec<Subscription>,
}

/// Words that refuse: such an option is drawn in red.
pub(super) fn refusing(label: &str) -> bool {
    let l = label.trim_start().to_ascii_lowercase();
    ["no", "cancel", "deny", "reject"].iter().any(|w| {
        l.strip_prefix(w).is_some_and(|rest| rest.chars().next().is_none_or(|c| !c.is_alphanumeric()))
    })
}

/// Text that may run over several lines, each made visible.
pub(super) fn visible_lines(s: &str) -> String {
    s.replace("\r\n", "\n").split('\n').map(visible_unsafe).collect::<Vec<_>>().join("\n")
}

fn prompt_key(q: &Prompt) -> String {
    if q.prompt_id.is_empty() { format!("{}|{}|{}", q.kind, q.title, q.body.len()) } else { q.prompt_id.clone() }
}

/// What a field holds now, typed or chosen.
fn field_value(ask: &Ask, f: &PromptField, cx: &gpui::App) -> Option<Value> {
    let typed = |k: &str| ask.inputs.get(k).map(|i| i.read(cx).text().trim().to_string()).filter(|s| !s.is_empty());
    match f.kind.as_str() {
        "multiselect" => ask.values.get(&f.key).cloned(),
        "boolean" => ask.values.get(&f.key).cloned(),
        "number" | "integer" => typed(&f.key).map(|s| {
            if f.kind == "integer" {
                s.parse::<i64>().map(Value::from).unwrap_or(Value::String(s))
            } else {
                s.parse::<f64>().ok().and_then(|n| serde_json::Number::from_f64(n).map(Value::Number)).unwrap_or(Value::String(s))
            }
        }),
        _ if !f.options.is_empty() && !ask.other.contains(&f.key) => ask.values.get(&f.key).cloned(),
        _ => typed(&f.key).map(Value::String),
    }
}

fn shown(ask: &Ask, fields: &[PromptField], f: &PromptField, cx: &gpui::App) -> bool {
    f.when.iter().all(|w| {
        let v = fields.iter().find(|o| o.key == w.key).and_then(|o| field_value(ask, o, cx)).unwrap_or(Value::Null);
        if w.op == "neq" { v != w.value } else { v == w.value }
    })
}

/// The title of Claude Code's plan approval, whose card may not say that it
/// asks for a permission.
const PLAN_READY: &str = "Ready to code?";

/// The answer lets a read-only agent do more than read, or may (a command
/// allowed, a plan approved): any option of such a card but a refusal.
fn lets_edit(q: &Prompt, choice: &Value) -> bool {
    (q.kind == "permission" || q.title.trim() == PLAN_READY) && choice.as_u64().is_some_and(|i| !q.options.iter().any(|o| u64::from(o.index) == i && refusing(&o.label)))
}

impl ChatView {
    pub(super) fn open_prompt(&self) -> Option<&Prompt> {
        self.prompt.as_ref().and_then(|p| p.prompt.as_ref())
    }

    /// A new dialog: its card starts afresh, with its fields' defaults.
    pub(super) fn sync_prompt(&mut self, cx: &mut Context<Self>) {
        let Some(q) = self.open_prompt().cloned() else {
            if !self.ask.key.is_empty() && !self.ask.busy {
                let notice = self.ask.notice.take();
                self.ask = Ask { notice, ..Ask::default() };
            }
            return;
        };
        let key = prompt_key(&q);
        if key == self.ask.key {
            return;
        }
        self.ask = Ask { key, ..Ask::default() };
        for f in q.fields.iter().flatten() {
            if let Some(d) = f.default.clone() {
                self.ask.values.insert(f.key.clone(), d);
            }
            let typed = f.options.is_empty() && matches!(f.kind.as_str(), "string" | "number" | "integer");
            if typed || (f.custom && !f.options.is_empty()) {
                let input = cx.new(|cx| {
                    let mut a = TextArea::new(cx, if f.placeholder.is_empty() { "Type your answer".to_string() } else { visible_unsafe(&f.placeholder) });
                    a.set_single_line(true);
                    if typed {
                        match &f.default {
                            Some(Value::String(s)) => a.set_text(s.clone(), cx),
                            Some(Value::Number(n)) => a.set_text(n.to_string(), cx),
                            _ => {}
                        }
                    }
                    a
                });
                self.ask._subs.push(cx.observe(&input, |_, _, cx| cx.notify()));
                self.ask.inputs.insert(f.key.clone(), input);
            }
        }
        cx.notify();
    }

    /// Reads the dialog again at once (after an answer).
    pub(super) fn refresh_prompt(&mut self, cx: &mut Context<Self>) {
        let (client, pane, generation) = (self.client.clone(), self.pane.clone(), self.generation);
        cx.spawn(async move |this, cx| {
            let r = client.agent_prompt(&pane).await;
            let _ = this.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                if let Ok(p) = r {
                    this.prompt = Some(p);
                    this.prompt_at = Instant::now();
                    this.sync_prompt(cx);
                    this.note_asks(cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn answer(&mut self, choice: Value, cx: &mut Context<Self>) {
        let Some(id) = self.open_prompt().map(|q| q.prompt_id.clone()).filter(|id| !id.is_empty()) else { return };
        if self.ask.busy {
            return;
        }
        if self.thread.is_some() && self.open_prompt().is_some_and(|q| lets_edit(q, &choice)) {
            cx.emit(ChatEvent::ThreadMayEdit);
        }
        self.note_answer();
        self.card_answered(true);
        self.ask.busy = true;
        self.ask.notice = None;
        let agent = self.label();
        let (client, pane, generation) = (self.client.clone(), self.pane.clone(), self.generation);
        cx.spawn(async move |this, cx| {
            let r = client.agent_answer(&pane, &id, choice).await;
            let _ = this.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                this.ask.busy = false;
                this.ask.confirming = None;
                let reread = match r {
                    Ok(()) => {
                        this.ask.sent = true;
                        this.ask.free = None;
                        true
                    }
                    Err(e) if e.unauthorized() => {
                        cx.emit(ChatEvent::Unauthorized);
                        false
                    }
                    Err(e) => {
                        let (text, reread) = match e.code.as_deref() {
                            Some("invalid_choice") => (format!("{agent} did not take this answer; check it and send again."), false),
                            Some("invalid_text") => ("The answer cannot hold line breaks or control characters.".into(), false),
                            Some("text_too_long") => (format!("The answer is too long: the limit is {MAX_FREE_TEXT} bytes."), false),
                            Some("text_not_confirmed") => ("The text may be in the dialog but was not sent; check it in the terminal.".into(), true),
                            Some("prompt_changed") => ("The screen changed; check the dialog again.".into(), true),
                            Some("step_not_confirmed") => ("That tab did not open; check the dialog.".into(), true),
                            Some("busy") => ("Zellij is busy; try again.".into(), true),
                            Some("prompt_answered_elsewhere") => ("This question was already answered in the terminal.".into(), true),
                            Some("prompt_expired") => ("This dialog was already answered.".into(), true),
                            Some("view_only") => ("This device may only view.".into(), false),
                            Some("answer_not_confirmed") => {
                                ("The answer was sent but the dialog is still open; check it in the terminal.".into(), true)
                            }
                            _ => ("Could not confirm the answer; check the dialog.".into(), true),
                        };
                        this.ask.notice = Some(text);
                        reread
                    }
                };
                if reread {
                    this.refresh_prompt(cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn send_free_text(&mut self, cx: &mut Context<Self>) {
        let Some(text) = self.ask.free.as_ref().map(|f| f.read(cx).text()) else { return };
        if text.trim().is_empty() || text.len() > MAX_FREE_TEXT {
            return;
        }
        self.answer(json!({ "text": text }), cx);
    }

    fn open_free_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| {
            let mut a = TextArea::new(cx, "Type your answer");
            a.set_single_line(true);
            a
        });
        self.ask._subs.push(cx.subscribe(&input, |this: &mut Self, _, ev: &TextAreaEvent, cx| match ev {
            TextAreaEvent::Submit => this.send_free_text(cx),
            TextAreaEvent::Cancel => {
                this.ask.free = None;
                cx.notify();
            }
            TextAreaEvent::Changed => cx.notify(),
            _ => {}
        }));
        window.focus(&input.focus_handle(cx), cx);
        self.ask.free = Some(input);
        cx.notify();
    }

    fn send_form(&mut self, cx: &mut Context<Self>) {
        let Some(fields) = self.open_prompt().and_then(|q| q.fields.clone()) else { return };
        let mut answer = serde_json::Map::new();
        for f in &fields {
            if !shown(&self.ask, &fields, f, cx) {
                continue;
            }
            match field_value(&self.ask, f, cx) {
                Some(Value::String(s)) if matches!(f.kind.as_str(), "number" | "integer") => {
                    self.ask.notice = Some(format!("“{}” takes a number, not “{}”.", visible_unsafe(if f.title.is_empty() { &f.key } else { &f.title }), visible_unsafe(&s)));
                    cx.notify();
                    return;
                }
                Some(Value::Array(a)) if a.is_empty() && f.required => {
                    self.ask.notice = Some("Answer every required question.".into());
                    cx.notify();
                    return;
                }
                Some(v) => {
                    answer.insert(f.key.clone(), v);
                }
                None if f.required => {
                    self.ask.notice = Some("Answer every required question.".into());
                    cx.notify();
                    return;
                }
                None => {}
            }
        }
        self.answer(json!({ "answer": answer }), cx);
    }

    fn show_terminal(&mut self, cx: &mut Context<Self>) {
        cx.emit(ChatEvent::ShowTerminal);
    }

    // --- drawing -------------------------------------------------------------

    pub(super) fn choice_row(&self, id: SharedString, n: Option<u32>, label: String, detail: String, on: bool, tick: Option<bool>, danger: bool, t: &Theme) -> gpui::Stateful<gpui::Div> {
        let busy = self.ask.busy;
        div()
            .id(id)
            .w_full()
            .flex()
            .items_start()
            .gap(u(12.))
            .min_h(u(40.))
            .px(u(10.))
            .py(u(8.))
            .rounded(u(RADIUS_CONTROL))
            .border_1()
            .text_size(u(14.))
            .text_color(if danger { t.danger } else { t.text })
            .map(|d| if on { d.border_color(t.accent.opacity(0.5)).bg(t.accent_soft) } else { d.border_color(t.border_strong).hover(|s| s.bg(t.surface)) })
            .when(busy, |d| d.opacity(0.6))
            .when(!busy, |d| d.cursor_pointer())
            .when_some(n, |d, n| {
                d.child(
                    div()
                        .size(u(24.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(u(RADIUS_CONTROL))
                        .border_1()
                        .text_size(u(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .map(|d| {
                            if on {
                                d.border_color(t.accent).bg(t.accent).text_color(t.accent_fg)
                            } else if danger {
                                d.border_color(t.danger.opacity(0.4)).text_color(t.danger)
                            } else {
                                d.border_color(t.border_strong).bg(t.surface).text_color(t.muted)
                            }
                        })
                        .child(n.to_string()),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().font_weight(FontWeight::MEDIUM).child(label))
                    .when(!detail.is_empty(), |d| d.child(div().text_size(u(13.)).text_color(t.muted).child(detail))),
            )
            .when_some(tick, |d, on| {
                d.child(
                    div()
                        .mt(u(2.))
                        .size(u(16.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(3.))
                        .border_1()
                        .map(|d| if on { d.border_color(t.accent).bg(t.accent).text_color(t.accent_fg) } else { d.border_color(t.border_strong) })
                        .text_size(u(11.))
                        .when(on, |d| d.child("✓")),
                )
            })
    }

    fn option_row(&self, q: &Prompt, o: &PromptOption, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let multi = q.kind == "multiselect";
        let ticks = multi && o.label != "Chat about this";
        let opencode = self.agent == "opencode" && q.kind == "permission";
        let label = match (opencode, o.index) {
            (true, 1) => "Yes, once".to_string(),
            (true, 2) => "Yes, always".to_string(),
            (true, 3) => "No".to_string(),
            _ => visible_unsafe(&o.label),
        };
        let mut detail = visible_unsafe(&o.detail);
        if !o.preview.is_empty() {
            detail = if detail.is_empty() { visible_lines(&o.preview) } else { format!("{detail}\n{}", visible_lines(&o.preview)) };
        }
        let (index, grants) = (o.index, o.grants);
        self.choice_row(
            SharedString::from(format!("opt-{}", o.index)),
            Some(o.index),
            label,
            detail,
            ticks && o.checked,
            ticks.then_some(o.checked),
            refusing(&o.label),
            t,
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            if this.ask.busy {
                return;
            }
            if grants {
                this.ask.confirming = Some(index);
                cx.notify();
            } else {
                this.answer(json!(index), cx);
            }
        }))
        .into_any_element()
    }

    fn free_text_row(&self, index: u32, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(input) = self.ask.free.clone() else {
            return self
                .choice_row(SharedString::from("opt-free"), Some(index), "Other…".into(), String::new(), false, None, false, t)
                .on_click(cx.listener(|this, _, window, cx| {
                    if !this.ask.busy {
                        this.open_free_text(window, cx)
                    }
                }))
                .into_any_element();
        };
        let len = input.read(cx).text().len();
        let empty = input.read(cx).text().trim().is_empty();
        let ok = !empty && len <= MAX_FREE_TEXT && !self.ask.busy;
        div()
            .flex()
            .flex_col()
            .gap(u(6.))
            .child(div().text_size(u(13.)).font_weight(FontWeight::MEDIUM).text_color(t.muted).child("Your answer"))
            .child(self.input_box(input, t))
            .when(len > MAX_FREE_TEXT, |d| d.child(div().text_size(u(12.)).text_color(t.danger).child(format!("Too long: the limit is {MAX_FREE_TEXT} bytes."))))
            .child(
                div()
                    .flex()
                    .gap(u(8.))
                    .child(
                        button("free-send", "Send", Kind::Primary, cx)
                            .when(!ok, |d| d.opacity(0.5))
                            .on_click(cx.listener(|this, _, _, cx| this.send_free_text(cx))),
                    )
                    .child(button("free-cancel", "Cancel", Kind::Plain, cx).on_click(cx.listener(|this, _, _, cx| {
                        this.ask.free = None;
                        cx.notify();
                    }))),
            )
            .into_any_element()
    }

    fn input_box(&self, input: Entity<TextArea>, t: &Theme) -> impl IntoElement {
        div()
            .px(u(10.))
            .py(u(8.))
            .rounded(u(RADIUS_CONTROL))
            .border_1()
            .border_color(t.border_strong)
            .bg(t.composer_bg)
            .text_size(u(14.))
            .line_height(relative(1.5))
            .child(input)
    }

    fn form(&self, fields: &[PromptField], t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let mut out: Vec<AnyElement> = Vec::new();
        for f in fields.iter().filter(|f| shown(&self.ask, fields, f, cx)) {
            let title = visible_unsafe(if f.title.is_empty() { &f.key } else { &f.title });
            let mut rows: Vec<AnyElement> = Vec::new();
            let key = f.key.clone();
            match f.kind.as_str() {
                "boolean" => {
                    for (i, (label, v)) in [("Yes", true), ("No", false)].into_iter().enumerate() {
                        let on = self.ask.values.get(&f.key) == Some(&Value::Bool(v));
                        let key = key.clone();
                        rows.push(
                            self.choice_row(SharedString::from(format!("f-{key}-{i}")), None, label.into(), String::new(), on, None, false, t)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.ask.values.insert(key.clone(), Value::Bool(v));
                                    cx.notify();
                                }))
                                .into_any_element(),
                        );
                    }
                }
                "multiselect" => {
                    let chosen: Vec<Value> = self.ask.values.get(&f.key).and_then(|v| v.as_array().cloned()).unwrap_or_default();
                    for (i, o) in f.options.iter().enumerate() {
                        let on = chosen.contains(&Value::String(o.value.clone()));
                        let (key, value) = (key.clone(), o.value.clone());
                        rows.push(
                            self.choice_row(SharedString::from(format!("f-{key}-{i}")), None, visible_unsafe(&o.label), visible_unsafe(&o.detail), on, Some(on), false, t)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let mut list = this.ask.values.get(&key).and_then(|v| v.as_array().cloned()).unwrap_or_default();
                                    let v = Value::String(value.clone());
                                    if let Some(p) = list.iter().position(|x| *x == v) {
                                        list.remove(p);
                                    } else {
                                        list.push(v);
                                    }
                                    this.ask.values.insert(key.clone(), Value::Array(list));
                                    cx.notify();
                                }))
                                .into_any_element(),
                        );
                    }
                }
                _ if !f.options.is_empty() => {
                    let other = self.ask.other.contains(&f.key);
                    for (i, o) in f.options.iter().enumerate() {
                        let on = !other && self.ask.values.get(&f.key) == Some(&Value::String(o.value.clone()));
                        let (key, value) = (key.clone(), o.value.clone());
                        rows.push(
                            self.choice_row(SharedString::from(format!("f-{key}-{i}")), Some(i as u32 + 1), visible_unsafe(&o.label), visible_unsafe(&o.detail), on, None, false, t)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.ask.other.remove(&key);
                                    this.ask.values.insert(key.clone(), Value::String(value.clone()));
                                    cx.notify();
                                }))
                                .into_any_element(),
                        );
                    }
                    if f.custom {
                        let k2 = key.clone();
                        rows.push(
                            self.choice_row(SharedString::from(format!("f-{key}-other")), Some(f.options.len() as u32 + 1), "Other…".into(), String::new(), other, None, false, t)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.ask.other.insert(k2.clone());
                                    if let Some(i) = this.ask.inputs.get(&k2) {
                                        window.focus(&i.focus_handle(cx), cx);
                                    }
                                    cx.notify();
                                }))
                                .into_any_element(),
                        );
                        if let Some(input) = self.ask.inputs.get(&f.key).filter(|_| other) {
                            rows.push(self.input_box(input.clone(), t).into_any_element());
                        }
                    }
                }
                _ => {
                    if let Some(input) = self.ask.inputs.get(&f.key) {
                        rows.push(self.input_box(input.clone(), t).into_any_element());
                    }
                }
            }
            out.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(u(6.))
                    .child(
                        div()
                            .flex()
                            .gap(u(6.))
                            .text_size(u(14.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(title)
                            .when(f.required, |d| d.child(div().text_color(t.subtle).font_weight(FontWeight::NORMAL).child("required"))),
                    )
                    .when(!f.description.is_empty(), |d| d.child(div().text_size(u(13.)).text_color(t.muted).child(visible_lines(&f.description))))
                    .children(rows)
                    .into_any_element(),
            );
        }
        div().flex().flex_col().gap(u(14.)).children(out).into_any_element()
    }

    /// The card in the composer's place while the agent asks.
    pub(super) fn prompt_card(&self, q: &Prompt, max_h: gpui::Pixels, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let agent = self.label();
        let read_only = super::read_only(q);
        let answerable = !read_only && !q.prompt_id.is_empty() && !self.ask.sent;
        let multi = q.kind == "multiselect";
        let title = if self.agent == "opencode" && q.kind == "permission" && !q.action.is_empty() {
            format!("Allow {}?", visible_unsafe(&q.action))
        } else {
            visible_unsafe(&q.title)
        };
        let confirming = q.options.iter().find(|o| o.grants && Some(o.index) == self.ask.confirming).cloned();
        let notice = self.ask.notice.clone().or_else(|| read_only.then(|| "Answer this dialog in the terminal.".to_string()));

        let steps: Vec<AnyElement> = q
            .steps
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let last = i + 1 == q.steps.len();
                div()
                    .id(("step", i))
                    .flex()
                    .items_center()
                    .gap(u(6.))
                    .h(u(32.))
                    .px(u(10.))
                    .border_b_2()
                    .border_color(if s.current { t.accent } else { gpui::transparent_black() })
                    .text_size(u(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if s.current { t.text } else { t.muted })
                    .child(
                        div()
                            .size(u(20.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .text_size(u(11.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .map(|d| {
                                if s.answered {
                                    d.bg(t.ok.opacity(0.15)).text_color(t.ok).child("✓")
                                } else if s.current {
                                    d.bg(t.accent).text_color(t.accent_fg).child(if last { "➤".to_string() } else { (i + 1).to_string() })
                                } else {
                                    d.border_1().border_color(t.border_strong).child(if last { "➤".to_string() } else { (i + 1).to_string() })
                                }
                            }),
                    )
                    .child(div().max_w(u(220.)).truncate().child(visible_unsafe(&s.label)))
                    .when(answerable && !s.current, |d| {
                        d.cursor_pointer().hover(|s| s.text_color(t.text)).on_click(cx.listener(move |this, _, _, cx| this.answer(json!({ "step": i }), cx)))
                    })
                    .into_any_element()
            })
            .collect();

        let answers: Option<AnyElement> = if !answerable {
            None
        } else if let Some(fields) = q.fields.as_ref() {
            Some(self.form(fields, t, cx))
        } else if let Some(o) = confirming.as_ref() {
            let index = o.index;
            Some(
                div()
                    .flex()
                    .flex_col()
                    .gap(u(10.))
                    .child(div().text_size(u(14.)).child(format!(
                        "“{}”: once trusted, {agent} runs what is set up here (a folder’s settings, its hooks) without asking, and outside the sandbox. Trust it?",
                        visible_unsafe(&o.label)
                    )))
                    .child(
                        div()
                            .flex()
                            .gap(u(8.))
                            .child(button("trust-yes", "Yes, trust", Kind::Danger, cx).on_click(cx.listener(move |this, _, _, cx| this.answer(json!(index), cx))))
                            .child(button("trust-back", "Back", Kind::Plain, cx).on_click(cx.listener(|this, _, _, cx| {
                                this.ask.confirming = None;
                                cx.notify();
                            }))),
                    )
                    .into_any_element(),
            )
        } else {
            let free = q.free_text.as_ref().map(|f| f.index);
            let mut rows: Vec<AnyElement> = Vec::new();
            for o in q.options.iter().filter(|o| free.is_none_or(|f| o.index < f)) {
                rows.push(self.option_row(q, o, t, cx));
            }
            if let Some(f) = free {
                rows.push(self.free_text_row(f, t, cx));
                for o in q.options.iter().filter(|o| o.index > f) {
                    rows.push(self.option_row(q, o, t, cx));
                }
            }
            Some(div().flex().flex_col().gap(u(6.)).children(rows).into_any_element())
        };

        let open_terminal = button("open-terminal", "Open terminal", Kind::Plain, cx)
            .child(icon("square-terminal", 14., t.muted))
            .on_click(cx.listener(|this, _, _, cx| this.show_terminal(cx)));
        let actions = if answerable {
            let cancel_label = if q.hook {
                "Answer in the terminal"
            } else if self.agent == "opencode" {
                "Cancel"
            } else {
                "Cancel (Esc)"
            };
            let hook = q.hook;
            let primary = if q.fields.is_some() {
                Some(("Send", true))
            } else if multi && confirming.is_none() {
                Some((if q.steps.is_empty() { "Send" } else { "Next" }, false))
            } else {
                None
            };
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(u(8.))
                .pt(u(10.))
                .border_t_1()
                .border_color(t.border)
                .child(button("ask-cancel", cancel_label, Kind::Ghost, cx).on_click(cx.listener(move |this, _, _, cx| {
                    this.answer(json!("cancel"), cx);
                    if hook {
                        this.show_terminal(cx);
                    }
                })))
                .child(div().flex_1())
                .child(open_terminal)
                .when_some(primary, |d, (label, form)| {
                    d.child(button("ask-primary", label, Kind::Primary, cx).when(self.ask.busy, |d| d.opacity(0.6)).on_click(cx.listener(move |this, _, _, cx| {
                        if form { this.send_form(cx) } else { this.answer(json!("next"), cx) }
                    })))
                })
                .into_any_element()
        } else {
            div()
                .flex()
                .items_center()
                .gap(u(8.))
                .when(!read_only, |d| {
                    d.child(div().text_size(u(13.)).text_color(t.muted).child(if self.ask.sent { "Answer sent…".to_string() } else { format!("Waiting for {agent}…") }))
                })
                .child(div().flex_1())
                .child(open_terminal)
                .into_any_element()
        };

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
        let mut head = vec![header];
        if !steps.is_empty() {
            head.push(div().flex().flex_wrap().border_b_1().border_color(t.border).children(steps).into_any_element());
        }
        let mut middle: Vec<AnyElement> = Vec::new();
        // A question held for Claude Code's hook carries its own words, not
        // screen rows: shown as prose. With no header, the question is the
        // title; a long one is shown the same way instead.
        let question = q.hook.then(|| {
            if !q.body.is_empty() {
                Some(q.body.as_str())
            } else {
                (q.title.contains('\n') || q.title.chars().count() > 80).then_some(q.title.as_str())
            }
        });
        let question = question.flatten();
        if !(question.is_some() && q.body.is_empty()) {
            middle.push(div().text_size(u(15.)).font_weight(FontWeight::MEDIUM).child(if title.is_empty() { format!("{agent} is asking") } else { title }).into_any_element());
        }
        if let Some(text) = question {
            middle.push(self.question_prose(text, &q.prompt_id, t));
        } else if !q.body.is_empty() {
            middle.push(self.body_box(format!("prompt-body-{}", q.prompt_id), &q.body, true, t, cx));
        }
        if q.auto_block {
            middle.push(div().text_size(u(12.)).text_color(t.warn).child("Claude Code blocks this request by itself if it is not answered soon.").into_any_element());
        }
        if let Some(n) = notice {
            middle.push(div().text_size(u(13.)).text_color(t.warn).child(n).into_any_element());
        }
        if read_only || (!answerable && q.fields.is_some()) {
            // Shown only: what it asks, and its options, to read before
            // answering in the terminal.
            middle.extend(q.options.iter().map(|o| div().text_size(u(13.)).text_color(t.muted).child(format!("{}. {}", o.index, visible_unsafe(&o.label))).into_any_element()));
            middle.extend(q.fields.iter().flatten().map(|f| div().text_size(u(13.)).text_color(t.muted).child(format!("• {}", visible_unsafe(if f.title.is_empty() { &f.key } else { &f.title }))).into_any_element()));
        }
        middle.extend(answers);
        self.card_frame("prompt-card", max_h, head, middle, actions, t, cx)
    }

    /// A Claude Code question's words as markdown in the Chat's own font:
    /// the author's line breaks kept, a dense "intro: a; b; c" line as a
    /// list. Laid out once per text, not at every frame.
    fn question_prose(&self, text: &str, prompt_id: &str, t: &Theme) -> AnyElement {
        let md = {
            let mut cache = self.ask.question_md.borrow_mut();
            if cache.as_ref().is_none_or(|(src, _)| src != text) {
                *cache = Some((text.to_string(), super::question::question_markdown(text)));
            }
            cache.as_ref().map(|(_, md)| md.clone()).unwrap_or_default()
        };
        div()
            .flex()
            .flex_col()
            .gap(u(6.))
            .text_color(t.text)
            .children(crate::markdown::render(&md, &self.md_style(t), &format!("q-{prompt_id}"), None))
            .into_any_element()
    }

    /// The agent waits for an answer the server reads no dialog of: say so,
    /// with the terminal one click away.
    pub(super) fn waiting_card(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        // A thread says it where its box was (terminal_line).
        if self.agent_status() != "blocked" || self.open_prompt().is_some() || self.picker_quiet() || self.asks_elsewhere() {
            return None;
        }
        if self.answer_pending() {
            // The answer went; the agent's status has not caught up yet.
            return Some(div().mx(u(16.)).mt(u(8.)).px(u(12.)).text_size(u(13.)).text_color(t.muted).child("Answer sent…").into_any_element());
        }
        let text = if self.no_session {
            format!(
                "{} is waiting for you in the terminal: it asks something before its conversation starts, which Chat cannot read yet.",
                self.label()
            )
        } else {
            format!("{} is waiting for you in the terminal.", self.label())
        };
        Some(
            div()
                .mx(u(16.))
                .mt(u(8.))
                .px(u(12.))
                .py(u(8.))
                .flex()
                .items_center()
                .gap(u(8.))
                .rounded(u(10.))
                .border_1()
                .border_color(t.danger.opacity(0.5))
                .bg(t.raised)
                .text_size(u(13.))
                .child(icon("circle-alert", 16., t.danger))
                .child(div().flex_1().child(text))
                .child(
                    button("waiting-open", "Open terminal", Kind::Plain, cx)
                        .on_click(cx.listener(|this, _, _, cx| this.show_terminal(cx))),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refusing_words() {
        assert!(refusing("No, and tell Claude what to do differently"));
        assert!(refusing("Cancel"));
        assert!(!refusing("Nothing else"));
        assert!(!refusing("Yes"));
    }

    #[test]
    fn only_an_approval_lets_a_thread_edit() {
        let option = |index, label: &str| PromptOption { index, label: label.into(), ..Default::default() };
        let options = vec![option(1, "Yes"), option(2, "Yes, and don't ask again"), option(3, "No, keep planning")];
        let mut q = Prompt { kind: "permission".into(), options, ..Default::default() };
        assert!(lets_edit(&q, &json!(1)) && lets_edit(&q, &json!(2)));
        assert!(!lets_edit(&q, &json!(3)) && !lets_edit(&q, &json!("cancel")));
        // A question of the agent's allows nothing.
        q.kind = "select".into();
        assert!(!lets_edit(&q, &json!(1)));
        // A plan's approval, whatever kind of card it comes as.
        q.title = "Ready to code?".into();
        assert!(lets_edit(&q, &json!(1)) && !lets_edit(&q, &json!(3)) && !lets_edit(&q, &json!({"text": "Add tests"})));
    }
}

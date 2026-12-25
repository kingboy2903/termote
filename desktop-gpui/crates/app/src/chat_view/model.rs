//! The model chip under the composer: the model in use, and a menu to switch it in one click without touching the draft. Claude Code
//! takes "/model <alias>" and switches at once; Codex opens its own model
//! menu for "/model", which the Chat shows as a card. The PWA has no such
//! chip: it only shows the model on the agent's card.
//!
//! Claude Code's menu offers "All models…" first (a bare "/model", which
//! opens Claude Code's own picker: the models the account has, shown in the
//! Chat as the screen-menu card), then quick picks by full model ID (one
//! table, CLAUDE_MODELS, to update when new models come out) and
//! "Custom…", any ID or alias typed in.
//!
//! Every switch is for this session only. "/model <name>" would also save
//! the model as the default for new sessions (in ~/.claude/settings.json),
//! and has no session-only form; Claude Code's picker does: "s" on a row
//! (modelPicker:thisSessionOnly). So a quick pick or Custom… sends a bare
//! "/model", finds the model's row on the picker read off the screen, and
//! presses "s" there; a row the user picks on the card takes "s" too. The
//! chip shows the picked model at once, until the agent answers on it (then
//! the reported model again), and goes back if Claude Code refuses it. No
//! card shows while the chip picks its row, until the picker leaves.
//!
//! The model in use (in_use) comes from the transcript and the overview:
//! Claude Code's last "Set model to …" note, typed in the terminal or picked
//! here, until the agent answers after it, then the model of its last answer
//! (the overview's usage.model, read every 5 s with the other chips). A Chat
//! made again (back from the terminal, another tab, a restart) reads it the
//! same way; neither known, the chip says "Model". The "/model" command
//! that such a note answers shows as the note's line alone.

use gpui::{Anchor, AnyElement, Context, Focusable, SharedString, anchored, deferred, div, prelude::*, px};
use std::time::{Duration, Instant};

use super::screen::{PICKER_WAIT, is_claude_model_picker};
use super::{ChatView, Restore, visible_unsafe};
use termote_client::types::Entry;
use crate::theme::{RADIUS_CONTROL, Theme};
use crate::ui::{icon, u};

/// Claude Code's quick picks: what "/model <arg>" takes (a full model ID or
/// an alias) and the name shown. Older or newer models are one "All
/// models…" or "Custom…" away.
pub const CLAUDE_MODELS: &[(&str, &str)] = &[
    ("default", "Default (recommended)"),
    ("claude-fable-5-2", "Fable 5.2"),
    ("claude-opus-5-5", "Opus 5.5"),
    ("claude-sonnet-5-5", "Sonnet 5.5"),
    ("claude-haiku-5-5", "Haiku 5.5"),
    ("opusplan", "Opus Plan Mode"),
];

/// The quick pick a reported model is ("claude-fable-5-2-20261101" →
/// "claude-fable-5-2"): a full ID the model starts with, followed by its
/// end, a date or a "[1m]"-like tail. Default and Opus Plan Mode are
/// aliases the server never reports, so never checked.
pub fn current_pick(model: &str) -> Option<&'static str> {
    let m = model.to_ascii_lowercase();
    CLAUDE_MODELS.iter().map(|&(arg, _)| arg).filter(|a| a.starts_with("claude-")).find(|a| {
        m.strip_prefix(a).is_some_and(|rest| rest.is_empty() || rest.starts_with('-') || rest.starts_with('['))
    })
}

/// A model typed in "Custom…": an ID or alias as "/model" takes it, one
/// word without control characters.
pub fn custom_model(text: &str) -> Result<String, &'static str> {
    let t = text.trim();
    if t.is_empty() {
        return Err("Type a model ID or alias.");
    }
    if t.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("A model ID has no spaces.");
    }
    if t.chars().count() > 100 {
        return Err("That is too long for a model ID.");
    }
    Ok(t.to_string())
}

/// The name a quick pick or custom model is shown by on the chip and looked
/// for on Claude Code's picker ("claude-fable-5-2" → "Fable 5.2").
pub fn pick_name(arg: &str) -> String {
    match CLAUDE_MODELS.iter().find(|&&(a, _)| a == arg) {
        Some(&(_, name)) => name.trim_end_matches(" (recommended)").to_string(),
        None => short_model(arg),
    }
}

/// Where `needle` stands as whole words in `hay` (both lowercase): not
/// inside a longer word or version ("opus 5" is not in "opus 5.5").
fn has_phrase(hay: &str, needle: &str) -> Option<usize> {
    if needle.is_empty() {
        return None;
    }
    let mut from = 0;
    while let Some(k) = hay[from..].find(needle) {
        let at = from + k;
        let end = at + needle.len();
        let before_ok = hay[..at].chars().next_back().is_none_or(|c| !c.is_alphanumeric());
        let mut after = hay[end..].chars();
        let after_ok = match after.next() {
            None => true,
            Some('.') => !after.next().is_some_and(|c| c.is_ascii_digit()),
            Some(c) => !c.is_alphanumeric(),
        };
        if before_ok && after_ok {
            return Some(at);
        }
        from = at + needle.chars().next().map_or(1, char::len_utf8);
    }
    None
}

/// The row of Claude Code's model picker that a pick names: "default" its
/// Default row; else a row (not Default's, whose text names other models)
/// that names the model ("Fable 5.2"), its alias ("sonnet") or its ID, a row
/// that starts with it first. None: not listed (folded under "More models",
/// or not offered), and the user picks on the card.
pub fn picker_row(options: &[String], arg: &str, name: &str) -> Option<usize> {
    let rows: Vec<String> = options.iter().map(|o| o.trim().to_lowercase()).collect();
    if arg.eq_ignore_ascii_case("default") {
        return rows.iter().position(|r| r.starts_with("default"));
    }
    let mut needles = vec![name.to_lowercase(), arg.to_lowercase()];
    if arg.eq_ignore_ascii_case("opusplan") {
        needles.insert(0, "opus plan".into());
    }
    let others: Vec<(usize, &String)> = rows.iter().enumerate().filter(|(_, r)| !r.starts_with("default")).collect();
    needles.iter().find_map(|n| {
        let hits: Vec<(usize, usize)> = others.iter().filter_map(|&(i, r)| has_phrase(r, n).map(|at| (i, at))).collect();
        hits.iter().find(|&&(_, at)| at == 0).or(hits.first()).map(|&(i, _)| i)
    })
}

/// The model a picker row names, for the chip: "Default", "Opus Plan
/// Mode", else its first "<Family> <version>" ("Opus Opus 5.5 · Most
/// capable…" → "Opus 5.5"), else its first word.
pub fn option_name(option: &str) -> String {
    let o = option.trim();
    let l = o.to_lowercase();
    if l.starts_with("default") {
        return "Default".into();
    }
    if l.starts_with("opus plan") {
        return "Opus Plan Mode".into();
    }
    family_version(o).unwrap_or_else(|| o.split_whitespace().next().map(str::to_string).unwrap_or_default())
}

/// The first "<Family> <version>" in a text ("Opus 5.5 · For complex
/// work" → "Opus 5.5").
fn family_version(text: &str) -> Option<String> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let version = |w: &str| w.split('.').all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()));
    words
        .windows(2)
        .find(|w| w[0].chars().next().is_some_and(char::is_uppercase) && w[0].chars().all(char::is_alphabetic) && version(w[1]))
        .map(|w| format!("{} {}", w[0], w[1]))
}

/// What the Default row of Claude Code's picker says it is ("Default
/// (recommended) ✔  Opus 5.5 · For complex work…" → "Opus 5.5").
pub fn default_row_model(option: &str) -> Option<String> {
    let o = option.trim();
    if !o.to_lowercase().starts_with("default") {
        return None;
    }
    family_version(&o["default".len()..])
}

/// The quick pick a model Claude Code named is: "Opus 5.5 (default)" or
/// "Default (Opus 5.5)" the Default one, "Opus Plan Mode" its alias, else
/// the pick of that name or ID.
pub fn label_pick(label: &str) -> Option<&'static str> {
    let l = label.trim().to_lowercase();
    if l.starts_with("default") || l.ends_with("(default)") {
        return Some("default");
    }
    if l.starts_with("opus plan") {
        return Some("opusplan");
    }
    CLAUDE_MODELS.iter().map(|&(a, _)| a).find(|a| pick_name(a).eq_ignore_ascii_case(label.trim())).or_else(|| current_pick(&l))
}

/// The model a Default label names: "Opus 5.5 (default)", "Default (Opus
/// 5.5)" → "Opus 5.5"; None when it names none.
pub fn label_resolves(label: &str) -> Option<String> {
    let t = label.trim();
    if label_pick(t) != Some("default") {
        return None;
    }
    let l = t.to_lowercase();
    if l.ends_with("(default)") {
        return family_version(&t[..t.len() - "(default)".len()]);
    }
    family_version(&t["default".len()..].replace(['(', ')'], " "))
}

/// The model Claude Code last said it set in the conversation read ("Set
/// model to …"), and whether the agent answered after it.
#[derive(Debug, PartialEq)]
pub struct Noted {
    pub label: String,
    pub answered: bool,
}

/// The text of an entry's text parts.
fn entry_text(e: &Entry) -> String {
    e.parts.iter().filter(|p| p.kind == "text").map(|p| p.text.as_str()).collect::<Vec<_>>().join("\n")
}

/// The last switch Claude Code confirmed in `entries` (typed in the
/// terminal or picked from the chip; it stays in the transcript, so it
/// outlives the Chat and the app). A refusal changed nothing: the switch
/// before it still holds.
pub fn noted_model(entries: &[Entry]) -> Option<Noted> {
    let mut answered = false;
    for e in entries.iter().rev() {
        match e.role.as_str() {
            "assistant" => answered = true,
            "note" => {
                if let Some(Ok(label)) = model_note(&entry_text(e))
                    && !label.is_empty()
                {
                    return Some(Noted { label, answered });
                }
            }
            _ => {}
        }
    }
    None
}

/// What the chip shows and the menu checks, from the last switch noted and
/// the model of the last answer (the overview's, empty: unknown). A switch
/// not answered on yet is the model in use; once answered, the answer's
/// model is, the switch telling only which choice it was (Default, Opus Plan
/// Mode). Neither known: None, and the chip says "Model".
pub fn in_use(noted: Option<&Noted>, model: &str) -> (Option<String>, Option<&'static str>) {
    let reported = (!model.is_empty()).then(|| short_model(model));
    let Some(n) = noted else { return (reported, current_pick(model)) };
    let pick = label_pick(&n.label);
    let Some(r) = reported.filter(|_| n.answered) else { return (Some(n.label.clone()), pick) };
    match pick {
        Some("default") => match label_resolves(&n.label) {
            Some(x) if x.eq_ignore_ascii_case(&r) => (Some(n.label.clone()), pick),
            // Default answered on another model: the model is that one.
            Some(_) => (Some(r), current_pick(model)),
            None => (Some(r), pick),
        },
        Some("opusplan") => (Some(r), pick),
        _ => (Some(r), current_pick(model)),
    }
}

/// Whether an entry is the user's "/model" command (bare or with an
/// argument).
pub fn is_model_command(e: &Entry) -> bool {
    let t = entry_text(e);
    let t = t.trim();
    e.role == "user" && t.strip_prefix("/model").is_some_and(|r| r.is_empty() || r.starts_with(char::is_whitespace))
}

/// A "/model" the next entry answers with Claude Code's note: the note
/// line alone tells the switch, without the command's bubble above it.
pub fn model_command_answered(entries: &[Entry], i: usize) -> bool {
    entries.get(i).is_some_and(is_model_command)
        && entries.get(i + 1).is_some_and(|n| n.role == "note" && model_note(&entry_text(n)).is_some())
}

/// What Claude Code said about a model switch, in the note of its command
/// output: Some(Ok(name)) it switched ("Set model to `Fable 5.2` …"; the
/// name may be empty), Some(Err) it did not (another note about the model:
/// "Kept the model …", "Couldn't switch model: …"), None another note.
pub fn model_note(text: &str) -> Option<Result<String, ()>> {
    let t = text.trim();
    let l = t.to_lowercase();
    if l.starts_with("set model to") {
        let rest = t["set model to".len()..].trim_start();
        // Quoted (2.1.352: "Set model to `Opus 5.5 (default)` for this
        // session only"): the whole quote, its "(default)" too.
        for q in ["`", "**"] {
            if let Some(end) = rest.strip_prefix(q).and_then(|r| r.find(q)) {
                return Some(Ok(rest[q.len()..q.len() + end].trim().to_string()));
            }
        }
        let cut =[" (", " and ", " for ", "\n"].iter().filter_map(|c| rest.find(c)).min().unwrap_or(rest.len());
        let name = rest[..cut].trim_matches(|c: char| c == '`' || c == '*' || c == '.' || c.is_whitespace());
        return Some(Ok(name.to_string()));
    }
    l.contains("model").then_some(Err(()))
}

/// A switch picked from the chip, for this session only.
pub(super) struct Switch {
    /// What the chip shows meanwhile ("Fable 5.2").
    label: String,
    /// The quick pick it is, for the menu's check.
    pick: Option<&'static str>,
    /// Still to pick on Claude Code's picker: its "/model" argument.
    want: Option<String>,
    /// The model reported when it was picked.
    before: String,
    /// When the picker first showed while a row was still wanted.
    seen: Option<Instant>,
    /// When an answer came after it.
    answered: Option<Instant>,
    /// When the chip picked its row on the picker: until the picker goes
    /// (the arrows to the row, then "s"), its card does not show.
    pressed: Option<Instant>,
}

/// How long the picker may take to draw its rows before a model not on it
/// is given up (the card stays for the user).
const ROWS_WAIT: Duration = Duration::from_millis(1500);
/// After an answer, how long the overview may still report the older model.
const REPORT_WAIT: Duration = Duration::from_secs(12);
/// How long the picker may stay once the chip picked its row: the arrows'
/// wait (terminal_view's MOVE_WAIT) and the screen's grace after "s". Past
/// it, a picker still there is shown, for the user to pick on.
const PRESS_HOLD: Duration = Duration::from_secs(6);

/// Whether the chip still drives the picker (its card hidden): its row is
/// still to find (`wanted`), or the row was picked (`pressed`) and the
/// screen shows that picker or nothing, for PRESS_HOLD at most. Another
/// question in its place (Claude Code's "Switch model?") is the user's.
pub fn chip_drives(wanted: bool, pressed: Option<Instant>, menu: Option<&termote_term::Choices>) -> bool {
    wanted || pressed.is_some_and(|at| at.elapsed() < PRESS_HOLD && menu.is_none_or(is_claude_model_picker))
}

/// The chip's text for a switch: its model, or "Switching to <model>…"
/// while the app still drives the picker.
pub fn chip_label(label: &str, picking: bool) -> String {
    if picking { format!("Switching to {label}…") } else { label.to_string() }
}

/// "claude-opus-4-5-20251101" → "Opus 4.5", "claude-3-5-haiku-20241022" →
/// "Haiku 3.5"; another agent's model ("gpt-5.1-codex") as it is.
pub fn short_model(model: &str) -> String {
    let Some(rest) = model.strip_prefix("claude-") else { return model.to_string() };
    let (rest, tail) = match rest.find('[') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, ""),
    };
    let parts: Vec<&str> = rest.split('-').filter(|p| !(p.len() == 8 && p.chars().all(|c| c.is_ascii_digit()))).collect();
    let words: Vec<&str> = parts.iter().copied().filter(|p| !p.chars().all(|c| c.is_ascii_digit())).collect();
    let nums: Vec<&str> = parts.iter().copied().filter(|p| p.chars().all(|c| c.is_ascii_digit())).collect();
    if words.is_empty() {
        return model.to_string();
    }
    let family: Vec<String> = words
        .iter()
        .map(|w| {
            let mut c = w.chars();
            c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
        })
        .collect();
    let mut s = family.join(" ");
    if !nums.is_empty() {
        s.push(' ');
        s.push_str(&nums.join("."));
    }
    s.push_str(tail);
    s
}

impl ChatView {
    /// The model of the pane's agent, from the overview (empty: unknown).
    pub fn set_model(&mut self, model: String, cx: &mut Context<Self>) {
        // Answered on since the switch: the reported model is the agent's
        // own again, once it changed or the overview had time to.
        let done = self
            .model_switch
            .as_ref()
            .is_some_and(|s| s.want.is_none() && s.answered.is_some_and(|at| model != s.before || at.elapsed() >= REPORT_WAIT));
        if done {
            self.model_switch = None;
            cx.notify();
        }
        if self.model != model {
            self.model = model;
            cx.notify();
        }
    }

    /// The model the chip shows: "Switching to …" while its row is still
    /// to pick, a switch's until it is answered on, else the model in use
    /// (in_use).
    fn chip_model(&self) -> Option<String> {
        match &self.model_switch {
            Some(s) if !s.label.is_empty() => Some(chip_label(&s.label, s.want.is_some())),
            _ => self.in_use().0,
        }
    }

    /// The model in use and its quick pick: from Claude Code's last "Set
    /// model to …" in the conversation and the last answer's model. Read
    /// from the transcript, so a Chat made again (back from the terminal,
    /// another tab, the app started again) shows it too.
    fn in_use(&self) -> (Option<String>, Option<&'static str>) {
        let noted = if self.model_agent() == "claude" { noted_model(&self.entries) } else { None };
        in_use(noted.as_ref(), &self.model)
    }

    /// The chip drives Claude Code's model picker: "/model" went, and the
    /// picked model's row is still to press "s" on, or its keys are on their
    /// way while the picker still shows.
    pub(super) fn auto_picking(&self) -> bool {
        self.model_switch.as_ref().is_some_and(|s| chip_drives(s.want.is_some(), s.pressed, self.screen_menu()))
    }

    /// The switch went no further: the chip shows the reported model.
    pub(super) fn model_switch_failed(&mut self, why: Option<String>, cx: &mut Context<Self>) {
        if self.model_switch.take().is_some() {
            // A notice, not the error line, which the next transcript read
            // clears a moment later.
            if let Some(why) = why {
                self.notice = Some(super::send_notice::SendNotice::new(why));
            }
            cx.notify();
        }
    }

    /// A row of the picker was picked with "s" (by the chip, or on the
    /// card): the chip shows its model.
    pub(super) fn model_switch_picked(&mut self, name: Option<String>, cx: &mut Context<Self>) {
        let before = self.model_switch.as_ref().map_or_else(|| self.model.clone(), |s| s.before.clone());
        let pick = self.model_switch.as_ref().and_then(|s| s.pick);
        match name {
            Some(label) => {
                let pick = pick.filter(|p| pick_name(p) == label).or_else(|| CLAUDE_MODELS.iter().map(|&(a, _)| a).find(|a| pick_name(a) == label));
                self.model_switch = Some(Switch { label, pick, want: None, before, seen: None, answered: None, pressed: None });
            }
            None => {
                if let Some(s) = self.model_switch.as_mut() {
                    s.want = None;
                }
            }
        }
        cx.notify();
    }

    /// The picker on screen while a quick pick or Custom… waits for it: its
    /// row picked with "s". A model not on it, once its rows had time to
    /// draw (last: the timer's call), leaves the card to the user.
    pub(super) fn model_auto_pick(&mut self, last: bool, cx: &mut Context<Self>) {
        // Whatever opened it, the picker says what Default is.
        let default = self.screen_menu().filter(|c| self.model_agent() == "claude" && is_claude_model_picker(c)).and_then(|c| c.options.iter().find_map(|o| default_row_model(o)));
        if default.is_some() {
            self.model_default = default;
        }
        let Some(arg) = self.model_switch.as_ref().and_then(|s| s.want.clone()) else { return };
        if self.screen_sent() {
            return;
        }
        let Some(menu) = self.screen_menu().filter(|c| is_claude_model_picker(c)).cloned() else { return };
        let name = self.model_switch.as_ref().map(|s| s.label.clone()).unwrap_or_default();
        if let Some(i) = picker_row(&menu.options, &arg, &name) {
            self.choose_session_only(i, Some(name), cx);
            // No card while its keys go: the picker leaves by itself. Drawn
            // again once the hold is over, should it still be there.
            if let Some(s) = self.model_switch.as_mut() {
                s.pressed = Some(Instant::now());
            }
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(PRESS_HOLD).await;
                let _ = this.update(cx, |_, cx| cx.notify());
            })
            .detach();
            return;
        }
        if last {
            self.model_switch_failed(Some(format!("{} is not on Claude Code's list: pick a model below.", visible_unsafe(&name))), cx);
            return;
        }
        let first = match self.model_switch.as_mut() {
            Some(s) if s.seen.is_none() => {
                s.seen = Some(Instant::now());
                true
            }
            _ => false,
        };
        if first {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(ROWS_WAIT).await;
                let _ = this.update(cx, |this, cx| this.model_auto_pick(true, cx));
            })
            .detach();
        }
    }

    /// New transcript entries since a switch: Claude Code's note saying it
    /// switched (its name on the chip) or not (the chip goes back), and an
    /// answer, after which the reported model is the agent's own.
    pub(super) fn model_switch_heard(&mut self, new: &[Entry]) {
        if self.model_switch.is_none() {
            return;
        }
        for e in new {
            // A command's card: its output, not the command line before it.
            let text = || super::command_card::note_said(e);
            match e.role.as_str() {
                "note" => match model_note(&text()) {
                    Some(Ok(name)) => {
                        if let Some(s) = self.model_switch.as_mut() {
                            s.want = None;
                            if !name.is_empty() {
                                s.label = name;
                            }
                        }
                    }
                    Some(Err(())) => {
                        self.model_switch = None;
                        return;
                    }
                    None => {}
                },
                "assistant" => {
                    if let Some(s) = self.model_switch.as_mut().filter(|s| s.want.is_none()) {
                        s.answered.get_or_insert_with(Instant::now);
                    }
                }
                _ => {}
            }
        }
    }

    pub(super) fn model_agent(&self) -> String {
        let a = if self.agent.is_empty() { &self.pane_agent.0 } else { &self.agent };
        a.to_ascii_lowercase()
    }

    /// Picks a model: a bare "/model" as its own message, the draft
    /// untouched. It opens the agent's own picker, which the Chat shows as
    /// the screen-menu card; for a model picked here (Claude Code), its row
    /// is then picked with "s", for this session only.
    fn switch_model(&mut self, alias: Option<&str>, cx: &mut Context<Self>) {
        self.model_menu = false;
        self.model_custom_on = false;
        self.model_custom_err = None;
        if self.sending || self.cursor.is_empty() {
            self.notice = Some(super::send_notice::SendNotice::new("The agent cannot take a command now; try again in a moment."));
            cx.notify();
            return;
        }
        if let Some(arg) = alias {
            let label = pick_name(arg);
            let pick = CLAUDE_MODELS.iter().map(|&(a, _)| a).find(|a| *a == arg);
            self.model_switch = Some(Switch { label, pick, want: Some(arg.to_string()), before: self.model.clone(), seen: None, answered: None, pressed: None });
            // No picker by then: nothing changed.
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(PICKER_WAIT + Duration::from_secs(1)).await;
                let _ = this.update(cx, |this, cx| {
                    if this.model_switch.as_ref().is_some_and(|s| s.want.is_some() && s.seen.is_none()) {
                        this.model_switch_failed(Some("Claude Code's model menu did not open; the model is unchanged.".into()), cx);
                    }
                });
            })
            .detach();
        }
        self.expect_picker();
        self.deliver("/model".to_string(), Vec::new(), Restore::Nothing, cx);
    }

    /// "/model" did not go: no switch either.
    pub(super) fn model_send_failed(&mut self, cx: &mut Context<Self>) {
        self.model_switch_failed(None, cx);
    }

    /// The chip in the composer's footer: Claude Code opens the dropdown
    /// over it, Codex its own menu (as a card); nothing for another agent.
    pub(super) fn model_chip(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let agent = self.model_agent();
        if self.shell_on() || self.cursor.is_empty() || !matches!(agent.as_str(), "claude" | "codex") {
            return None;
        }
        let label = self.chip_model().map_or_else(|| "Model".to_string(), |m| visible_unsafe(&m));
        let codex = agent == "codex";
        let chip = div()
            .id("model-chip")
            .h(u(28.))
            .px(u(8.))
            .flex()
            .items_center()
            .gap(u(4.))
            .rounded(u(RADIUS_CONTROL))
            .border_1()
            .border_color(if self.model_menu { t.accent } else { t.border })
            .text_size(u(12.))
            .text_color(t.muted)
            .cursor_pointer()
            .hover(|s| s.bg(t.surface).text_color(t.text))
            .child(icon("bot", 13., t.muted))
            .child(div().max_w(u(200.)).truncate().child(label))
            .child(icon("chevron-down", 12., t.muted))
            .on_click(cx.listener(move |this, _, window, cx| {
                if codex {
                    this.switch_model(None, cx);
                } else if this.model_closed_at.take().is_some_and(|at| at.elapsed() < Duration::from_millis(400)) {
                    // This press already closed the open menu.
                } else {
                    this.open_model_menu(!this.model_menu, cx);
                }
                window.focus(&this.composer.focus_handle(cx), cx);
            }));
        // The dropdown hangs from the chip's top left, opening upward: it
        // floats over the Chat and leaves its layout alone.
        Some(
            div()
                .relative()
                .child(chip)
                .children(self.model_menu(t, cx).map(|menu| {
                    div().absolute().top_0().left_0().child(
                        deferred(anchored().anchor(Anchor::BottomLeft).snap_to_window_with_margin(px(8.)).child(menu)).with_priority(2),
                    )
                }))
                .into_any_element(),
        )
    }

    /// Opens (on the current model's row) or closes the dropdown.
    fn open_model_menu(&mut self, open: bool, cx: &mut Context<Self>) {
        self.model_menu = open;
        self.model_custom_on = false;
        self.model_custom_err = None;
        if open {
            self.model_active = menu_row_of(self.checked_pick());
        }
        cx.notify();
    }

    /// ↑/↓ while the dropdown is open: the next or previous row.
    pub(super) fn model_move(&mut self, down: bool, cx: &mut Context<Self>) {
        let n = MENU_ROWS;
        self.model_active = if down { (self.model_active + 1) % n } else { (self.model_active + n - 1) % n };
        cx.notify();
    }

    /// Enter while the dropdown is open: its highlighted row.
    pub(super) fn model_pick_active(&mut self, cx: &mut Context<Self>) {
        match self.model_active {
            0 => self.switch_model(None, cx),
            i if i <= CLAUDE_MODELS.len() => self.switch_model(Some(CLAUDE_MODELS[i - 1].0), cx),
            _ => {
                self.model_custom_on = true;
                self.model_custom_err = None;
                cx.notify();
            }
        }
    }

    /// "Custom…" entered: its text sent as "/model <text>", or why not.
    pub(super) fn submit_custom_model(&mut self, cx: &mut Context<Self>) {
        let text = self.model_custom.read(cx).text();
        match custom_model(&text) {
            Ok(m) => {
                self.model_custom.update(cx, |i, cx| i.set_text("", cx));
                self.switch_model(Some(&m), cx);
            }
            Err(e) => {
                self.model_custom_err = Some(e);
                cx.notify();
            }
        }
    }

    /// One row of the dropdown: a check and a name.
    fn model_row(&self, id: (&'static str, usize), name: SharedString, row: usize, on: bool, t: &Theme) -> gpui::Stateful<gpui::Div> {
        let active = self.model_active == row;
        div()
            .id(id)
            .h(u(26.))
            .px(u(8.))
            .flex()
            .items_center()
            .gap(u(6.))
            .rounded(u(RADIUS_CONTROL - 2.))
            .cursor_pointer()
            .map(|d| if active { d.bg(t.surface) } else { d.hover(|s| s.bg(t.surface)) })
            .text_size(u(13.))
            .text_color(t.text)
            .child(div().size(u(14.)).flex_none().children(on.then(|| icon("check", 14., t.accent))))
            .child(div().flex_1().min_w_0().truncate().child(name))
    }

    /// Claude Code's models in a small dropdown, the current one checked:
    /// All models and effort… (its own picker, with its effort line), the
    /// quick picks, Custom….
    fn model_menu(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.model_menu || self.model_agent() != "claude" {
            return None;
        }
        let current = self.checked_pick();
        let all = self.model_row(("model-all", 0), "All models and effort…".into(), 0, false, t).on_click(cx.listener(|this, _, window, cx| {
            this.switch_model(None, cx);
            window.focus(&this.composer.focus_handle(cx), cx);
        }));
        let default = self.default_model();
        let picks = CLAUDE_MODELS.iter().enumerate().map(|(i, &(arg, name))| {
            // Default says what it is, when known.
            let name: SharedString = match default.as_deref() {
                Some(m) if arg == "default" => format!("{name} · {}", visible_unsafe(m)).into(),
                _ => name.into(),
            };
            self.model_row(("model-pick", i), name, i + 1, current == Some(arg), t).on_click(cx.listener(move |this, _, window, cx| {
                this.switch_model(Some(arg), cx);
                window.focus(&this.composer.focus_handle(cx), cx);
            }))
        });
        let custom: AnyElement = if self.model_custom_on {
            div()
                .px(u(4.))
                .py(u(4.))
                .flex()
                .flex_col()
                .gap(u(4.))
                .child(self.model_custom.clone())
                .children(self.model_custom_err.map(|e| div().text_size(u(11.)).text_color(t.danger).child(e)))
                .into_any_element()
        } else {
            self.model_row(("model-custom", 0), "Custom…".into(), MENU_ROWS - 1, false, t)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.model_custom_on = true;
                    this.model_custom_err = None;
                    window.focus(&this.model_custom.focus_handle(cx), cx);
                    cx.notify();
                }))
                .into_any_element()
        };
        let divider = || div().mx(u(4.)).my(u(3.)).h(u(1.)).bg(t.border);
        Some(
            div()
                .id("model-menu")
                .occlude()
                .mb(u(4.))
                .w(u(240.))
                .p(u(4.))
                .flex()
                .flex_col()
                .rounded(u(10.))
                .border_1()
                .border_color(t.border_strong)
                .bg(t.raised)
                .shadow_lg()
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    if this.model_menu {
                        this.model_menu = false;
                        this.model_custom_on = false;
                        this.model_closed_at = Some(Instant::now());
                        cx.notify();
                    }
                }))
                .child(all)
                .child(divider())
                .children(picks)
                .child(divider())
                .child(custom)
                .into_any_element(),
        )
    }
}

impl ChatView {
    /// The quick pick the menu checks: a switch's, else the model in use's.
    fn checked_pick(&self) -> Option<&'static str> {
        match &self.model_switch {
            Some(s) => s.pick,
            None => self.in_use().1,
        }
    }

    /// What Default is: as Claude Code last named it ("Set model to `Opus
    /// 5.5 (default)`"), else as its picker last said.
    fn default_model(&self) -> Option<String> {
        let noted = noted_model(&self.entries).and_then(|n| label_resolves(&n.label));
        noted.or_else(|| self.model_default.clone())
    }
}

/// The dropdown's rows: All models…, the quick picks, Custom….
const MENU_ROWS: usize = CLAUDE_MODELS.len() + 2;

/// The row a quick pick sits on (the first quick pick when none).
fn menu_row_of(pick: Option<&str>) -> usize {
    pick.and_then(|p| CLAUDE_MODELS.iter().position(|&(arg, _)| arg == p)).map_or(1, |i| i + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_names() {
        assert_eq!(short_model("claude-opus-4-5-20251101"), "Opus 4.5");
        assert_eq!(short_model("claude-sonnet-4-5"), "Sonnet 4.5");
        assert_eq!(short_model("claude-3-5-haiku-20241022"), "Haiku 3.5");
        assert_eq!(short_model("claude-opus-4-1[1m]"), "Opus 4.1[1m]");
        assert_eq!(short_model("gpt-5.1-codex"), "gpt-5.1-codex");
        assert_eq!(short_model(""), "");
    }

    #[test]
    fn short_names_of_current_and_future_models() {
        assert_eq!(short_model("claude-fable-5-2-20261101"), "Fable 5.2");
        assert_eq!(short_model("claude-opus-5-5"), "Opus 5.5");
        assert_eq!(short_model("claude-haiku-5-5-20260901[1m]"), "Haiku 5.5[1m]");
        assert_eq!(short_model("claude-xyz-6-1-20271231"), "Xyz 6.1");
    }

    #[test]
    fn the_reported_model_checks_its_pick() {
        assert_eq!(current_pick("claude-fable-5-2-20261101"), Some("claude-fable-5-2"));
        assert_eq!(current_pick("claude-opus-5-5"), Some("claude-opus-5-5"));
        assert_eq!(current_pick("Claude-Sonnet-5-5[1m]"), Some("claude-sonnet-5-5"));
        // Another version of the family is not this pick.
        assert_eq!(current_pick("claude-opus-5-55"), None);
        assert_eq!(current_pick("claude-opus-4-5-20251101"), None);
        assert_eq!(current_pick(""), None);
        assert_eq!(current_pick("gpt-5.1-codex"), None);
    }

    #[test]
    fn the_menu_opens_on_the_current_model() {
        assert_eq!(menu_row_of(None), 1);
        assert_eq!(menu_row_of(Some("claude-opus-5-5")), 3);
        assert_eq!(menu_row_of(Some("opusplan")), CLAUDE_MODELS.len());
        assert_eq!(MENU_ROWS, CLAUDE_MODELS.len() + 2);
    }

    fn rows(r: &[&str]) -> Vec<String> {
        r.iter().map(|s| s.to_string()).collect()
    }

    /// Claude Code's picker rows, as screen_choices reads them.
    fn picker() -> Vec<String> {
        rows(&[
            "Default (recommended) Opus 5.5 for up to 50% of usage limits, then Sonnet 5.5",
            "Opus Opus 5.5 · Most capable for complex work ✔",
            "Sonnet Sonnet 5.5 · Best for everyday tasks",
            "Haiku Haiku 5.5 · Fastest for quick answers",
            "Fable Fable 5.2 · Our most capable model",
            "Opus Plan Mode Opus 5.5 in plan mode, else Sonnet 5.5",
        ])
    }

    #[test]
    fn a_pick_finds_its_row_on_the_picker() {
        let p = picker();
        let row = |arg: &str| picker_row(&p, arg, &pick_name(arg));
        assert_eq!(row("default"), Some(0));
        assert_eq!(row("claude-opus-5-5"), Some(1));
        // Default's row names Sonnet 5.5 too: Sonnet's own row is picked.
        assert_eq!(row("claude-sonnet-5-5"), Some(2));
        assert_eq!(row("claude-haiku-5-5"), Some(3));
        assert_eq!(row("claude-fable-5-2"), Some(4));
        assert_eq!(row("opusplan"), Some(5));
        // An alias typed in Custom….
        assert_eq!(row("sonnet"), Some(2));
        assert_eq!(row("fable"), Some(4));
        // Not listed: the card is left to the user.
        assert_eq!(row("claude-opus-4-5-20251101"), None);
        assert_eq!(row("claude-opus-5"), None);
        assert_eq!(picker_row(&rows(&["Opus 5.55 · later"]), "claude-opus-5-5", "Opus 5.5"), None);
    }

    #[test]
    fn whole_words_only() {
        assert_eq!(has_phrase("opus 5.5 · x", "opus 5.5"), Some(0));
        assert_eq!(has_phrase("opus 5.5.", "opus 5.5"), Some(0));
        assert_eq!(has_phrase("opus 5.5", "opus 5"), None);
        assert_eq!(has_phrase("magnum opus 5.5", "opus"), Some(7));
        assert_eq!(has_phrase("opusplan", "opus"), None);
        assert_eq!(has_phrase("x", ""), None);
    }

    #[test]
    fn a_row_names_its_model() {
        let p = picker();
        assert_eq!(option_name(&p[0]), "Default");
        assert_eq!(option_name(&p[1]), "Opus 5.5");
        assert_eq!(option_name(&p[4]), "Fable 5.2");
        assert_eq!(option_name(&p[5]), "Opus Plan Mode");
        assert_eq!(option_name("custom-model-x"), "custom-model-x");
        assert_eq!(option_name(""), "");
    }

    #[test]
    fn quick_picks_have_chip_names() {
        assert_eq!(pick_name("default"), "Default");
        assert_eq!(pick_name("claude-fable-5-2"), "Fable 5.2");
        assert_eq!(pick_name("opusplan"), "Opus Plan Mode");
        assert_eq!(pick_name("claude-opus-4-5-20251101"), "Opus 4.5");
        assert_eq!(pick_name("sonnet"), "sonnet");
    }

    #[test]
    fn claude_codes_note_confirms_or_refuses() {
        assert_eq!(model_note("Set model to `Fable 5.2` and saved as your default for new sessions"), Some(Ok("Fable 5.2".into())));
        assert_eq!(model_note("Set model to **Opus 5.5** for this session only"), Some(Ok("Opus 5.5".into())));
        assert_eq!(model_note("Set model to Default (Opus 5.5)"), Some(Ok("Default".into())));
        assert_eq!(model_note("Set model to"), Some(Ok(String::new())));
        assert_eq!(model_note("Kept the model (nothing was sent)"), Some(Err(())));
        assert_eq!(model_note("Couldn't switch model: not available"), Some(Err(())));
        assert_eq!(model_note("Compacted the conversation"), None);
    }

    #[test]
    fn custom_models_are_one_word() {
        assert_eq!(custom_model("  claude-fable-5-2 "), Ok("claude-fable-5-2".to_string()));
        assert_eq!(custom_model("sonnet[1m]"), Ok("sonnet[1m]".to_string()));
        assert!(custom_model("").is_err());
        assert!(custom_model("   ").is_err());
        assert!(custom_model("claude opus").is_err());
        assert!(custom_model("opus\u{7}").is_err());
        assert!(custom_model(&"x".repeat(101)).is_err());
    }

    #[test]
    fn rows_of_claude_code_2_1_347_picker() {
        // The options as read off 2.1.347's picker (columns joined).
        let rows: Vec<String> = [
            "Default (recommended) Opus 5.5 · For complex work and everyday tasks",
            "Opus 5.5 ✔ For complex work and everyday tasks",
            "Fable 5.2 For your toughest challenges",
            "Sonnet 5.5 Most efficient for simpler tasks",
            "Haiku 5.5 Fastest for quick answers",
        ]
        .map(String::from)
        .to_vec();
        for (arg, row) in [("default", 0), ("claude-opus-5-5", 1), ("claude-fable-5-2", 2), ("claude-sonnet-5-5", 3), ("claude-haiku-5-5", 4)] {
            assert_eq!(picker_row(&rows, arg, &pick_name(arg)), Some(row), "{arg}");
        }
        // An alias, and a model not listed.
        assert_eq!(picker_row(&rows, "sonnet", "sonnet"), Some(3));
        assert_eq!(picker_row(&rows, "claude-opus-5", "Opus 5"), None);
        assert_eq!(option_name(&rows[1]), "Opus 5.5");
        assert_eq!(option_name(&rows[2]), "Fable 5.2");
        assert_eq!(chip_label("Fable 5.2", true), "Switching to Fable 5.2…");
        assert_eq!(chip_label("Fable 5.2", false), "Fable 5.2");
    }

    fn entry(role: &str, text: &str) -> Entry {
        use termote_client::types::Part;
        Entry { role: role.into(), parts: vec![Part { kind: "text".into(), text: text.into(), ..Default::default() }], ..Default::default() }
    }

    #[test]
    fn claude_code_2_1_352_names_what_default_is() {
        // The note as 2.1.352 writes it to the transcript.
        assert_eq!(model_note("Set model to `Opus 5.5 (default)` for this session only"), Some(Ok("Opus 5.5 (default)".into())));
        assert_eq!(model_note("Set model to `Haiku 5.5` for this session only"), Some(Ok("Haiku 5.5".into())));
        assert_eq!(label_pick("Opus 5.5 (default)"), Some("default"));
        assert_eq!(label_pick("Default (Opus 5.5)"), Some("default"));
        assert_eq!(label_pick("Default"), Some("default"));
        assert_eq!(label_pick("Haiku 5.5"), Some("claude-haiku-5-5"));
        assert_eq!(label_pick("Opus Plan Mode"), Some("opusplan"));
        assert_eq!(label_pick("claude-fable-5-2"), Some("claude-fable-5-2"));
        assert_eq!(label_pick("Opus 4.1"), None);
        assert_eq!(label_resolves("Opus 5.5 (default)"), Some("Opus 5.5".into()));
        assert_eq!(label_resolves("Default (Opus 5.5)"), Some("Opus 5.5".into()));
        assert_eq!(label_resolves("Default"), None);
        assert_eq!(label_resolves("Haiku 5.5"), None);
        // The picker's Default row, ticked or not.
        assert_eq!(default_row_model("Default (recommended) ✔  Opus 5.5 · For complex work and everyday tasks"), Some("Opus 5.5".into()));
        assert_eq!(default_row_model("Default (recommended)"), None);
        assert_eq!(default_row_model("Opus 5.5 For complex work"), None);
    }

    #[test]
    fn the_last_switch_is_read_from_the_conversation() {
        let mut e = vec![
            entry("user", "say hi"),
            entry("assistant", "Hi there!"),
            entry("user", "/model"),
            entry("note", "Set model to `Opus 5.5 (default)` for this session only"),
            entry("user", "/model"),
            entry("note", "Set model to `Haiku 5.5` for this session only"),
        ];
        assert_eq!(noted_model(&e), Some(Noted { label: "Haiku 5.5".into(), answered: false }));
        // A refusal changes nothing; an answer comes after it.
        e.push(entry("user", "/model"));
        e.push(entry("note", "Kept model as Haiku 5.5"));
        e.push(entry("assistant", "ok"));
        assert_eq!(noted_model(&e), Some(Noted { label: "Haiku 5.5".into(), answered: true }));
        // No switch said: none, and other notes are not one.
        assert_eq!(noted_model(&[entry("note", "Compacted"), entry("assistant", "x")]), None);
        assert_eq!(noted_model(&[]), None);
    }

    #[test]
    fn the_chip_shows_the_model_in_use() {
        let n = |label: &str, answered| Noted { label: label.into(), answered };
        // Switched, not answered on yet: the overview still has the model
        // of the answer before the switch, which is not the one in use.
        assert_eq!(in_use(Some(&n("Haiku 5.5", false)), "claude-opus-5-5"), (Some("Haiku 5.5".into()), Some("claude-haiku-5-5")));
        // A Chat made again, before the overview was read.
        assert_eq!(in_use(Some(&n("Haiku 5.5", false)), ""), (Some("Haiku 5.5".into()), Some("claude-haiku-5-5")));
        // Answered on since: the answer's model.
        assert_eq!(in_use(Some(&n("Haiku 5.5", true)), "claude-haiku-5-5-20261001"), (Some("Haiku 5.5".into()), Some("claude-haiku-5-5")));
        assert_eq!(in_use(Some(&n("Haiku 5.5", true)), "claude-sonnet-5-5"), (Some("Sonnet 5.5".into()), Some("claude-sonnet-5-5")));
        // Default: checked as Default, named as what it is.
        assert_eq!(in_use(Some(&n("Opus 5.5 (default)", false)), "claude-haiku-5-5"), (Some("Opus 5.5 (default)".into()), Some("default")));
        assert_eq!(in_use(Some(&n("Opus 5.5 (default)", true)), "claude-opus-5-5"), (Some("Opus 5.5 (default)".into()), Some("default")));
        assert_eq!(in_use(Some(&n("Opus 5.5 (default)", true)), "claude-sonnet-5-5"), (Some("Sonnet 5.5".into()), Some("claude-sonnet-5-5")));
        assert_eq!(in_use(Some(&n("Default", true)), "claude-opus-5-5"), (Some("Opus 5.5".into()), Some("default")));
        assert_eq!(in_use(Some(&n("Opus Plan Mode", true)), "claude-sonnet-5-5"), (Some("Sonnet 5.5".into()), Some("opusplan")));
        // No switch: the last answer's model; nothing known: "Model".
        assert_eq!(in_use(None, "claude-fable-5-2-20261101"), (Some("Fable 5.2".into()), Some("claude-fable-5-2")));
        assert_eq!(in_use(None, ""), (None, None));
    }

    #[test]
    fn a_model_command_with_its_note_is_one_line() {
        let e = vec![
            entry("user", "/model"),
            entry("note", "Set model to `Haiku 5.5` for this session only"),
            entry("user", "/model sonnet"),
            entry("note", "Kept model as Haiku 5.5"),
            entry("user", "/model"),
            entry("user", "/models are great"),
            entry("note", "Set model to x"),
        ];
        assert!(model_command_answered(&e, 0));
        assert!(model_command_answered(&e, 2));
        // Not answered (yet), or not the command.
        assert!(!model_command_answered(&e, 4));
        assert!(!model_command_answered(&e, 5));
        assert!(!model_command_answered(&e, 1));
        assert!(!model_command_answered(&e, 9));
    }

    #[test]
    fn no_picker_card_while_the_chip_picks_its_row() {
        let p = termote_term::Choices { title: "Select model".into(), options: picker(), selected: Some(1), ..Default::default() };
        let confirm = termote_term::Choices { title: "Switch model?".into(), options: rows(&["Yes, switch to Opus 5.5 (default)", "No, go back"]), selected: Some(0), ..Default::default() };
        let now = Some(Instant::now());
        // Its row still to find.
        assert!(chip_drives(true, None, Some(&p)));
        // Picked: the arrows and "s" are on their way, the picker still
        // drawn, or gone already.
        assert!(chip_drives(false, now, Some(&p)));
        assert!(chip_drives(false, now, None));
        // Claude Code asks to confirm: that card is the user's.
        assert!(!chip_drives(false, now, Some(&confirm)));
        // Picked long ago and still there: the user picks on the card.
        let long_ago = Instant::now().checked_sub(PRESS_HOLD + Duration::from_secs(1));
        assert!(!chip_drives(false, long_ago, Some(&p)));
        assert!(!chip_drives(false, None, Some(&p)));
    }
}

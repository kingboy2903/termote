//! The model chip under the composer: the model of the agent's last answer
//! (the overview's usage.model, read every 5 s with the other chips), and a
//! menu to switch it in one click without touching the draft. Claude Code
//! takes "/model <alias>" and switches at once; Codex opens its own model
//! menu for "/model", which the Chat shows as a card. The PWA has no such
//! chip: it only shows the model on the agent's card.
//!
//! Claude Code's menu offers "All models…" first (a bare "/model", which
//! opens Claude Code's own picker: the models the account has, shown in the
//! Chat as the screen-menu card), then quick picks by full model ID (one
//! table, CLAUDE_MODELS, to update when new models come out) and
//! "Custom…", any ID or alias typed in.

use gpui::{Anchor, AnyElement, Context, Focusable, SharedString, anchored, deferred, div, prelude::*, px};
use std::time::{Duration, Instant};

use super::{ChatView, Restore, visible_unsafe};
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
        if self.model != model {
            self.model = model;
            cx.notify();
        }
    }

    fn model_agent(&self) -> String {
        let a = if self.agent.is_empty() { &self.pane_agent.0 } else { &self.agent };
        a.to_ascii_lowercase()
    }

    /// Picks a model: a separate "/model …" message, the draft untouched.
    /// A bare "/model" opens the agent's own picker, which the Chat then
    /// shows as the screen-menu card.
    fn switch_model(&mut self, alias: Option<&str>, cx: &mut Context<Self>) {
        self.model_menu = false;
        self.model_custom_on = false;
        self.model_custom_err = None;
        if self.sending || self.cursor.is_empty() {
            self.error = Some("The agent cannot take a command now; try again in a moment.".into());
            cx.notify();
            return;
        }
        let text = match alias {
            Some(a) => format!("/model {a}"),
            None => {
                self.expect_picker();
                "/model".to_string()
            }
        };
        self.deliver(text, Vec::new(), Restore::Nothing, cx);
    }

    /// The chip in the composer's footer: Claude Code opens the dropdown
    /// over it, Codex its own menu (as a card); nothing for another agent.
    pub(super) fn model_chip(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let agent = self.model_agent();
        if self.shell_on() || self.cursor.is_empty() || !matches!(agent.as_str(), "claude" | "codex") {
            return None;
        }
        let label = if self.model.is_empty() { "Model".to_string() } else { visible_unsafe(&short_model(&self.model)) };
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
            .child(div().max_w(u(160.)).truncate().child(label))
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
            self.model_active = menu_row_of(current_pick(&self.model));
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
    /// All models… (its own picker), the quick picks, Custom….
    fn model_menu(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.model_menu || self.model_agent() != "claude" {
            return None;
        }
        let current = current_pick(&self.model);
        let all = self.model_row(("model-all", 0), "All models…".into(), 0, false, t).on_click(cx.listener(|this, _, window, cx| {
            this.switch_model(None, cx);
            window.focus(&this.composer.focus_handle(cx), cx);
        }));
        let picks = CLAUDE_MODELS.iter().enumerate().map(|(i, &(arg, name))| {
            self.model_row(("model-pick", i), name.into(), i + 1, current == Some(arg), t).on_click(cx.listener(move |this, _, window, cx| {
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
}

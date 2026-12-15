//! The model chip under the composer: the model of the agent's last answer
//! (the overview's usage.model, read every 5 s with the other chips), and a
//! menu to switch it in one click without touching the draft. Claude Code
//! takes "/model <alias>" and switches at once; Codex opens its own model
//! menu for "/model", which the Chat shows as a card. The PWA has no such
//! chip: it only shows the model on the agent's card.

use gpui::{AnyElement, Context, Focusable, div, prelude::*};

use super::{ChatView, Restore, visible_unsafe};
use crate::theme::{RADIUS_CONTROL, Theme};
use crate::ui::{icon, u};

/// Claude Code's model aliases (/model <alias>).
pub const CLAUDE_MODELS: &[(&str, &str)] = &[
    ("default", "Default (recommended)"),
    ("opus", "Opus"),
    ("sonnet", "Sonnet"),
    ("haiku", "Haiku"),
    ("opusplan", "Opus Plan Mode"),
];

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

/// The alias of CLAUDE_MODELS a model id is, if any ("claude-opus-4-5" →
/// "opus").
pub fn claude_alias(model: &str) -> Option<&'static str> {
    let m = model.to_ascii_lowercase();
    ["opus", "sonnet", "haiku"].into_iter().find(|a| m.contains(a))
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
    fn switch_model(&mut self, alias: Option<&str>, cx: &mut Context<Self>) {
        self.model_menu = false;
        if self.sending || self.cursor.is_empty() {
            self.error = Some("The agent cannot take a command now; try again in a moment.".into());
            cx.notify();
            return;
        }
        let text = match alias {
            Some(a) => format!("/model {a}"),
            None => "/model".to_string(),
        };
        self.deliver(text, Vec::new(), Restore::Nothing, cx);
    }

    /// The chip in the composer's footer: Claude Code opens the menu,
    /// Codex its own menu (as a card); nothing for another agent.
    pub(super) fn model_chip(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let agent = self.model_agent();
        if self.shell_on() || self.cursor.is_empty() || !matches!(agent.as_str(), "claude" | "codex") {
            return None;
        }
        let label = if self.model.is_empty() { "Model".to_string() } else { visible_unsafe(&short_model(&self.model)) };
        let codex = agent == "codex";
        Some(
            div()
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
                    } else {
                        this.model_menu = !this.model_menu;
                        cx.notify();
                    }
                    window.focus(&this.composer.focus_handle(cx), cx);
                }))
                .into_any_element(),
        )
    }

    /// Claude Code's models over the composer, the current one checked.
    pub(super) fn model_menu(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.model_menu || self.model_agent() != "claude" {
            return None;
        }
        let current = claude_alias(&self.model);
        Some(
            div()
                .mx(u(16.))
                .mt(u(8.))
                .py(u(4.))
                .rounded(u(10.))
                .border_1()
                .border_color(t.border_strong)
                .bg(t.raised)
                .shadow_md()
                .child(div().px(u(12.)).py(u(4.)).text_size(u(11.)).text_color(t.subtle).child("Switch the model (sent as /model, your draft stays)"))
                .children(CLAUDE_MODELS.iter().map(|&(alias, name)| {
                    let on = current == Some(alias);
                    div()
                        .id(("model", alias.len() * 31 + alias.as_bytes()[0] as usize))
                        .h(u(32.))
                        .px(u(12.))
                        .flex()
                        .items_center()
                        .gap(u(8.))
                        .cursor_pointer()
                        .hover(|s| s.bg(t.surface))
                        .text_size(u(13.))
                        .text_color(t.text)
                        .child(div().size(u(14.)).flex_none().children(on.then(|| icon("check", 14., t.accent))))
                        .child(div().flex_1().child(name))
                        .child(div().text_size(u(12.)).text_color(t.subtle).child(alias))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.switch_model(Some(alias), cx);
                            window.focus(&this.composer.focus_handle(cx), cx);
                        }))
                }))
                .into_any_element(),
        )
    }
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
    fn aliases() {
        assert_eq!(claude_alias("claude-opus-4-5-20251101"), Some("opus"));
        assert_eq!(claude_alias("claude-3-5-haiku"), Some("haiku"));
        assert_eq!(claude_alias("gpt-5"), None);
    }
}

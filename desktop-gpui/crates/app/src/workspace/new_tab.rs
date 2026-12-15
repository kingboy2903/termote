//! The new-tab dialog: pick what the tab runs (Claude Code, Codex, OpenCode
//! or a plain terminal) on the left, name it on the right, then OK. An
//! agent is started in the new tab's shell the way `termote agents start`
//! does (server/cli_agents.go tabTarget, startInPane): the tab is made,
//! its pane read from the next snapshot, then POST .../agent/start with
//! newTab, followed through GET .../agent/start until it is over. A tab made
//! for an agent opens on Chat, one for a terminal on Terminal.

use super::*;
use crate::theme::RADIUS_CONTROL;
use crate::ui::{agent_logo, icon, u};
use gpui::{AnyElement, FontWeight, KeyDownEvent, div, prelude::*};
use std::time::Instant;
use termote_client::types::Caps;

/// What a new tab can run, in the order the list shows them: the agents the
/// server can start (Codex only where it has a Chat view, as the PWA's
/// chat-view.tsx offers them), then a terminal.
pub(super) fn new_tab_kinds(caps: &Caps) -> Vec<&'static str> {
    let mut kinds = Vec::new();
    if caps.agent_start && caps.can_write() {
        kinds.push("claude");
        if caps.agent_start_codex {
            kinds.push("codex");
        }
        kinds.push("opencode");
    }
    kinds.push("terminal");
    kinds
}

/// The kind picked when the dialog opens: the last one used if the server
/// still offers it, else the first (Claude Code, or a terminal where no
/// agent can be started).
pub(super) fn default_kind(saved: &str, kinds: &[&'static str]) -> &'static str {
    kinds.iter().copied().find(|k| *k == saved).or(kinds.first().copied()).unwrap_or("terminal")
}

pub(super) fn kind_label(kind: &str) -> &'static str {
    match kind {
        "claude" => "Claude Code",
        "codex" => "Codex",
        "opencode" => "OpenCode",
        _ => "Terminal",
    }
}

/// The name asked for: what was typed, or, left empty for an agent, the
/// agent's own name ("claude"); in a group ("review/"), the agent's name in
/// that group. A terminal left unnamed keeps the server's automatic name.
pub(super) fn tab_name_for(typed: &str, kind: &str) -> String {
    let typed = typed.trim();
    if kind == "terminal" {
        return typed.to_string();
    }
    if typed.is_empty() {
        kind.to_string()
    } else if typed.ends_with('/') {
        format!("{typed}{kind}")
    } else {
        typed.to_string()
    }
}

/// The pane of tab `tab` in group `gid`: a new tab has one, its shell.
pub(super) fn pane_of_tab(s: &Snapshot, gid: &str, tab: &str) -> Option<String> {
    s.groups.iter().find(|g| g.id == gid)?.tabs.iter().find(|t| t.id == tab)?.panes.first().map(|p| p.id.clone())
}

/// What a refused start tells the user (use-start-agent.ts startErrorKey).
pub(super) fn start_error_text(code: Option<&str>, kind: &str) -> String {
    match code {
        Some("pane_busy") => "This pane is running something. Start the agent in a pane that shows only its shell.".into(),
        Some("unsupported") if kind == "opencode" => "This Herdr cannot start OpenCode. Update Herdr.".into(),
        Some("unsupported") if kind == "codex" => "This server cannot start Codex.".into(),
        Some("unsupported") => "This Herdr cannot start agents. Update Herdr to 0.8.2 or later.".into(),
        Some("not_found") => "This pane is gone.".into(),
        Some("start_pending") => "Herdr still holds the last start in this pane for up to 30 seconds. Try again shortly.".into(),
        Some("starting") => "An agent is already starting in this pane.".into(),
        Some("view_only") => "This device may only view.".into(),
        Some("text_too_long") => "The first message is too long.".into(),
        _ => format!("Could not start {}.", kind_label(kind)),
    }
}

/// A start the server may have typed even though the request failed: it is
/// followed anyway (use-start-agent.ts followAfter).
fn follow_after(e: &ApiError) -> bool {
    e.status == 0 || matches!(e.code.as_deref(), Some("starting") | Some("start_unknown"))
}

/// How often a start is read while it runs, and when following it stops.
const START_POLL: Duration = Duration::from_secs(2);
const START_GIVE_UP: Duration = Duration::from_secs(60);

impl Workspace {
    /// The dialog opens on the last kind used, the name field focused.
    pub(super) fn reset_new_tab_kind(&mut self) {
        let kinds = self.snapshot.as_ref().map(|s| new_tab_kinds(&s.caps)).unwrap_or_else(|| vec!["terminal"]);
        self.new_tab_kind = default_kind(&self.settings.new_tab_kind, &kinds).to_string();
    }

    fn kinds_now(&self) -> Vec<&'static str> {
        self.snapshot.as_ref().map(|s| new_tab_kinds(&s.caps)).unwrap_or_else(|| vec!["terminal"])
    }

    /// Up and Down move in the list while the dialog is open.
    pub(super) fn new_tab_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let step: isize = match ev.keystroke.key.as_str() {
            "up" => -1,
            "down" => 1,
            _ => return false,
        };
        let kinds = self.kinds_now();
        let i = kinds.iter().position(|k| *k == self.new_tab_kind).unwrap_or(0) as isize;
        let n = kinds.len() as isize;
        self.new_tab_kind = kinds[((i + step) % n + n) as usize % n as usize].to_string();
        cx.notify();
        true
    }

    /// The dialog's body: the list on the left, the name (and an agent's
    /// first message) on the right.
    pub(super) fn new_tab_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.global::<Theme>().clone();
        let kinds = self.kinds_now();
        let agent = self.new_tab_kind != "terminal";
        let rows: Vec<AnyElement> = kinds
            .iter()
            .map(|&k| {
                let on = self.new_tab_kind == k;
                let mark: AnyElement = match agent_logo(k, 18.) {
                    Some(logo) => logo.into_any_element(),
                    None => icon("square-terminal", 18., if on { t.text } else { t.muted }).into_any_element(),
                };
                div()
                    .id(SharedString::from(format!("kind-{k}")))
                    .h(u(36.))
                    .px(u(10.))
                    .flex()
                    .items_center()
                    .gap(u(10.))
                    .rounded(u(RADIUS_CONTROL))
                    .border_1()
                    .text_size(u(14.))
                    .cursor_pointer()
                    .map(|d| {
                        if on {
                            d.border_color(t.accent.opacity(0.5)).bg(t.accent_soft).text_color(t.text).font_weight(FontWeight::MEDIUM)
                        } else {
                            d.border_color(gpui::transparent_black()).text_color(t.muted).hover(|s| s.bg(t.surface).text_color(t.text))
                        }
                    })
                    .child(mark)
                    .child(kind_label(k))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.new_tab_kind = k.to_string();
                        cx.notify();
                    }))
                    .into_any_element()
            })
            .collect();
        let opens = if agent { "Opens in Chat; the agent starts in the new tab's shell." } else { "Opens in the terminal." };
        div()
            .flex()
            .gap(u(16.))
            .child(div().w(u(190.)).flex_none().flex().flex_col().gap(u(4.)).children(rows))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(field(if agent { "Name (empty: the agent's name)" } else { "Name (optional)" }, self.input.clone(), cx))
                    .when(agent, |d| d.child(field("First message (optional)", self.first_message_box(&t), cx)))
                    .child(div().text_size(u(12.)).text_color(t.subtle).child(opens)),
            )
            .into_any_element()
    }

    /// The first message's box: it wraps, grows from 2 to 6 lines, then
    /// scrolls; drawn like the single-line fields beside it.
    fn first_message_box(&self, t: &Theme) -> AnyElement {
        let line = 18.;
        div()
            .id("first-message")
            .w_full()
            .min_w_0()
            .px(u(8.))
            .py(u(6.))
            .min_h(u(line * 2. + 12.))
            .max_h(u(line * 6. + 12.))
            .overflow_y_scroll()
            .rounded(u(4.))
            .border_1()
            .border_color(t.border)
            .hover(|s| s.border_color(t.border_strong))
            .bg(t.input_bg)
            .text_color(t.text)
            .text_size(u(13.))
            .line_height(u(line))
            .child(self.first_message.clone())
            .into_any_element()
    }

    /// OK: the tab is made, then its agent started; the tab is shown in
    /// Chat (agent) or Terminal.
    pub(super) fn create_tab(&mut self, gid: String, typed: String, prompt: String, cx: &mut Context<Self>) {
        let kind = self.new_tab_kind.clone();
        if self.settings.new_tab_kind != kind {
            self.settings.new_tab_kind = kind.clone();
            cx.emit(WorkspaceEvent::SettingsChanged(self.settings.clone()));
        }
        let agent = kind != "terminal";
        let name = self.new_tab_name_for(&gid, &tab_name_for(&typed, &kind));
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let made: Result<Option<String>, ApiError> = async {
                let tab = client.new_tab(&gid, &name).await?;
                // The new tab's pane, from the next snapshot (a backend may
                // take a moment to report it).
                for _ in 0..6 {
                    let s = client.snapshot().await?;
                    if let Some(p) = pane_of_tab(&s, &gid, &tab) {
                        return Ok(Some(p));
                    }
                    cx.background_executor().timer(Duration::from_millis(300)).await;
                }
                Ok(None)
            }
            .await;
            let _ = this.update(cx, |this, cx| {
                match made {
                    Err(e) => this.api_failed(e, cx),
                    Ok(None) => {}
                    Ok(Some(pane)) => {
                        this.error = None;
                        this.views.insert(pane.clone(), if agent { View::Chat } else { View::Terminal });
                        this.pending_pane = Some((gid.clone(), pane.clone()));
                        if agent {
                            this.start_agent(pane, kind.clone(), prompt.clone(), cx);
                        }
                    }
                }
                this.refresh(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Starts kind in the new tab's pane and follows the start until it is
    /// over; meanwhile its Chat says the agent is starting.
    fn start_agent(&mut self, pane: String, kind: String, prompt: String, cx: &mut Context<Self>) {
        self.starting.insert(pane.clone(), kind.clone());
        self.push_starting(&pane, cx);
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let sent = client.agent_start(&pane, &kind, Some(&prompt), true).await;
            let outcome: Result<String, String> = match sent {
                Err(e) if !follow_after(&e) => Err(start_error_text(e.code.as_deref(), &kind)),
                _ => {
                    let since = Instant::now();
                    loop {
                        cx.background_executor().timer(START_POLL).await;
                        match client.agent_start_state(&pane).await {
                            Ok(s) if s.is_final() => break Ok(s.state),
                            Err(e) if e.status == 404 => break Err("Could not follow the start. Open the terminal to check.".into()),
                            _ if since.elapsed() > START_GIVE_UP => {
                                break Err("Could not follow the start. Open the terminal to check.".into());
                            }
                            _ => {}
                        }
                    }
                }
            };
            let _ = this.update(cx, |this, cx| {
                this.starting.remove(&pane);
                match outcome {
                    Ok(state) if state == "exited" || state == "timeout" => {
                        this.error = Some(format!("{} did not start. Open the terminal to see why.", kind_label(&kind)));
                        this.views.insert(pane.clone(), View::Terminal);
                    }
                    Ok(_) => {}
                    Err(text) => {
                        this.error = Some(text);
                        this.views.insert(pane.clone(), View::Terminal);
                    }
                }
                this.push_starting(&pane, cx);
                this.refresh(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Tells the Chat showing `pane` whether its agent is starting.
    fn push_starting(&mut self, pane: &str, cx: &mut Context<Self>) {
        self.sync_chat(cx);
        let label = self.starting.get(pane).map(|k| kind_label(k).to_string());
        for c in self.chats.values() {
            if c.read(cx).pane() == pane {
                let label = label.clone();
                c.update(cx, |c, cx| c.set_starting(label, cx));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use termote_client::types::{Pane, Tab as T};

    #[test]
    fn kinds_follow_caps() {
        let mut c = Caps::default();
        assert_eq!(new_tab_kinds(&c), ["terminal"]);
        c.agent_start = true;
        assert_eq!(new_tab_kinds(&c), ["claude", "opencode", "terminal"]);
        c.agent_start_codex = true;
        assert_eq!(new_tab_kinds(&c), ["claude", "codex", "opencode", "terminal"]);
        c.role = Some("view".into());
        assert_eq!(new_tab_kinds(&c), ["terminal"]);
    }

    #[test]
    fn default_kind_is_the_last_used_if_offered() {
        assert_eq!(default_kind("codex", &["claude", "codex", "terminal"]), "codex");
        assert_eq!(default_kind("codex", &["claude", "opencode", "terminal"]), "claude");
        assert_eq!(default_kind("claude", &["terminal"]), "terminal");
    }

    #[test]
    fn names() {
        assert_eq!(tab_name_for("", "claude"), "claude");
        assert_eq!(tab_name_for("  ", "terminal"), "");
        assert_eq!(tab_name_for("review/", "codex"), "review/codex");
        assert_eq!(tab_name_for("fix bug", "claude"), "fix bug");
        assert_eq!(tab_name_for("review/", "terminal"), "review/");
    }

    #[test]
    fn finds_new_tab_pane() {
        let mut s = Snapshot::default();
        let mut g = Group { id: "g1".into(), ..Default::default() };
        g.tabs.push(T { id: "t2".into(), panes: vec![Pane { id: "p9".into(), ..Default::default() }], ..Default::default() });
        s.groups.push(g);
        assert_eq!(pane_of_tab(&s, "g1", "t2").as_deref(), Some("p9"));
        assert_eq!(pane_of_tab(&s, "g1", "t3"), None);
        assert_eq!(pane_of_tab(&s, "g2", "t2"), None);
    }

    #[test]
    fn start_errors() {
        assert!(start_error_text(Some("pane_busy"), "claude").starts_with("This pane is running"));
        assert_eq!(start_error_text(Some("unsupported"), "codex"), "This server cannot start Codex.");
        assert_eq!(start_error_text(None, "opencode"), "Could not start OpenCode.");
        assert!(follow_after(&ApiError { status: 409, code: Some("starting".into()), message: String::new() }));
        assert!(!follow_after(&ApiError { status: 409, code: Some("pane_busy".into()), message: String::new() }));
    }
}

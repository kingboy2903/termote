//! The new-tab dialog: pick what the tab runs (Claude Code, Codex, OpenCode
//! or a plain terminal) on the left, name it on the right, then OK. An
//! agent is started in the new tab's shell the way `termote agents start`
//! does (server/cli_agents.go tabTarget, startInPane): the tab is made,
//! its pane read from the next snapshot, then POST .../agent/start with
//! newTab, followed through GET .../agent/start until it is over. A tab made
//! for an agent opens on Chat; one for a terminal opens on Chat too when
//! Settings names Chat for new tabs and the Chat can run its commands
//! (terminal_opens_on_chat), else on Terminal.

use super::*;
use crate::theme::RADIUS_CONTROL;
use crate::ui::{agent_logo, icon, u};
use gpui::{AnyElement, App, FontWeight, KeyDownEvent, div, prelude::*, px, relative};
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

/// The tab name the dialog starts with for a kind, kept while the user has
/// not typed their own: the agent's own name ("claude"), or "terminal".
pub(super) fn default_tab_name(kind: &str) -> &'static str {
    match kind {
        "claude" => "claude",
        "codex" => "codex",
        "opencode" => "opencode",
        _ => "terminal",
    }
}

/// The tab name after the kind picked changes from `old` to `new`: the new
/// kind's name while the field still holds the old kind's (or nothing);
/// None keeps what the user typed.
pub(super) fn name_after_kind_change(current: &str, old: &str, new: &str) -> Option<&'static str> {
    let current = current.trim();
    (current.is_empty() || current == default_tab_name(old)).then(|| default_tab_name(new))
}

/// The new tab's name from the dialog's two fields: "group/name", or just
/// the name without a group. The name is required; neither part may hold
/// the separator, and a group may not look like a path ("~", ".", "..").
pub(super) fn compose_tab_name(group: &str, name: &str) -> Result<String, &'static str> {
    let (group, name) = (group.trim(), name.trim());
    if name.is_empty() {
        return Err("Give the tab a name.");
    }
    if name.contains(tab_groups::SEPARATOR) {
        return Err("A tab name cannot contain /.");
    }
    if group.is_empty() {
        return Ok(name.to_string());
    }
    if !tab_groups::valid_group_name(group) {
        return Err("A group name cannot contain / or be ~, . or ..");
    }
    Ok(tab_groups::join(Some(group), name))
}

/// What "a/b" typed (or pasted) into one of the fields means: the group
/// before the first separator, the name after it.
pub(super) fn split_typed(text: &str) -> Option<(String, String)> {
    let at = text.find(tab_groups::SEPARATOR)?;
    let rest = text[at + tab_groups::SEPARATOR.len_utf8()..].replace(tab_groups::SEPARATOR, "");
    Some((text[..at].trim().to_string(), rest.trim().to_string()))
}

/// The groups offered while a group is typed: the workspace's groups whose
/// name starts with what was typed (case ignored), the one typed exactly
/// left out; none while nothing is typed. At most 6, in the order given.
pub(super) fn group_suggestions(groups: &[String], typed: &str) -> Vec<String> {
    let typed = typed.trim();
    if typed.is_empty() {
        return Vec::new();
    }
    let low = typed.to_lowercase();
    groups.iter().filter(|g| g.as_str() != typed && g.to_lowercase().starts_with(&low)).take(6).cloned().collect()
}

/// The two fields of the name row, between which Tab moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NameField {
    Group,
    Name,
}

/// Tab (or Shift+Tab, `back`) pressed in `from`: whether a highlighted
/// group suggestion is taken first (Tab in the group field only), and the
/// field that gets the focus. The two fields make a cycle of their own:
/// either key moves to the other one.
pub(super) fn tab_focus(from: NameField, back: bool, suggestion: bool) -> (bool, NameField) {
    match from {
        NameField::Group => (suggestion && !back, NameField::Name),
        NameField::Name => (false, NameField::Group),
    }
}

/// Where a new tab starts: the backends open it in its session's folder
/// (tmux new-window without -c, Herdr tab.create), which the snapshot does
/// not name; the folder of the session's first pane is the best guess.
pub(super) fn session_folder(s: &Snapshot, gid: &str) -> Option<String> {
    let g = s.groups.iter().find(|g| g.id == gid)?;
    g.tabs.iter().flat_map(|t| t.panes.first()).filter_map(|p| p.process.as_ref()).map(|p| p.cwd.clone()).find(|c| !c.is_empty())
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
pub(super) fn follow_after(e: &ApiError) -> bool {
    e.status == 0 || matches!(e.code.as_deref(), Some("starting") | Some("start_unknown"))
}

/// How often a start is read while it runs, and when following it stops.
const START_POLL: Duration = Duration::from_secs(2);
const START_GIVE_UP: Duration = Duration::from_secs(60);

impl Workspace {
    /// The dialog opens on the last kind used, no group, the kind's name in
    /// the name field (focused) and no first message.
    pub(super) fn reset_new_tab(&mut self, cx: &mut Context<Self>) {
        let kinds = self.kinds_now();
        self.new_tab_kind = default_kind(&self.settings.new_tab_kind, &kinds).to_string();
        let name = default_tab_name(&self.new_tab_kind);
        self.new_tab_group.update(cx, |i, cx| i.set_text("", cx));
        self.new_tab_name.update(cx, |i, cx| {
            i.set_text(name, cx);
            i.select_all_text(cx);
        });
        self.first_message.update(cx, |a, cx| a.set_text(String::new(), cx));
        self.group_pick = 0;
        self.group_pick_off = false;
        self.new_tab_hint = None;
        self.reset_start_folder();
    }

    /// A kind picked: the name follows it unless the user typed their own.
    fn pick_new_tab_kind(&mut self, kind: &str, cx: &mut Context<Self>) {
        let current = self.new_tab_name.read(cx).text();
        if let Some(name) = name_after_kind_change(&current, &self.new_tab_kind, kind) {
            self.new_tab_name.update(cx, |i, cx| {
                i.set_text(name, cx);
                i.select_all_text(cx);
            });
            self.new_tab_hint = None;
        }
        self.new_tab_kind = kind.to_string();
        cx.notify();
    }

    /// The new tab's full name from the two fields (the group field counts
    /// only with tab groups on).
    pub(super) fn new_tab_full_name(&self, cx: &App) -> Result<String, &'static str> {
        let group = if self.settings.tab_groups { self.new_tab_group.read(cx).text() } else { String::new() };
        compose_tab_name(&group, &self.new_tab_name.read(cx).text())
    }

    /// The groups of the dialog's session, in the header's order.
    fn session_groups(&self) -> Vec<String> {
        let Some(Dialog::NewTab(gid)) = &self.dialog else { return Vec::new() };
        let mut out: Vec<String> = Vec::new();
        for t in self.group(gid).map(|g| g.tabs.as_slice()).unwrap_or_default() {
            if let (Some(g), _) = tab_groups::split(&t.name) {
                if !out.iter().any(|o| o == g) {
                    out.push(g.to_string());
                }
            }
        }
        out
    }

    /// The group suggestions shown now (none once closed).
    fn shown_group_suggestions(&self, cx: &App) -> Vec<String> {
        if self.group_pick_off || !self.settings.tab_groups {
            return Vec::new();
        }
        group_suggestions(&self.session_groups(), &self.new_tab_group.read(cx).text())
    }

    /// Takes the highlighted suggestion; false when none is shown.
    fn take_group_suggestion(&mut self, cx: &mut Context<Self>) -> bool {
        let list = self.shown_group_suggestions(cx);
        let Some(pick) = list.get(self.group_pick.min(list.len().saturating_sub(1))).cloned() else { return false };
        self.new_tab_group.update(cx, |i, cx| i.set_text(pick, cx));
        self.group_pick_off = true;
        true
    }

    /// The group field: a "/" typed (or "a/b" pasted) moves on to the name;
    /// Enter, Tab or a click takes the highlighted suggestion.
    pub(super) fn on_group_field(&mut self, ev: &TextInputEvent, cx: &mut Context<Self>) {
        match ev {
            TextInputEvent::Changed => {
                let text = self.new_tab_group.read(cx).text();
                if let Some((group, rest)) = split_typed(&text) {
                    self.new_tab_group.update(cx, |i, cx| i.set_text(group, cx));
                    if !rest.is_empty() {
                        self.new_tab_name.update(cx, |i, cx| i.set_text(rest, cx));
                    }
                    self.name_focus = Some(NameField::Name);
                }
                self.group_pick = 0;
                self.group_pick_off = false;
                self.new_tab_hint = None;
            }
            TextInputEvent::Submit => {
                if self.take_group_suggestion(cx) {
                    self.name_focus = Some(NameField::Name);
                } else {
                    self.confirm_dialog(cx);
                }
            }
            TextInputEvent::Cancel => {
                if self.shown_group_suggestions(cx).is_empty() {
                    self.close_dialog(cx);
                } else {
                    self.group_pick_off = true;
                }
            }
            TextInputEvent::Tab(back) => {
                let shown = !self.shown_group_suggestions(cx).is_empty();
                let (take, to) = tab_focus(NameField::Group, *back, shown);
                if take {
                    self.take_group_suggestion(cx);
                }
                self.name_focus = Some(to);
            }
            TextInputEvent::BackspaceEmpty => {}
        }
        cx.notify();
    }

    /// The name field: "a/b" typed into it fills an empty group field.
    pub(super) fn on_name_field(&mut self, ev: &TextInputEvent, cx: &mut Context<Self>) {
        match ev {
            TextInputEvent::Changed => {
                let text = self.new_tab_name.read(cx).text();
                if let Some((group, rest)) = split_typed(&text).filter(|_| self.settings.tab_groups) {
                    let empty = self.new_tab_group.read(cx).text().trim().is_empty();
                    if empty && !group.is_empty() {
                        self.new_tab_group.update(cx, |i, cx| i.set_text(group, cx));
                        self.group_pick_off = true;
                    }
                    self.new_tab_name.update(cx, |i, cx| i.set_text(rest, cx));
                }
                self.new_tab_hint = None;
            }
            TextInputEvent::Submit => self.confirm_dialog(cx),
            TextInputEvent::Cancel => self.close_dialog(cx),
            TextInputEvent::Tab(back) => {
                if self.settings.tab_groups {
                    self.name_focus = Some(tab_focus(NameField::Name, *back, false).1);
                }
            }
            TextInputEvent::BackspaceEmpty => {}
        }
        cx.notify();
    }

    /// Focuses the name row's field the events asked for (at render).
    pub(super) fn apply_name_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.apply_folder_focus(window, cx);
        let Some(f) = self.name_focus.take() else { return };
        if !matches!(self.dialog, Some(Dialog::NewTab(_))) {
            return;
        }
        let input = if f == NameField::Group { &self.new_tab_group } else { &self.new_tab_name };
        window.focus(&input.focus_handle(cx), cx);
    }

    fn kinds_now(&self) -> Vec<&'static str> {
        self.snapshot.as_ref().map(|s| new_tab_kinds(&s.caps)).unwrap_or_else(|| vec!["terminal"])
    }

    /// Up and Down move in the group suggestions while they show, else in
    /// the list of kinds.
    pub(super) fn new_tab_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        if ev.keystroke.key == "up" && ev.keystroke.modifiers.alt && self.folder_pick_up(cx) {
            return true;
        }
        let step: isize = match ev.keystroke.key.as_str() {
            "up" => -1,
            "down" => 1,
            _ => return false,
        };
        if self.folder_pick_key(step, cx) {
            return true;
        }
        let groups = self.shown_group_suggestions(cx);
        if !groups.is_empty() {
            let n = groups.len() as isize;
            self.group_pick = ((self.group_pick as isize + step) % n + n) as usize % n as usize;
            cx.notify();
            return true;
        }
        let kinds = self.kinds_now();
        let i = kinds.iter().position(|k| *k == self.new_tab_kind).unwrap_or(0) as isize;
        let n = kinds.len() as isize;
        let next = kinds[((i + step) % n + n) as usize % n as usize];
        self.pick_new_tab_kind(next, cx);
        true
    }

    /// A new terminal tab opens on Chat as a tab first shown does (App.tsx's
    /// newTabView): Settings names Chat, and the Chat can run commands in its
    /// shell (the server reads pane text, the device may type).
    pub(super) fn terminal_opens_on_chat(&self) -> bool {
        let caps = self.snapshot.as_ref().map(|s| (s.caps.pane_text, s.caps.can_write()));
        self.settings.new_tab_view == "chat" && caps.is_some_and(|(text, write)| text && write)
    }

    /// The dialog's body: the name (and an agent's first message) on the
    /// left, the list of kinds and the start folder under it on the right
    /// (the row is reversed, so that column, its first child, is drawn
    /// last), and the folder picker across both while it is open.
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
                    .on_click(cx.listener(move |this, _, _, cx| this.pick_new_tab_kind(k, cx)))
                    .into_any_element()
            })
            .collect();
        let opens = if agent {
            "Opens in Chat; the agent starts in the new tab's shell."
        } else if self.terminal_opens_on_chat() {
            "Opens in Chat: what you send runs in the new tab's shell."
        } else {
            "Opens in the terminal."
        };
        let gid = match &self.dialog {
            Some(Dialog::NewTab(g)) => g.as_str(),
            _ => "",
        };
        let guess = self.snapshot.as_ref().and_then(|s| session_folder(s, gid));
        let right = div()
            .w(u(220.))
            .flex_none()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(u(4.))
            .children(rows)
            .child(div().h(px(1.)).my(u(8.)).bg(t.border))
            .child(self.starts_in_view(guess, &t, cx));
        let columns = div()
            .flex()
            .flex_row_reverse()
            .gap(u(16.))
            .child(right)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(field("Name", self.name_row(&t, cx), cx))
                    .when(agent, |d| d.child(field("First message (optional)", self.first_message_box(&t), cx)))
                    .child(div().text_size(u(12.)).text_color(t.subtle).child(opens)),
            );
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(columns)
            .children(self.folder_picker_view(&t, cx))
            .into_any_element()
    }

    /// The name row: [group] / [tab name], the group's suggestions under its
    /// field, and why OK did nothing. Without tab groups, only the name.
    fn name_row(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let grouped = self.settings.tab_groups;
        let suggestions = self.shown_group_suggestions(cx);
        let pick = self.group_pick.min(suggestions.len().saturating_sub(1));
        let list = (!suggestions.is_empty()).then(|| {
            div()
                .id("group-suggestions")
                .occlude()
                .absolute()
                .top(u(34.))
                .left_0()
                .right_0()
                .py(u(4.))
                .flex()
                .flex_col()
                .rounded(u(6.))
                .border_1()
                .border_color(t.border_strong)
                .bg(t.raised)
                .shadow_lg()
                .children(suggestions.into_iter().enumerate().map(|(i, g)| {
                    div()
                        .id(("group-suggestion", i))
                        .px(u(10.))
                        .py(u(5.))
                        .text_size(u(13.))
                        .cursor_pointer()
                        .map(|d| if i == pick { d.bg(t.accent_soft).text_color(t.text) } else { d.text_color(t.muted).hover(|s| s.bg(t.surface)) })
                        .child(g.clone())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.new_tab_group.update(cx, |i, cx| i.set_text(g.clone(), cx));
                            this.group_pick_off = true;
                            this.name_focus = Some(NameField::Name);
                            cx.notify();
                        }))
                }))
        });
        let row = div()
            .flex()
            .items_center()
            .gap(u(6.))
            .when(grouped, |d| {
                d.child(div().w(relative(0.4)).flex_none().relative().child(self.new_tab_group.clone()).children(list)).child(
                    div().flex_none().text_size(u(16.)).text_color(t.muted).child(tab_groups::SEPARATOR.to_string()),
                )
            })
            .child(div().flex_1().min_w_0().child(self.new_tab_name.clone()));
        let note: AnyElement = match self.new_tab_hint {
            Some(h) => div().text_size(u(12.)).text_color(t.danger).child(h).into_any_element(),
            None if grouped => div()
                .text_size(u(12.))
                .text_color(t.subtle)
                .child("Tabs with the same group are shown together. Tab moves between the two fields.")
                .into_any_element(),
            None => div().into_any_element(),
        };
        div().flex().flex_col().gap_1().child(row).child(note).into_any_element()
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
    /// cwd: the folder the user picked (caps.tabCwd); while it is sent the
    /// dialog stays open, and a refusal is shown in it.
    pub(super) fn create_tab(&mut self, gid: String, name: String, prompt: String, cwd: Option<String>, cx: &mut Context<Self>) {
        let kind = self.new_tab_kind.clone();
        if self.settings.new_tab_kind != kind {
            self.settings.new_tab_kind = kind.clone();
            cx.emit(WorkspaceEvent::SettingsChanged(self.settings.clone()));
        }
        let agent = kind != "terminal";
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let made: Result<(String, Option<String>), ApiError> = async {
                let tab = client.new_tab(&gid, &name, cwd.as_deref()).await?;
                // Made in the user's folder: the dialog that waited goes.
                if let Some(dir) = &cwd {
                    let _ = this.update(cx, |this, cx| {
                        this.folder_used(dir);
                        this.start_folder.creating = false;
                        if matches!(this.dialog, Some(Dialog::NewTab(_))) {
                            this.dialog = None;
                        }
                        cx.notify();
                    });
                }
                // The new tab's pane, from the next snapshot (a backend may
                // take a moment to report it).
                for _ in 0..6 {
                    let s = client.snapshot().await?;
                    if let Some(p) = pane_of_tab(&s, &gid, &tab) {
                        return Ok((tab, Some(p)));
                    }
                    cx.background_executor().timer(Duration::from_millis(300)).await;
                }
                Ok((tab, None))
            }
            .await;
            let _ = this.update(cx, |this, cx| {
                this.start_folder.creating = false;
                match made {
                    Err(e) if cwd.is_some() && folder_pick::cwd_error_text(e.code.as_deref()).is_some() => {
                        this.start_folder.error = folder_pick::cwd_error_text(e.code.as_deref());
                    }
                    Err(e) => {
                        // The dialog waited for this answer: it goes now.
                        if cwd.is_some() && matches!(this.dialog, Some(Dialog::NewTab(_))) {
                            this.dialog = None;
                        }
                        this.api_failed(e, cx)
                    }
                    // Its pane was not listed yet: the tab is shown once
                    // it is (its view follows the usual rule).
                    Ok((tab, None)) if !tab.is_empty() => this.show_when_listed(gid.clone(), tab),
                    Ok((_, None)) => {}
                    Ok((_, Some(pane))) => {
                        this.error = None;
                        let chat = agent || this.terminal_opens_on_chat();
                        this.views.insert(pane.clone(), if chat { View::Chat } else { View::Terminal });
                        this.show_when_listed(gid.clone(), pane.clone());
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
    fn names_from_the_two_fields() {
        assert_eq!(compose_tab_name("", "claude").unwrap(), "claude");
        assert_eq!(compose_tab_name(" review ", " codex ").unwrap(), "review/codex");
        assert!(compose_tab_name("review", "  ").is_err());
        assert!(compose_tab_name("", "a/b").is_err());
        assert!(compose_tab_name("~", "x").is_err());
        assert!(compose_tab_name("..", "x").is_err());
        assert_eq!(split_typed("review/fix bug").unwrap(), ("review".to_string(), "fix bug".to_string()));
        assert_eq!(split_typed("review/").unwrap(), ("review".to_string(), String::new()));
        assert_eq!(split_typed("a/b/c").unwrap(), ("a".to_string(), "bc".to_string()));
        assert!(split_typed("plain").is_none());
    }

    #[test]
    fn the_name_follows_the_kind_until_typed() {
        assert_eq!(name_after_kind_change("claude", "claude", "codex"), Some("codex"));
        assert_eq!(name_after_kind_change("", "claude", "terminal"), Some("terminal"));
        assert_eq!(name_after_kind_change("fix bug", "claude", "codex"), None);
        assert_eq!(name_after_kind_change("terminal", "terminal", "opencode"), Some("opencode"));
    }

    #[test]
    fn group_suggestions_by_prefix() {
        let groups: Vec<String> = ["review", "Research", "fix", "re"].iter().map(|s| s.to_string()).collect();
        assert_eq!(group_suggestions(&groups, "re"), ["review", "Research"]);
        assert_eq!(group_suggestions(&groups, "RE"), ["review", "Research", "re"]);
        assert!(group_suggestions(&groups, "").is_empty());
        assert!(group_suggestions(&groups, "zzz").is_empty());
    }

    #[test]
    fn tab_cycles_between_the_two_fields() {
        assert_eq!(tab_focus(NameField::Group, false, false), (false, NameField::Name));
        assert_eq!(tab_focus(NameField::Group, false, true), (true, NameField::Name));
        assert_eq!(tab_focus(NameField::Group, true, true), (false, NameField::Name));
        assert_eq!(tab_focus(NameField::Name, false, false), (false, NameField::Group));
        assert_eq!(tab_focus(NameField::Name, true, false), (false, NameField::Group));
    }

    #[test]
    fn starts_in_the_sessions_folder() {
        use termote_client::types::Process;
        let mut s = Snapshot::default();
        let mut g = Group { id: "g1".into(), ..Default::default() };
        g.tabs.push(T { id: "t1".into(), panes: vec![Pane { id: "p1".into(), ..Default::default() }], ..Default::default() });
        let p = Pane { id: "p2".into(), process: Some(Process { cwd: "/home/me/repo".into(), ..Default::default() }), ..Default::default() };
        g.tabs.push(T { id: "t2".into(), panes: vec![p], ..Default::default() });
        s.groups.push(g);
        assert_eq!(session_folder(&s, "g1").as_deref(), Some("/home/me/repo"));
        assert_eq!(session_folder(&s, "g2"), None);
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

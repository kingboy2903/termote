//! The signed-in window's shell, drawn as the PWA's desktop layout draws it
//! (App.tsx): the sidebar (workspaces, agents, plan limits), the header (tabs
//! and chips), the pane strip, the terminal and the right-hand rail.

use super::{Dialog, Menu, MenuItem, View, Workspace, tab_groups};
use crate::actions::*;
use crate::theme::{RADIUS_CONTROL, Theme};
use crate::ui::{Kind, agent_logo, ago, avatar, button, icon, icon_btn, parse_time, status_badge, status_rank, tip, u};
use gpui::{
    Context, FontWeight, Hsla, MouseButton, MouseDownEvent, Pixels, Point, Window, div, prelude::*, px, relative,
};
use termote_client::types::{Account, Group, Tab, UsageWindow};

/// The status that speaks for many agents: blocked, working, done, idle.
pub(super) fn worst<'a>(statuses: impl Iterator<Item = &'a str>) -> Option<String> {
    statuses.filter(|s| !s.is_empty()).min_by_key(|s| status_rank(s)).map(str::to_string)
}

fn group_status(g: &Group) -> Option<String> {
    worst(g.tabs.iter().flat_map(|t| &t.panes).filter_map(|p| p.agent.as_ref()).map(|a| a.status.as_str()))
}

pub(super) fn tab_status(t: &Tab) -> Option<String> {
    worst(t.panes.iter().filter_map(|p| p.agent.as_ref()).map(|a| a.status.as_str()))
}

/// The agent a tab is shown with: its active pane's, else its first.
fn tab_agent(t: &Tab) -> Option<String> {
    t.active_pane()
        .and_then(|p| p.agent.as_ref())
        .or_else(|| t.panes.iter().find_map(|p| p.agent.as_ref()))
        .map(|a| a.name.clone())
}

fn tab_name(t: &Tab) -> String {
    if t.name.is_empty() { format!("Tab {}", t.id) } else { t.name.clone() }
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// A window still running: its reset is ahead, or unknown.
fn running(w: &UsageWindow, now: i64) -> bool {
    parse_time(&w.resets_at).is_none_or(|t| t > now)
}

/// "7d", "5h", "30m" (utils/usage-format.ts).
fn window_label(minutes: u64) -> String {
    if minutes >= 1440 && minutes % 1440 == 0 {
        format!("{}d", minutes / 1440)
    } else if minutes >= 60 && minutes % 60 == 0 {
        format!("{}h", minutes / 60)
    } else {
        format!("{minutes}m")
    }
}

/// The colour of a share used: warning from `warn`, danger from `danger`.
fn level(p: f64, warn: f64, danger: f64, t: &Theme) -> Option<Hsla> {
    if p >= danger {
        Some(t.danger)
    } else if p >= warn {
        Some(t.warn)
    } else {
        None
    }
}

impl Workspace {
    fn open_menu(&mut self, pos: Point<Pixels>, items: Vec<(&'static str, MenuItem)>, cx: &mut Context<Self>) {
        self.open_menu_items(pos, items.into_iter().map(|(l, i)| (SharedString::from(l), i)).collect(), cx);
    }

    /// A menu whose labels are made at run time (a tab group's name).
    pub(super) fn open_menu_items(&mut self, pos: Point<Pixels>, items: Vec<(SharedString, MenuItem)>, cx: &mut Context<Self>) {
        self.menu = Some(Menu { pos, items, active: None, sub: None, sub_active: None, in_sub: false });
        self.menu_sub_task = None;
        cx.notify();
    }

    fn group_menu(&self, g: &Group) -> Vec<(&'static str, MenuItem)> {
        let caps = self.snapshot.as_ref().map(|s| s.caps.clone()).unwrap_or_default();
        // A linked worktree's: Close worktree and Remove worktree.
        super::worktree::group_menu_items(g, &caps)
    }

    fn tab_menu(&self, tab: &Tab) -> Vec<(&'static str, MenuItem)> {
        let caps = self.snapshot.as_ref().map(|s| s.caps.clone()).unwrap_or_default();
        let mut items = Vec::new();
        if self.can_write() {
            if caps.rename_tab {
                items.push(("Rename tab", MenuItem::RenameTab(tab.clone())));
            }
            items.push(("Close tab", MenuItem::CloseTab(tab.clone())));
        }
        items
    }

    fn pane_menu(&self) -> Vec<(&'static str, MenuItem)> {
        let caps = self.snapshot.as_ref().map(|s| s.caps.clone()).unwrap_or_default();
        let Some(p) = self.current_pane() else { return Vec::new() };
        let mut items = Vec::new();
        if self.can_write() {
            if caps.pane_layout {
                items.push(("Split right", MenuItem::SplitRight));
                items.push(("Split down", MenuItem::SplitDown));
                items.push(("Zoom pane", MenuItem::Zoom));
            }
            if caps.rename_pane {
                items.push(("Rename pane", MenuItem::RenamePane(p.clone())));
            }
            items.push(("Send keys…", MenuItem::SendKeys(p.clone())));
            items.push(("Close pane", MenuItem::ClosePane(p)));
        }
        // A viewer can copy a link too: it only names the pane.
        if let Some(l) = self.current_link_target() {
            items.push(("Copy link to this pane", MenuItem::CopyLink(l)));
        }
        items
    }

    // --- sidebar ---------------------------------------------------------------

    fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.global::<Theme>().clone();
        let can_new = self.can_write() && self.snapshot.as_ref().is_some_and(|s| s.caps.groups);
        div()
            .id("sidebar")
            .relative()
            .w(u(self.settings.sidebar_width))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .bg(t.sidebar_bg)
            .border_r_1()
            .border_color(t.border)
            .child(
                // New workspace, when it can be made, beside the collapse
                // button on the header row; the button takes the row's width
                // left (its label cut short if the panel is too narrow).
                div()
                    .h(u(48.))
                    .pl(u(12.))
                    .pr(u(6.))
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_end()
                    .gap(u(6.))
                    .when(can_new, |d| {
                        d.child(
                            div()
                                .id("new-group")
                                .flex_1()
                                .min_w_0()
                                .h(u(32.))
                                .px(u(10.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .gap(u(6.))
                                .rounded(u(RADIUS_CONTROL))
                                .border_1()
                                .border_color(t.border)
                                .bg(t.surface)
                                .text_color(t.text)
                                .text_size(u(13.))
                                .font_weight(FontWeight::MEDIUM)
                                .cursor_pointer()
                                .hover(|s| s.bg(t.raised).border_color(t.border_strong))
                                .child(icon("folder-plus", 14., t.text))
                                .child(div().min_w_0().truncate().child("New workspace"))
                                .on_click(cx.listener(|this, _, w, cx| this.open_dialog(Dialog::NewGroup, w, cx))),
                        )
                    })
                    .child(
                        icon_btn("collapse", "panel-left-close", 40., 18., cx)
                            .on_click(cx.listener(|this, _, w, cx| this.on_toggle_sidebar(&ToggleSidebar, w, cx))),
                    ),
            )
            .child(
                div()
                    .id("groups")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(u(8.))
                    .pb(u(8.))
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .children(self.group_rows(cx)),
            )
            .child(self.agents_panel(cx))
            .children(self.plan_limits(cx))
            .child(self.status_row(cx))
            // The resize handle: 8px over the right edge, an accent line on
            // hover.
            .child(
                div()
                    .id("sidebar-resize")
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .right(px(-4.))
                    .w(px(8.))
                    .flex()
                    .justify_center()
                    .cursor_col_resize()
                    .child(div().w(px(2.)).h_full().when(self.resizing, |d| d.bg(t.accent)))
                    .hover(|s| s.bg(t.accent.opacity(0.5)))
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.resizing = true;
                        cx.notify();
                    })),
            )
    }

    fn group_rows(&self, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let t = cx.global::<Theme>().clone();
        let groups = self.snapshot.as_ref().map(|s| s.groups.clone()).unwrap_or_default();
        let ids: Vec<String> = groups.iter().map(|g| g.id.clone()).collect();
        let current = self.current_group.clone();
        let mut rows = Vec::new();
        for (gi, g) in groups.iter().enumerate() {
            let parent = g.worktree.as_ref().map(|w| w.parent.clone()).filter(|p| ids.contains(p));
            let nested = parent.is_some();
            if parent.as_ref().is_some_and(|p| self.collapsed.contains(p)) {
                continue;
            }
            let collapsible = !nested && groups.iter().any(|o| o.worktree.as_ref().is_some_and(|w| w.parent == g.id));
            let collapsed = self.collapsed.contains(&g.id);
            let selected = current.as_deref() == Some(g.id.as_str());
            let name = if g.name.is_empty() { g.id.clone() } else { g.name.clone() };
            let branch = g.worktree.as_ref().map(|w| w.branch.clone()).filter(|b| !b.is_empty() && *b != name);
            let status = group_status(g);
            let gid = g.id.clone();
            let menu = self.group_menu(g);
            let row = div()
                .id(("group", gi))
                .group("group-row")
                .relative()
                .h(u(32.))
                .flex()
                .flex_none()
                .items_center()
                .rounded(u(RADIUS_CONTROL))
                .text_size(u(13.))
                .cursor_pointer()
                .when(nested, |d| d.ml(u(12.)).border_l_1().border_color(t.border).rounded_l_none())
                .when(selected, |d| d.bg(t.accent_soft).text_color(t.text).font_weight(FontWeight::MEDIUM))
                .when(!selected, |d| d.text_color(t.muted).hover(|s| s.bg(t.raised).text_color(t.text)))
                .when(!nested, |d| {
                    d.child(
                        div()
                            .id(("fold", gi))
                            .w(u(16.))
                            .h_full()
                            .flex()
                            .flex_none()
                            .items_center()
                            .justify_center()
                            .when(collapsible, |d| {
                                d.child(icon(if collapsed { "chevron-right" } else { "chevron-down" }, 12., t.subtle)).on_click(
                                    cx.listener({
                                        let gid = gid.clone();
                                        move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            if !this.collapsed.remove(&gid) {
                                                this.collapsed.insert(gid.clone());
                                            }
                                            cx.notify();
                                        }
                                    }),
                                )
                            }),
                    )
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .flex()
                        .items_center()
                        .gap(u(8.))
                        .pl(u(4.))
                        .pr(u(8.))
                        .child(if nested {
                            div().flex_none().child(icon("git-branch", 14., t.subtle))
                        } else {
                            avatar(&name, &t)
                        })
                        .child(div().flex_1().min_w_0().truncate().child(name.clone()))
                        .children(branch.map(|b| {
                            div().max_w(relative(0.45)).truncate().text_size(u(11.)).text_color(t.subtle).child(b)
                        }))
                        .children(status.map(|s| status_badge(&s, 12., &t))),
                )
                .on_click(cx.listener({
                    let gid = gid.clone();
                    move |this, _, w, cx| {
                        super::user_picked(&mut this.pending_pane);
                        this.select_group(gid.clone(), w, cx)
                    }
                }))
                .when(!menu.is_empty(), |d| {
                    d.on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, ev: &MouseDownEvent, _, cx| this.open_menu(ev.position, menu.clone(), cx)),
                    )
                });
            rows.push(row.into_any_element());
        }
        rows
    }

    fn agents_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.global::<Theme>().clone();
        let now = now();
        let current_pane = self.current_pane();
        // Every agent: (status, group id, group name, tab name, pane id, since,
        // the thread it answers)
        type Row = (String, String, String, String, String, i64, Option<String>);
        let mut agents: Vec<Row> = Vec::new();
        let group_name = |g: &Group| if g.name.is_empty() { g.id.clone() } else { g.name.clone() };
        for g in self.snapshot.iter().flat_map(|s| &s.groups) {
            for tab in &g.tabs {
                for p in &tab.panes {
                    if let Some(a) = &p.agent {
                        let since = parse_time(&a.since).unwrap_or(now);
                        agents.push((a.status.clone(), g.id.clone(), group_name(g), tab_name(tab), p.id.clone(), since, None));
                    }
                }
            }
        }
        for (thread, gid, tab) in self.hidden_threads() {
            let gname = self.group(gid).map(group_name).unwrap_or_default();
            for p in &tab.panes {
                let Some(a) = &p.agent else { continue };
                let since = parse_time(&a.since).unwrap_or(now);
                agents.push((a.status.clone(), gid.to_string(), gname.clone(), tab_name(tab), p.id.clone(), since, Some(thread.to_string())));
            }
        }
        let count = agents.len();
        let open = self.agents_open;
        let mut sections: Vec<gpui::AnyElement> = Vec::new();
        if open {
            for (status, label) in [("blocked", "Blocked"), ("working", "Working"), ("done", "Done"), ("idle", "Idle")] {
                let mut rows: Vec<_> = agents
                    .iter()
                    .filter(|a| if status == "idle" { status_rank(&a.0) == 3 } else { status_rank(&a.0) == status_rank(status) })
                    .cloned()
                    .collect();
                if rows.is_empty() {
                    continue;
                }
                rows.sort_by_key(|a| std::cmp::Reverse(a.5));
                sections.push(
                    div()
                        .pt(u(4.))
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .px(u(8.))
                                .pb(u(2.))
                                .text_size(u(11.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.subtle)
                                .child(format!("{label} {}", rows.len())),
                        )
                        .child(div().flex().flex_col().gap(px(1.)).children(rows.into_iter().map(|(st, gid, gname, tname, pid, since, thread)| {
                            let selected = match &thread {
                                Some(id) => self.thread_open() == Some(id.as_str()),
                                None => current_pane.as_deref() == Some(pid.as_str()),
                            };
                            // Its tab has its name: "Thread: …".
                            let mark = thread.is_some() && !tname.starts_with(crate::threads::TAB_PREFIX);
                            let tname = if mark { format!("{}{tname}", crate::threads::TAB_PREFIX) } else { tname };
                            div()
                                .id(SharedString::from(format!("agent-{pid}")))
                                .h(u(32.))
                                .px(u(8.))
                                .flex()
                                .flex_none()
                                .items_center()
                                .gap(u(8.))
                                .rounded(u(RADIUS_CONTROL))
                                .text_size(u(13.))
                                .cursor_pointer()
                                .when(selected, |d| d.bg(t.accent_soft))
                                .when(!selected, |d| d.hover(|s| s.bg(t.raised)))
                                .child(status_badge(&st, 12., &t))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .child(
                                            div()
                                                .flex()
                                                .min_w_0()
                                                .child(div().flex_none().font_weight(FontWeight::MEDIUM).text_color(t.text).child(gname))
                                                .child(div().flex_none().text_color(t.subtle).child(" · "))
                                                .child(div().min_w_0().truncate().text_color(t.muted).child(tname)),
                                        ),
                                )
                                .child(div().flex_none().text_size(u(11.)).text_color(t.subtle).child(ago(now - since)))
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    super::user_picked(&mut this.pending_pane);
                                    match &thread {
                                        Some(id) => this.show_thread(id, w, cx),
                                        None => this.select(gid.clone(), pid.clone(), w, cx),
                                    }
                                }))
                        })))
                        .into_any_element(),
                );
            }
        }
        div()
            .flex()
            .flex_col()
            .flex_none()
            .bg(t.agents_bg)
            .border_t_1()
            .border_color(t.border)
            .when(open, |d| d.h(u(240.)))
            .child(
                div()
                    .id("agents-head")
                    .h(u(36.))
                    .px(u(12.))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(u(6.))
                    .text_size(u(11.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.text)
                    .cursor_pointer()
                    .child(icon(if open { "chevron-down" } else { "chevron-right" }, 12., t.text))
                    .child("AGENTS")
                    .child(div().ml_auto().font_weight(FontWeight::NORMAL).text_color(t.muted).child(format!("{count}")))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.agents_open = !this.agents_open;
                        cx.notify();
                    })),
            )
            .when(open, |d| {
                d.child(div().id("agents").flex_1().min_h_0().overflow_y_scroll().px(u(8.)).pb(u(8.)).children(sections))
            })
    }

    /// Each account's weekly window (the sidebar's plan limits chip).
    fn plan_limits(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let t = cx.global::<Theme>().clone();
        let now = now();
        let accounts: Vec<&Account> = self.overview.as_ref()?.accounts.iter().collect();
        let mut lines = Vec::new();
        for a in accounts {
            let weekly = a
                .windows
                .iter()
                .filter(|w| w.model.is_empty() && (w.kind == "weekly" || (w.kind.is_empty() && w.window_minutes == 10080)))
                .find(|w| running(w, now));
            let Some(w) = weekly else { continue };
            let name = match a.agent.as_str() {
                "claude" => "Claude Code",
                "codex" => "Codex",
                other => other,
            }
            .to_string();
            if lines.iter().any(|(n, _): &(String, f64)| *n == name) {
                continue;
            }
            lines.push((name, w.used_percent));
        }
        lines.sort_by_key(|(n, _)| n != "Claude Code");
        if lines.is_empty() {
            return None;
        }
        Some(div().flex_none().border_t_1().border_color(t.border).px(u(8.)).py(u(6.)).flex().flex_col().gap(u(4.)).text_size(u(12.)).children(
            lines.into_iter().map(|(name, p)| {
                let fill = level(p, 70., 90., &t).unwrap_or(t.muted);
                div()
                    .flex()
                    .flex_col()
                    .gap(u(2.))
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .child(div().flex().child(div().text_color(t.muted).child(name)).child(div().text_color(t.subtle).child(" · Weekly")))
                            .child(div().text_color(t.text).child(format!("{}%", p.round() as i64))),
                    )
                    .child(
                        div()
                            .h(u(4.))
                            .w_full()
                            .rounded_full()
                            .bg(t.raised)
                            .child(div().h_full().w(relative((p / 100.).clamp(0., 1.) as f32)).rounded_full().bg(fill)),
                    )
            }),
        ))
    }

    // --- header ----------------------------------------------------------------

    fn header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.global::<Theme>().clone();
        let group = self.current().cloned();
        let can_write = self.can_write();
        let tabs: Vec<Tab> = group.as_ref().map(|g| g.tabs.clone()).unwrap_or_default();
        let active_i = tabs.iter().position(|t| t.active);
        let gid = group.as_ref().map(|g| g.id.clone()).unwrap_or_default();
        let mut items: Vec<gpui::AnyElement> = Vec::new();
        // The row layout's line of tab groups, above the tab bar.
        let group_row = self.group_row(cx);
        let mut prev: Option<usize> = None;
        let entries = self.strip_for(&gid, &tabs);
        // The unfolded group whose tabs come now: its "+" after its last.
        let mut open_group: Option<String> = None;
        // Inline, each group has its own "+": the one at the end of the
        // line then opens a tab in no group.
        let groups_have_plus = entries.iter().any(|e| matches!(e, tab_groups::Item::Group { collapsed: false, .. }));
        // The active tab's place among the line's children (a folded
        // group's chip stands for its tabs): kept in view.
        let mut active_child: Option<usize> = None;
        for (at, entry) in entries.iter().cloned().enumerate() {
            let (i, tab_group) = match entry {
                tab_groups::Item::Group { name, members, collapsed } => {
                    let list: Vec<&Tab> = members.iter().map(|&m| &tabs[m]).collect();
                    if collapsed && active_i.is_some_and(|a| members.contains(&a)) {
                        active_child = Some(items.len());
                    }
                    items.push(self.group_chip(&gid, &name, &list, collapsed, cx));
                    open_group = (!collapsed).then_some(name);
                    prev = None;
                    continue;
                }
                tab_groups::Item::Tab { index, group } => (index, group),
            };
            // The group's last tab: its "+" (a new tab in it) follows it.
            let group_plus = open_group.clone().filter(|g| {
                can_write
                    && tab_group.as_deref() == Some(g.as_str())
                    && !matches!(entries.get(at + 1), Some(tab_groups::Item::Tab { group: Some(n), .. }) if n == g)
            });
            let tab = &tabs[i];
            let active = Some(i) == active_i;
            // A divider between two tabs that are not the active one.
            if !active && prev.is_some_and(|p| Some(p) != active_i) {
                items.push(div().w(px(1.)).h(u(16.)).mb(u(10.)).flex_none().bg(t.subtle).opacity(0.4).into_any_element());
            }
            prev = Some(i);
            let agent = tab_agent(tab);
            let status = tab_status(tab);
            let ws_id = gid.clone();
            let (gid, tab_id, tab2) = (gid.clone(), tab.id.clone(), tab.clone());
            let mut menu: Vec<(SharedString, MenuItem)> = self.tab_menu(tab).into_iter().map(|(l, m)| (SharedString::from(l), m)).collect();
            if !gid.is_empty() {
                menu.push((SharedString::from("Copy link to this tab"), MenuItem::CopyLink(self.link_target(&gid, tab))));
            }
            menu.extend(self.tab_group_menu(tab));
            // A grouped tab is underlined in its group's colour.
            let line = tab_group.as_deref().map(|g| t.avatar(g));
            let close_tab = tab.clone();
            let el = div()
                .id(("tab", i))
                .group("tab")
                .flex()
                .flex_none()
                .items_center()
                .gap(u(8.))
                .pl(u(12.))
                .pr(u(4.))
                .min_w(u(120.))
                .max_w(u(240.))
                .text_size(u(13.))
                .cursor_pointer()
                .when(active, |d| {
                    d.h(u(36.))
                        .bg(t.term_bg)
                        .text_color(t.text)
                        .border_t_1()
                        .border_l_1()
                        .border_r_1()
                        .border_color(t.border)
                        .rounded_t(u(10.))
                })
                .when(!active, |d| d.h(u(32.)).mb(u(2.)).rounded(u(8.)).text_color(t.muted).hover(|s| s.bg(t.raised)))
                .relative()
                .when_some(line, |d, c| {
                    d.child(div().absolute().left_0().right_0().bottom(if active { px(2.) } else { px(0.) }).h(px(2.)).bg(c))
                })
                .child(match agent.as_deref().and_then(|a| agent_logo(a, 16.)) {
                    Some(logo) => logo.into_any_element(),
                    None => icon("square-terminal", 16., t.subtle).into_any_element(),
                })
                .child(div().flex_1().min_w_0().truncate().child(self.tab_label(tab)))
                .children(status.map(|s| status_badge(&s, 12., &t)))
                .when(can_write, |d| {
                    d.child(
                        div()
                            .id(("tab-x", i))
                            .size(u(20.))
                            .flex()
                            .flex_none()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .when(!active, |d| d.opacity(0.).group_hover("tab", |s| s.opacity(1.)))
                            .hover(|s| s.bg(t.raised))
                            .child(icon("x", 12., t.subtle))
                            .on_click(cx.listener(move |this, _, w, cx| {
                                cx.stop_propagation();
                                this.open_dialog(Dialog::CloseTab(close_tab.clone()), w, cx);
                            })),
                    )
                })
                .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, w, cx| {
                    let caps = this.snapshot.as_ref().map(|s| s.caps.clone()).unwrap_or_default();
                    if ev.click_count() >= 2 && this.can_write() && caps.rename_tab {
                        this.open_dialog(Dialog::RenameTab(tab2.clone()), w, cx);
                    } else {
                        // A tab half hidden at an edge comes into view.
                        this.tab_strip.refollow();
                        super::user_picked(&mut this.pending_pane);
                        this.select(gid.clone(), tab_id.clone(), w, cx);
                    }
                }))
                .when(!menu.is_empty(), |d| {
                    d.on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, ev: &MouseDownEvent, _, cx| this.open_menu_items(ev.position, menu.clone(), cx)),
                    )
                });
            if active {
                active_child = Some(items.len());
            }
            items.push(el.into_any_element());
            if let Some(g) = group_plus {
                let (gid, name) = (ws_id, g.clone());
                items.push(
                    div()
                        .mb(u(6.))
                        .flex_none()
                        .child(
                            icon_btn(SharedString::from(format!("group-new-tab-{g}")), "plus", 24., 14., cx)
                                .on_click(cx.listener(move |this, _, w, cx| this.open_new_tab(gid.clone(), Some(name.clone()), w, cx))),
                        )
                        .into_any_element(),
                );
                prev = None;
            }
        }
        let active_key = active_i.map(|a| format!("{gid}\u{1}{}", tabs[a].id));
        self.tab_strip.follow(active_key.as_deref(), active_child);
        let fades = self.tab_strip.fades(t.tab_bar_bg, 24.);
        let tabs_line = div()
            .id("tabs")
            .flex_1()
            .min_w_0()
            .flex()
            .items_end()
            .gap(u(4.))
            .overflow_x_scroll()
            .track_scroll(&self.tab_strip.handle)
            .on_scroll(cx.listener(|this, _, _, _| this.tab_strip.user_scrolled()))
            .children(items)
            .when(can_write && group.is_some(), |d| {
                d.child(
                    div().mb(u(2.)).flex_none().child(
                        icon_btn("new-tab", "plus", 32., 16., cx).on_click(cx.listener(move |this, _, w, cx| {
                            match this.current_group.clone().filter(|_| groups_have_plus) {
                                Some(g) => this.open_new_tab(g, None, w, cx),
                                None => this.on_new_tab(&NewTab, w, cx),
                            }
                        })),
                    ),
                )
            });
        div()
            .relative()
            .flex()
            .flex_none()
            .items_end()
            .min_h(u(44.))
            .px(u(8.))
            .gap(u(8.))
            .bg(t.tab_bar_bg)
            // The groups on a line of their own, the header's whole width.
            .when(group_row.is_some(), |d| d.flex_wrap())
            .children(group_row)
            // The bottom line, under the active tab.
            .child(div().absolute().bottom_0().left_0().right_0().h(px(1.)).bg(t.border))
            .when(!self.settings.sidebar, |d| {
                d.child(
                    div().mb(u(2.)).child(
                        icon_btn("expand", "panel-left-open", 32., 16., cx)
                            .on_click(cx.listener(|this, _, w, cx| this.on_toggle_sidebar(&ToggleSidebar, w, cx))),
                    ),
                )
            })
            // Only as wide as the room left of the side panels: the tabs
            // past it scroll sideways (a wheel's vertical turn too, as
            // GPUI scrolls a strip that scrolls only one way).
            .child(div().relative().flex_1().min_w_0().flex().items_end().child(tabs_line).children(fades))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(u(4.))
                    .mb(u(2.))
                    // With the sidebar shown they sit at its bottom instead.
                    .when(!self.settings.sidebar, |d| {
                        d.children(self.host_chip(&t, 28.).filter(|_| self.settings.show_host_chip))
                            .children(self.usage_chip(&t, 28.))
                            .child(self.connection(&t, 32., cx))
                    }),
            )
    }

    /// The host, usage and connection chips at the sidebar's bottom, under
    /// the plan limits: one row that wraps when the sidebar is narrow.
    fn status_row(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.global::<Theme>().clone();
        div()
            .flex_none()
            .border_t_1()
            .border_color(t.border)
            .px(u(8.))
            .py(u(6.))
            .flex()
            .flex_wrap()
            .items_center()
            .gap(u(4.))
            .children(self.host_chip(&t, 24.).filter(|_| self.settings.show_host_chip))
            .children(self.usage_chip(&t, 24.))
            .child(self.connection(&t, 24., cx))
    }

    /// A chip as the header frames it: border, surface, an inner row
    /// `h` high; its text is cut rather than overflowing a narrow sidebar.
    fn chip(t: &Theme, tone: Option<Hsla>, h: f32, child: impl IntoElement) -> gpui::Div {
        div()
            .min_w_0()
            .max_w_full()
            .overflow_hidden()
            .p(u(2.))
            .rounded(u(RADIUS_CONTROL))
            .border_1()
            .border_color(tone.map(|c| c.opacity(0.6)).unwrap_or(t.border))
            .bg(t.surface)
            .child(
                div()
                    .h(u(h))
                    .px(u(8.))
                    .flex()
                    .items_center()
                    .gap(u(4.))
                    .text_size(u(12.))
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .text_color(tone.unwrap_or(t.muted))
                    .child(child),
            )
    }

    /// The host's load: the larger of CPU and memory (host-chip.tsx).
    fn host_chip(&self, t: &Theme, height: f32) -> Option<impl IntoElement> {
        let h = self.host.as_ref()?;
        let cpu = h.cpu.as_ref().map(|c| c.percent);
        let mem = h.memory.as_ref().map(|m| (m.percent, m.approx));
        let (p, approx) = match (cpu, mem) {
            (Some(c), Some((m, a))) => if m >= c { (m, a) } else { (c, false) },
            (Some(c), None) => (c, false),
            (None, Some((m, a))) => (m, a),
            (None, None) => return None,
        };
        let tone = level(p, 80., 95., t);
        Some(Self::chip(
            t,
            tone,
            height,
            div()
                .flex()
                .items_center()
                .gap(u(4.))
                .child(icon("gauge", 14., tone.unwrap_or(t.muted)))
                .child(format!("{}{}%", if approx { "~" } else { "" }, p.round() as i64)),
        ))
    }

    /// The current pane's context and its account's fullest running window
    /// (usage-chip.tsx).
    fn usage_chip(&self, t: &Theme, h: f32) -> Option<impl IntoElement> {
        let o = self.overview.as_ref()?;
        let pane = self.current_pane()?;
        let p = o.panes.iter().find(|p| p.pane_id == pane)?;
        let now = now();
        let mut parts = Vec::new();
        let mut used: f64 = 0.;
        if let Some(c) = p.usage.as_ref().and_then(|u| u.context_percent.map(|c| (c, u.exact))) {
            parts.push(format!("ctx {}{}%", if c.1 { "" } else { "~" }, c.0.round() as i64));
            used = used.max(c.0);
        }
        if let Some(a) = o.accounts.iter().find(|a| !p.account_key.is_empty() && a.key == p.account_key) {
            if let Some(w) = a.windows.iter().filter(|w| running(w, now)).max_by(|a, b| a.used_percent.total_cmp(&b.used_percent)) {
                parts.push(format!("{} {}%", window_label(w.window_minutes), w.used_percent.round() as i64));
                used = used.max(w.used_percent);
            }
        }
        if parts.is_empty() {
            return None;
        }
        Some(Self::chip(t, level(used, 70., 90., t), h, parts.join(" · ")))
    }

    fn connection(&self, t: &Theme, h: f32, cx: &mut Context<Self>) -> impl IntoElement {
        use crate::terminal_view::StreamState;
        let state = self.current_group.as_ref().and_then(|g| self.terminals.get(g)).map(|v| v.read(cx).state.clone());
        let link_up = !self.client.link().is_closed();
        let (color, up) = match state {
            _ if !link_up => (t.danger, false),
            Some(StreamState::Live) | None => (t.ok, true),
            Some(StreamState::Ended(_)) => (t.danger, false),
            _ => (t.warn, true),
        };
        div()
            .h(u(h))
            .flex_none()
            .px(u(8.))
            .flex()
            .items_center()
            .gap(u(6.))
            .child(div().size(u(8.)).rounded_full().bg(color))
            .child(icon(if up { "wifi" } else { "wifi-off" }, 14., t.muted))
    }

    // --- pane strip and rail ---------------------------------------------------

    /// The tab's panes, when it has two or more (pane-strip.tsx).
    fn pane_strip(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let t = cx.global::<Theme>().clone();
        let tab = self.current_tab()?.clone();
        if tab.panes.len() < 2 {
            return None;
        }
        let gid = self.current_group.clone()?;
        let can_write = self.can_write();
        Some(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(u(4.))
                .px(u(8.))
                .py(u(4.))
                .bg(t.term_bg)
                .border_b_1()
                .border_color(t.border)
                .children(tab.panes.iter().enumerate().map(|(i, p)| {
                    let active = p.active;
                    let (gid, pid, close) = (gid.clone(), p.id.clone(), p.id.clone());
                    div()
                        .id(("pane", i))
                        .group("pane")
                        .h(u(28.))
                        .px(u(8.))
                        .flex()
                        .items_center()
                        .gap(u(6.))
                        .rounded(u(RADIUS_CONTROL))
                        .text_size(u(12.))
                        .cursor_pointer()
                        .when(active, |d| d.bg(t.accent_soft).text_color(t.accent_text_sel))
                        .when(!active, |d| d.text_color(t.muted).hover(|s| s.bg(t.surface)))
                        .children(p.agent.as_ref().map(|a| status_badge(&a.status, 12., &t)))
                        .child(div().max_w(u(140.)).truncate().child(p.label()))
                        .when(can_write, |d| {
                            d.child(
                                div()
                                    .id(("pane-x", i))
                                    .size(u(20.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded_full()
                                    .when(!active, |d| d.opacity(0.).group_hover("pane", |s| s.opacity(1.)))
                                    .hover(|s| s.bg(t.raised))
                                    .child(icon("x", 12., t.subtle))
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        cx.stop_propagation();
                                        this.open_dialog(Dialog::ClosePane(close.clone()), w, cx);
                                    })),
                            )
                        })
                        .on_click(cx.listener(move |this, _, w, cx| {
                                    super::user_picked(&mut this.pending_pane);
                                    this.select(gid.clone(), pid.clone(), w, cx)
                                }))
                })),
        )
    }

    /// The right-hand rail (toolbar-rail.tsx): the views, then the pane's
    /// actions: Terminal, Chat, Files and Changes. The PWA's Tasks view is
    /// not built here, so it has no button.
    fn rail(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.global::<Theme>().clone();
        let view = self.current_view();
        let chat_why = self.current_pane().map_or(Err("No pane"), |p| self.chat_offer(&p));
        let chat_offered = chat_why.is_ok();
        let rail_btn = |id: &'static str, name: &str, on: bool, enabled: bool| {
            div()
                .id(id)
                .size(u(32.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(u(RADIUS_CONTROL - 2.))
                .when(on, |d| d.bg(t.raised).shadow_sm())
                .when(!enabled, |d| d.opacity(0.35))
                .when(enabled && !on, |d| d.cursor_pointer().hover(|s| s.bg(t.raised)))
                .child(icon(name, 14., if on { t.text } else { t.muted }))
        };
        let pane_items = self.pane_menu();
        div()
            .w(u(40.))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .items_center()
            .py(u(6.))
            .gap(u(4.))
            .bg(t.rail_bg)
            .border_l_1()
            .border_color(t.border)
            .child(
                div()
                    .p(u(2.))
                    .rounded(u(RADIUS_CONTROL))
                    .border_1()
                    .border_color(t.border)
                    .bg(t.rail_bg)
                    .flex()
                    .flex_col()
                    .gap(u(2.))
                    .child(
                        rail_btn("v-term", "square-terminal", view == View::Terminal, true)
                            .on_click(cx.listener(|this, _, w, cx| this.set_view(View::Terminal, w, cx))),
                    )
                    .child(
                        rail_btn("v-chat", "messages-square", view == View::Chat, chat_offered)
                            .map(|d| match chat_why {
                                Ok(()) => d.tooltip(tip("Chat")).on_click(cx.listener(|this, _, w, cx| this.set_view(View::Chat, w, cx))),
                                Err(why) => d.tooltip(tip(why)),
                            }),
                    )
                    .child({
                        // Files: a panel docked beside the rail, over any view.
                        let on = self.files_open() && self.files_offered();
                        let enabled = self.files_offered();
                        rail_btn("v-files", "folder-tree", on, enabled)
                            .when(enabled, |d| d.on_click(cx.listener(|this, _, w, cx| this.toggle_files(w, cx))))
                    })
                    .child({
                        // Git: a panel docked beside the rail, over any view.
                        let on = self.git_panel.is_some();
                        let enabled = self.current_pane().is_some() && self.snapshot.as_ref().is_some_and(|s| s.caps.files);
                        rail_btn("v-changes", "git-compare", on, enabled || on)
                            .when(enabled || on, |d| d.on_click(cx.listener(|this, _, _, cx| this.toggle_git(cx))))
                    }),
            )
            .when(!pane_items.is_empty(), |d| {
                d.child(
                    icon_btn("pane-menu", "columns-2", 32., 16., cx).on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, _, cx| this.open_menu(ev.position, pane_items.clone(), cx)),
                    ),
                )
            })
            .child(div().flex_1())
            .child(icon_btn("zoom-pane", "maximize", 32., 16., cx).on_click(cx.listener(|this, _, w, cx| this.on_zoom(&ToggleZoom, w, cx))))
            // The app's own area, apart from the pane's: Settings (Devices
            // is one of its pages) and Sign out, which asks first.
            .child(div().w(u(20.)).h(u(1.)).my(u(4.)).bg(t.border))
            .child(
                icon_btn("settings", "settings", 32., 16., cx)
                    .tooltip(tip("Settings"))
                    .on_click(cx.listener(|this, _, w, cx| this.on_settings(&OpenSettings, w, cx))),
            )
            .child(
                icon_btn("sign-out", "log-out", 32., 16., cx)
                    .tooltip(tip("Sign out"))
                    .on_click(cx.listener(|this, _, w, cx| this.open_dialog(Dialog::SignOut, w, cx))),
            )
    }

}

use gpui::SharedString;

impl Workspace {
    /// A dialog (Settings included) is modal: while one is open the keys
    /// never go to what is under it. Whatever moved the focus there (an
    /// agent starting to ask in its terminal, a thread panel opening) is
    /// undone, and the workspace, whose key context the dialog's keys
    /// (Esc, Enter, a shortcut being recorded) go through, has it again.
    fn keep_dialog_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dialog.is_none() {
            return;
        }
        use gpui::Focusable;
        let behind = self.terminals.values().any(|t| t.focus_handle(cx).contains_focused(window, cx))
            || self.chats.values().any(|c| c.focus_handle(cx).contains_focused(window, cx))
            || self.thread_terminals(cx).iter().any(|t| t.focus_handle(cx).contains_focused(window, cx))
            || self.thread_has_focus(window, cx);
        if behind {
            window.focus(&self.focus, cx);
        }
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.apply_name_focus(window, cx);
        self.apply_thread_focus(window, cx);
        self.menu_focus_step(window, cx);
        self.keep_dialog_focus(window, cx);
        // The tab beside one just closed, if it is still there.
        if let Some((gid, id)) = self.pending_select.take() {
            if self.group(&gid).is_some_and(|g| g.tabs.iter().any(|t| t.id == id)) {
                self.select(gid, id, window, cx);
            }
        }
        // A job's pane, picked in the Chat's orchestrator list, or a tab
        // just made: its session, tab and pane (select takes a tab or pane
        // id), shown in its last view once this snapshot lists it (a new
        // tab is listed only after the refresh that follows it).
        if let Some((gid, id, deadline)) = self.pending_pane.take() {
            let whole = id == gid;
            let listed = self.group(&gid).is_some_and(|g| whole || g.tabs.iter().any(|t| t.id == id || t.panes.iter().any(|p| p.id == id)));
            match super::pending_show(listed, std::time::Instant::now(), deadline) {
                super::PendingShow::Show if whole => self.select_group(gid, window, cx),
                super::PendingShow::Show => self.select(gid, id, window, cx),
                super::PendingShow::Wait => self.pending_pane = Some((gid, id, deadline)),
                super::PendingShow::Drop => {}
            }
        }
        self.note_shown_tab();
        let t = cx.global::<Theme>().clone();
        let chat = (self.current_view() == View::Chat)
            .then(|| self.current_group.as_ref().and_then(|g| self.chats.get(g)).cloned())
            .flatten();
        // A question the Chat has no card for: the menu on the pane's
        // terminal screen is read off it (the terminal is watched while the
        // agent asks) and offered in the Chat, in the composer's place. Only
        // a question with no menu to read shows the pane's terminal in the
        // Chat's place, until it is answered (the Chat keeps reading, and
        // comes back by itself), unless the user keeps the Chat.
        let asking = chat.as_ref().filter(|c| c.read(cx).needs_terminal()).map(|c| (c.read(cx).pane().to_string(), c.read(cx).agent_name()));
        // The screen is read while the agent asks, and while a model picker
        // ("/model" from the model chip) is expected or shown.
        let reading = chat.as_ref().filter(|c| c.read(cx).wants_screen_menu()).map(|c| c.read(cx).pane().to_string());
        if reading.is_some() {
            // Its screen is read even while it is not shown.
            self.ensure_terminal(cx);
        }
        let terminal = self.current_group.as_ref().and_then(|g| self.terminals.get(g)).cloned();
        let screen_term = reading.as_ref().and_then(|p| terminal.clone().filter(|t| t.read(cx).pane_id() == p));
        let watching = screen_term.as_ref().map(|t| t.entity_id());
        if watching != self.asking_watch {
            self.asking_sub = screen_term.as_ref().map(|t| cx.observe(t, |_, _, cx| cx.notify()));
            self.asking_watch = watching;
        }
        if let Some(c) = chat.as_ref() {
            // One read of the screen: its menu, and what the slash card
            // shows of it (a view, a live copy, a command's output). Read
            // and parsed again only once the terminal changed: this runs at
            // every draw of the workspace.
            match screen_term.as_ref() {
                Some(term) => {
                    let (id, changes) = (term.entity_id(), term.read(cx).screen_changes());
                    let same = self.screen_cache.as_ref().is_some_and(|k| k.terminal == id && k.changes == changes && k.palette == t.term);
                    if !same {
                        let read = term.read(cx).screen_read(&t.term);
                        let menu = termote_term::screen_choices(&read.text);
                        self.screen_cache = Some(crate::workspace::ScreenCache { terminal: id, changes, palette: t.term.clone(), read, menu });
                    }
                }
                None => self.screen_cache = None,
            }
            let cache = self.screen_cache.as_ref();
            c.update(cx, |c, cx| {
                c.set_screen_menu(cache.and_then(|k| k.menu.clone()), cx);
                c.slash_screen_read(cache.map(|k| &k.read), cx);
            });
        }
        let asking = asking.filter(|_| !chat.as_ref().is_some_and(|c| c.read(cx).screen_shown()));
        self.stay_chat.retain(|p| asking.as_ref().is_some_and(|(a, _)| a == p));
        let asking = asking.filter(|(p, _)| !self.stay_chat.contains(p) && terminal.is_some());
        // Not at once: right after an answer the agent's status still says
        // it asks, and between one card and the next there is a moment with
        // none; the terminal would flash up in the Chat's place.
        let at = std::time::Instant::now();
        match &asking {
            Some((p, _)) if self.asking_since.as_ref().is_some_and(|(s, _)| s == p) => {}
            Some((p, _)) => self.asking_since = Some((p.clone(), at)),
            None => self.asking_since = None,
        }
        let answered = chat.as_ref().and_then(|c| c.read(cx).answered_at());
        let asking = match crate::chat_view::terminal_takeover(asking.is_some(), self.asking_since.as_ref().map(|s| s.1), answered, at) {
            crate::chat_view::Takeover::Terminal => {
                self.asking_wake = None;
                asking
            }
            crate::chat_view::Takeover::Chat => {
                self.asking_wake = None;
                None
            }
            crate::chat_view::Takeover::Wait(d) => {
                // One timer per wait, kept while it is still to fire no
                // later than the wait's end (when it fires early, the rest
                // is waited by one more).
                let wake = at + d;
                if !self.asking_wake.as_ref().is_some_and(|(w, _)| *w > at && *w <= wake) {
                    let task = cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(d).await;
                        // A fired timer never stands in for the next one.
                        let _ = this.update(cx, |this, cx| {
                            this.asking_wake = None;
                            cx.notify();
                        });
                    });
                    self.asking_wake = Some((wake, task));
                }
                None
            }
        };
        let now = asking.as_ref().map(|(p, _)| p.clone());
        if now != self.asking_in_terminal {
            // Not away from a thread being written to.
            if now.is_some() && !self.thread_focused(window, cx) {
                self.focus_terminal(window, cx);
            }
            self.asking_in_terminal = now;
        }
        let chat = if asking.is_some() { None } else { chat };
        let dialog = self.dialog.clone();
        let menu = self.menu.clone();
        let loading = self.snapshot.is_none();
        let can_new = self.can_write();
        let scale = self.settings.ui_scale as f32 / 100.0;
        let files_max = self.files_maximized();
        let (thread_beside, thread_alone) = match self.thread_panel(window, cx) {
            Some(super::threads::ThreadPlace::Beside(p)) => (Some(p), None),
            Some(super::threads::ThreadPlace::Alone(p)) => (None, Some(p)),
            None => (None, None),
        };
        // A divider drag (the sidebar's, a side panel's) keeps every
        // terminal's grid until it ends, so the pane is resized once.
        let dragging = self.resizing || self.panel_drag.is_some();
        if dragging != self.terms_frozen {
            self.terms_frozen = dragging;
            for term in self.terminals.values() {
                term.update(cx, |t, cx| t.set_resize_frozen(dragging, cx));
            }
        }
        div()
            .key_context("Workspace")
            .on_mouse_move(cx.listener(move |this, ev: &gpui::MouseMoveEvent, window, cx| {
                // A side panel's drag (side_panel.rs): nothing without one.
                if this.panel_drag_move(f32::from(ev.position.x), ev.pressed_button == Some(MouseButton::Left), window, cx) {
                    return;
                }
                if this.resizing {
                    if ev.pressed_button != Some(MouseButton::Left) {
                        this.resizing = false;
                        cx.emit(super::WorkspaceEvent::SettingsChanged(this.settings.clone()));
                    } else {
                        this.settings.sidebar_width = (f32::from(ev.position.x) / scale).clamp(208.0, 560.0);
                    }
                    cx.notify();
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| {
                this.panel_drag_end(cx);
                if this.resizing {
                    this.resizing = false;
                    cx.emit(super::WorkspaceEvent::SettingsChanged(this.settings.clone()));
                    cx.notify();
                }
            }))
            .track_focus(&self.focus)
            .size_full()
            .relative()
            .flex()
            .bg(t.bg)
            .text_color(t.text)
            .on_action(cx.listener(Self::on_new_tab))
            .on_action(cx.listener(Self::on_close_tab))
            .on_action(cx.listener(Self::on_next_tab))
            .on_action(cx.listener(Self::on_prev_tab))
            .on_action(cx.listener(Self::on_split_right))
            .on_action(cx.listener(Self::on_split_down))
            .on_action(cx.listener(Self::on_zoom))
            .on_action(cx.listener(Self::on_close_pane))
            .on_action(cx.listener(Self::on_toggle_sidebar))
            .on_action(cx.listener(Self::on_settings))
            .on_action(cx.listener(Self::on_font_bigger))
            .on_action(cx.listener(Self::on_font_smaller))
            .on_action(cx.listener(Self::on_font_reset))
            .on_action(cx.listener(Self::on_refresh))
            .on_action(cx.listener(Self::on_reconnect))
            .on_action(cx.listener(Self::on_escape))
            .on_action(cx.listener(Self::on_copy_pane_link))
            .when(self.settings.sidebar, |d| d.child(self.sidebar(cx)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    // Files maximized takes the views' room.
                    .when(files_max, |d| d.hidden())
                    .child(self.header(cx))
                    .children(self.pane_strip(cx))
                    .child(div().flex_1().min_h_0().w_full().bg(t.term_bg).map(|d| match (chat, terminal) {
                        _ if thread_alone.is_some() => d.bg(t.chat_bg).children(thread_alone),
                        (Some(chat), _) => d.bg(t.chat_bg).child(chat),
                        (None, Some(term)) => match asking.clone() {
                            Some((pane, agent)) => d.flex().flex_col().child(
                                div()
                                    .flex()
                                    .flex_none()
                                    .items_center()
                                    .gap(u(8.))
                                    .px(u(12.))
                                    .py(u(6.))
                                    .bg(t.raised)
                                    .border_b_1()
                                    .border_color(t.danger.opacity(0.5))
                                    .text_size(u(13.))
                                    .text_color(t.text)
                                    .child(icon("circle-alert", 16., t.danger))
                                    .child(div().flex_1().child(format!(
                                        "{agent} is asking in the terminal: answer it here (↑/↓, Enter). Chat comes back once it is answered."
                                    )))
                                    .child(button("stay-chat", "Show Chat", Kind::Plain, cx).on_click(cx.listener(move |this, _, _, cx| {
                                        this.stay_chat.insert(pane.clone());
                                        cx.notify();
                                    }))),
                            )
                            .child(div().flex_1().min_h_0().child(term.clone())),
                            None => d.child(term),
                        },
                        (None, None) => d.flex().flex_col().gap(u(12.)).items_center().justify_center().text_color(t.muted).text_size(u(14.)).child(
                            if loading { "Loading…" } else { "No workspace yet." },
                        )
                        .when(!loading && can_new, |d| {
                            d.child(button("first-group", "New workspace", Kind::Primary, cx).on_click(
                                cx.listener(|this, _, w, cx| this.open_dialog(Dialog::NewGroup, w, cx)),
                            ))
                        }),
                    })),
            )
            .children(thread_beside)
            .children(self.git_panel_view(window, cx))
            .children(self.files_panel_view(window, cx))
            .child(self.rail(cx))
            .children(self.notice.clone().map(|n| {
                div()
                    .id("notice")
                    .absolute()
                    .bottom(u(if self.error.is_some() { 64. } else { 16. }))
                    .right(u(56.))
                    .max_w(u(480.))
                    .px(u(12.))
                    .py(u(8.))
                    .rounded(u(10.))
                    .border_1()
                    .border_color(t.border)
                    .bg(t.raised)
                    .shadow_lg()
                    .text_size(u(13.))
                    .text_color(t.text)
                    .child(n)
            }))
            .children(self.error.clone().map(|e| {
                div()
                    .id("error")
                    .absolute()
                    .bottom(u(16.))
                    .right(u(56.))
                    .max_w(u(480.))
                    .px(u(12.))
                    .py(u(8.))
                    .rounded(u(10.))
                    .border_1()
                    .border_color(t.danger.opacity(0.6))
                    .bg(t.raised)
                    .shadow_lg()
                    .text_size(u(13.))
                    .text_color(t.danger)
                    .cursor_pointer()
                    .child(e)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.error = None;
                        cx.notify();
                    }))
            }))
            .children(menu.map(|m| self.menu_view(&m, window, cx)))
            .children(dialog.map(|d| self.dialog_view(&d, cx)))
    }
}

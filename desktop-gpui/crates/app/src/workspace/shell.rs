//! The signed-in window's shell, drawn as the PWA's desktop layout draws it
//! (App.tsx): the sidebar (workspaces, agents, plan limits), the header (tabs
//! and chips), the pane strip, the terminal and the right-hand rail.

use super::{Dialog, Menu, MenuItem, View, Workspace, tab_groups};
use crate::actions::*;
use crate::theme::{RADIUS_CONTROL, Theme};
use crate::ui::{Kind, agent_logo, ago, avatar, button, icon, icon_btn, parse_time, status_badge_id, status_rank, u};
use crate::terminal_view::TerminalView;
use gpui::{
    AnyElement, Context, Entity, FontWeight, Hsla, MouseButton, MouseDownEvent, Pixels, Point, Window, div, prelude::*, px, relative, svg,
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
        self.menu = Some(Menu { pos, items });
        cx.notify();
    }

    fn group_menu(&self, g: &Group) -> Vec<(&'static str, MenuItem)> {
        let caps = self.snapshot.as_ref().map(|s| s.caps.clone()).unwrap_or_default();
        let mut items = Vec::new();
        if self.can_write() {
            items.push(("New tab", MenuItem::NewTab(g.id.clone())));
            if caps.groups {
                items.push(("Rename", MenuItem::RenameGroup(g.id.clone())));
                items.push(("Close workspace", MenuItem::CloseGroup(g.id.clone(), g.name.clone())));
            }
        }
        items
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
        items
    }

    fn app_menu(&self) -> Vec<(&'static str, MenuItem)> {
        vec![
            ("Settings", MenuItem::Settings),
            ("Devices", MenuItem::Devices),
            ("Reconnect terminal", MenuItem::Reconnect),
            ("Refresh", MenuItem::Refresh),
            ("Sign out", MenuItem::SignOut),
        ]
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
            .bg(t.surface)
            .border_r_1()
            .border_color(t.border)
            .child(
                div()
                    .h(u(48.))
                    .pl(u(12.))
                    .pr(u(6.))
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(u(8.))
                            .child(svg().path("icons/termote.svg").size(u(24.)).text_color(t.text))
                            .child(div().text_size(u(15.)).font_weight(FontWeight::SEMIBOLD).text_color(t.text).child("Termote")),
                    )
                    .child(
                        icon_btn("collapse", "panel-left-close", 40., 18., cx)
                            .on_click(cx.listener(|this, _, w, cx| this.on_toggle_sidebar(&ToggleSidebar, w, cx))),
                    ),
            )
            .when(can_new, |d| {
                d.child(
                    div().px(u(12.)).pb(u(8.)).flex_none().child(
                        div()
                            .id("new-group")
                            .w_full()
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
                            .child("New workspace")
                            .on_click(cx.listener(|this, _, w, cx| this.open_dialog(Dialog::NewGroup, w, cx))),
                    ),
                )
            })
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
                        .children(status.map(|s| status_badge_id("tab-status", &s, 12., &t))),
                )
                .on_click(cx.listener({
                    let gid = gid.clone();
                    move |this, _, w, cx| this.select_group(gid.clone(), w, cx)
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
        // Every agent: (status, group id, group name, tab name, pane id, since)
        let mut agents: Vec<(String, String, String, String, String, i64)> = Vec::new();
        for g in self.snapshot.iter().flat_map(|s| &s.groups) {
            for tab in &g.tabs {
                for p in &tab.panes {
                    if let Some(a) = &p.agent {
                        let since = parse_time(&a.since).unwrap_or(now);
                        let gname = if g.name.is_empty() { g.id.clone() } else { g.name.clone() };
                        agents.push((a.status.clone(), g.id.clone(), gname, tab_name(tab), p.id.clone(), since));
                    }
                }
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
                        .child(div().flex().flex_col().gap(px(1.)).children(rows.into_iter().map(|(st, gid, gname, tname, pid, since)| {
                            let selected = current_pane.as_deref() == Some(pid.as_str());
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
                                .child(status_badge_id("agent-status", &st, 12., &t))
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
                                .on_click(cx.listener(move |this, _, w, cx| this.select(gid.clone(), pid.clone(), w, cx)))
                        })))
                        .into_any_element(),
                );
            }
        }
        div()
            .flex()
            .flex_col()
            .flex_none()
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
        for entry in self.strip_for(&gid, &tabs) {
            let (i, tab_group) = match entry {
                tab_groups::Item::Group { name, members, collapsed } => {
                    let list: Vec<&Tab> = members.iter().map(|&m| &tabs[m]).collect();
                    items.push(self.group_chip(&gid, &name, &list, collapsed, cx));
                    prev = None;
                    continue;
                }
                tab_groups::Item::Tab { index, group } => (index, group),
            };
            let tab = &tabs[i];
            let active = Some(i) == active_i;
            // A divider between two tabs that are not the active one.
            if !active && prev.is_some_and(|p| Some(p) != active_i) {
                items.push(div().w(px(1.)).h(u(16.)).mb(u(10.)).flex_none().bg(t.subtle).opacity(0.4).into_any_element());
            }
            prev = Some(i);
            let agent = tab_agent(tab);
            let status = tab_status(tab);
            let (gid, tab_id, tab2) = (gid.clone(), tab.id.clone(), tab.clone());
            let mut menu: Vec<(SharedString, MenuItem)> = self.tab_menu(tab).into_iter().map(|(l, m)| (SharedString::from(l), m)).collect();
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
                .children(status.map(|s| status_badge_id("group-status", &s, 12., &t)))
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
                        this.select(gid.clone(), tab_id.clone(), w, cx);
                    }
                }))
                .when(!menu.is_empty(), |d| {
                    d.on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, ev: &MouseDownEvent, _, cx| this.open_menu_items(ev.position, menu.clone(), cx)),
                    )
                });
            items.push(el.into_any_element());
        }
        div()
            .relative()
            .flex()
            .flex_none()
            .items_end()
            .min_h(u(44.))
            .px(u(8.))
            .gap(u(8.))
            .bg(t.surface)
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
            .child(
                div()
                    .id("tabs")
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_end()
                    .gap(u(4.))
                    .overflow_x_scroll()
                    .children(items)
                    .when(can_write && group.is_some(), |d| {
                        d.child(
                            div().mb(u(2.)).flex_none().child(
                                icon_btn("new-tab", "plus", 32., 16., cx).on_click(cx.listener(|this, _, w, cx| this.on_new_tab(&NewTab, w, cx))),
                            ),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(u(4.))
                    .mb(u(2.))
                    .children(self.host_chip(&t).filter(|_| self.settings.show_host_chip))
                    .children(self.usage_chip(&t))
                    .child(self.connection(&t, cx))
                    .child(icon_btn("app-menu", "ellipsis", 40., 20., cx).on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                            let items = this.app_menu();
                            this.open_menu(ev.position, items, cx)
                        }),
                    )),
            )
    }

    /// A chip as the header frames it: border, surface, an inner row.
    fn chip(t: &Theme, tone: Option<Hsla>, child: impl IntoElement) -> gpui::Div {
        div()
            .p(u(2.))
            .rounded(u(RADIUS_CONTROL))
            .border_1()
            .border_color(tone.map(|c| c.opacity(0.6)).unwrap_or(t.border))
            .bg(t.surface)
            .child(
                div()
                    .h(u(28.))
                    .px(u(8.))
                    .flex()
                    .items_center()
                    .gap(u(4.))
                    .text_size(u(12.))
                    .text_color(tone.unwrap_or(t.muted))
                    .child(child),
            )
    }

    /// The host's load: the larger of CPU and memory (host-chip.tsx).
    fn host_chip(&self, t: &Theme) -> Option<impl IntoElement> {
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
    fn usage_chip(&self, t: &Theme) -> Option<impl IntoElement> {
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
        Some(Self::chip(t, level(used, 70., 90., t), parts.join(" · ")))
    }

    fn connection(&self, t: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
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
            .h(u(32.))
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
                        .children(p.agent.as_ref().map(|a| status_badge_id("pane-status", &a.status, 12., &t)))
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
                        .on_click(cx.listener(move |this, _, w, cx| this.select(gid.clone(), pid.clone(), w, cx)))
                })),
        )
    }

    /// The right-hand rail (toolbar-rail.tsx): the views, then the pane's
    /// actions. Only the terminal view is drawn here; the others are the
    /// PWA's (Chat, Files, Changes, Tasks), shown dimmed.
    fn rail(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.global::<Theme>().clone();
        let view = self.current_view();
        let chat_offered = self.current_pane().is_some_and(|p| self.chat_offered(&p));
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
            .bg(t.surface)
            .border_l_1()
            .border_color(t.border)
            .child(
                div()
                    .p(u(2.))
                    .rounded(u(RADIUS_CONTROL))
                    .border_1()
                    .border_color(t.border)
                    .bg(t.surface)
                    .flex()
                    .flex_col()
                    .gap(u(2.))
                    .child(
                        rail_btn("v-term", "square-terminal", view == View::Terminal, true)
                            .on_click(cx.listener(|this, _, w, cx| this.set_view(View::Terminal, w, cx))),
                    )
                    .child(
                        rail_btn("v-chat", "messages-square", view == View::Chat, chat_offered)
                            .when(chat_offered, |d| d.on_click(cx.listener(|this, _, w, cx| this.set_view(View::Chat, w, cx)))),
                    )
                    .child(rail_btn("v-files", "folder-tree", false, false))
                    .child(rail_btn("v-changes", "git-compare", false, false))
                    .child(rail_btn("v-tasks", "list-checks", false, false)),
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
            .child(icon_btn("settings", "settings", 32., 16., cx).on_click(cx.listener(|this, _, w, cx| this.on_settings(&OpenSettings, w, cx))))
    }

    fn menu_view(&self, menu: &Menu, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = cx.global::<Theme>().clone();
        let w = 200.0 * self.settings.ui_scale as f32 / 100.0;
        let h = (menu.items.len() as f32 * 30.0 + 8.0) * self.settings.ui_scale as f32 / 100.0;
        let size = window.viewport_size();
        let x = menu.pos.x.min(size.width - px(w + 4.));
        let y = if menu.pos.y + px(h) > size.height { menu.pos.y - px(h) } else { menu.pos.y };
        div()
            .id("menu-backdrop")
            .absolute()
            .inset_0()
            // While a menu is open, nothing under it scrolls or reacts.
            .occlude()
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                this.menu = None;
                cx.notify();
            }))
            .on_mouse_down(MouseButton::Right, cx.listener(|this, _, _, cx| {
                this.menu = None;
                cx.notify();
            }))
            .child(
                div()
                    .id("menu")
                    .absolute()
                    .left(x)
                    .top(y)
                    .w(u(200.))
                    .p(u(4.))
                    .flex()
                    .flex_col()
                    .rounded(u(10.))
                    .border_1()
                    .border_color(t.border)
                    .bg(t.raised)
                    .shadow_lg()
                    .text_size(u(13.))
                    .text_color(t.text)
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .children(menu.items.iter().enumerate().map(|(i, (label, item))| {
                        let item = item.clone();
                        let danger = label.starts_with("Close") || label.as_ref() == "Sign out";
                        div()
                            .id(("menu-item", i))
                            .h(u(30.))
                            .px(u(8.))
                            .flex()
                            .items_center()
                            .rounded(u(RADIUS_CONTROL - 2.))
                            .cursor_pointer()
                            .when(danger, |d| d.text_color(t.danger))
                            .hover(|s| s.bg(t.accent_soft))
                            .child(div().truncate().child(label.clone()))
                            .on_click(cx.listener(move |this, _, w, cx| this.run_menu(item.clone(), w, cx)))
                    })),
            )
    }
}

use gpui::SharedString;

impl Workspace {
    /// The menu on the terminal's screen, as buttons a click picks (the
    /// keys it would take are sent), floating over the terminal's top right.
    fn menu_panel(&self, term: &Entity<TerminalView>, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = cx.global::<Theme>().clone();
        let c = term.read(cx).choices()?;
        let rows = c.options.iter().enumerate().map(|(i, label)| {
            let on = c.selected == Some(i);
            let term = term.clone();
            div()
                .id(("menu-opt", i))
                .flex()
                .items_start()
                .gap(u(10.))
                .px(u(10.))
                .py(u(7.))
                .rounded(u(7.))
                .border_1()
                .text_size(u(13.))
                .map(|d| if on { d.border_color(t.accent.opacity(0.5)).bg(t.accent_soft) } else { d.border_color(t.border_strong).hover(|s| s.bg(t.surface)) })
                .cursor_pointer()
                .child(
                    div()
                        .size(u(22.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(u(6.))
                        .border_1()
                        .border_color(if on { t.accent } else { t.border_strong })
                        .text_size(u(12.))
                        .text_color(if on { t.accent_text_sel } else { t.muted })
                        .child((i + 1).to_string()),
                )
                .child(div().flex_1().min_w_0().child(crate::chat_view::visible_unsafe(label)))
                .on_click(cx.listener(move |this, _, window, cx| {
                    term.update(cx, |t, cx| t.choose(i, cx));
                    this.focus_terminal(window, cx);
                }))
        });
        let cancel_term = term.clone();
        Some(
            div()
                .id("menu-panel")
                .occlude()
                .absolute()
                .top(u(12.))
                .right(u(16.))
                .w(u(360.))
                .max_h(relative(0.9))
                .overflow_y_scroll()
                .p(u(12.))
                .flex()
                .flex_col()
                .gap(u(6.))
                .rounded(u(10.))
                .border_1()
                .border_color(t.accent.opacity(0.6))
                .bg(t.raised)
                .shadow_lg()
                .text_color(t.text)
                .child(div().text_size(u(12.)).text_color(t.muted).child("Click an option (or use ↑/↓ and Enter in the terminal)"))
                .when(!c.title.is_empty(), |d| d.child(div().text_size(u(14.)).font_weight(gpui::FontWeight::MEDIUM).child(crate::chat_view::visible_unsafe(&c.title))))
                .children(rows)
                .child(
                    div().flex().child(div().flex_1()).child(button("menu-cancel", "Cancel (Esc)", Kind::Ghost, cx).on_click(cx.listener(move |this, _, window, cx| {
                        cancel_term.update(cx, |t, cx| t.cancel_menu(cx));
                        this.focus_terminal(window, cx);
                    }))),
                )
                .into_any_element(),
        )
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The tab beside one Ctrl+W closed, if it is still there.
        if let Some((gid, id)) = self.pending_select.take() {
            if self.group(&gid).is_some_and(|g| g.tabs.iter().any(|t| t.id == id)) {
                self.select(gid, id, window, cx);
            }
        }
        // A job's pane, picked in the Chat's orchestrator list: its session,
        // tab and pane (select takes a pane id), shown in its last view.
        if let Some((gid, pane)) = self.pending_pane.take() {
            if self.group(&gid).is_some_and(|g| g.tabs.iter().any(|t| t.panes.iter().any(|p| p.id == pane))) {
                self.select(gid, pane, window, cx);
            }
        }
        self.note_shown_tab();
        let t = cx.global::<Theme>().clone();
        let terminal = self.current_group.as_ref().and_then(|g| self.terminals.get(g)).cloned();
        let chat = (self.current_view() == View::Chat)
            .then(|| self.current_group.as_ref().and_then(|g| self.chats.get(g)).cloned())
            .flatten();
        // A question the Chat cannot show: the pane's terminal takes the
        // Chat's place until it is answered (the Chat keeps reading, and
        // comes back by itself), unless the user keeps the Chat.
        let asking = chat.as_ref().filter(|c| c.read(cx).needs_terminal()).map(|c| (c.read(cx).pane().to_string(), c.read(cx).agent_name()));
        self.stay_chat.retain(|p| asking.as_ref().is_some_and(|(a, _)| a == p));
        let asking = asking.filter(|(p, _)| !self.stay_chat.contains(p) && self.current_group.as_ref().is_some_and(|g| self.terminals.contains_key(g)));
        let now = asking.as_ref().map(|(p, _)| p.clone());
        if now != self.asking_in_terminal {
            self.asking_sub = None;
            if now.is_some() {
                self.focus_terminal(window, cx);
                if let Some(term) = self.current_group.as_ref().and_then(|g| self.terminals.get(g)).cloned() {
                    self.asking_sub = Some(cx.observe(&term, |_, _, cx| cx.notify()));
                }
            }
            self.asking_in_terminal = now;
        }
        let chat = if asking.is_some() { None } else { chat };
        let dialog = self.dialog.clone();
        let menu = self.menu.clone();
        let loading = self.snapshot.is_none();
        let can_new = self.can_write();
        let pane_title = self.current_tab().and_then(|t| t.active_pane()).map(|p| p.title.clone());
        let title = match self
            .current_group
            .as_ref()
            .and_then(|g| self.titles.get(g).cloned())
            .or(pane_title)
            .filter(|t| !t.trim().is_empty())
        {
            Some(t) => format!("{t} — Termote ({})", self.client.target.label()),
            None => format!("Termote ({})", self.client.target.label()),
        };
        window.set_window_title(&title);
        let scale = self.settings.ui_scale as f32 / 100.0;
        div()
            .key_context("Workspace")
            .on_mouse_move(cx.listener(move |this, ev: &gpui::MouseMoveEvent, _, cx| {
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
            .on_action(cx.listener(Self::on_ctrl_w))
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
            .when(self.settings.sidebar, |d| d.child(self.sidebar(cx)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(self.header(cx))
                    .children(self.pane_strip(cx))
                    .child(div().flex_1().min_h_0().w_full().bg(t.term_bg).map(|d| match (chat, terminal) {
                        (Some(chat), _) => d.bg(t.bg).child(chat),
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
                            .child(div().flex_1().min_h_0().relative().child(term.clone()).children(self.menu_panel(&term, cx))),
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
            .child(self.rail(cx))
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

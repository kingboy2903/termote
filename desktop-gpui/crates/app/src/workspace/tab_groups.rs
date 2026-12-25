//! Tab groups, as the PWA has them (pwa/src/utils/tab-group.ts,
//! components/session-tabs.tsx, components/tab-group-row.tsx): a tab named
//! "review/PR 1" is the tab "PR 1" of the group "review". The group lives in
//! the tab's name on the server, so every device shows the same groups;
//! moving a tab into a group or out of it is a rename. Which groups are
//! folded is this app's own (the PWA keeps it per browser).
//!
//! In the header a group is a coloured chip before its tabs (inline), or the
//! groups are a row above the tab bar, which then shows the picked group's
//! tabs (row). A click on a chip folds or unfolds it; folded, it counts its
//! tabs and shows their heaviest agent status, and only the active tab of it
//! stays in the bar.

use super::*;
use crate::ui::{status_badge, u};
use gpui::{AnyElement, MouseButton, MouseDownEvent, SharedString, div, prelude::*};
use std::cmp::Ordering;

/// What separates a tab's group from its label.
pub const SEPARATOR: char = '/';
/// A name starting like a path is no group ("~/notes", "../x").
const PATH_STARTS: [&str; 3] = ["~", ".", ".."];

/// A tab's name as its group and its label (splitTabGroup).
pub fn split(name: &str) -> (Option<&str>, &str) {
    let Some(at) = name.find(SEPARATOR) else { return (None, name) };
    let group = name[..at].trim();
    let label = name[at + SEPARATOR.len_utf8()..].trim();
    if group.is_empty() || label.is_empty() || PATH_STARTS.contains(&group) {
        return (None, name);
    }
    (Some(group), label)
}

/// A group's name and a label as a tab's name (joinTabGroup).
pub fn join(group: Option<&str>, label: &str) -> String {
    match group {
        Some(g) => format!("{g}{SEPARATOR}{label}"),
        None => label.to_string(),
    }
}

/// A tab renamed to `name` stays in its group unless the name gives its
/// own (tabGroupNewName).
pub fn renamed(current: &str, name: &str) -> String {
    if split(name).0.is_some() {
        return name.to_string();
    }
    join(split(current).0, name)
}

/// A name a group may take (validGroupName).
/// The new names of the tabs of group `from` renamed to `to` (the PWA's
/// renameAll): "from/label" becomes "to/label", other tabs are left out. A
/// group that takes an existing group's name joins it.
pub fn group_renames(names: &[String], from: &str, to: &str) -> Vec<(usize, String)> {
    if from == to {
        return Vec::new();
    }
    names
        .iter()
        .enumerate()
        .filter_map(|(i, n)| match split(n) {
            (Some(g), label) if g == from => Some((i, join(Some(to), label))),
            _ => None,
        })
        .collect()
}

pub fn valid_group_name(name: &str) -> bool {
    !name.is_empty() && !name.contains(SEPARATOR) && !PATH_STARTS.contains(&name)
}

/// Names compared as people read them: "PR 2" before "PR 10", case
/// ignored (Intl.Collator numeric, sensitivity base).
pub fn natural(a: &str, b: &str) -> Ordering {
    fn chunks(s: &str) -> Vec<(bool, String)> {
        let mut out: Vec<(bool, String)> = Vec::new();
        for c in s.chars() {
            let digit = c.is_ascii_digit();
            match out.last_mut() {
                Some((d, text)) if *d == digit => text.push(c),
                _ => out.push((digit, c.to_string())),
            }
        }
        out
    }
    let (x, y) = (chunks(a), chunks(b));
    for (p, q) in x.iter().zip(&y) {
        let o = match (p.0, q.0) {
            (true, true) => {
                let (p1, q1) = (p.1.trim_start_matches('0'), q.1.trim_start_matches('0'));
                p1.len().cmp(&q1.len()).then_with(|| p1.cmp(q1))
            }
            _ => p.1.to_lowercase().cmp(&q.1.to_lowercase()),
        };
        if o != Ordering::Equal {
            return o;
        }
    }
    x.len().cmp(&y.len())
}

/// One thing in the tab bar.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    /// A group's chip: its name, its tabs (indices into the tab list) and
    /// whether it is folded.
    Group { name: String, members: Vec<usize>, collapsed: bool },
    /// A tab, and the group it is in.
    Tab { index: usize, group: Option<String> },
}

/// The order the header shows tabs in, as indices into names. Sorted, the
/// rule is: (1) the tabs in no group and the groups together, by name (a
/// group by its group name), natural order, case ignored; (2) a group's
/// tabs by their label; (3) equal names keep the server's order. A group's
/// tabs always stay together. grouped false: every tab by its whole name.
/// Not sorted: the server's order.
pub fn order(names: &[String], grouped: bool, sorted: bool) -> Vec<usize> {
    let all: Vec<usize> = (0..names.len()).collect();
    if !sorted {
        return all;
    }
    let group_of = |i: usize| if grouped { split(&names[i]).0 } else { None };
    // The top level: a tab in no group, or a group (by its first tab).
    let mut top: Vec<(String, Vec<usize>)> = Vec::new();
    for &i in &all {
        match group_of(i) {
            Some(g) => match top.iter_mut().find(|(name, l)| name == g && group_of(l[0]).is_some()) {
                Some((_, l)) => l.push(i),
                None => top.push((g.to_string(), vec![i])),
            },
            None => top.push((names[i].clone(), vec![i])),
        }
    }
    // sort_by is stable: equal names keep the server's order.
    top.sort_by(|a, b| natural(&a.0, &b.0));
    let mut out = Vec::with_capacity(names.len());
    for (_, mut list) in top {
        if list.len() > 1 {
            list.sort_by(|&a, &b| natural(split(&names[a]).1, split(&names[b]).1));
        }
        out.extend(list);
    }
    out
}

/// The tab bar's items (stripItems): in `order`, each group's chip where
/// its first tab is, then its tabs (folded, only the active one), the tabs
/// in no group where they are.
pub fn strip(names: &[String], collapsed: impl Fn(&str) -> bool, active: Option<usize>, sorted: bool) -> Vec<Item> {
    let ord = order(names, true, sorted);
    let mut members: Vec<(String, Vec<usize>)> = Vec::new();
    for &i in &ord {
        if let Some(g) = split(&names[i]).0 {
            match members.iter_mut().find(|(name, _)| name == g) {
                Some((_, list)) => list.push(i),
                None => members.push((g.to_string(), vec![i])),
            }
        }
    }
    let mut out = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for i in ord {
        let n = &names[i];
        let Some(g) = split(n).0 else {
            out.push(Item::Tab { index: i, group: None });
            continue;
        };
        if !seen.insert(g.to_string()) {
            continue;
        }
        let list = members.iter().find(|(name, _)| name == g).map(|(_, l)| l.clone()).unwrap_or_default();
        let folded = collapsed(g);
        out.push(Item::Group { name: g.to_string(), members: list.clone(), collapsed: folded });
        for m in list {
            if !folded || Some(m) == active {
                out.push(Item::Tab { index: m, group: Some(g.to_string()) });
            }
        }
    }
    out
}

/// Every tab in the order the header shows them, folded groups' tabs too,
/// each with its group (None: in no group), a group's tabs together where
/// its first one comes: what closing a tab picks its successor from.
pub fn full_order(names: &[String], grouped: bool, sorted: bool) -> Vec<(Option<String>, usize)> {
    let ord = order(names, grouped, sorted);
    let group_of = |i: usize| if grouped { split(&names[i]).0.map(str::to_string) } else { None };
    let mut out: Vec<(Option<String>, usize)> = Vec::with_capacity(ord.len());
    let mut seen: HashSet<String> = HashSet::new();
    for &i in &ord {
        match group_of(i) {
            None => out.push((None, i)),
            Some(g) => {
                if seen.insert(g.clone()) {
                    out.extend(ord.iter().filter(|&&j| group_of(j).as_deref() == Some(&g)).map(|&j| (Some(g.clone()), j)));
                }
            }
        }
    }
    out
}

/// The tab to show once `closed` is closed, from the header's order (each
/// tab with its group): the next tab of its own group (`previous`: the one
/// before), else the one on the other side; the only one of its group:
/// the first tab of the next group (`previous`: the previous group), else
/// of the group on the other side. Tabs in no group that sit together are
/// a group of their own. None: it was the only tab, or is not in `order`.
pub fn tab_after_close<T: Clone + PartialEq>(order: &[(Option<String>, T)], closed: &T, previous: bool) -> Option<T> {
    let i = order.iter().position(|(_, t)| t == closed)?;
    let group = &order[i].0;
    // The run of `order` that is this tab's group.
    let mut start = i;
    while start > 0 && &order[start - 1].0 == group {
        start -= 1;
    }
    let mut end = i + 1;
    while end < order.len() && &order[end].0 == group {
        end += 1;
    }
    let after = (i + 1 < end).then(|| order[i + 1].1.clone());
    let before = (i > start).then(|| order[i - 1].1.clone());
    let (first, second) = if previous { (before, after) } else { (after, before) };
    if let Some(t) = first.or(second) {
        return Some(t);
    }
    // The first tab of the run after this group, or of the run before it.
    let next = order.get(end).map(|(_, t)| t.clone());
    let prev = start.checked_sub(1).map(|p| {
        let g = &order[p].0;
        let mut s = p;
        while s > 0 && &order[s - 1].0 == g {
            s -= 1;
        }
        order[s].1.clone()
    });
    let (first, second) = if previous { (prev, next) } else { (next, prev) };
    first.or(second)
}

/// The row layout's groups (tabGroupRows), in the order their first tab
/// comes in `order`, each with its tabs in that order, the tabs in no group
/// as the group None; none at all while no tab is in a group.
pub fn rows(names: &[String], sorted: bool) -> Vec<(Option<String>, Vec<usize>)> {
    if !names.iter().any(|n| split(n).0.is_some()) {
        return Vec::new();
    }
    let mut out: Vec<(Option<String>, Vec<usize>)> = Vec::new();
    for i in order(names, true, sorted) {
        let g = split(&names[i]).0.map(str::to_string);
        match out.iter_mut().find(|(name, _)| *name == g) {
            Some((_, list)) => list.push(i),
            None => out.push((g, vec![i])),
        }
    }
    out
}

/// The header's order kept between snapshots: each tab's id with the group
/// it had then. `keep_order` brings it up to date with the tabs now (id,
/// group, in the server's order): a tab gone leaves without moving the
/// others; a tab that stays in its group stays where it is; a tab moved
/// into a group that has other tabs goes to that group's end (a group
/// renamed to an existing group's name: its tabs at that group's end),
/// while a whole group renamed, or a tab whose new group has no other tab,
/// keeps its place; a new tab goes to the end of its group, else (a new
/// group, or no group) to the end of the line, several new ones in the
/// server's order.
pub fn keep_order(prev: &[(String, Option<String>)], now: &[(String, Option<String>)]) -> Vec<(String, Option<String>)> {
    let cur: HashMap<&str, &Option<String>> = now.iter().map(|(id, g)| (id.as_str(), g)).collect();
    // (id, group now, whether it had that group before)
    let mut list: Vec<(String, Option<String>, bool)> = prev
        .iter()
        .filter_map(|(id, was)| cur.get(id.as_str()).map(|g| (id.clone(), (*g).clone(), *g == was)))
        .collect();
    // Each group's tabs together: where its tabs that stayed are (all of
    // them when none stayed), those moved in after them.
    let mut groups: Vec<String> = Vec::new();
    for (_, g, _) in &list {
        if let Some(g) = g {
            if !groups.contains(g) {
                groups.push(g.clone());
            }
        }
    }
    for g in groups {
        let at: Vec<usize> = list.iter().enumerate().filter(|(_, (_, h, _))| h.as_ref() == Some(&g)).map(|(i, _)| i).collect();
        let any_stayed = at.iter().any(|&i| list[i].2);
        let anchor: Vec<usize> = at.iter().copied().filter(|&i| !any_stayed || list[i].2).collect();
        let moved: Vec<usize> = at.iter().copied().filter(|i| !anchor.contains(i)).collect();
        let together = at.windows(2).all(|w| w[1] == w[0] + 1);
        let in_order = anchor.iter().chain(moved.iter()).copied().eq(at.iter().copied());
        if together && in_order {
            continue;
        }
        let first = anchor[0];
        let block: Vec<(String, Option<String>, bool)> = anchor.iter().chain(moved.iter()).map(|&i| list[i].clone()).collect();
        // Where the block goes: the anchor's first place, counted without
        // the group's tabs before it.
        let pos = first - at.iter().filter(|&&i| i < first).count();
        list = list.into_iter().enumerate().filter(|(i, _)| !at.contains(i)).map(|(_, e)| e).collect();
        list.splice(pos..pos, block);
    }
    let mut out: Vec<(String, Option<String>)> = list.into_iter().map(|(id, g, _)| (id, g)).collect();
    let known: HashSet<&str> = prev.iter().map(|(id, _)| id.as_str()).collect();
    for (id, g) in now.iter().filter(|(id, _)| !known.contains(id.as_str())) {
        let end = g.as_ref().and_then(|g| out.iter().rposition(|(_, h)| h.as_ref() == Some(g)));
        match end {
            Some(i) => out.insert(i + 1, (id.clone(), g.clone())),
            None => out.push((id.clone(), g.clone())),
        }
    }
    out
}

/// A tab group's action, from a menu.
#[derive(Clone)]
pub(super) enum GroupAction {
    /// A new tab in the group (workspace id, group).
    NewTab(String, String),
    Rename(String, String),
    Fold(String, String),
    Ungroup(String, String),
    /// A tab into a group, or out of its own (None).
    MoveTo(Tab, Option<String>),
    /// A new group for a tab, named in a dialog.
    NewGroupFor(Tab),
}

/// The name a dialog asks for.
#[derive(Clone)]
pub(super) enum GroupAsk {
    NewGroupFor(Tab),
    Rename(String, String),
}

impl Workspace {
    fn fold_key(gid: &str, group: &str) -> String {
        format!("{gid}\n{group}")
    }

    pub(super) fn is_folded(&self, gid: &str, group: &str) -> bool {
        self.settings.tab_groups_collapsed.contains(&Self::fold_key(gid, group))
    }

    fn set_folded(&mut self, gid: &str, group: &str, fold: bool, cx: &mut Context<Self>) {
        let key = Self::fold_key(gid, group);
        self.settings.tab_groups_collapsed.retain(|k| *k != key);
        if fold {
            self.settings.tab_groups_collapsed.push(key);
        }
        cx.emit(WorkspaceEvent::SettingsChanged(self.settings.clone()));
        cx.notify();
    }

    /// The name a tab shows: its label when tabs are grouped.
    pub(super) fn tab_label(&self, tab: &Tab) -> String {
        let name = if tab.name.is_empty() { format!("Tab {}", tab.id) } else { tab.name.clone() };
        if self.settings.tab_groups { split(&name).1.to_string() } else { name }
    }

    /// The group of the active tab of a workspace, when tabs are grouped.
    pub(super) fn active_tab_group(&self) -> Option<String> {
        if !self.settings.tab_groups {
            return None;
        }
        self.current_tab().and_then(|t| split(&t.name).0.map(str::to_string))
    }

    /// Brings every session's kept tab order up to date with the snapshot
    /// (keep_order): sorted the first time a session is read (or after
    /// grouping is turned on or off), then kept. Sorting off: the server's
    /// order, nothing kept, so turning it on sorts again.
    pub(super) fn keep_tab_order(&mut self) {
        let Some(s) = self.snapshot.as_ref() else { return };
        if !self.settings.sort_tabs {
            self.tab_order.clear();
            return;
        }
        let grouped = self.settings.tab_groups;
        let mut next: HashMap<String, (bool, Vec<(String, Option<String>)>)> = HashMap::new();
        for g in &s.groups {
            let now: Vec<(String, Option<String>)> =
                g.tabs.iter().map(|t| (t.id.clone(), split(&t.name).0.map(str::to_string))).collect();
            let kept = match self.tab_order.get(&g.id) {
                Some((was_grouped, prev)) if *was_grouped == grouped => keep_order(prev, &now),
                _ => {
                    let names: Vec<String> = g.tabs.iter().map(|t| t.name.clone()).collect();
                    order(&names, grouped, true).into_iter().map(|i| now[i].clone()).collect()
                }
            };
            next.insert(g.id.clone(), (grouped, kept));
        }
        self.tab_order = next;
    }

    /// A session's tab names in the order the header shows them, with the
    /// index in `tabs` of each, and whether the order functions should
    /// still sort them: the kept order when there is one (then they keep
    /// it: not sorted), else the server's order.
    fn shown_names(&self, gid: &str, tabs: &[Tab]) -> (Vec<String>, Vec<usize>, bool) {
        let sorted = self.settings.sort_tabs;
        // Kept while sorting, with grouping as it was sorted (else sorted
        // here until the next snapshot sorts and keeps it again).
        let kept = self.tab_order.get(gid).filter(|(grouped, _)| sorted && *grouped == self.settings.tab_groups);
        let Some((_, kept)) = kept else {
            return (tabs.iter().map(|t| t.name.clone()).collect(), (0..tabs.len()).collect(), sorted);
        };
        let at: HashMap<&str, usize> = tabs.iter().enumerate().map(|(i, t)| (t.id.as_str(), i)).collect();
        let mut map: Vec<usize> = kept.iter().filter_map(|(id, _)| at.get(id.as_str()).copied()).collect();
        // A tab not kept yet (a name shown before its snapshot): at the end.
        let mut seen = vec![false; tabs.len()];
        for &i in &map {
            seen[i] = true;
        }
        map.extend((0..tabs.len()).filter(|&i| !seen[i]));
        (map.iter().map(|&i| tabs[i].name.clone()).collect(), map, false)
    }

    /// The tab bar's items for a workspace's tabs; in the row layout, only
    /// the tabs of the active tab's group (the tabs in no group when it is
    /// in none).
    pub(super) fn strip_for(&self, gid: &str, tabs: &[Tab]) -> Vec<Item> {
        let (names, map, sorted) = self.shown_names(gid, tabs);
        let back = |items: Vec<Item>| -> Vec<Item> {
            items
                .into_iter()
                .map(|it| match it {
                    Item::Tab { index, group } => Item::Tab { index: map[index], group },
                    Item::Group { name, members, collapsed } => {
                        Item::Group { name, members: members.into_iter().map(|m| map[m]).collect(), collapsed }
                    }
                })
                .collect()
        };
        let active = names.iter().enumerate().position(|(i, _)| tabs[map[i]].active);
        if !self.settings.tab_groups {
            return back(order(&names, false, sorted).into_iter().map(|i| Item::Tab { index: i, group: None }).collect());
        }
        if self.settings.tab_groups_layout == "row" && !rows(&names, sorted).is_empty() {
            let picked = active.and_then(|a| split(&names[a]).0.map(str::to_string));
            return back(
                order(&names, true, sorted)
                    .into_iter()
                    .filter(|&i| split(&names[i]).0.map(str::to_string) == picked)
                    .map(|i| Item::Tab { index: i, group: picked.clone() })
                    .collect(),
            );
        }
        back(strip(&names, |g| self.is_folded(gid, g), active, sorted))
    }

    /// The ids of a session's tabs in the order the header shows them
    /// (grouped, sorted; a folded group's hidden tabs left out, the row
    /// layout's other groups too), for next and previous tab.
    pub(super) fn displayed_tab_order(&self, gid: &str) -> Vec<String> {
        let Some(g) = self.group(gid) else { return Vec::new() };
        self.strip_for(gid, &g.tabs)
            .into_iter()
            .filter_map(|it| match it {
                Item::Tab { index, .. } => g.tabs.get(index).map(|t| t.id.clone()),
                Item::Group { .. } => None,
            })
            .collect()
    }

    /// When `closed` is the tab on screen: (its session, the tab to show
    /// once it is closed), from every tab in the header's order (folded
    /// groups' too; tab_after_close). None when another tab is on screen
    /// (closing it changes nothing shown) or no tab is left.
    pub(super) fn shown_tab_successor(&self, closed: &str) -> Option<(String, String)> {
        let gid = self.current_group.clone()?;
        if self.current_tab()?.id != closed {
            return None;
        }
        let g = self.group(&gid)?;
        let (names, map, sorted) = self.shown_names(&gid, &g.tabs);
        let order: Vec<(Option<String>, &str)> = full_order(&names, self.settings.tab_groups, sorted)
            .into_iter()
            .map(|(group, i)| (group, g.tabs[map[i]].id.as_str()))
            .collect();
        let previous = self.settings.after_close_tab == "previous";
        tab_after_close(&order, &closed, previous).map(|id| (gid, id.to_string()))
    }

    /// Whether tabs (and so tab groups) can be renamed here.
    pub(super) fn can_rename_tabs(&self) -> bool {
        self.can_write() && self.snapshot.as_ref().is_some_and(|s| s.caps.rename_tab)
    }

    /// The group chip's menu (the PWA's: new tab, rename, fold, ungroup).
    pub(super) fn group_chip_menu(&self, gid: &str, group: &str, collapsed: bool) -> Vec<(SharedString, MenuItem)> {
        let (g, n) = (gid.to_string(), group.to_string());
        let mut items: Vec<(SharedString, MenuItem)> = Vec::new();
        let write = self.can_write();
        let rename = write && self.can_rename_tabs();
        if write {
            items.push(("New tab in this group".into(), MenuItem::TabGroup(GroupAction::NewTab(g.clone(), n.clone()))));
        }
        if rename {
            items.push(("Rename tab group".into(), MenuItem::TabGroup(GroupAction::Rename(g.clone(), n.clone()))));
        }
        items.push((if collapsed { "Expand" } else { "Collapse" }.into(), MenuItem::TabGroup(GroupAction::Fold(g.clone(), n.clone()))));
        if rename {
            items.push(("Ungroup".into(), MenuItem::TabGroup(GroupAction::Ungroup(g, n))));
        }
        items
    }

    /// The tab menu's one group row, Add to tab group, whose submenu holds
    /// the session's groups (its own checked), a new group, and out of its own.
    pub(super) fn tab_group_menu(&self, tab: &Tab) -> Vec<(SharedString, MenuItem)> {
        let rename = self.can_write() && self.snapshot.as_ref().is_some_and(|s| s.caps.rename_tab);
        if !self.settings.tab_groups || !rename {
            return Vec::new();
        }
        let own = split(&tab.name).0.map(str::to_string);
        let mut groups: Vec<String> = Vec::new();
        for t in self.current().map(|g| g.tabs.as_slice()).unwrap_or_default() {
            if let Some(g) = split(&t.name).0 {
                if !groups.iter().any(|x| x == g) {
                    groups.push(g.to_string());
                }
            }
        }
        vec![("Add to tab group".into(), MenuItem::Submenu(add_to_group_items(tab, &groups, own.as_deref())))]
    }

    /// The new tab dialog, its group field already naming the group the tab
    /// goes into (a group's own +, Ctrl+T in a grouped tab).
    pub(super) fn open_new_tab(&mut self, gid: String, group: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.open_dialog(Dialog::NewTab(gid), window, cx);
        if let Some(g) = group.filter(|_| self.settings.tab_groups) {
            self.new_tab_group.update(cx, |i, cx| i.set_text(g, cx));
        }
    }

    /// Renames tabs one after the other, then reads the snapshot again.
    fn rename_tabs(&mut self, renames: Vec<(Tab, String)>, cx: &mut Context<Self>) {
        let renames: Vec<(Tab, String)> = renames.into_iter().filter(|(t, n)| t.name != *n).collect();
        if renames.is_empty() {
            return;
        }
        // Shown under their new names at once; the snapshot read after the
        // renames (act) puts the server's names back if one failed.
        if let Some(s) = self.snapshot.as_mut() {
            for (tab, name) in &renames {
                if let Some(t) = s.groups.iter_mut().flat_map(|g| g.tabs.iter_mut()).find(|t| t.id == tab.id) {
                    t.name = name.clone();
                }
            }
        }
        // Placed by their new names now (a tab moved into a group: at its
        // end), not when the server's names come back.
        self.keep_tab_order();
        cx.notify();
        self.act(cx, move |c| async move {
            for (tab, name) in renames {
                c.rename_tab(&tab, &name).await?;
            }
            Ok(())
        });
    }

    fn group_members(&self, gid: &str, group: &str) -> Vec<Tab> {
        self.group(gid).map(|g| g.tabs.iter().filter(|t| split(&t.name).0 == Some(group)).cloned().collect()).unwrap_or_default()
    }

    pub(super) fn run_group_action(&mut self, a: GroupAction, window: &mut Window, cx: &mut Context<Self>) {
        match a {
            GroupAction::NewTab(gid, group) => self.open_new_tab(gid, Some(group), window, cx),
            GroupAction::Fold(gid, group) => {
                let fold = !self.is_folded(&gid, &group);
                self.set_folded(&gid, &group, fold, cx);
            }
            GroupAction::Ungroup(gid, group) => {
                self.set_folded(&gid, &group, false, cx);
                let renames = self.group_members(&gid, &group).into_iter().map(|t| {
                    let label = split(&t.name).1.to_string();
                    (t, label)
                });
                self.rename_tabs(renames.collect(), cx);
            }
            GroupAction::MoveTo(tab, to) => {
                let name = join(to.as_deref(), split(&tab.name).1);
                self.rename_tabs(vec![(tab, name)], cx);
            }
            GroupAction::Rename(gid, group) => {
                self.open_dialog(Dialog::TabGroupName(GroupAsk::Rename(gid, group.clone())), window, cx);
                self.input.update(cx, |i, cx| i.set_text(group, cx));
                window.focus(&self.input.focus_handle(cx), cx);
            }
            GroupAction::NewGroupFor(tab) => {
                self.open_dialog(Dialog::TabGroupName(GroupAsk::NewGroupFor(tab)), window, cx);
                self.input.update(cx, |i, cx| i.set_text("", cx));
                window.focus(&self.input.focus_handle(cx), cx);
            }
        }
    }

    /// The group name typed in the dialog: refused (the dialog stays) when
    /// it cannot be a group's.
    pub(super) fn confirm_group_name(&mut self, ask: GroupAsk, name: String, cx: &mut Context<Self>) {
        if !valid_group_name(&name) {
            self.error = Some(format!("A tab group's name can't be empty, contain \"{SEPARATOR}\" or be ~, . or .."));
            self.dialog = Some(Dialog::TabGroupName(ask));
            cx.notify();
            return;
        }
        match ask {
            GroupAsk::NewGroupFor(tab) => {
                let label = split(&tab.name).1.to_string();
                self.rename_tabs(vec![(tab, join(Some(&name), &label))], cx);
            }
            GroupAsk::Rename(gid, from) => {
                if name == from {
                    return;
                }
                let folded = self.is_folded(&gid, &from);
                self.set_folded(&gid, &from, false, cx);
                if folded {
                    self.set_folded(&gid, &name, true, cx);
                }
                let tabs = self.group(&gid).map(|g| g.tabs.clone()).unwrap_or_default();
                let names: Vec<String> = tabs.iter().map(|t| t.name.clone()).collect();
                let renames = group_renames(&names, &from, &name).into_iter().map(|(i, n)| (tabs[i].clone(), n));
                self.rename_tabs(renames.collect(), cx);
            }
        }
    }

    pub(super) fn group_name_dialog(&self, ask: &GroupAsk, cx: &mut Context<Self>) -> (String, AnyElement, Option<&'static str>, bool) {
        match ask {
            GroupAsk::NewGroupFor(tab) => (
                format!("New tab group for {}", crate::chat_view::visible_unsafe(split(&tab.name).1)),
                field("Tab group", self.input.clone(), cx).into_any_element(),
                Some("Create"),
                false,
            ),
            GroupAsk::Rename(_, from) => (
                format!("Rename tab group {}", crate::chat_view::visible_unsafe(from)),
                field("New name", self.input.clone(), cx).into_any_element(),
                Some("Rename"),
                false,
            ),
        }
    }

    // --- drawing -----------------------------------------------------------------

    /// A group's coloured chip in the tab bar: a click folds or unfolds it,
    /// a right click opens its menu; folded, it counts its tabs and shows
    /// their heaviest agent status, and unfolded still shows a blocked one.
    pub(super) fn group_chip(&self, gid: &str, name: &str, members: &[&Tab], collapsed: bool, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.global::<Theme>().clone();
        let fill = t.avatar(name);
        let status = chip_status(members.iter().copied(), collapsed);
        let menu = self.group_chip_menu(gid, name, collapsed);
        let (g, n) = (gid.to_string(), name.to_string());
        let count = members.len();
        div()
            .id(SharedString::from(format!("tab-group-{name}")))
            .mb(u(4.))
            .h(u(32.))
            .flex()
            .flex_none()
            .items_center()
            .px(u(2.))
            .child(
                div()
                    .h(u(24.))
                    .max_w(u(180.))
                    .flex()
                    .items_center()
                    .gap(u(6.))
                    .px(u(8.))
                    .rounded(u(6.))
                    .bg(fill)
                    .text_color(t.on_color)
                    .text_size(u(12.))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .cursor_pointer()
                    .child(div().truncate().child(crate::chat_view::visible_unsafe(name)))
                    .when(collapsed, |d| {
                        d.child(
                            div()
                                .h(u(16.))
                                .min_w(u(16.))
                                .px(u(4.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded_full()
                                .bg(t.on_color.opacity(0.25))
                                .text_size(u(10.))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child(count.to_string()),
                        )
                    })
                    .children(status.map(|s| status_badge(&s, 11., &t))),
            )
            .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, w, cx| {
                // The first click of a double click folded or unfolded it:
                // undone, and the double click renames the group, as a
                // tab's does.
                let fold = !this.is_folded(&g, &n);
                this.set_folded(&g, &n, fold, cx);
                if ev.click_count() >= 2 && this.can_rename_tabs() {
                    this.run_group_action(GroupAction::Rename(g.clone(), n.clone()), w, cx);
                }
            }))
            .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, _, cx| this.open_menu_items(ev.position, menu.clone(), cx)))
            .into_any_element()
    }

    /// The row layout's line of groups above the tab bar: a click shows the
    /// group's tabs, opening the one last shown in it.
    pub(super) fn group_row(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.settings.tab_groups || self.settings.tab_groups_layout != "row" {
            return None;
        }
        let g = self.current()?;
        let (names, map, sorted) = self.shown_names(&g.id, &g.tabs);
        let rows: Vec<(Option<String>, Vec<usize>)> =
            rows(&names, sorted).into_iter().map(|(name, list)| (name, list.into_iter().map(|i| map[i]).collect())).collect();
        if rows.is_empty() {
            return None;
        }
        let t = cx.global::<Theme>().clone();
        let active = self.active_tab_group();
        let gid = g.id.clone();
        let selected_at = rows.iter().position(|(name, _)| *name == active);
        let chips: Vec<AnyElement> = rows
            .into_iter()
            .enumerate()
            .map(|(i, (name, list))| {
                let selected = name == active;
                let label = name.as_deref().map(crate::chat_view::visible_unsafe).unwrap_or_else(|| "No group".into());
                let fill = name.as_deref().map(|n| t.avatar(n));
                let first: Vec<String> = list.iter().map(|&i| g.tabs[i].id.clone()).collect();
                let status = chip_status(list.iter().map(|&i| &g.tabs[i]), true);
                let (gid, key) = (gid.clone(), name.clone());
                div()
                    .id(("tab-group-row", i))
                    .h(u(24.))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(u(6.))
                    .px(u(8.))
                    .rounded(u(6.))
                    .text_size(u(12.))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .cursor_pointer()
                    .map(|d| match (selected, fill) {
                        (true, Some(f)) => d.bg(f).text_color(t.on_color),
                        (true, None) => d.bg(t.term_bg).text_color(t.text).shadow_sm(),
                        (false, _) => d.text_color(t.muted).hover(|s| s.bg(t.raised).text_color(t.text)),
                    })
                    .when_some(fill.filter(|_| !selected), |d, f| d.child(div().size(u(8.)).flex_none().rounded_full().bg(f)))
                    .child(div().max_w(u(160.)).truncate().child(label))
                    .child(div().text_size(u(11.)).opacity(0.7).child(list.len().to_string()))
                    .children(status.map(|s| status_badge(&s, 11., &t)))
                    .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, w, cx| {
                        this.group_strip.refollow();
                        if ev.click_count() >= 2 && this.can_rename_tabs() {
                            if let Some(name) = key.clone() {
                                this.run_group_action(GroupAction::Rename(gid.clone(), name), w, cx);
                                return;
                            }
                        }
                        let last = this.row_last_shown.get(&(gid.clone(), key.clone())).cloned();
                        let to = last.filter(|l| first.contains(l)).or_else(|| first.first().cloned());
                        if let Some(to) = to {
                            super::user_picked(&mut this.pending_pane);
                            this.select(gid.clone(), to, w, cx);
                        }
                    }))
                    .into_any_element()
            })
            .collect();
        let key = selected_at.map(|_| format!("{gid}\u{1}{}", active.as_deref().unwrap_or("\u{0}")));
        self.group_strip.follow(key.as_deref(), selected_at);
        let fades = self.group_strip.fades(t.tab_bar_bg, 24.);
        // Its own line, no wider than the header (the room left of the
        // side panels): the groups past it scroll sideways, as the tabs do.
        Some(
            div()
                .relative()
                .w_full()
                .min_w_0()
                .pt(u(4.))
                .child(
                    div()
                        .id("tab-group-row-strip")
                        .w_full()
                        .flex()
                        .items_center()
                        .gap(u(4.))
                        .overflow_x_scroll()
                        .track_scroll(&self.group_strip.handle)
                        .on_scroll(cx.listener(|this, _, _, _| this.group_strip.user_scrolled()))
                        // No "+" here: the tab line's own, after the picked
                        // group's tabs, opens a tab in that group.
                        .children(chips),
                )
                .children(fades)
                .into_any_element(),
        )
    }

    /// Remembers the tab shown in its group, which picking the group in the
    /// row opens again.
    pub(super) fn note_shown_tab(&mut self) {
        let Some(gid) = self.current_group.clone() else { return };
        let Some(tab) = self.current_tab() else { return };
        let key = (gid, split(&tab.name).0.map(str::to_string));
        let id = tab.id.clone();
        self.row_last_shown.insert(key, id);
    }
}

/// The status a group's chip shows: its tabs' heaviest agent status, every
/// pane of every tab counted (not only the shown one), as the PWA's folded chip and row entry show it;
/// unfolded, where its tabs show their own, only a blocked one, so a question
/// waiting in the group is never missed.
pub(super) fn chip_status<'a>(tabs: impl Iterator<Item = &'a Tab>, folded: bool) -> Option<String> {
    let statuses: Vec<&str> = tabs.flat_map(|t| &t.panes).filter_map(|p| p.agent.as_ref()).map(|a| a.status.as_str()).collect();
    if statuses.contains(&"blocked") {
        // First, as in the PWA's order, even beside an error of the same rank.
        return Some("blocked".into());
    }
    if folded { super::shell::worst(statuses.into_iter()) } else { None }
}

/// The Add to tab group submenu (the PWA's group of the same name): every
/// group of the session, the tab's own checked and doing nothing, then a
/// line, a new group, and out of its own when it has one.
fn add_to_group_items(tab: &Tab, groups: &[String], own: Option<&str>) -> Vec<(SharedString, MenuItem)> {
    let mut items: Vec<(SharedString, MenuItem)> = groups
        .iter()
        .map(|g| {
            let label = SharedString::from(crate::chat_view::visible_unsafe(g));
            if Some(g.as_str()) == own {
                (label, MenuItem::Current)
            } else {
                (label, MenuItem::TabGroup(GroupAction::MoveTo(tab.clone(), Some(g.clone()))))
            }
        })
        .collect();
    if !items.is_empty() {
        items.push((SharedString::default(), MenuItem::Divider));
    }
    items.push(("New tab group…".into(), MenuItem::TabGroup(GroupAction::NewGroupFor(tab.clone()))));
    if own.is_some() {
        items.push(("Remove from tab group".into(), MenuItem::TabGroup(GroupAction::MoveTo(tab.clone(), None))));
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;
    use termote_client::types::{Agent, Pane};

    #[test]
    fn add_to_group_submenu() {
        let tab: Tab = serde_json::from_str(r#"{"id":"t1","name":"aws/api","panes":[]}"#).unwrap();
        let groups = vec!["aws".to_string(), "bugs".to_string()];
        let items = add_to_group_items(&tab, &groups, Some("aws"));
        let labels: Vec<&str> = items.iter().map(|(l, _)| l.as_ref()).collect();
        assert_eq!(labels, ["aws", "bugs", "", "New tab group…", "Remove from tab group"]);
        assert!(matches!(items[0].1, MenuItem::Current));
        assert!(matches!(&items[1].1, MenuItem::TabGroup(GroupAction::MoveTo(_, Some(g))) if g == "bugs"));
        assert!(matches!(items[2].1, MenuItem::Divider));
        // A tab in no group: no Remove; no groups at all: no line either.
        let plain: Tab = serde_json::from_str(r#"{"id":"t2","name":"api","panes":[]}"#).unwrap();
        let items = add_to_group_items(&plain, &groups, None);
        assert_eq!(items.last().map(|(l, _)| l.as_ref()), Some("New tab group…"));
        let items = add_to_group_items(&plain, &[], None);
        assert_eq!(items.len(), 1);
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    /// (id, group) pairs from "id:group" ("id" alone: no group).
    fn tabs(list: &[&str]) -> Vec<(String, Option<String>)> {
        list.iter()
            .map(|e| match e.split_once(':') {
                Some((id, g)) => (id.to_string(), Some(g.to_string())),
                None => (e.to_string(), None),
            })
            .collect()
    }
    fn ids(order: &[(String, Option<String>)]) -> Vec<&str> {
        order.iter().map(|(id, _)| id.as_str()).collect()
    }

    #[test]
    fn the_order_is_kept_after_the_first_sort() {
        // Seeded sorted: what keep_tab_order does the first time.
        let n = names(&["b", "g/2", "a", "g/1"]);
        let seeded: Vec<usize> = order(&n, true, true);
        // a, b, then the group g by its tabs' labels: g/1, g/2.
        assert_eq!(seeded, [2, 0, 3, 1]);
        let prev = tabs(&["a", "1:g", "2:g", "b"]);
        // A new tab in a group: at that group's end, not by its name.
        assert_eq!(ids(&keep_order(&prev, &tabs(&["a", "1:g", "2:g", "b", "0:g"]))), ["a", "1", "2", "0", "b"]);
        // A new tab in no group, and a new group: at the end of the line.
        assert_eq!(ids(&keep_order(&prev, &tabs(&["0", "a", "1:g", "2:g", "b", "9:aa"]))), ["a", "1", "2", "b", "0", "9"]);
        // A second new tab of that new group joins it.
        assert_eq!(ids(&keep_order(&prev, &tabs(&["a", "1:g", "2:g", "b", "8:new", "x", "9:new"]))), ["a", "1", "2", "b", "8", "9", "x"]);
        // A close: the others keep their places.
        assert_eq!(ids(&keep_order(&prev, &tabs(&["a", "2:g", "b"]))), ["a", "2", "b"]);
        // A rename in its group (same ids, same group): no move.
        assert_eq!(ids(&keep_order(&prev, &tabs(&["b", "2:g", "1:g", "a"]))), ["a", "1", "2", "b"]);
        // The single tab "a" renamed into g: at g's end.
        assert_eq!(ids(&keep_order(&prev, &tabs(&["a:g", "1:g", "2:g", "b"]))), ["1", "2", "a", "b"]);
        // The whole group renamed: in its place.
        let r = keep_order(&prev, &tabs(&["a", "1:h", "2:h", "b"]));
        assert_eq!(ids(&r), ["a", "1", "2", "b"]);
        assert_eq!(r[1].1.as_deref(), Some("h"));
        // A group renamed to an existing group's name: merged at its end.
        let prev2 = tabs(&["1:g", "2:g", "a", "3:h", "4:h"]);
        assert_eq!(ids(&keep_order(&prev2, &tabs(&["1:g", "2:g", "a", "3:g", "4:g"]))), ["1", "2", "3", "4", "a"]);
        // A group renamed tab by tab (one snapshot in between): no jump.
        let mid = keep_order(&prev, &tabs(&["a", "1:h", "2:g", "b"]));
        assert_eq!(ids(&mid), ["a", "1", "2", "b"]);
        assert_eq!(ids(&keep_order(&mid, &tabs(&["a", "1:h", "2:h", "b"]))), ["a", "1", "2", "b"]);
    }

    #[test]
    fn the_tab_after_a_close() {
        let o = |list: &[(Option<&str>, &str)]| -> Vec<(Option<String>, String)> {
            list.iter().map(|(g, t)| (g.map(str::to_string), t.to_string())).collect()
        };
        let after = |order: &Vec<(Option<String>, String)>, t: &str, prev: bool| tab_after_close(order, &t.to_string(), prev);
        let order = o(&[(Some("a"), "a1"), (Some("a"), "a2"), (Some("a"), "a3"), (Some("b"), "b1"), (None, "x"), (None, "y"), (Some("c"), "c1")]);
        // In the middle of its group: the next one (previous: the one before).
        assert_eq!(after(&order, "a2", false).as_deref(), Some("a3"));
        assert_eq!(after(&order, "a2", true).as_deref(), Some("a1"));
        // The last of its group: the one before it, not the next group.
        assert_eq!(after(&order, "a3", false).as_deref(), Some("a2"));
        // The only tab of its group: the next group's first tab.
        assert_eq!(after(&order, "b1", false).as_deref(), Some("x"));
        // previous: the previous group's first tab, not its last.
        assert_eq!(after(&order, "b1", true).as_deref(), Some("a1"));
        // The only tab of the last group: the previous group's first tab.
        assert_eq!(after(&order, "c1", false).as_deref(), Some("x"));
        // Tabs in no group that sit together are a group of their own.
        assert_eq!(after(&order, "x", false).as_deref(), Some("y"));
        assert_eq!(after(&order, "y", false).as_deref(), Some("x"));
        // A single tab, or one not in the order.
        assert_eq!(after(&o(&[(None, "z")]), "z", false), None);
        assert_eq!(after(&order, "nope", false), None);
    }

    #[test]
    fn full_order_keeps_groups_together_and_folded_tabs() {
        // Not sorted: the server's order, a group gathered where it starts.
        let n = names(&["a/1", "x", "a/2", "b/1"]);
        let got: Vec<(Option<String>, usize)> = full_order(&n, true, false);
        let want: Vec<(Option<String>, usize)> =
            vec![(Some("a".into()), 0), (Some("a".into()), 2), (None, 1), (Some("b".into()), 3)];
        assert_eq!(got, want);
        // Groups off: every tab on its own.
        assert!(full_order(&n, false, false).iter().all(|(g, _)| g.is_none()));
    }

    #[test]
    fn a_group_renamed_renames_its_tabs() {
        let n = names(&["review/PR 1", "plain", "review/PR 2", "other/x", "~/notes"]);
        assert_eq!(group_renames(&n, "review", "done"), vec![(0, "done/PR 1".to_string()), (2, "done/PR 2".to_string())]);
        // Joining an existing group.
        assert_eq!(group_renames(&n, "review", "other"), vec![(0, "other/PR 1".to_string()), (2, "other/PR 2".to_string())]);
        assert!(group_renames(&n, "review", "review").is_empty());
        assert!(group_renames(&n, "none", "x").is_empty());
    }

    #[test]
    fn group_key_rules() {
        assert_eq!(split("review/PR 1"), (Some("review"), "PR 1"));
        assert_eq!(split(" review / PR 1 "), (Some("review"), "PR 1"));
        assert_eq!(split("a/b/c"), (Some("a"), "b/c"));
        // No group: no separator, an empty side, or a path.
        assert_eq!(split("plain"), (None, "plain"));
        assert_eq!(split("/x"), (None, "/x"));
        assert_eq!(split("x/"), (None, "x/"));
        assert_eq!(split("~/notes"), (None, "~/notes"));
        assert_eq!(split("../up"), (None, "../up"));
        assert_eq!(join(Some("g"), "t"), "g/t");
        assert_eq!(join(None, "t"), "t");
        assert_eq!(renamed("review/PR 1", "PR 2"), "review/PR 2");
        assert_eq!(renamed("review/PR 1", "other/x"), "other/x");
        assert_eq!(renamed("plain", "x"), "x");
        assert!(valid_group_name("review") && !valid_group_name("a/b") && !valid_group_name("~") && !valid_group_name(""));
    }

    fn tab(statuses: &[&str]) -> Tab {
        let panes = statuses
            .iter()
            .map(|s| Pane { agent: (!s.is_empty()).then(|| Agent { status: s.to_string(), ..Default::default() }), ..Default::default() })
            .collect();
        Tab { panes, ..Default::default() }
    }

    #[test]
    fn chip_shows_a_blocked_agent_folded_or_not() {
        // Blocked in a split pane of a tab that is not shown.
        let tabs = [tab(&["working"]), tab(&["", "blocked"])];
        assert_eq!(chip_status(tabs.iter(), true).as_deref(), Some("blocked"));
        assert_eq!(chip_status(tabs.iter(), false).as_deref(), Some("blocked"));
        // Blocked wins over an error of the same rank, either order.
        let tabs = [tab(&["error"]), tab(&["blocked"])];
        assert_eq!(chip_status(tabs.iter(), false).as_deref(), Some("blocked"));
        assert_eq!(chip_status(tabs.iter().rev(), true).as_deref(), Some("blocked"));
        // Without one: folded shows the heaviest, unfolded nothing.
        let tabs = [tab(&["done"]), tab(&["working", "idle"])];
        assert_eq!(chip_status(tabs.iter(), true).as_deref(), Some("working"));
        assert_eq!(chip_status(tabs.iter(), false), None);
        assert_eq!(chip_status([tab(&[""])].iter(), true), None);
    }

    #[test]
    fn natural_order() {
        let mut v = vec!["PR 10", "pr 2", "PR 1", "alpha", "PR 02b"];
        v.sort_by(|a, b| natural(a, b));
        assert_eq!(v, ["alpha", "PR 1", "pr 2", "PR 02b", "PR 10"]);
    }

    #[test]
    fn strip_groups_fold_and_sort() {
        let list = names(&["a", "g/PR 10", "b", "g/PR 2", "h/x"]);
        let items = strip(&list, |_| false, Some(0), false);
        assert_eq!(
            items,
            vec![
                Item::Tab { index: 0, group: None },
                Item::Group { name: "g".into(), members: vec![1, 3], collapsed: false },
                Item::Tab { index: 1, group: Some("g".into()) },
                Item::Tab { index: 3, group: Some("g".into()) },
                Item::Tab { index: 2, group: None },
                Item::Group { name: "h".into(), members: vec![4], collapsed: false },
                Item::Tab { index: 4, group: Some("h".into()) },
            ]
        );
        // Sorted: a, b, then g's tabs by label; folded keeps only the
        // active tab.
        let sorted = strip(&list, |g| g == "g", Some(1), true);
        assert_eq!(sorted[1], Item::Tab { index: 2, group: None });
        assert_eq!(sorted[2], Item::Group { name: "g".into(), members: vec![3, 1], collapsed: true });
        assert_eq!(sorted[3], Item::Tab { index: 1, group: Some("g".into()) });
        assert_eq!(sorted[4], Item::Group { name: "h".into(), members: vec![4], collapsed: false });
    }

    #[test]
    fn row_layout_groups() {
        assert!(rows(&names(&["a", "b"]), false).is_empty());
        let r = rows(&names(&["a", "g/1", "b", "h/1", "g/2"]), false);
        assert_eq!(r, vec![(None, vec![0, 2]), (Some("g".into()), vec![1, 4]), (Some("h".into()), vec![3])]);
        // Sorted: "a", "b" (no group) come first, then g, then h.
        let r = rows(&names(&["h/1", "g/2", "b", "g/1", "a"]), true);
        assert_eq!(r, vec![(None, vec![4, 2]), (Some("g".into()), vec![3, 1]), (Some("h".into()), vec![0])]);
    }

    #[test]
    fn order_rule() {
        // Natural order, case ignored: a2 before A10.
        assert_eq!(order(&names(&["A10", "a2", "B1"]), true, true), [1, 0, 2]);
        // Groups and tabs in no group interleave by name; a group's tabs
        // by label, kept together.
        let list = names(&["zeta", "review/PR 10", "alpha", "review/PR 2", "build", "ci/x"]);
        assert_eq!(order(&list, true, true), [2, 4, 5, 3, 1, 0]);
        // Grouping off: each tab by its whole name.
        assert_eq!(order(&list, false, true), [2, 4, 5, 3, 1, 0]);
        // Equal names keep the server's order.
        assert_eq!(order(&names(&["b", "a", "b", "A"]), true, true), [1, 3, 0, 2]);
        // A tab in no group named like a group stays apart from it.
        assert_eq!(order(&names(&["g/2", "g", "g/1"]), true, true), [2, 0, 1]);
        // Sorting off: the server's order.
        assert_eq!(order(&list, true, false), [0, 1, 2, 3, 4, 5]);
    }

    #[test]
    fn strip_follows_order() {
        let list = names(&["zeta", "review/PR 10", "alpha", "review/PR 2"]);
        let items = strip(&list, |_| false, None, true);
        assert_eq!(
            items,
            vec![
                Item::Tab { index: 2, group: None },
                Item::Group { name: "review".into(), members: vec![3, 1], collapsed: false },
                Item::Tab { index: 3, group: Some("review".into()) },
                Item::Tab { index: 1, group: Some("review".into()) },
                Item::Tab { index: 0, group: None },
            ]
        );
        // The tabs of the strip, in the strip's order, are `order` (what
        // displayed_tab_order hands Ctrl+W and Ctrl+Tab).
        let tabs: Vec<usize> = items.iter().filter_map(|i| if let Item::Tab { index, .. } = i { Some(*index) } else { None }).collect();
        assert_eq!(tabs, order(&list, true, true));
    }
}

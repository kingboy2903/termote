//! A worktree's workspace in the sidebar (the PWA's session-sidebar.tsx and
//! worktree-dialog.tsx): its menu says Close worktree, and Remove worktree
//! while it is a linked checkout; Remove reads the checkout first and names
//! it, as the request then does (the server removes nothing else), and asks
//! a second time, with force, when it has uncommitted changes.

use super::{Dialog, MenuItem, Workspace};
use crate::theme::Theme;
use gpui::{Context, IntoElement, ParentElement, Styled, Window, div};
use termote_client::ApiError;
use termote_client::types::{Caps, Group};

/// Remove worktree's question.
#[derive(Clone)]
pub(super) struct WorktreeAsk {
    pub group: String,
    /// The checkout's folder and branch, once read: what the request names.
    pub found: Option<(String, String)>,
    /// Why there is nothing to remove (the read failed, or it is gone).
    pub problem: Option<String>,
    /// The second ask: the checkout has uncommitted or untracked changes.
    pub force: bool,
}

/// A group's menu: a linked worktree's in worktree words, any other
/// group's as before.
pub(super) fn group_menu_items(g: &Group, caps: &Caps) -> Vec<(&'static str, MenuItem)> {
    let mut items = Vec::new();
    if !caps.can_write() {
        return items;
    }
    items.push(("New tab", MenuItem::NewTab(g.id.clone())));
    if !caps.groups {
        return items;
    }
    items.push(("Rename", MenuItem::RenameGroup(g.id.clone())));
    if g.worktree.as_ref().is_some_and(|w| w.linked) {
        items.push(("Close worktree", MenuItem::CloseWorktree(g.id.clone(), g.name.clone())));
        if caps.worktrees {
            items.push(("Remove worktree", MenuItem::RemoveWorktree(g.id.clone())));
        }
    } else {
        items.push(("Close workspace", MenuItem::CloseGroup(g.id.clone(), g.name.clone())));
    }
    items
}

/// What a worktree route's refusal means (the PWA's WORKTREE_PROBLEMS).
pub(super) fn worktree_problem(e: &ApiError) -> String {
    match e.code.as_deref().unwrap_or_default() {
        "not_git" => "This workspace is not in a git repository",
        "not_linked" => "Herdr does not manage this worktree",
        "changed" => "This worktree changed; look again",
        "ambiguous" => "More than one worktree uses this branch",
        "not_found" | "unknown_group" => "It no longer exists; the list was refreshed",
        "busy" => "Another worktree change is still running; try again",
        "in_use" => {
            "A program still has a file open in the worktree. Its workspaces were closed and nothing was deleted; close that program and remove again"
        }
        "unknown" => "The change is still running; check the list in a moment",
        "unsupported" => "This backend cannot manage worktrees",
        "dirty" => "The worktree has uncommitted or untracked changes",
        _ => "Could not change the worktree",
    }
    .to_string()
}

/// The last part of a checkout's folder, for a title without a branch.
fn last_part(path: &str) -> &str {
    path.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().filter(|s| !s.is_empty()).unwrap_or(path)
}

impl Workspace {
    /// The repository's workspace a worktree's group belongs to, when open.
    pub(super) fn worktree_parent(&self, group: &str) -> Option<String> {
        let parent = self.group(group)?.worktree.as_ref()?.parent.clone();
        self.group(&parent).map(|_| parent)
    }

    /// After a worktree's workspace closed: its repository's workspace.
    pub(super) fn show_parent(&mut self, parent: Option<String>, cx: &mut Context<Self>) {
        if let Some(p) = parent {
            self.current_group = Some(p);
        }
        self.refresh(cx);
        cx.notify();
    }

    /// Remove worktree: asks while the checkout is read.
    pub(super) fn ask_remove_worktree(&mut self, group: String, window: &mut Window, cx: &mut Context<Self>) {
        let ask = WorktreeAsk { group: group.clone(), found: None, problem: None, force: false };
        self.open_dialog(Dialog::RemoveWorktree(ask), window, cx);
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let r = client.worktrees(&group).await;
            let _ = this.update(cx, |this, cx| {
                let Some(Dialog::RemoveWorktree(ask)) = this.dialog.as_mut() else { return };
                if ask.group != group {
                    return;
                }
                match r {
                    Ok(list) => match list.linked_of(&group) {
                        Some(w) => ask.found = Some((w.path.clone(), w.branch.clone())),
                        None => {
                            ask.problem = Some("This worktree is no longer on disk. Close worktree closes its workspace.".into())
                        }
                    },
                    Err(e) if e.unauthorized() || e.unreachable() => {
                        this.dialog = None;
                        this.api_failed(e, cx);
                    }
                    Err(e) => ask.problem = Some(worktree_problem(&e)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Close worktree confirmed: its workspace closes, the checkout stays.
    pub(super) fn close_worktree(&mut self, group: String, cx: &mut Context<Self>) {
        let parent = self.worktree_parent(&group);
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let r = client.close_group(&group).await;
            let _ = this.update(cx, |this, cx| match r {
                Ok(()) => {
                    this.error = None;
                    this.show_parent(parent, cx);
                }
                Err(e) if e.code.as_deref() == Some("unknown_group") => this.refresh(cx),
                Err(e) if e.unauthorized() || e.unreachable() => this.api_failed(e, cx),
                Err(_) => {
                    this.error = Some("Could not close the worktree".into());
                    this.refresh(cx);
                }
            });
        })
        .detach();
    }

    /// Remove worktree confirmed: the checkout read is deleted. One with
    /// changes is asked about again, with force.
    pub(super) fn remove_worktree(&mut self, ask: WorktreeAsk, cx: &mut Context<Self>) {
        let Some((path, branch)) = ask.found.clone() else { return };
        let parent = self.worktree_parent(&ask.group);
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let r = client.remove_worktree(&ask.group, &path, &branch, ask.force).await;
            let _ = this.update(cx, |this, cx| match r {
                Ok(()) => {
                    this.error = None;
                    this.show_parent(parent, cx);
                }
                Err(e) if e.code.as_deref() == Some("dirty") && !ask.force => {
                    this.dialog = Some(Dialog::RemoveWorktree(WorktreeAsk { force: true, ..ask }));
                    cx.notify();
                }
                Err(e) if e.unauthorized() || (e.unreachable() && this.client.link().is_closed()) => this.api_failed(e, cx),
                Err(e) => {
                    let code = e.code.clone();
                    this.error = Some(worktree_problem(&e));
                    if code.as_deref() != Some("unknown") {
                        this.refresh(cx);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Close worktree's question: title, body, confirm label.
    pub(super) fn close_worktree_dialog(&self, id: &str, name: &str, cx: &Context<Self>) -> (String, gpui::AnyElement, Option<&'static str>, bool) {
        let t = cx.global::<Theme>();
        let tabs = format!("{}{}", self.group_tabs(id), self.threads_in(id));
        (
            "Close worktree?".into(),
            div()
                .text_sm()
                .text_color(t.muted)
                .child(format!(
                    "Close worktree \"{name}\"? {tabs} and everything running in them will end. Its checkout stays on disk: Remove worktree deletes it."
                ))
                .into_any_element(),
            Some("Close worktree"),
            true,
        )
    }

    /// "Its N tabs" of a group (as the close question counts them).
    fn group_tabs(&self, id: &str) -> String {
        let n = self.group(id).map_or(0, |g| g.tabs.len());
        if n == 1 { "Its 1 tab".into() } else { format!("Its {n} tabs") }
    }

    /// Remove worktree's question: reading, gone, the first ask or the
    /// second (with force).
    pub(super) fn remove_worktree_dialog(&self, ask: &WorktreeAsk, cx: &Context<Self>) -> (String, gpui::AnyElement, Option<&'static str>, bool) {
        let t = cx.global::<Theme>();
        let line = |s: String| div().text_sm().text_color(t.muted).child(s);
        match (&ask.found, ask.force) {
            (Some((_, branch)), true) => (
                format!("Remove worktree \"{branch}\" anyway?"),
                line(
                    "This worktree has uncommitted or untracked changes. Remove it anyway? They are lost, and its terminals are ended first."
                        .into(),
                )
                .into_any_element(),
                Some("Remove anyway"),
                true,
            ),
            (Some((path, branch)), false) => (
                format!("Remove worktree \"{}\"?", if branch.is_empty() { last_part(path) } else { branch }),
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children((!branch.is_empty()).then(|| line(format!("Branch {branch}"))))
                    .child(line(format!(
                        "Ends its terminals, deletes {path} and closes this workspace. Files ignored by git (.env, node_modules) are deleted too. The branch is kept."
                    )))
                    .into_any_element(),
                Some("Remove worktree"),
                true,
            ),
            (None, _) => (
                "Remove worktree".into(),
                line(ask.problem.clone().unwrap_or_else(|| "Reading the worktree…".into())).into_any_element(),
                None,
                true,
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use termote_client::types::Worktree;

    fn labels(g: &Group, caps: &Caps) -> Vec<&'static str> {
        group_menu_items(g, caps).into_iter().map(|(l, _)| l).collect()
    }

    fn group(worktree: Option<Worktree>) -> Group {
        Group { id: "w2".into(), name: "fix".into(), worktree, ..Default::default() }
    }

    #[test]
    fn a_worktree_gets_worktree_items() {
        let caps = Caps { groups: true, worktrees: true, ..Default::default() };
        let linked = group(Some(Worktree { linked: true, branch: "fix/a".into(), parent: "w1".into() }));
        assert_eq!(labels(&linked, &caps), ["New tab", "Rename", "Close worktree", "Remove worktree"]);
        // A backend that cannot remove worktrees: Close only.
        let no_remove = Caps { worktrees: false, ..caps.clone() };
        assert_eq!(labels(&linked, &no_remove), ["New tab", "Rename", "Close worktree"]);
    }

    #[test]
    fn other_groups_keep_the_workspace_menu() {
        let caps = Caps { groups: true, worktrees: true, ..Default::default() };
        let main = group(Some(Worktree { linked: false, branch: "develop".into(), parent: String::new() }));
        assert_eq!(labels(&main, &caps), ["New tab", "Rename", "Close workspace"]);
        assert_eq!(labels(&group(None), &caps), ["New tab", "Rename", "Close workspace"]);
        let view = Caps { role: Some("view".into()), ..caps };
        assert!(labels(&group(None), &view).is_empty());
    }

    #[test]
    fn problems_are_short_sentences() {
        let e = |code: &str| ApiError { status: 409, code: Some(code.into()), message: "git: fatal ...".into() };
        assert_eq!(worktree_problem(&e("busy")), "Another worktree change is still running; try again");
        assert_eq!(worktree_problem(&e("whatever")), "Could not change the worktree");
        assert_eq!(last_part("/home/u/repo-fix/"), "repo-fix");
        assert_eq!(last_part(r"C:\w\repo-fix"), "repo-fix");
    }
}

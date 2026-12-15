//! The Git panel, opened from the right-hand rail: what the PWA's Changes
//! view shows (changes-view.tsx, use-git-changes.ts) for the current pane's
//! repository. git status grouped as Conflicts, Staged, Changes and
//! Untracked; a side's diff; stage, unstage and discard of a file or one
//! hunk, a discard asked first and undone from Termote's trash; and the last
//! commit with its files' diffs. The list is read every 5 s while the panel
//! shows (backing off to a minute after failures); a list or a diff comes
//! off the UI thread, and only its rows on screen are laid out.

mod diff;
pub mod model;

use crate::text_input::{TextInput, TextInputEvent};
use crate::theme::{RADIUS_CONTROL, Theme};
use crate::ui::{Kind, ago, button, icon, icon_btn, u};
use gpui::{
    App, Context, Entity, EventEmitter, FocusHandle, Focusable, Hsla, SharedString, Subscription, Task, UniformListScrollHandle,
    Window, div, prelude::*, relative, uniform_list,
};
use model::{DrawnDiff, Row, Side, Tone};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;
use termote_client::git::{ApplyRequest, ChangeAction, ChangeEntry, GitChanges, LastCommit, ROOT_MOVED};
use termote_client::{ApiError, Client};

/// What the panel tells the workspace.
pub enum GitPanelEvent {
    Close,
    Unauthorized,
}

/// A diff being read or shown.
enum DiffState {
    Loading,
    Ready { lines: Arc<DrawnDiff>, notes: Vec<&'static str>, worktree_hash: Option<String> },
    /// A file that may hold secrets, not shown until the user says so.
    Sensitive,
    Error(&'static str),
}

/// The diff open beside the list: a side of a changed file, or a file of
/// the last commit (commit: its hash).
struct Open {
    side: Side,
    commit: Option<String>,
    reveal: bool,
    state: DiffState,
}

/// The discard's hash: read without the file's contents.
enum Hash {
    Loading,
    Ready(Option<String>),
    Error(&'static str),
}

/// A box asked before acting (discard-change-dialog.tsx, the sensitive
/// stage or unstage, showing a sensitive file).
enum Confirm {
    Discard { entry: ChangeEntry, hunk: Option<(usize, String, String)>, hash: Hash, sending: bool, problem: Option<String>, permanent: bool },
    Sensitive { action: ChangeAction, entry: ChangeEntry, staged: bool, hunk: Option<String> },
    Reveal,
}

/// The line under the list: what an action did, with Undo after a discard.
struct Notice {
    text: String,
    danger: bool,
    undo: Option<(ChangeEntry, String, String)>,
    id: u64,
}

pub struct GitPanel {
    client: Client,
    pane: String,
    read_only: bool,
    can_discard: bool,
    mono: SharedString,
    focus: FocusHandle,
    root: String,
    changes: Option<GitChanges>,
    error: Option<&'static str>,
    rows: Rc<Vec<Row>>,
    filter: Entity<TextInput>,
    list_scroll: UniformListScrollHandle,
    diff_scroll: UniformListScrollHandle,
    open: Option<Open>,
    /// The last commit shown in place of the changes (None: the changes).
    commit: Option<Result<LastCommit, &'static str>>,
    showing_commit: bool,
    confirm: Option<Confirm>,
    notice: Option<Notice>,
    notices: u64,
    busy: bool,
    /// Bumped when the pane or its root changes: an older answer is dropped.
    generation: u64,
    diff_generation: u64,
    /// A side the user just acted on: its diff closing is no news.
    expect_gone: Option<Side>,
    _poll: Option<Task<()>>,
    _subs: Vec<Subscription>,
}

impl EventEmitter<GitPanelEvent> for GitPanel {}

impl Focusable for GitPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// The answer of a request made off the UI thread.
async fn off_thread<T: Send + 'static>(cx: &gpui::AsyncApp, f: impl std::future::Future<Output = T> + Send + 'static) -> T {
    cx.background_executor().spawn(f).await
}

impl GitPanel {
    pub fn new(client: Client, pane: String, read_only: bool, can_discard: bool, mono: SharedString, cx: &mut Context<Self>) -> Self {
        let filter = cx.new(|cx| TextInput::new(cx, "Filter changes…", false));
        let subs = vec![cx.subscribe(&filter, |this: &mut Self, _, ev: &TextInputEvent, cx| {
            if matches!(ev, TextInputEvent::Changed) {
                this.rebuild_rows(cx);
            }
        })];
        let mut p = GitPanel {
            client,
            pane,
            read_only,
            can_discard,
            mono,
            focus: cx.focus_handle(),
            root: String::new(),
            changes: None,
            error: None,
            rows: Rc::new(Vec::new()),
            filter,
            list_scroll: UniformListScrollHandle::new(),
            diff_scroll: UniformListScrollHandle::new(),
            open: None,
            commit: None,
            showing_commit: false,
            confirm: None,
            notice: None,
            notices: 0,
            busy: false,
            generation: 0,
            diff_generation: 0,
            expect_gone: None,
            _poll: None,
            _subs: subs,
        };
        p.start_poll(cx);
        p
    }

    /// The pane, role and font the panel follows: another pane starts again.
    pub fn set_context(&mut self, pane: &str, read_only: bool, can_discard: bool, mono: SharedString, cx: &mut Context<Self>) {
        let mut changed = false;
        if (read_only, can_discard) != (self.read_only, self.can_discard) {
            (self.read_only, self.can_discard) = (read_only, can_discard);
            changed = true;
        }
        if mono != self.mono {
            self.mono = mono;
            changed = true;
        }
        if pane != self.pane {
            self.pane = pane.to_string();
            self.reset(cx);
            changed = true;
        }
        if changed {
            cx.notify();
        }
    }

    /// Everything read is dropped, and the list read again.
    fn reset(&mut self, cx: &mut Context<Self>) {
        self.root.clear();
        self.changes = None;
        self.error = None;
        self.open = None;
        self.commit = None;
        self.showing_commit = false;
        self.confirm = None;
        self.expect_gone = None;
        self.rebuild_rows(cx);
        self.start_poll(cx);
    }

    // --- the list ---------------------------------------------------------------

    /// Reads the list now, then every 5 s (use-git-changes.ts).
    fn start_poll(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        let generation = self.generation;
        self._poll = Some(cx.spawn(async move |this, cx| {
            let mut failures = 0u32;
            loop {
                let Ok((client, pane, root)) = this.update(cx, |this, _| (this.client.clone(), this.pane.clone(), this.root.clone())) else { break };
                let r = off_thread(cx, async move { client.git_changes(&pane, &root).await }).await;
                let ok = r.is_ok();
                let alive = this.update(cx, |this, cx| {
                    if this.generation == generation {
                        this.on_changes(r, cx);
                    }
                    this.generation == generation
                });
                if !matches!(alive, Ok(true)) {
                    break;
                }
                failures = if ok { 0 } else { failures + 1 };
                cx.background_executor().timer(Duration::from_millis(model::poll_delay_ms(failures))).await;
            }
        }));
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.start_poll(cx);
        if self.showing_commit {
            self.load_commit(cx);
        }
    }

    /// The root moved under the pane: everything starts again from it.
    fn root_moved(&mut self, root: String, cx: &mut Context<Self>) {
        self.reset(cx);
        self.root = root;
        self.notify_text("The pane's directory changed", false, cx);
    }

    fn failed(&mut self, e: &ApiError, cx: &mut Context<Self>) -> bool {
        if e.unauthorized() {
            cx.emit(GitPanelEvent::Unauthorized);
            return true;
        }
        if e.code.as_deref() == Some(ROOT_MOVED) {
            self.root_moved(e.message.clone(), cx);
            return true;
        }
        false
    }

    fn on_changes(&mut self, r: Result<GitChanges, ApiError>, cx: &mut Context<Self>) {
        match r {
            Ok(c) => {
                // Nothing changed: no redraw every 5 s.
                if self.error.is_none() && self.changes.as_ref() == Some(&c) {
                    return;
                }
                self.root = c.root.clone();
                self.changes = Some(c);
                self.error = None;
                self.rebuild_rows(cx);
                self.prune(cx);
            }
            Err(e) => {
                if self.failed(&e, cx) {
                    return;
                }
                self.error = Some(model::changes_error(e.status, e.code.as_deref()));
            }
        }
        cx.notify();
    }

    /// The open diff of a side git no longer lists closes (committed,
    /// staged, reverted), and says so unless the user just did it; one still
    /// listed is read again, as it may have changed.
    fn prune(&mut self, cx: &mut Context<Self>) {
        let Some(open) = self.open.as_ref().filter(|o| o.commit.is_none()) else { return };
        let entries = self.changes.as_ref().map(|c| c.entries.as_slice()).unwrap_or(&[]);
        if model::find_entry(entries, &open.side).is_some() {
            let (side, reveal) = (open.side.clone(), open.reveal);
            self.load_diff(side, None, reveal, false, cx);
            return;
        }
        let side = open.side.clone();
        self.open = None;
        if self.expect_gone.take().as_ref() != Some(&side) {
            self.notify_text(&format!("No changes left in {}", model::split_path(&side.path).1), false, cx);
        }
    }

    fn rebuild_rows(&mut self, cx: &mut Context<Self>) {
        let filter = self.filter.read(cx).text();
        let entries = self.changes.as_ref().map(|c| c.entries.as_slice()).unwrap_or(&[]);
        let filter = if entries.len() > model::FILTER_MIN { filter } else { String::new() };
        self.rows = Rc::new(model::rows(entries, &filter));
        cx.notify();
    }

    fn entry(&self, i: usize) -> Option<&ChangeEntry> {
        self.changes.as_ref()?.entries.get(i)
    }

    // --- the diff ---------------------------------------------------------------

    /// Reads a side's diff (or a commit's file's) off the UI thread; `fresh`
    /// shows Loading and starts at the top, else the diff shown stays until
    /// the new one comes.
    fn load_diff(&mut self, side: Side, commit: Option<String>, reveal: bool, fresh: bool, cx: &mut Context<Self>) {
        self.diff_generation += 1;
        let generation = self.diff_generation;
        let sensitive = match &commit {
            Some(_) => self.commit_file_sensitive(&side.path),
            None => self.changes.as_ref().and_then(|c| model::find_entry(&c.entries, &side)).is_some_and(|e| e.sensitive),
        };
        let keep = !fresh && self.open.as_ref().is_some_and(|o| o.side == side && o.commit == commit && matches!(o.state, DiffState::Ready { .. }));
        if !keep {
            let state = if sensitive && !reveal { DiffState::Sensitive } else { DiffState::Loading };
            self.open = Some(Open { side: side.clone(), commit: commit.clone(), reveal, state });
            self.diff_scroll = UniformListScrollHandle::new();
        }
        cx.notify();
        if sensitive && !reveal {
            return;
        }
        let (client, pane, root) = (self.client.clone(), self.pane.clone(), self.root.clone());
        cx.spawn(async move |this, cx| {
            let r = off_thread(cx, async move {
                let d = match &commit {
                    Some(hash) => client.commit_diff(&pane, &root, hash, &side.path, side.orig.as_deref(), reveal).await,
                    None => client.file_diff(&pane, &root, &side.path, side.orig.as_deref(), side.staged, reveal).await,
                };
                // Flattened here too: a large diff costs the UI thread nothing.
                d.map(|d| {
                    let sensitive = d.sensitive;
                    let notes = model::diff_notes(&d);
                    let drawn = Arc::new(model::draw_diff(&d));
                    (sensitive, drawn, notes, d.worktree_hash)
                })
            })
            .await;
            let _ = this.update(cx, |this, cx| {
                if this.diff_generation != generation {
                    return;
                }
                let state = match r {
                    Ok((true, ..)) => DiffState::Sensitive,
                    Ok((false, lines, notes, worktree_hash)) => DiffState::Ready { lines, notes, worktree_hash },
                    Err(e) => {
                        if this.failed(&e, cx) {
                            return;
                        }
                        match e.code.as_deref() {
                            Some("head_moved") => DiffState::Error("Not in the last commit"),
                            _ => DiffState::Error(model::diff_error(e.status)),
                        }
                    }
                };
                if let Some(o) = this.open.as_mut() {
                    o.state = state;
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn open_side(&mut self, side: Side, cx: &mut Context<Self>) {
        self.load_diff(side, None, false, true, cx);
    }

    fn close_diff(&mut self, cx: &mut Context<Self>) {
        self.open = None;
        self.diff_generation += 1;
        cx.notify();
    }

    // --- the last commit -------------------------------------------------------

    fn load_commit(&mut self, cx: &mut Context<Self>) {
        let (client, pane, root, generation) = (self.client.clone(), self.pane.clone(), self.root.clone(), self.generation);
        cx.spawn(async move |this, cx| {
            let r = off_thread(cx, async move { client.last_commit(&pane, &root).await }).await;
            let _ = this.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                match r {
                    Ok(c) => this.commit = Some(Ok(c)),
                    Err(e) => {
                        if this.failed(&e, cx) {
                            return;
                        }
                        this.commit = Some(Err("Could not load the commit"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn show_commit(&mut self, on: bool, cx: &mut Context<Self>) {
        self.showing_commit = on;
        self.open = None;
        if on {
            self.commit = None;
            self.load_commit(cx);
        }
        cx.notify();
    }

    fn commit_file_sensitive(&self, path: &str) -> bool {
        matches!(&self.commit, Some(Ok(LastCommit { commit: Some(c), .. })) if c.files.iter().any(|f| f.path == path && f.sensitive))
    }

    // --- actions ----------------------------------------------------------------

    fn notify_text(&mut self, text: &str, danger: bool, cx: &mut Context<Self>) {
        self.set_notice(text.to_string(), danger, None, cx);
    }

    fn set_notice(&mut self, text: String, danger: bool, undo: Option<(ChangeEntry, String, String)>, cx: &mut Context<Self>) {
        self.notices += 1;
        let id = self.notices;
        self.notice = Some(Notice { text, danger, undo, id });
        cx.notify();
        // Gone after a while, as the PWA's toasts go.
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(8)).await;
            let _ = this.update(cx, |this, cx| {
                if this.notice.as_ref().is_some_and(|n| n.id == id) {
                    this.notice = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// A stage, unstage or discard asked for from a row or the diff: a
    /// discard asks first; a sensitive file is asked about before a stage.
    fn run(&mut self, action: ChangeAction, entry: ChangeEntry, staged: bool, hunk: Option<(usize, String, String)>, revealed: bool, cx: &mut Context<Self>) {
        if action == ChangeAction::Discard {
            let known = self.open.as_ref().and_then(|o| match &o.state {
                DiffState::Ready { worktree_hash, .. } if o.commit.is_none() && o.side == Side::of(&entry, false) => worktree_hash.clone(),
                _ => None,
            });
            let needs = model::discard_needs_hash(&entry, hunk.is_some());
            let hash = if !needs || known.is_some() { Hash::Ready(known) } else { Hash::Loading };
            let loading = matches!(hash, Hash::Loading);
            self.confirm = Some(Confirm::Discard { entry: entry.clone(), hunk, hash, sending: false, problem: None, permanent: false });
            if loading {
                self.read_hash(entry, cx);
            }
            cx.notify();
            return;
        }
        if entry.sensitive && !revealed {
            self.confirm = Some(Confirm::Sensitive { action, entry, staged, hunk: hunk.map(|h| h.1) });
            cx.notify();
            return;
        }
        let req = ApplyRequest { path: entry.path.clone(), orig: entry.orig.clone(), hunk: hunk.map(|h| h.1), reveal: entry.sensitive, ..Default::default() };
        self.busy = true;
        cx.notify();
        let (client, pane, root) = (self.client.clone(), self.pane.clone(), self.root.clone());
        cx.spawn(async move |this, cx| {
            let r = client.apply_change(&pane, &root, action, &req).await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                match r {
                    Ok(_) => this.applied(&entry, staged, cx),
                    Err(e) => {
                        if this.failed(&e, cx) {
                            return;
                        }
                        let code = e.code.clone().unwrap_or_default();
                        if code.is_empty() || model::apply_stale(&code) {
                            this.refresh(cx);
                        }
                        let name = model::split_path(&entry.path).1.to_string();
                        let text = model::apply_refused(&code).map(str::to_string).unwrap_or_else(|| match action {
                            ChangeAction::Unstage => format!("Could not unstage {name}"),
                            _ => format!("Could not stage {name}"),
                        });
                        this.notify_text(&text, true, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Done: the side acted on may be gone, which is no news to tell.
    fn applied(&mut self, entry: &ChangeEntry, staged: bool, cx: &mut Context<Self>) {
        self.expect_gone = Some(Side::of(entry, staged));
        self.refresh(cx);
    }

    fn read_hash(&mut self, entry: ChangeEntry, cx: &mut Context<Self>) {
        let (client, pane, root) = (self.client.clone(), self.pane.clone(), self.root.clone());
        cx.spawn(async move |this, cx| {
            let r = client.file_hash(&pane, &root, &entry.path).await;
            let _ = this.update(cx, |this, cx| {
                let Some(Confirm::Discard { hash, .. }) = this.confirm.as_mut() else { return };
                *hash = match r {
                    Ok(h) if h.hash.is_some() => Hash::Ready(h.hash),
                    Ok(_) => Hash::Error("Too large to discard here; use the terminal"),
                    Err(e) if e.code.as_deref() == Some(ROOT_MOVED) => {
                        this.confirm = None;
                        this.failed(&e, cx);
                        return;
                    }
                    Err(e) if e.status == 404 => Hash::Error("File not found"),
                    Err(_) => Hash::Error("Could not read the file"),
                };
                cx.notify();
            });
        })
        .detach();
    }

    fn send_discard(&mut self, permanent: bool, cx: &mut Context<Self>) {
        let Some(Confirm::Discard { entry, hunk, hash, sending, problem, .. }) = self.confirm.as_mut() else { return };
        let Hash::Ready(base_hash) = hash else { return };
        *sending = true;
        *problem = None;
        let req = ApplyRequest {
            path: entry.path.clone(),
            orig: entry.orig.clone(),
            hunk: hunk.as_ref().map(|h| h.1.clone()),
            base_hash: base_hash.clone(),
            reveal: entry.sensitive,
            permanent,
        };
        let entry = entry.clone();
        cx.notify();
        let (client, pane, root) = (self.client.clone(), self.pane.clone(), self.root.clone());
        cx.spawn(async move |this, cx| {
            let r = client.apply_change(&pane, &root, ChangeAction::Discard, &req).await;
            let _ = this.update(cx, |this, cx| {
                match r {
                    Ok(res) => {
                        this.confirm = None;
                        this.applied(&entry, false, cx);
                        let (text, undo) = model::discarded_notice(&entry, res.trash_id.as_deref(), res.permanent);
                        let undo = res.trash_id.filter(|_| undo).map(|id| (entry.clone(), id, res.root.clone()));
                        this.set_notice(text, false, undo, cx);
                    }
                    Err(e) => {
                        if e.unauthorized() || e.code.as_deref() == Some(ROOT_MOVED) {
                            this.confirm = None;
                            this.failed(&e, cx);
                            return;
                        }
                        let code = e.code.clone().unwrap_or_default();
                        if e.unreachable() || model::apply_stale(&code) {
                            this.refresh(cx);
                        }
                        let Some(Confirm::Discard { sending, problem, permanent, .. }) = this.confirm.as_mut() else { return };
                        *sending = false;
                        if code == "cross_device" {
                            *permanent = true;
                        } else if e.unreachable() {
                            *problem = Some("It may have been discarded. Refresh to check.".into());
                        } else {
                            *problem = Some(model::apply_refused(&code).unwrap_or("Could not discard it").into());
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// A discard's Undo: the file back from the trash.
    fn undo(&mut self, entry: ChangeEntry, trash_id: String, root: String, cx: &mut Context<Self>) {
        self.notice = None;
        let (client, pane) = (self.client.clone(), self.pane.clone());
        cx.spawn(async move |this, cx| {
            let r = client.restore_file(&pane, &root, &trash_id, entry.sensitive).await;
            let _ = this.update(cx, |this, cx| {
                let name = model::split_path(&entry.path).1.to_string();
                match r {
                    Ok(()) => {
                        this.refresh(cx);
                        this.notify_text(&format!("Restored {name}"), false, cx);
                    }
                    Err(e) => {
                        if this.failed(&e, cx) {
                            return;
                        }
                        let text = match e.code.as_deref() {
                            Some("exists") => format!("{name} exists again, so it was not restored"),
                            _ => format!("Could not restore {name}"),
                        };
                        this.notify_text(&text, true, cx);
                    }
                }
            });
        })
        .detach();
    }
}

/// The colour of a status letter.
fn tone_color(code: &str, t: &Theme) -> Hsla {
    match model::tone(code) {
        Tone::Ok => t.ok,
        Tone::Danger => t.danger,
        Tone::Warn => t.warn,
        Tone::Info => t.info,
    }
}

fn action_icon(a: ChangeAction) -> &'static str {
    match a {
        ChangeAction::Stage => "plus",
        ChangeAction::Unstage => "minus",
        ChangeAction::Discard => "undo-2",
    }
}

const ROW_H: f32 = 28.;

impl GitPanel {
    fn header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.global::<Theme>().clone();
        let branch = self.changes.as_ref().and_then(|c| c.branch.clone());
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(u(6.))
            .h(u(40.))
            .px(u(10.))
            .border_b_1()
            .border_color(t.border)
            .child(icon("git-compare", 15., t.muted))
            .child(div().text_size(u(13.)).font_weight(gpui::FontWeight::SEMIBOLD).child(if self.showing_commit { "Last commit" } else { "Changes" }))
            .children(branch.map(|b| {
                div()
                    .flex()
                    .items_center()
                    .gap(u(4.))
                    .min_w_0()
                    .px(u(6.))
                    .py(u(1.))
                    .rounded(u(6.))
                    .bg(t.raised)
                    .text_size(u(11.))
                    .text_color(t.muted)
                    .child(icon("git-branch", 11., t.muted))
                    .child(div().truncate().child(crate::chat_view::visible_unsafe(&b)))
            }))
            .child(div().flex_1())
            .child(
                div()
                    .id("git-mode")
                    .px(u(6.))
                    .py(u(2.))
                    .rounded(u(6.))
                    .text_size(u(11.))
                    .text_color(t.muted)
                    .cursor_pointer()
                    .hover(|s| s.bg(t.raised).text_color(t.text))
                    .child(if self.showing_commit { "Back to changes" } else { "Last commit" })
                    .on_click(cx.listener(|this, _, _, cx| {
                        let on = !this.showing_commit;
                        this.show_commit(on, cx);
                    })),
            )
            .child(icon_btn("git-refresh", "refresh-cw", 26., 13., cx).on_click(cx.listener(|this, _, _, cx| this.refresh(cx))))
            .child(icon_btn("git-close", "x", 26., 14., cx).on_click(cx.listener(|_, _, _, cx| cx.emit(GitPanelEvent::Close))))
    }

    /// A message in the list's place.
    fn message(text: impl Into<SharedString>, t: &Theme) -> gpui::Div {
        div().px(u(14.)).py(u(12.)).text_size(u(13.)).text_color(t.muted).child(text.into())
    }

    fn changes_list(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = cx.global::<Theme>().clone();
        let Some(c) = self.changes.as_ref() else {
            return match self.error {
                Some(e) => Self::message(e, &t).text_color(t.danger).into_any_element(),
                None => Self::message("Loading…", &t).into_any_element(),
            };
        };
        if !c.is_repo {
            return Self::message(format!("Not a git repository: {}", crate::chat_view::visible_unsafe(&c.root)), &t).into_any_element();
        }
        if c.entries.is_empty() {
            return div()
                .flex()
                .flex_col()
                .gap(u(8.))
                .child(Self::message("No changes since the last commit", &t))
                .child(div().px(u(14.)).child(button("git-show-commit", "Show last commit", Kind::Plain, cx).on_click(cx.listener(|this, _, _, cx| this.show_commit(true, cx)))))
                .into_any_element();
        }
        let filtered = c.entries.len() > model::FILTER_MIN;
        let rows = self.rows.clone();
        let count = rows.len();
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .when(filtered, |d| {
                d.child(
                    div()
                        .flex_none()
                        .mx(u(10.))
                        .my(u(6.))
                        .px(u(8.))
                        .h(u(30.))
                        .flex()
                        .items_center()
                        .rounded(u(RADIUS_CONTROL))
                        .border_1()
                        .border_color(t.border)
                        .bg(t.input_bg)
                        .text_size(u(13.))
                        .child(self.filter.clone()),
                )
            })
            .when_some(self.error, |d, e| d.child(Self::message(e, &t).text_color(t.danger)))
            .when(c.truncated, |d| d.child(Self::message("Only the first 5000 changes are shown", &t)))
            .when(count == 0, |d| d.child(Self::message("No changes match", &t)))
            .child(
                uniform_list("git-rows", count, cx.processor(move |this, range: std::ops::Range<usize>, _w, cx| {
                    range.map(|i| this.row(i, &rows[i], cx)).collect::<Vec<_>>()
                }))
                .track_scroll(&self.list_scroll)
                .flex_1()
                .min_h_0(),
            )
            .into_any_element()
    }

    fn row(&self, i: usize, row: &Row, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = cx.global::<Theme>().clone();
        match row {
            Row::Group { label, count } => div()
                .id(("git-row", i))
                .h(u(ROW_H))
                .flex()
                .items_end()
                .pb(u(4.))
                .px(u(12.))
                .gap(u(6.))
                .text_size(u(11.))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(t.muted)
                .child(label.to_uppercase())
                .child(div().text_color(t.subtle).child(count.to_string()))
                .into_any_element(),
            Row::Item { entry, staged, code } => {
                let Some(e) = self.entry(*entry).cloned() else { return div().h(u(ROW_H)).into_any_element() };
                let side = Side::of(&e, *staged);
                let on = self.open.as_ref().is_some_and(|o| o.commit.is_none() && o.side == side);
                let (dir, name) = model::split_path(&e.path);
                let dir = match &e.orig {
                    Some(o) => format!("{o} → {dir}"),
                    None => dir.to_string(),
                };
                let actions = model::actions_of(&e, *staged, self.read_only, self.can_discard);
                let staged = *staged;
                let group: SharedString = "git-row".into();
                div()
                    .id(("git-row", i))
                    .group(group.clone())
                    .h(u(ROW_H))
                    .flex()
                    .items_center()
                    .gap(u(8.))
                    .px(u(12.))
                    .text_size(u(13.))
                    .cursor_pointer()
                    .when(on, |d| d.bg(t.selected))
                    .when(!on, |d| d.hover(|s| s.bg(t.hover)))
                    .child(div().w(u(12.)).flex_none().font_family(self.mono.clone()).font_weight(gpui::FontWeight::SEMIBOLD).text_color(tone_color(code, &t)).child(code.clone()))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_baseline()
                            .gap(u(6.))
                            .overflow_hidden()
                            .child(div().flex_none().text_color(t.text).child(crate::chat_view::visible_unsafe(name)))
                            .child(div().min_w_0().truncate().text_size(u(12.)).text_color(t.subtle).child(crate::chat_view::visible_unsafe(&dir))),
                    )
                    .when(e.sensitive, |d| d.child(icon("lock", 12., t.warn)))
                    .child(div().flex().flex_none().gap(u(2.)).opacity(0.).group_hover(group, |s| s.opacity(1.)).children(actions.into_iter().map(|a| {
                        let e = e.clone();
                        icon_btn(SharedString::from(format!("git-act-{i}-{}", a.as_str())), action_icon(a), 22., 13., cx)
                            .when(self.busy, |d| d.opacity(0.4))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                if !this.busy {
                                    this.run(a, e.clone(), staged, None, false, cx);
                                }
                            }))
                    })))
                    .on_click(cx.listener(move |this, _, _, cx| this.open_side(side.clone(), cx)))
                    .into_any_element()
            }
        }
    }

    fn commit_list(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = cx.global::<Theme>().clone();
        let c = match &self.commit {
            None => return Self::message("Loading…", &t).into_any_element(),
            Some(Err(e)) => return Self::message(*e, &t).text_color(t.danger).into_any_element(),
            Some(Ok(c)) => c,
        };
        if !c.is_repo {
            return Self::message(format!("Not a git repository: {}", crate::chat_view::visible_unsafe(&c.root)), &t).into_any_element();
        }
        let Some(info) = c.commit.clone() else { return Self::message("No commits yet", &t).into_any_element() };
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
        let message = if info.message.trim().is_empty() { "(no message)".to_string() } else { crate::chat_view::visible_unsafe(info.message.trim()).replace('↵', "\n") };
        let hash = info.hash.clone();
        let files = Rc::new(info.files.clone());
        let n = files.len();
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_none()
                    .px(u(12.))
                    .py(u(8.))
                    .flex()
                    .flex_col()
                    .gap(u(4.))
                    .border_b_1()
                    .border_color(t.border)
                    .child(div().text_size(u(13.)).text_color(t.text).child(message))
                    .child(
                        div()
                            .flex()
                            .gap(u(8.))
                            .text_size(u(11.))
                            .text_color(t.muted)
                            .child(div().font_family(self.mono.clone()).child(info.hash.chars().take(8).collect::<String>()))
                            .child(crate::chat_view::visible_unsafe(&info.author))
                            .child(ago((now - info.time).max(0))),
                    )
                    .when(info.parents.len() > 1, |d| d.child(div().text_size(u(11.)).text_color(t.muted).child("Merge: changes against the first parent"))),
            )
            .when(info.truncated, |d| d.child(Self::message("Only the first 5000 files are shown", &t)))
            .when(n == 0, |d| d.child(Self::message("No files changed", &t)))
            .child(
                uniform_list("git-commit-files", n, cx.processor(move |this, range: std::ops::Range<usize>, _w, cx| {
                    let t = cx.global::<Theme>().clone();
                    range
                        .map(|i| {
                            let f = &files[i];
                            let side = Side { path: f.path.clone(), orig: f.orig.clone(), staged: false };
                            let on = this.open.as_ref().is_some_and(|o| o.commit.as_deref() == Some(hash.as_str()) && o.side == side);
                            let (dir, name) = model::split_path(&f.path);
                            let hash = hash.clone();
                            div()
                                .id(("git-cfile", i))
                                .h(u(ROW_H))
                                .flex()
                                .items_center()
                                .gap(u(8.))
                                .px(u(12.))
                                .text_size(u(13.))
                                .cursor_pointer()
                                .when(on, |d| d.bg(t.selected))
                                .when(!on, |d| d.hover(|s| s.bg(t.hover)))
                                .child(div().w(u(12.)).flex_none().font_family(this.mono.clone()).text_color(tone_color(&f.status, &t)).child(f.status.clone()))
                                .child(div().flex_none().child(crate::chat_view::visible_unsafe(name)))
                                .child(div().min_w_0().truncate().text_size(u(12.)).text_color(t.subtle).child(crate::chat_view::visible_unsafe(dir)))
                                .when(f.sensitive, |d| d.child(icon("lock", 12., t.warn)))
                                .on_click(cx.listener(move |this, _, _, cx| this.load_diff(side.clone(), Some(hash.clone()), false, true, cx)))
                        })
                        .collect::<Vec<_>>()
                }))
                .flex_1()
                .min_h_0(),
            )
            .into_any_element()
    }

    fn notice_bar(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let t = cx.global::<Theme>().clone();
        let n = self.notice.as_ref()?;
        let undo = n.undo.clone();
        Some(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(u(8.))
                .m(u(8.))
                .px(u(10.))
                .py(u(6.))
                .rounded(u(RADIUS_CONTROL))
                .border_1()
                .border_color(if n.danger { t.danger.opacity(0.6) } else { t.border })
                .bg(t.raised)
                .text_size(u(12.))
                .text_color(if n.danger { t.danger } else { t.text })
                .child(div().flex_1().min_w_0().child(crate::chat_view::visible_unsafe(&n.text)))
                .children(undo.map(|(e, id, root)| {
                    div()
                        .id("git-undo")
                        .px(u(6.))
                        .rounded(u(5.))
                        .text_color(t.accent_text)
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .cursor_pointer()
                        .hover(|s| s.bg(t.hover))
                        .child("Undo")
                        .on_click(cx.listener(move |this, _, _, cx| this.undo(e.clone(), id.clone(), root.clone(), cx)))
                }))
                .into_any_element(),
        )
    }

    /// The box asked before acting, over the panel.
    fn confirm_box(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let t = cx.global::<Theme>().clone();
        let c = self.confirm.as_ref()?;
        let path = |p: &str| {
            let root = if self.root.ends_with('/') { self.root.clone() } else { format!("{}/", self.root) };
            crate::chat_view::visible_unsafe(&format!("{root}{p}"))
        };
        let cancel = button("git-cancel", "Cancel", Kind::Plain, cx).on_click(cx.listener(|this, _, _, cx| {
            this.confirm = None;
            cx.notify();
        }));
        let card = div().w(u(380.)).max_w(relative(0.94)).p(u(16.)).flex().flex_col().gap(u(10.)).rounded(u(10.)).border_1().border_color(t.border_strong).bg(t.raised).shadow_lg();
        let title = |s: String| div().text_size(u(15.)).font_weight(gpui::FontWeight::SEMIBOLD).child(s);
        let muted = |s: String| div().text_size(u(13.)).text_color(t.muted).child(s);
        let card = match c {
            // A second ask, never defaulting to the destructive button.
            Confirm::Discard { entry, sending, problem, permanent, .. } if *permanent => card
                .child(title("Delete permanently?".into()))
                .child(div().text_size(u(12.)).font_family(self.mono.clone()).text_color(t.text).child(path(&entry.path)))
                .child(muted("This file is on another file system than Termote's trash, so it cannot be moved there. Delete it permanently? This cannot be undone.".into()))
                .children(problem.clone().map(|p| div().text_size(u(13.)).text_color(t.danger).child(p)))
                .child(div().flex().justify_end().gap(u(8.)).child(cancel).child(
                    button("git-permanent", "Delete permanently", Kind::Danger, cx)
                        .when(*sending, |d| d.opacity(0.5))
                        .when(!*sending, |d| d.on_click(cx.listener(|this, _, _, cx| this.send_discard(true, cx)))),
                )),
            Confirm::Discard { entry, hunk, hash, sending, problem, .. } => {
                let (ttl, what, label) = model::discard_words(entry, hunk.is_some());
                let ready = matches!(hash, Hash::Ready(_)) && !*sending;
                card.child(title(ttl))
                    .child(div().text_size(u(12.)).font_family(self.mono.clone()).text_color(t.text).child(path(&entry.path)))
                    .children(hunk.as_ref().map(|h| div().text_size(u(12.)).font_family(self.mono.clone()).text_color(t.muted).child(h.2.clone())))
                    .child(muted(what.into()))
                    .when(entry.sensitive, |d| d.child(div().text_size(u(13.)).text_color(t.warn).child("This is a sensitive file")))
                    .children(match hash {
                        Hash::Error(e) => Some(div().text_size(u(13.)).text_color(t.danger).child(*e)),
                        _ => None,
                    })
                    .children(problem.clone().map(|p| div().text_size(u(13.)).text_color(t.danger).child(p)))
                    .child(div().flex().justify_end().gap(u(8.)).child(cancel).child(
                        button("git-discard", label, Kind::Danger, cx)
                            .when(!ready, |d| d.opacity(0.5))
                            .when(ready, |d| d.on_click(cx.listener(|this, _, _, cx| this.send_discard(false, cx)))),
                    ))
            }
            Confirm::Sensitive { action, entry, .. } => {
                let (ttl, ok) = match action {
                    ChangeAction::Unstage => ("Unstage a sensitive file?", "Unstage"),
                    _ => ("Stage a sensitive file?", "Stage"),
                };
                card.child(title(ttl.into()))
                    .child(muted(format!("{} may contain secrets.", crate::chat_view::visible_unsafe(&entry.path))))
                    .child(div().flex().justify_end().gap(u(8.)).child(cancel).child(button("git-ask-ok", ok, Kind::Primary, cx).on_click(cx.listener(
                        |this, _, _, cx| {
                            if let Some(Confirm::Sensitive { action, entry, staged, hunk }) = this.confirm.take() {
                                let hunk = hunk.map(|id| (0, id, String::new()));
                                this.run(action, entry, staged, hunk, true, cx);
                            }
                        },
                    ))))
            }
            Confirm::Reveal => card
                .child(title("Show this file?".into()))
                .child(muted("This file may contain secrets. Show its contents?".into()))
                .child(div().flex().justify_end().gap(u(8.)).child(cancel).child(button("git-reveal", "Show", Kind::Primary, cx).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.confirm = None;
                        if let Some(o) = this.open.as_ref() {
                            let (side, commit) = (o.side.clone(), o.commit.clone());
                            this.load_diff(side, commit, true, true, cx);
                        }
                    },
                )))),
        };
        Some(
            div()
                .id("git-confirm")
                .occlude()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .bg(t.overlay)
                .child(card)
                .into_any_element(),
        )
    }
}

impl Render for GitPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.global::<Theme>().clone();
        let has_diff = self.open.is_some();
        let list = if self.showing_commit { self.commit_list(cx) } else { self.changes_list(cx) };
        div()
            .id("git-panel")
            .track_focus(&self.focus)
            .relative()
            .h_full()
            .flex_none()
            .flex()
            .bg(t.surface)
            .border_l_1()
            .border_color(t.border)
            .map(|d| if has_diff { d.w(relative(0.62)).min_w(u(620.)) } else { d.w(u(340.)) })
            .child(
                div()
                    .h_full()
                    .flex()
                    .flex_col()
                    .map(|d| if has_diff { d.w(u(300.)).flex_none().border_r_1().border_color(t.border) } else { d.flex_1().min_w_0() })
                    .child(self.header(cx))
                    .child(list)
                    .children(self.notice_bar(cx)),
            )
            .when(has_diff, |d| d.child(self.diff_view(cx)))
            .children(self.confirm_box(cx))
    }
}

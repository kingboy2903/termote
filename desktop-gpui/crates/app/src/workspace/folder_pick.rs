//! The New tab dialog's start folder (POST /api/mux/tabs cwd, offered only
//! while caps.tabCwd says the server takes one). "Change…" opens a picker
//! in the dialog that browses folders through the Files routes, which list
//! only under a pane's root or a Place (never an arbitrary path): this
//! session's folder (one of its panes) and the server's Places. A path typed
//! into its field is browsed when it lies under one of those, else taken as
//! is: the server checks it when the tab is made (resolveTabCwd) and the
//! dialog stays open with its refusal.

use super::*;
use crate::text_input::{TextInput, TextInputEvent};
use crate::theme::RADIUS_CONTROL;
use crate::ui::{Kind, button, icon, tip, u};
use gpui::{AnyElement, ClickEvent, ScrollStrategy, UniformListScrollHandle, uniform_list};
use std::ops::Range;
use termote_client::files::{FilesTarget, Place, join_path, parent_path};

/// The recent folders offered in the picker, newest first.
const RECENT_MAX: usize = 5;

/// What the dialog holds about the start folder.
#[derive(Default)]
pub(super) struct StartFolder {
    /// The folder picked (absolute, or ~/… as typed); None: the session's.
    pub chosen: Option<String>,
    /// Why the server refused the folder, under the Starts in line.
    pub error: Option<&'static str>,
    /// The tab is being made in the chosen folder (the dialog waits).
    pub creating: bool,
    /// Folders new tabs started in, newest first (this run only).
    pub recent: Vec<String>,
    pub picker: Option<Picker>,
    /// Focus the picker's path field at the next render.
    pub focus_path: bool,
}

/// Where the picker browses: this session's folder (through one of its
/// panes) or a Place.
#[derive(Clone, PartialEq)]
pub(super) enum Source {
    Session { pane: String },
    Place(Place),
}

impl Source {
    fn label(&self) -> String {
        match self {
            Source::Session { .. } => "This session".into(),
            Source::Place(p) => p.name.clone(),
        }
    }
}

pub(super) struct Picker {
    source: Source,
    /// The session's pane, through which a Place is read too.
    pane: String,
    places: Vec<Place>,
    /// The folder shown, under the source's root ("" is the root).
    rel: String,
    /// The source's root as the server resolved it, once read.
    root: Option<String>,
    entries: Vec<String>,
    truncated: bool,
    loading: bool,
    error: Option<&'static str>,
    sel: usize,
    path: Entity<TextInput>,
    _sub: Subscription,
    scroll: UniformListScrollHandle,
    /// Bumped per listing: a slower, older answer is dropped.
    seq: u64,
}

/// The separator of a root the server gave ("C:\x" on Windows).
fn sep_of(root: &str) -> char {
    if root.contains('\\') && !root.contains('/') { '\\' } else { '/' }
}

/// The absolute folder of `rel` (a files path, "/"-separated) under root.
pub(super) fn abs_path(root: &str, rel: &str) -> String {
    if rel.is_empty() {
        return root.to_string();
    }
    let sep = sep_of(root);
    let base = root.trim_end_matches(sep);
    format!("{base}{sep}{}", rel.replace('/', &sep.to_string()))
}

/// The files path of `abs` under root, if it lies there ("" is the root).
pub(super) fn rel_under(root: &str, abs: &str) -> Option<String> {
    let sep = sep_of(root);
    let (root, abs) = (root.trim_end_matches(sep), abs.trim().trim_end_matches(sep));
    let fold = sep == '\\';
    let same = |a: &str, b: &str| if fold { a.eq_ignore_ascii_case(b) } else { a == b };
    if same(abs, root) {
        return Some(String::new());
    }
    let head = abs.get(..root.len())?;
    let rest = abs.get(root.len()..)?;
    (same(head, root) && rest.starts_with(sep)).then(|| rest[1..].replace(sep, "/"))
}

/// A folder as shown: a home folder (/home/<user>, /Users/<user>, /root,
/// C:\Users\<user>) written ~. Only for show: what is sent is the path.
pub(super) fn display_path(p: &str) -> String {
    let p = p.trim();
    for prefix in ["/home/", "/Users/"] {
        if let Some(rest) = p.strip_prefix(prefix) {
            let (user, tail) = rest.split_once('/').map(|(u, t)| (u, Some(t))).unwrap_or((rest, None));
            if !user.is_empty() {
                return match tail {
                    Some(t) if !t.is_empty() => format!("~/{t}"),
                    _ => "~".into(),
                };
            }
        }
    }
    if p == "/root" {
        return "~".into();
    }
    if let Some(rest) = p.strip_prefix("/root/") {
        return format!("~/{rest}");
    }
    let low = p.to_ascii_lowercase();
    if low.len() > 9 && low[1..].starts_with(":\\users\\") {
        let rest = &p[9..];
        return match rest.split_once('\\') {
            Some((_, t)) if !t.is_empty() => format!("~\\{t}"),
            _ => "~".into(),
        };
    }
    p.to_string()
}

/// The breadcrumb of a folder: the source's label at the root, then each
/// folder down to rel, each with the files path it opens.
pub(super) fn crumbs(root_label: &str, rel: &str) -> Vec<(String, String)> {
    let mut out = vec![(root_label.to_string(), String::new())];
    let mut at = String::new();
    for part in rel.split('/').filter(|p| !p.is_empty()) {
        at = join_path(&at, part);
        out.push((part.to_string(), at.clone()));
    }
    out
}

/// What a refused folder tells the user (server/mux_tab_cwd.go codes).
pub(super) fn cwd_error_text(code: Option<&str>) -> Option<&'static str> {
    Some(match code? {
        "invalid_cwd" => "Use a full path: /…, ~/… (or X:\\… on Windows).",
        "not_found" => "That folder does not exist.",
        "not_directory" => "That is a file, not a folder.",
        "not_allowed" => "A tab cannot start there (system, secret and git folders are refused).",
        "busy" => "The folder did not answer in time. Try again.",
        "unsupported" => "This server cannot start a tab in another folder.",
        "view_only" => "This device may only view.",
        _ => return None,
    })
}

/// A path typed into the picker's field: under which known root it lies
/// (index into roots) and its files path there, if any.
fn locate(roots: &[String], typed: &str) -> Option<(usize, String)> {
    roots.iter().enumerate().find_map(|(i, r)| rel_under(r, typed).map(|rel| (i, rel)))
}

/// Adds a folder to the recent list (newest first, once, at most 5).
fn remember(recent: &mut Vec<String>, dir: &str) {
    recent.retain(|r| r != dir);
    recent.insert(0, dir.to_string());
    recent.truncate(RECENT_MAX);
}

impl Workspace {
    /// Whether the dialog may offer another folder.
    pub(super) fn can_pick_folder(&self) -> bool {
        self.snapshot.as_ref().is_some_and(|s| s.caps.tab_cwd && s.caps.can_write())
    }

    /// The folder the dialog opened with: the session's (recent kept).
    pub(super) fn reset_start_folder(&mut self) {
        let recent = std::mem::take(&mut self.start_folder.recent);
        self.start_folder = StartFolder { recent, ..Default::default() };
    }

    /// The folder to send with the new tab, when one was picked.
    pub(super) fn chosen_cwd(&self) -> Option<String> {
        self.start_folder.chosen.clone().filter(|c| !c.trim().is_empty())
    }

    /// The session's pane the picker reads through: the one whose folder
    /// the dialog shows (new_tab::session_folder), else the first.
    fn session_pane(&self, gid: &str) -> Option<String> {
        let g = self.snapshot.as_ref()?.groups.iter().find(|g| g.id == gid)?;
        let panes = || g.tabs.iter().flat_map(|t| t.panes.first());
        panes()
            .find(|p| p.process.as_ref().is_some_and(|pr| !pr.cwd.is_empty()))
            .or_else(|| panes().next())
            .map(|p| p.id.clone())
    }

    fn open_folder_picker(&mut self, cx: &mut Context<Self>) {
        let gid = match &self.dialog {
            Some(Dialog::NewTab(g)) => g.clone(),
            _ => return,
        };
        let Some(pane) = self.session_pane(&gid) else {
            self.start_folder.error = Some("This session has no pane to browse from.");
            cx.notify();
            return;
        };
        let path = cx.new(|cx| TextInput::new(cx, "A folder's full path, then Enter", false));
        let sub = cx.subscribe(&path, |this, _, ev: &TextInputEvent, cx| match ev {
            TextInputEvent::Submit => this.folder_path_submit(cx),
            TextInputEvent::Cancel => {
                this.start_folder.picker = None;
                cx.notify();
            }
            TextInputEvent::Changed | TextInputEvent::Tab(_) => {}
        });
        self.start_folder.picker = Some(Picker {
            source: Source::Session { pane: pane.clone() },
            pane,
            places: Vec::new(),
            rel: String::new(),
            root: None,
            entries: Vec::new(),
            truncated: false,
            loading: false,
            error: None,
            sel: 0,
            path,
            _sub: sub,
            scroll: UniformListScrollHandle::new(),
            seq: 0,
        });
        self.start_folder.error = None;
        self.start_folder.focus_path = true;
        // The pane's own folder first (the tree's dir under its root).
        self.load_folder(String::new(), true, cx);
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let places = client.places().await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                if let Some(p) = this.start_folder.picker.as_mut() {
                    p.places = places;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Lists the folders of `rel` under the picker's source; follow_dir: go
    /// on to the pane's own folder once the root is read.
    fn load_folder(&mut self, rel: String, follow_dir: bool, cx: &mut Context<Self>) {
        let Some(p) = self.start_folder.picker.as_mut() else { return };
        p.seq += 1;
        p.loading = true;
        p.error = None;
        let seq = p.seq;
        // A Place is read through the session's pane: the route names one.
        let target = match &p.source {
            Source::Session { pane } => FilesTarget { pane: pane.clone(), place: None },
            Source::Place(place) => FilesTarget { pane: p.pane.clone(), place: Some(place.id.clone()) },
        };
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let tree = client.files_tree(&target, &rel, false).await;
            let _ = this.update(cx, |this, cx| {
                let Some(p) = this.start_folder.picker.as_mut().filter(|p| p.seq == seq) else { return };
                p.loading = false;
                match tree {
                    Ok(t) => {
                        let mut dirs: Vec<String> = t.entries.iter().filter(|e| e.is_dir()).map(|e| e.name.clone()).collect();
                        dirs.sort_by_key(|d| d.to_lowercase());
                        p.root = Some(t.root.clone());
                        p.rel = t.path.clone();
                        p.entries = dirs;
                        p.truncated = t.truncated;
                        p.sel = 0;
                        p.scroll.scroll_to_item(0, ScrollStrategy::Top);
                        let shown = abs_path(&t.root, &t.path);
                        p.path.update(cx, |i, cx| i.set_text(shown, cx));
                        if follow_dir {
                            if let Some(d) = t.dir.filter(|d| !d.is_empty() && *d != t.path) {
                                this.load_folder(d, false, cx);
                            }
                        }
                    }
                    Err(_) => p.error = Some("This folder could not be listed."),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn picker_open(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(p) = self.start_folder.picker.as_ref() else { return };
        let Some(name) = p.entries.get(i) else { return };
        let rel = join_path(&p.rel, name);
        self.load_folder(rel, false, cx);
    }

    fn picker_go(&mut self, rel: String, cx: &mut Context<Self>) {
        self.load_folder(rel, false, cx);
    }

    fn picker_source(&mut self, source: Source, cx: &mut Context<Self>) {
        let Some(p) = self.start_folder.picker.as_mut() else { return };
        if p.source == source {
            return;
        }
        let session = matches!(source, Source::Session { .. });
        p.source = source;
        p.root = None;
        p.entries.clear();
        self.load_folder(String::new(), session, cx);
    }

    /// Enter in the path field: the folder highlighted when the field still
    /// shows the folder listed; a path under a known root is browsed; any
    /// other is taken as typed (the server checks it when the tab is made).
    fn folder_path_submit(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.start_folder.picker.as_ref() else { return };
        let typed = p.path.read(cx).text().trim().to_string();
        let shown = p.root.as_deref().map(|r| abs_path(r, &p.rel));
        if typed.is_empty() || shown.as_deref() == Some(typed.as_str()) {
            if !p.entries.is_empty() {
                let i = p.sel;
                self.picker_open(i, cx);
            }
            return;
        }
        // Under this source's root, or a Place's.
        let mut roots: Vec<(Source, String)> = Vec::new();
        if let Some(r) = &p.root {
            roots.push((p.source.clone(), r.clone()));
        }
        roots.extend(p.places.iter().map(|pl| (Source::Place(pl.clone()), pl.path.clone())));
        let paths: Vec<String> = roots.iter().map(|(_, r)| r.clone()).collect();
        if let Some((i, rel)) = locate(&paths, &typed) {
            let source = roots[i].0.clone();
            if let Some(p) = self.start_folder.picker.as_mut() {
                if p.source != source {
                    p.source = source;
                    p.root = None;
                }
            }
            self.load_folder(rel, false, cx);
            return;
        }
        self.start_folder.chosen = Some(typed);
        self.start_folder.picker = None;
        self.start_folder.error = None;
        cx.notify();
    }

    /// "Use this folder": the folder listed becomes the tab's.
    fn use_listed_folder(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.start_folder.picker.as_ref() else { return };
        let Some(root) = &p.root else { return };
        self.start_folder.chosen = Some(abs_path(root, &p.rel));
        self.start_folder.picker = None;
        self.start_folder.error = None;
        cx.notify();
    }

    /// Up and Down move in the picker's list while it is open.
    pub(super) fn folder_pick_key(&mut self, step: isize, cx: &mut Context<Self>) -> bool {
        let Some(p) = self.start_folder.picker.as_mut() else { return false };
        let n = p.entries.len() as isize;
        if n > 0 {
            p.sel = ((p.sel as isize + step).rem_euclid(n)) as usize;
            p.scroll.scroll_to_item(p.sel, ScrollStrategy::Nearest);
            cx.notify();
        }
        true
    }

    /// Focuses the picker's path field when it just opened (at render).
    pub(super) fn apply_folder_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.start_folder.focus_path) {
            return;
        }
        if let Some(p) = &self.start_folder.picker {
            window.focus(&p.path.focus_handle(cx), cx);
        }
    }

    /// The tab was made in `dir`: it joins the recent folders.
    pub(super) fn folder_used(&mut self, dir: &str) {
        remember(&mut self.start_folder.recent, dir);
    }

    /// The Starts in line: the session's folder (or the one picked), with
    /// Change… and Reset where the server takes a folder, the server's
    /// refusal, and the picker while it is open.
    pub(super) fn starts_in_view(&self, guess: Option<String>, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let mono = self.settings.font_family.clone();
        let sf = &self.start_folder;
        if !self.can_pick_folder() {
            return div()
                .id("starts-in")
                .flex()
                .items_center()
                .gap(u(6.))
                .min_w_0()
                .text_size(u(12.))
                .text_color(t.muted)
                .child(icon("folder", 14., t.muted))
                .child(div().flex_none().child("Starts in this session's folder"))
                .children(guess.map(|f| div().min_w_0().truncate().font_family(mono.clone()).text_color(t.text).child(display_path(&f))))
                .tooltip(tip("This server opens a new tab in its session's folder; it cannot start one elsewhere."))
                .into_any_element();
        }
        let (label, shown) = match &sf.chosen {
            Some(c) => ("Starts in", Some(c.clone())),
            None => ("Starts in this session's folder", guess),
        };
        let line = div()
            .flex()
            .items_center()
            .gap(u(6.))
            .min_w_0()
            .text_size(u(12.))
            .text_color(t.muted)
            .child(icon("folder", 14., t.muted))
            .child(div().flex_none().child(label))
            .children(shown.map(|f| div().min_w_0().flex_1().truncate().font_family(mono.clone()).text_color(t.text).child(display_path(&f))))
            .when(sf.picker.is_none(), |d| {
                d.child(button("folder-change", "Change…", Kind::Plain, cx).on_click(cx.listener(|this, _, _, cx| this.open_folder_picker(cx))))
            })
            .when(sf.chosen.is_some(), |d| {
                d.child(button("folder-reset", "Reset", Kind::Plain, cx).on_click(cx.listener(|this, _, _, cx| {
                    this.start_folder.chosen = None;
                    this.start_folder.error = None;
                    cx.notify();
                })))
            });
        div()
            .flex()
            .flex_col()
            .gap(u(6.))
            .child(line)
            .children(sf.error.map(|e| div().text_size(u(12.)).text_color(t.danger).child(e)))
            .children(sf.picker.as_ref().map(|p| self.picker_view(p, t, cx)))
            .into_any_element()
    }

    fn picker_view(&self, p: &Picker, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let mut sources = vec![Source::Session { pane: p.pane.clone() }];
        sources.extend(p.places.iter().cloned().map(Source::Place));
        let chips = (sources.len() > 1).then(|| {
            div().flex().flex_wrap().gap(u(4.)).children(sources.into_iter().enumerate().map(|(i, s)| {
                let on = s == p.source;
                div()
                    .id(("folder-source", i))
                    .px(u(8.))
                    .py(u(2.))
                    .rounded(u(RADIUS_CONTROL))
                    .border_1()
                    .text_size(u(12.))
                    .cursor_pointer()
                    .map(|d| if on { d.border_color(t.accent.opacity(0.5)).bg(t.accent_soft).text_color(t.text) } else { d.border_color(t.border).text_color(t.muted).hover(|s| s.bg(t.surface)) })
                    .child(s.label())
                    .on_click(cx.listener(move |this, _, _, cx| this.picker_source(s.clone(), cx)))
            }))
        });
        let trail = crumbs(&p.source.label(), &p.rel);
        let last = trail.len() - 1;
        let crumb_row = div()
            .flex()
            .items_center()
            .gap(u(2.))
            .min_w_0()
            .text_size(u(12.))
            .child(
                div()
                    .id("folder-up")
                    .flex_none()
                    .p(u(3.))
                    .rounded(u(4.))
                    .when(p.rel.is_empty(), |d| d.opacity(0.4))
                    .when(!p.rel.is_empty(), |d| d.cursor_pointer().hover(|s| s.bg(t.surface)))
                    .child(icon("arrow-left", 13., t.muted))
                    .tooltip(tip("Up one folder"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        let Some(p) = this.start_folder.picker.as_ref() else { return };
                        if !p.rel.is_empty() {
                            let up = parent_path(&p.rel).to_string();
                            this.picker_go(up, cx);
                        }
                    })),
            )
            .children(trail.into_iter().enumerate().map(|(i, (name, rel))| {
                div()
                    .id(("folder-crumb", i))
                    .flex()
                    .items_center()
                    .min_w_0()
                    .when(i > 0, |d| d.child(div().px(u(2.)).text_color(t.subtle).child("/")))
                    .child(
                        div()
                            .truncate()
                            .px(u(3.))
                            .rounded(u(4.))
                            .map(|d| if i == last { d.text_color(t.text) } else { d.text_color(t.muted).cursor_pointer().hover(|s| s.bg(t.surface)) })
                            .child(name),
                    )
                    .when(i != last, |d| d.on_click(cx.listener(move |this, _, _, cx| this.picker_go(rel.clone(), cx))))
            }));
        let n = p.entries.len();
        let list: AnyElement = if p.loading && n == 0 {
            div().h(u(150.)).p(u(8.)).text_size(u(12.)).text_color(t.muted).child("Loading…").into_any_element()
        } else if let Some(e) = p.error {
            div().h(u(150.)).p(u(8.)).text_size(u(12.)).text_color(t.danger).child(e).into_any_element()
        } else if n == 0 {
            div().h(u(150.)).p(u(8.)).text_size(u(12.)).text_color(t.muted).child("No folders in here.").into_any_element()
        } else {
            uniform_list("folder-pick-list", n, cx.processor(|this, range, _, cx| this.folder_rows(range, cx)))
                .track_scroll(&p.scroll)
                .h(u(150.))
                .into_any_element()
        };
        let recent = (!self.start_folder.recent.is_empty()).then(|| {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(u(4.))
                .text_size(u(12.))
                .child(div().text_color(t.subtle).child("Recent"))
                .children(self.start_folder.recent.iter().enumerate().map(|(i, dir)| {
                    let pick = dir.clone();
                    div()
                        .id(("folder-recent", i))
                        .max_w(u(220.))
                        .truncate()
                        .px(u(6.))
                        .py(u(1.))
                        .rounded(u(RADIUS_CONTROL))
                        .border_1()
                        .border_color(t.border)
                        .text_color(t.muted)
                        .cursor_pointer()
                        .hover(|s| s.bg(t.surface).text_color(t.text))
                        .child(display_path(dir))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.start_folder.chosen = Some(pick.clone());
                            this.start_folder.picker = None;
                            this.start_folder.error = None;
                            cx.notify();
                        }))
                }))
        });
        let note = p.truncated.then(|| div().text_size(u(11.)).text_color(t.subtle).child("Only the first 5000 entries are listed."));
        div()
            .flex()
            .flex_col()
            .gap(u(6.))
            .p(u(8.))
            .rounded(u(6.))
            .border_1()
            .border_color(t.border)
            .bg(t.surface)
            .children(chips)
            .child(crumb_row)
            .child(p.path.clone())
            .child(div().rounded(u(4.)).border_1().border_color(t.border).bg(t.input_bg).child(list))
            .children(note)
            .children(recent)
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(button("folder-cancel", "Cancel", Kind::Plain, cx).on_click(cx.listener(|this, _, _, cx| {
                        this.start_folder.picker = None;
                        cx.notify();
                    })))
                    .child(
                        button("folder-use", "Use this folder", Kind::Primary, cx)
                            .when(p.root.is_none(), |b| b.opacity(0.5))
                            .on_click(cx.listener(|this, _, _, cx| this.use_listed_folder(cx))),
                    ),
            )
            .into_any_element()
    }

    fn folder_rows(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = cx.global::<Theme>().clone();
        let Some(p) = self.start_folder.picker.as_ref() else { return Vec::new() };
        let sel = p.sel;
        range
            .filter_map(|i| p.entries.get(i).cloned().map(|name| (i, name)))
            .map(|(i, name)| {
                let on = i == sel;
                div()
                    .id(("folder-row", i))
                    .h(u(26.))
                    .px(u(8.))
                    .flex()
                    .items_center()
                    .gap(u(6.))
                    .text_size(u(13.))
                    .cursor_pointer()
                    .map(|d| if on { d.bg(t.accent_soft).text_color(t.text) } else { d.text_color(t.muted).hover(|s| s.bg(t.surface)) })
                    .child(icon("folder", 14., if on { t.accent } else { t.muted }))
                    .child(div().min_w_0().truncate().child(name))
                    .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                        if ev.click_count() >= 2 {
                            this.picker_open(i, cx);
                        } else if let Some(p) = this.start_folder.picker.as_mut() {
                            p.sel = i;
                            cx.notify();
                        }
                    }))
                    .into_any_element()
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_under_a_root() {
        assert_eq!(abs_path("/home/me/repo", ""), "/home/me/repo");
        assert_eq!(abs_path("/home/me/repo/", "src/app"), "/home/me/repo/src/app");
        assert_eq!(abs_path("C:\\work\\repo", "src/app"), "C:\\work\\repo\\src\\app");
        assert_eq!(rel_under("/home/me/repo", "/home/me/repo/src/").as_deref(), Some("src"));
        assert_eq!(rel_under("/home/me/repo", "/home/me/repo").as_deref(), Some(""));
        assert_eq!(rel_under("/home/me/repo", "/home/me/repository"), None);
        assert_eq!(rel_under("/home/me/repo", "/etc"), None);
        assert_eq!(rel_under("C:\\Work\\Repo", "c:\\work\\repo\\a\\b").as_deref(), Some("a/b"));
        let roots = vec!["/home/me/repo".to_string(), "/srv/notes".to_string()];
        assert_eq!(locate(&roots, "/srv/notes/2026"), Some((1, "2026".into())));
        assert_eq!(locate(&roots, "/tmp"), None);
    }

    #[test]
    fn home_is_shown_as_tilde() {
        assert_eq!(display_path("/home/me/repo"), "~/repo");
        assert_eq!(display_path("/home/me"), "~");
        assert_eq!(display_path("/Users/me/src/x"), "~/src/x");
        assert_eq!(display_path("/root/a"), "~/a");
        assert_eq!(display_path("C:\\Users\\me\\w\\x"), "~\\w\\x");
        assert_eq!(display_path("/srv/data"), "/srv/data");
        assert_eq!(display_path("~/src"), "~/src");
    }

    #[test]
    fn breadcrumb_of_a_folder() {
        assert_eq!(crumbs("This session", ""), vec![("This session".to_string(), String::new())]);
        assert_eq!(
            crumbs("notes", "a/b"),
            vec![("notes".to_string(), String::new()), ("a".to_string(), "a".to_string()), ("b".to_string(), "a/b".to_string())]
        );
    }

    #[test]
    fn refusals_in_words() {
        assert_eq!(cwd_error_text(Some("not_found")), Some("That folder does not exist."));
        assert!(cwd_error_text(Some("not_allowed")).unwrap().contains("git"));
        assert_eq!(cwd_error_text(Some("too_many_tabs")), None);
        assert_eq!(cwd_error_text(None), None);
    }

    #[test]
    fn recent_folders_newest_first_once() {
        let mut r = Vec::new();
        for d in ["/a", "/b", "/a", "/c", "/d", "/e", "/f"] {
            remember(&mut r, d);
        }
        assert_eq!(r, ["/f", "/e", "/d", "/c", "/a"]);
    }
}

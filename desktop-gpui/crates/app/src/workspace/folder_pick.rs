//! The New tab dialog's start folder (POST /api/mux/tabs cwd, offered only
//! while caps.tabCwd says the server takes one). "Change…" opens a picker
//! in the dialog. With caps.folders (GET /api/mux/folders) it browses any
//! folder: Home, Up, the drives, a breadcrumb, a folder's sub-folders and a
//! path field. A server without that route is browsed through the Files
//! routes, which list only under a pane's root or a Place: this session's
//! folder and the server's Places; a path typed outside them is taken as
//! is. Either way the server checks the folder when the tab is made
//! (resolveTabCwd) and the dialog stays open with its refusal.

use super::*;
use crate::text_input::{TextInput, TextInputEvent};
use crate::theme::RADIUS_CONTROL;
use crate::ui::{Kind, button, icon, tip, tip_text, u};
use gpui::{
    Animation, AnimationExt, AnyElement, ClickEvent, Div, Hsla, ScrollStrategy, Stateful, Transformation, UniformListScrollHandle,
    percentage,
    uniform_list,
};
use std::ops::Range;
use termote_client::files::{FilesTarget, Place, join_path, parent_path};
use termote_client::folders::{FolderEntry, FolderList};

/// The recent folders offered in the picker, newest first.
const RECENT_MAX: usize = 5;
/// The list's height in the dialog.
const LIST_H: f32 = 180.;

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

/// What the picker browses with.
enum Mode {
    /// Any folder, through the folder list route.
    Folders(Browser),
    /// The session's folder tree and the Places, through the Files routes.
    Files(FilesBrowse),
}

pub(super) struct Picker {
    mode: Mode,
    /// The folder shown, or a path typed to go to.
    path: Entity<TextInput>,
    _sub: Subscription,
    scroll: UniformListScrollHandle,
}

// --- any folder (GET /api/mux/folders) ---------------------------------------

/// The folder list route's state: the folder shown and its sub-folders.
/// Its methods hold no GPUI state, so they are tested as they are.
#[derive(Default)]
pub(super) struct Browser {
    /// The folder shown, as the server resolved it ("" before the first).
    path: String,
    /// Its parent ("" at a root).
    parent: String,
    home: String,
    /// "/" or the drives (Windows).
    roots: Vec<String>,
    /// Visible sub-folders first, then the dot-named ones (the server's order).
    entries: Vec<FolderEntry>,
    truncated: bool,
    loading: bool,
    /// The last listing was refused: why (its list is not shown).
    error: Option<&'static str>,
    /// The sub-folder picked in the list, if any.
    sel: Option<usize>,
    /// Bumped per listing: a slower, older answer is dropped.
    seq: u64,
}

impl Browser {
    /// A listing starts: its answer must carry the number returned.
    fn begin(&mut self) -> u64 {
        self.seq += 1;
        self.loading = true;
        self.seq
    }

    /// A listing's answer (Err: the server's code). false: an older one,
    /// dropped. A refusal keeps the folder shown but no list, so a typed
    /// path's error never sits over another folder's folders.
    fn finish(&mut self, seq: u64, res: Result<FolderList, Option<String>>) -> bool {
        if seq != self.seq {
            return false;
        }
        self.loading = false;
        self.sel = None;
        match res {
            Ok(l) => {
                self.path = l.path;
                self.parent = l.parent;
                self.home = l.home;
                if !l.roots.is_empty() {
                    self.roots = l.roots;
                }
                self.entries = l.folders;
                self.truncated = l.truncated;
                self.error = None;
            }
            Err(code) => {
                self.entries.clear();
                self.truncated = false;
                self.error = Some(folder_error_text(code.as_deref()));
            }
        }
        true
    }

    /// Up or Down in the list (from none: Down the first, Up the last).
    fn step(&mut self, step: isize) -> Option<usize> {
        let n = self.entries.len() as isize;
        if n == 0 {
            return None;
        }
        let at = match self.sel {
            Some(i) => (i as isize + step).rem_euclid(n),
            None if step < 0 => n - 1,
            None => 0,
        } as usize;
        self.sel = Some(at);
        self.sel
    }

    /// The folder a listed entry opens.
    fn opened(&self, i: usize) -> Option<String> {
        self.entries.get(i).map(|e| join_dir(&self.path, &e.name))
    }

    /// The folder "Use" picks: the sub-folder picked, else the folder shown;
    /// none while nothing is listed or the last listing was refused.
    fn use_target(&self) -> Option<String> {
        if self.path.is_empty() || self.error.is_some() {
            return None;
        }
        match self.sel {
            Some(i) => self.opened(i),
            None => Some(self.path.clone()),
        }
    }

    /// The Use button's words: which folder it picks.
    fn use_label(&self) -> String {
        match self.sel.and_then(|i| self.entries.get(i)) {
            Some(e) => format!("Use {}", short_name(&e.name, 28)),
            None => "Use this folder".into(),
        }
    }
}

/// A name cut to `max` characters with an ellipsis.
fn short_name(name: &str, max: usize) -> String {
    if name.chars().count() <= max { name.to_string() } else { format!("{}…", name.chars().take(max - 1).collect::<String>()) }
}

/// A folder's separator ("C:\x" on Windows).
fn sep_of(root: &str) -> char {
    if root.contains('\\') && !root.contains('/') { '\\' } else { '/' }
}

/// A sub-folder of `dir`, with dir's separator ("/" + "a" is "/a").
pub(super) fn join_dir(dir: &str, name: &str) -> String {
    let sep = sep_of(dir);
    if dir.ends_with(sep) { format!("{dir}{name}") } else { format!("{dir}{sep}{name}") }
}

/// The breadcrumb of a folder: ~ for the home folder when it lies there,
/// else its root ("/" or a drive), then each folder down to it, each with
/// the absolute folder it opens.
pub(super) fn path_crumbs(path: &str, home: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if path.is_empty() {
        return out;
    }
    let sep = sep_of(path);
    let (mut at, rest) = match (!home.is_empty()).then(|| rel_under(home, path)).flatten() {
        Some(rel) => {
            out.push(("~".to_string(), home.to_string()));
            (home.to_string(), rel.replace('/', &sep.to_string()))
        }
        None => {
            let root = if sep == '\\' { path.get(..3).filter(|r| r.ends_with(":\\")).unwrap_or(&path[..0]) } else { "/" };
            let root = if root.is_empty() { path.split(sep).next().unwrap_or(path) } else { root };
            out.push((root.to_string(), root.to_string()));
            (root.to_string(), path.get(root.len()..).unwrap_or("").to_string())
        }
    };
    for part in rest.split(sep).filter(|p| !p.is_empty()) {
        at = join_dir(&at, part);
        out.push((part.to_string(), at.clone()));
    }
    out
}

/// What a refused listing tells (server/mux_folders.go codes).
pub(super) fn folder_error_text(code: Option<&str>) -> &'static str {
    match code.unwrap_or("") {
        "invalid_path" => "Use a full path: /…, ~/… (or X:\\… on Windows).",
        "not_found" => "That folder does not exist.",
        "not_directory" => "That is a file, not a folder.",
        "not_allowed" => "This folder cannot be listed (system, secret and git folders are refused).",
        "busy" => "The folder did not answer in time. Try again.",
        "view_only" => "This device may only view.",
        "unsupported" => "This server cannot list folders.",
        _ => "This folder could not be listed.",
    }
}

// --- the session's tree and the Places (Files routes) ------------------------

/// Where the Files routes browse: this session's folder (through one of its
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

struct FilesBrowse {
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
    /// Bumped per listing: a slower, older answer is dropped.
    seq: u64,
    /// The path field names a folder these routes cannot list: no list is
    /// shown, and Use takes the path as typed.
    outside: bool,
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

/// The breadcrumb of a files path: the source's label at the root, then
/// each folder down to rel, each with the files path it opens.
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

/// Whether a typed path is one the Files routes cannot list: not the folder
/// shown and under none of the known roots.
fn typed_outside(typed: &str, shown: Option<&str>, roots: &[String]) -> bool {
    let typed = typed.trim();
    !typed.is_empty() && shown != Some(typed) && locate(roots, typed).is_none()
}

/// Adds a folder to the recent list (newest first, once, at most 5).
fn remember(recent: &mut Vec<String>, dir: &str) {
    recent.retain(|r| r != dir);
    recent.insert(0, dir.to_string());
    recent.truncate(RECENT_MAX);
}

impl FilesBrowse {
    /// The roots a typed path may lie under: this source's, then the Places'.
    fn roots(&self) -> Vec<(Source, String)> {
        let mut roots: Vec<(Source, String)> = Vec::new();
        if let Some(r) = &self.root {
            roots.push((self.source.clone(), r.clone()));
        }
        roots.extend(self.places.iter().map(|pl| (Source::Place(pl.clone()), pl.path.clone())));
        roots
    }

    fn shown(&self) -> Option<String> {
        self.root.as_deref().map(|r| abs_path(r, &self.rel))
    }
}

impl Workspace {
    /// Whether the dialog may offer another folder.
    pub(super) fn can_pick_folder(&self) -> bool {
        self.snapshot.as_ref().is_some_and(|s| s.caps.tab_cwd && s.caps.can_write())
    }

    /// Whether the server lists any folder (else the Files routes).
    fn can_browse_any(&self) -> bool {
        self.snapshot.as_ref().is_some_and(|s| s.caps.folders && s.caps.can_write())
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

    /// The session's pane the Files routes read through: the one whose
    /// folder the dialog shows (new_tab::session_folder), else the first.
    fn session_pane(&self, gid: &str) -> Option<String> {
        let g = self.snapshot.as_ref()?.groups.iter().find(|g| g.id == gid)?;
        let panes = || g.tabs.iter().flat_map(|t| t.panes.first());
        panes()
            .find(|p| p.process.as_ref().is_some_and(|pr| !pr.cwd.is_empty()))
            .or_else(|| panes().next())
            .map(|p| p.id.clone())
    }

    /// Opens the picker at `start` (the folder the Starts in line shows).
    fn open_folder_picker(&mut self, start: Option<String>, cx: &mut Context<Self>) {
        let gid = match &self.dialog {
            Some(Dialog::NewTab(g)) => g.clone(),
            _ => return,
        };
        let mode = if self.can_browse_any() {
            Mode::Folders(Browser::default())
        } else {
            let Some(pane) = self.session_pane(&gid) else {
                self.start_folder.error = Some("This session has no pane to browse from.");
                cx.notify();
                return;
            };
            Mode::Files(FilesBrowse {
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
                seq: 0,
                outside: false,
            })
        };
        let files = matches!(mode, Mode::Files(_));
        let path = cx.new(|cx| TextInput::new(cx, "A folder's full path, then Enter", false).with_backspace_events());
        let sub = cx.subscribe(&path, |this, _, ev: &TextInputEvent, cx| match ev {
            TextInputEvent::Submit => this.folder_path_submit(cx),
            TextInputEvent::Cancel => {
                this.start_folder.picker = None;
                cx.notify();
            }
            TextInputEvent::Changed => this.folder_path_changed(cx),
            TextInputEvent::BackspaceEmpty => {
                this.folder_pick_up(cx);
            }
            TextInputEvent::Tab(_) => {}
        });
        self.start_folder.picker = Some(Picker { mode, path, _sub: sub, scroll: UniformListScrollHandle::new() });
        self.start_folder.error = None;
        self.start_folder.focus_path = true;
        if files {
            // The pane's own folder first (the tree's dir under its root).
            self.load_folder(String::new(), true, cx);
            let client = self.client.clone();
            cx.spawn(async move |this, cx| {
                let places = client.places().await.unwrap_or_default();
                let _ = this.update(cx, |this, cx| {
                    if let Some(Mode::Files(f)) = this.start_folder.picker.as_mut().map(|p| &mut p.mode) {
                        f.places = places;
                        cx.notify();
                    }
                });
            })
            .detach();
        } else {
            self.browse(start.unwrap_or_default(), cx);
        }
        cx.notify();
    }

    /// Lists `path` through the folder list route ("" is home); one request
    /// per call, an older answer dropped.
    fn browse(&mut self, path: String, cx: &mut Context<Self>) {
        let Some(Mode::Folders(b)) = self.start_folder.picker.as_mut().map(|p| &mut p.mode) else { return };
        let seq = b.begin();
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let res = client.list_folders(&path).await.map_err(|e| e.code);
            let _ = this.update(cx, |this, cx| {
                let Some(p) = this.start_folder.picker.as_mut() else { return };
                let Mode::Folders(b) = &mut p.mode else { return };
                if !b.finish(seq, res) {
                    return;
                }
                if b.error.is_none() {
                    let shown = b.path.clone();
                    p.path.update(cx, |i, cx| i.set_text(shown, cx));
                    p.scroll.scroll_to_item(0, ScrollStrategy::Top);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Lists the folders of `rel` under the Files source; follow_dir: go on
    /// to the pane's own folder once the root is read.
    fn load_folder(&mut self, rel: String, follow_dir: bool, cx: &mut Context<Self>) {
        let Some(Mode::Files(f)) = self.start_folder.picker.as_mut().map(|p| &mut p.mode) else { return };
        f.seq += 1;
        f.loading = true;
        f.error = None;
        let seq = f.seq;
        // A Place is read through the session's pane: the route names one.
        let target = match &f.source {
            Source::Session { pane } => FilesTarget { pane: pane.clone(), place: None },
            Source::Place(place) => FilesTarget { pane: f.pane.clone(), place: Some(place.id.clone()) },
        };
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let tree = client.files_tree(&target, &rel, false).await;
            let _ = this.update(cx, |this, cx| {
                let Some(p) = this.start_folder.picker.as_mut() else { return };
                let Mode::Files(f) = &mut p.mode else { return };
                if f.seq != seq {
                    return;
                }
                f.loading = false;
                match tree {
                    Ok(t) => {
                        let mut dirs: Vec<String> = t.entries.iter().filter(|e| e.is_dir()).map(|e| e.name.clone()).collect();
                        dirs.sort_by_key(|d| d.to_lowercase());
                        f.root = Some(t.root.clone());
                        f.rel = t.path.clone();
                        f.entries = dirs;
                        f.truncated = t.truncated;
                        f.sel = 0;
                        f.outside = false;
                        p.scroll.scroll_to_item(0, ScrollStrategy::Top);
                        let shown = abs_path(&t.root, &t.path);
                        p.path.update(cx, |i, cx| i.set_text(shown, cx));
                        if follow_dir {
                            if let Some(d) = t.dir.filter(|d| !d.is_empty() && *d != t.path) {
                                this.load_folder(d, false, cx);
                            }
                        }
                    }
                    Err(_) => f.error = Some("This folder could not be listed."),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Opens a listed folder (double-click, or Enter on it).
    fn picker_open(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(p) = self.start_folder.picker.as_ref() else { return };
        match &p.mode {
            Mode::Folders(b) => {
                if let Some(dir) = b.opened(i) {
                    self.browse(dir, cx);
                }
            }
            Mode::Files(f) => {
                if let Some(name) = f.entries.get(i) {
                    let rel = join_path(&f.rel, name);
                    self.load_folder(rel, false, cx);
                }
            }
        }
    }

    /// Up one folder (the Up button, Alt+Up, Backspace in an empty path
    /// field); false: no picker is open.
    pub(super) fn folder_pick_up(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(p) = self.start_folder.picker.as_ref() else { return false };
        match &p.mode {
            Mode::Folders(b) => {
                if !b.parent.is_empty() {
                    let up = b.parent.clone();
                    self.browse(up, cx);
                }
            }
            Mode::Files(f) => {
                if !f.rel.is_empty() {
                    let up = parent_path(&f.rel).to_string();
                    self.load_folder(up, false, cx);
                }
            }
        }
        true
    }

    fn picker_source(&mut self, source: Source, cx: &mut Context<Self>) {
        let Some(Mode::Files(f)) = self.start_folder.picker.as_mut().map(|p| &mut p.mode) else { return };
        if f.source == source {
            return;
        }
        let session = matches!(source, Source::Session { .. });
        f.source = source;
        f.root = None;
        f.entries.clear();
        self.load_folder(String::new(), session, cx);
    }

    /// The path field changed: through the Files routes, a path they cannot
    /// list hides the list (no request: a comparison of the text only).
    fn folder_path_changed(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.start_folder.picker.as_mut() else { return };
        let Mode::Files(f) = &mut p.mode else { return };
        let typed = p.path.read(cx).text();
        let roots: Vec<String> = f.roots().into_iter().map(|(_, r)| r).collect();
        let outside = typed_outside(&typed, f.shown().as_deref(), &roots);
        if outside != f.outside {
            f.outside = outside;
            cx.notify();
        }
    }

    /// Enter in the path field: the folder picked in the list when the
    /// field still shows the folder listed; else the typed folder is listed
    /// (through the Files routes: when it lies under a known root, else it
    /// is taken as typed and the server checks it when the tab is made).
    fn folder_path_submit(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.start_folder.picker.as_ref() else { return };
        let typed = p.path.read(cx).text().trim().to_string();
        match &p.mode {
            Mode::Folders(b) => {
                if typed.is_empty() || typed == b.path {
                    if let Some(i) = b.sel {
                        self.picker_open(i, cx);
                    }
                } else {
                    self.browse(typed, cx);
                }
            }
            Mode::Files(f) => {
                if typed.is_empty() || f.shown().as_deref() == Some(typed.as_str()) {
                    if !f.entries.is_empty() {
                        let i = f.sel;
                        self.picker_open(i, cx);
                    }
                    return;
                }
                let roots = f.roots();
                let paths: Vec<String> = roots.iter().map(|(_, r)| r.clone()).collect();
                if let Some((i, rel)) = locate(&paths, &typed) {
                    let source = roots[i].0.clone();
                    if let Some(Mode::Files(f)) = self.start_folder.picker.as_mut().map(|p| &mut p.mode) {
                        if f.source != source {
                            f.source = source;
                            f.root = None;
                        }
                    }
                    self.load_folder(rel, false, cx);
                    return;
                }
                self.pick_folder(typed, cx);
            }
        }
    }

    /// The picker's choice becomes the tab's folder.
    fn pick_folder(&mut self, dir: String, cx: &mut Context<Self>) {
        self.start_folder.chosen = Some(dir);
        self.start_folder.picker = None;
        self.start_folder.error = None;
        cx.notify();
    }

    /// "Use …": the sub-folder picked or the folder shown (through the Files
    /// routes: the folder listed, or the path typed outside them).
    fn use_listed_folder(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.start_folder.picker.as_ref() else { return };
        let dir = match &p.mode {
            Mode::Folders(b) => b.use_target(),
            Mode::Files(f) if f.outside => Some(p.path.read(cx).text().trim().to_string()).filter(|t| !t.is_empty()),
            Mode::Files(f) => f.shown(),
        };
        if let Some(dir) = dir {
            self.pick_folder(dir, cx);
        }
    }

    /// Up and Down move in the picker's list while it is open.
    pub(super) fn folder_pick_key(&mut self, step: isize, cx: &mut Context<Self>) -> bool {
        let Some(p) = self.start_folder.picker.as_mut() else { return false };
        let at = match &mut p.mode {
            Mode::Folders(b) => b.step(step),
            Mode::Files(f) => {
                let n = f.entries.len() as isize;
                (n > 0).then(|| {
                    f.sel = ((f.sel as isize + step).rem_euclid(n)) as usize;
                    f.sel
                })
            }
        };
        if let Some(i) = at {
            p.scroll.scroll_to_item(i, ScrollStrategy::Nearest);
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

    /// The Starts in block, laid out for the dialog's narrow right column
    /// under the list of kinds: the label, the session's folder (or the one
    /// picked) on its own line, cut at the start with the full path as its
    /// tooltip, Change… and Reset where the server takes a folder, and the
    /// server's refusal. The picker is drawn apart (folder_picker_view),
    /// across the whole dialog.
    pub(super) fn starts_in_view(&self, guess: Option<String>, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let mono = self.settings.font_family.clone();
        let sf = &self.start_folder;
        let can_pick = self.can_pick_folder();
        let (label, shown) = match &sf.chosen {
            Some(c) if can_pick => ("Starts in", Some(c.clone())),
            _ => ("Starts in this session's folder", guess),
        };
        let start = shown.clone();
        let head = div()
            .flex()
            .items_start()
            .gap(u(6.))
            .min_w_0()
            .child(div().flex_none().pt(u(1.)).child(icon("folder", 14., t.muted)))
            .child(div().flex_1().min_w_0().child(label));
        let path = shown.map(|f| {
            div()
                .id("starts-in-path")
                .w_full()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis_start()
                .font_family(mono.clone())
                .text_color(t.text)
                .child(display_path(&f))
                .tooltip(tip_text(f))
        });
        let block = div().id("starts-in").flex().flex_col().gap(u(4.)).min_w_0().text_size(u(12.)).text_color(t.muted).child(head).children(path);
        if !can_pick {
            return block.tooltip(tip("This server opens a new tab in its session's folder; it cannot start one elsewhere.")).into_any_element();
        }
        let buttons = (sf.picker.is_none() || sf.chosen.is_some()).then(|| {
            div()
                .flex()
                .flex_wrap()
                .justify_end()
                .gap(u(6.))
                .when(sf.picker.is_none(), |d| {
                    d.child(
                        button("folder-change", "Change…", Kind::Plain, cx)
                            .on_click(cx.listener(move |this, _, _, cx| this.open_folder_picker(start.clone(), cx))),
                    )
                })
                .when(sf.chosen.is_some(), |d| {
                    d.child(button("folder-reset", "Reset", Kind::Plain, cx).on_click(cx.listener(|this, _, _, cx| {
                        this.start_folder.chosen = None;
                        this.start_folder.error = None;
                        cx.notify();
                    })))
                })
        });
        block
            .children(buttons)
            .children(sf.error.map(|e| div().text_color(t.danger).child(e)))
            .into_any_element()
    }

    /// The folder picker while it is open, drawn across the whole dialog
    /// under its two columns (the right one is too narrow for it).
    pub(super) fn folder_picker_view(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.start_folder.picker.as_ref().map(|p| self.picker_view(p, t, cx))
    }

    fn picker_view(&self, p: &Picker, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let (head, list, note, use_label, can_use) = match &p.mode {
            Mode::Folders(b) => self.folders_parts(b, p, t, cx),
            Mode::Files(f) => self.files_parts(f, p, t, cx),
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
                        .on_click(cx.listener(move |this, _, _, cx| this.pick_folder(pick.clone(), cx)))
                }))
        });
        div()
            .flex()
            .flex_col()
            .gap(u(6.))
            .p(u(8.))
            .rounded(u(6.))
            .border_1()
            .border_color(t.border)
            .bg(t.surface)
            .child(head)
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
                        button("folder-use", use_label, Kind::Primary, cx)
                            .when(!can_use, |b| b.opacity(0.5))
                            .on_click(cx.listener(|this, _, _, cx| this.use_listed_folder(cx))),
                    ),
            )
            .into_any_element()
    }

    /// A small button of the picker's head row.
    fn head_btn(id: &'static str, name: &str, on: bool, hint: &'static str, t: &Theme) -> Stateful<Div> {
        div()
            .id(id)
            .flex_none()
            .p(u(3.))
            .rounded(u(4.))
            .when(!on, |d| d.opacity(0.4))
            .when(on, |d| d.cursor_pointer().hover(|s| s.bg(t.surface)))
            .child(icon(name, 13., t.muted))
            .tooltip(tip(hint))
    }

    /// The head, list, note and Use button of the folder list route.
    fn folders_parts(&self, b: &Browser, p: &Picker, t: &Theme, cx: &mut Context<Self>) -> (AnyElement, AnyElement, Option<AnyElement>, String, bool) {
        let trail = path_crumbs(&b.path, &b.home);
        let last = trail.len().saturating_sub(1);
        let drives = (b.roots.len() > 1).then(|| {
            div().flex().gap(u(2.)).children(b.roots.iter().enumerate().map(|(i, r)| {
                let root = r.clone();
                div()
                    .id(("folder-root", i))
                    .px(u(4.))
                    .rounded(u(4.))
                    .text_color(t.muted)
                    .cursor_pointer()
                    .hover(|s| s.bg(t.surface).text_color(t.text))
                    .child(r.clone())
                    .on_click(cx.listener(move |this, _, _, cx| this.browse(root.clone(), cx)))
            }))
        });
        let head = div()
            .flex()
            .items_center()
            .gap(u(2.))
            .min_w_0()
            .text_size(u(12.))
            .child(Self::head_btn("folder-home", "house", true, "Home folder", t).on_click(cx.listener(|this, _, _, cx| this.browse(String::new(), cx))))
            .child(
                Self::head_btn("folder-up", "arrow-up", !b.parent.is_empty(), "Up one folder (Alt+Up, or Backspace in an empty field)", t)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.folder_pick_up(cx);
                    })),
            )
            .children(drives)
            .child(div().flex().items_center().min_w_0().flex_1().overflow_hidden().children(trail.into_iter().enumerate().map(|(i, (name, dir))| {
                div()
                    .id(("folder-crumb", i))
                    .flex()
                    .items_center()
                    .min_w_0()
                    .when(i > 0 && !name.is_empty(), |d| d.child(div().px(u(1.)).text_color(t.subtle).child("›")))
                    .child(
                        div()
                            .truncate()
                            .px(u(3.))
                            .rounded(u(4.))
                            .map(|d| if i == last { d.text_color(t.text) } else { d.text_color(t.muted).cursor_pointer().hover(|s| s.bg(t.surface)) })
                            .child(name),
                    )
                    .when(i != last, |d| d.on_click(cx.listener(move |this, _, _, cx| this.browse(dir.clone(), cx))))
            })))
            .when(b.loading, |d| {
                d.child(
                    icon("loader-circle", 13., t.muted)
                        .with_animation("folder-loading", Animation::new(std::time::Duration::from_secs(1)).repeat(), |s, delta| {
                            s.with_transformation(Transformation::rotate(percentage(delta)))
                        }),
                )
            })
            .into_any_element();
        let n = b.entries.len();
        let line = |text: &'static str, color: Hsla| div().h(u(LIST_H)).p(u(8.)).text_size(u(12.)).text_color(color).child(text).into_any_element();
        let list = if let Some(e) = b.error {
            line(e, t.danger)
        } else if n == 0 && (b.loading || b.path.is_empty()) {
            line("Loading…", t.muted)
        } else if n == 0 {
            line("No folders in here.", t.muted)
        } else {
            uniform_list("folder-pick-list", n, cx.processor(|this, range, _, cx| this.folder_rows(range, cx)))
                .track_scroll(&p.scroll)
                .h(u(LIST_H))
                .into_any_element()
        };
        let note = b.truncated.then(|| div().text_size(u(11.)).text_color(t.subtle).child("Only the first 2000 folders are listed.").into_any_element());
        (head, list, note, b.use_label(), b.use_target().is_some())
    }

    /// The head, list, note and Use button of the Files routes.
    fn files_parts(&self, f: &FilesBrowse, p: &Picker, t: &Theme, cx: &mut Context<Self>) -> (AnyElement, AnyElement, Option<AnyElement>, String, bool) {
        let mut sources = vec![Source::Session { pane: f.pane.clone() }];
        sources.extend(f.places.iter().cloned().map(Source::Place));
        let chips = (sources.len() > 1).then(|| {
            div().flex().flex_wrap().gap(u(4.)).children(sources.into_iter().enumerate().map(|(i, s)| {
                let on = s == f.source;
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
        let trail = crumbs(&f.source.label(), &f.rel);
        let last = trail.len() - 1;
        let crumb_row = div()
            .flex()
            .items_center()
            .gap(u(2.))
            .min_w_0()
            .text_size(u(12.))
            .child(Self::head_btn("folder-up", "arrow-up", !f.rel.is_empty(), "Up one folder (Alt+Up)", t).on_click(cx.listener(|this, _, _, cx| {
                this.folder_pick_up(cx);
            })))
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
                    .when(i != last, |d| d.on_click(cx.listener(move |this, _, _, cx| this.load_folder(rel.clone(), false, cx))))
            }));
        let head = div().flex().flex_col().gap(u(6.)).children(chips).child(crumb_row).into_any_element();
        let n = f.entries.len();
        let line = |text: &'static str, color: Hsla| div().h(u(LIST_H)).p(u(8.)).text_size(u(12.)).text_color(color).child(text).into_any_element();
        let list = if f.outside {
            line("Can't browse here on this server; Use this folder uses the typed path.", t.muted)
        } else if f.loading && n == 0 {
            line("Loading…", t.muted)
        } else if let Some(e) = f.error {
            line(e, t.danger)
        } else if n == 0 {
            line("No folders in here.", t.muted)
        } else {
            uniform_list("folder-pick-list", n, cx.processor(|this, range, _, cx| this.folder_rows(range, cx)))
                .track_scroll(&p.scroll)
                .h(u(LIST_H))
                .into_any_element()
        };
        let note = f.truncated.then(|| div().text_size(u(11.)).text_color(t.subtle).child("Only the first 5000 entries are listed.").into_any_element());
        (head, list, note, "Use this folder".into(), f.outside || f.root.is_some())
    }

    fn folder_rows(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = cx.global::<Theme>().clone();
        let Some(p) = self.start_folder.picker.as_ref() else { return Vec::new() };
        // (name, dot-named, picked) per row.
        let rows: Vec<(usize, String, bool, bool)> = match &p.mode {
            Mode::Folders(b) => range.filter_map(|i| b.entries.get(i).map(|e| (i, e.name.clone(), e.hidden, b.sel == Some(i)))).collect(),
            Mode::Files(f) => range.filter_map(|i| f.entries.get(i).map(|n| (i, n.clone(), n.starts_with('.'), f.sel == i))).collect(),
        };
        rows.into_iter()
            .map(|(i, name, hidden, on)| {
                let color = if on {
                    t.text
                } else if hidden {
                    t.subtle
                } else {
                    t.muted
                };
                div()
                    .id(("folder-row", i))
                    .h(u(26.))
                    .px(u(8.))
                    .flex()
                    .items_center()
                    .gap(u(6.))
                    .text_size(u(13.))
                    .cursor_pointer()
                    .text_color(color)
                    .map(|d| if on { d.bg(t.accent_soft) } else { d.hover(|s| s.bg(t.surface)) })
                    .child(icon("folder", 14., if on { t.accent } else { color }))
                    .child(div().min_w_0().truncate().child(name))
                    .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                        if ev.click_count() >= 2 {
                            this.picker_open(i, cx);
                            return;
                        }
                        let Some(p) = this.start_folder.picker.as_mut() else { return };
                        match &mut p.mode {
                            Mode::Folders(b) => b.sel = Some(i),
                            Mode::Files(f) => f.sel = i,
                        }
                        cx.notify();
                    }))
                    .into_any_element()
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(path: &str, parent: &str, names: &[&str]) -> FolderList {
        FolderList {
            path: path.into(),
            parent: parent.into(),
            home: "/home/me".into(),
            roots: vec!["/".into()],
            folders: names.iter().map(|n| FolderEntry { name: n.to_string(), hidden: n.starts_with('.') }).collect(),
            truncated: false,
        }
    }

    #[test]
    fn crumbs_of_any_folder() {
        let c = |p: &str, h: &str| path_crumbs(p, h).into_iter().map(|(l, d)| format!("{l}={d}")).collect::<Vec<_>>();
        assert_eq!(c("/home/me/src/app", "/home/me"), ["~=/home/me", "src=/home/me/src", "app=/home/me/src/app"]);
        assert_eq!(c("/home/me", "/home/me"), ["~=/home/me"]);
        assert_eq!(c("/etc/ssl", "/home/me"), ["/=/", "etc=/etc", "ssl=/etc/ssl"]);
        assert_eq!(c("/", "/home/me"), ["/=/"]);
        assert_eq!(c("/home/meow", "/home/me"), ["/=/", "home=/home", "meow=/home/meow"]);
        assert_eq!(c("C:\\Users\\me\\w", "C:\\Users\\me"), ["~=C:\\Users\\me", "w=C:\\Users\\me\\w"]);
        assert_eq!(c("D:\\data\\x", "C:\\Users\\me"), ["D:\\=D:\\", "data=D:\\data", "x=D:\\data\\x"]);
        assert_eq!(c("D:\\", ""), ["D:\\=D:\\"]);
        assert!(c("", "/home/me").is_empty());
        assert_eq!(join_dir("/", "home"), "/home");
        assert_eq!(join_dir("C:\\", "Users"), "C:\\Users");
        assert_eq!(join_dir("/home/me", "a"), "/home/me/a");
    }

    #[test]
    fn navigation_drops_older_answers() {
        let mut b = Browser::default();
        let first = b.begin();
        let second = b.begin();
        assert!(b.loading);
        // The first, slower answer comes after the second was asked: dropped.
        assert!(!b.finish(first, Ok(list("/srv", "/", &["a"]))));
        assert!(b.loading && b.path.is_empty());
        assert!(b.finish(second, Ok(list("/home/me", "/home", &["src", ".config"]))));
        assert!(!b.loading);
        assert_eq!(b.path, "/home/me");
        assert_eq!(b.parent, "/home");
        assert_eq!(b.entries.len(), 2);
        assert!(b.entries[1].hidden);
        assert_eq!(b.opened(0).as_deref(), Some("/home/me/src"));
    }

    #[test]
    fn a_refusal_shows_no_other_folders_list() {
        let mut b = Browser::default();
        let s = b.begin();
        b.finish(s, Ok(list("/home/me", "/home", &["src"])));
        let s = b.begin();
        b.finish(s, Err(Some("not_found".into())));
        assert_eq!(b.error, Some("That folder does not exist."));
        assert!(b.entries.is_empty());
        assert_eq!(b.path, "/home/me", "the breadcrumb stays on the folder shown");
        assert_eq!(b.use_target(), None);
        assert_eq!(folder_error_text(Some("not_allowed")).contains("git"), true);
        assert_eq!(folder_error_text(None), "This folder could not be listed.");
        let s = b.begin();
        b.finish(s, Ok(list("/home/me", "/home", &["src"])));
        assert_eq!(b.error, None);
    }

    #[test]
    fn use_picks_the_sub_folder_or_the_folder_shown() {
        let mut b = Browser::default();
        assert_eq!(b.use_target(), None);
        let s = b.begin();
        b.finish(s, Ok(list("/home/me", "/home", &["src", "a-very-long-folder-name-that-goes-on-and-on"])));
        assert_eq!(b.use_target().as_deref(), Some("/home/me"));
        assert_eq!(b.use_label(), "Use this folder");
        assert_eq!(b.step(1), Some(0));
        assert_eq!(b.use_target().as_deref(), Some("/home/me/src"));
        assert_eq!(b.use_label(), "Use src");
        assert_eq!(b.step(1), Some(1));
        assert_eq!(b.use_label(), "Use a-very-long-folder-name-tha…");
        assert_eq!(b.step(1), Some(0), "wraps");
        b.sel = None;
        assert_eq!(b.step(-1), Some(1), "Up from none: the last");
        // A new folder listed: nothing picked in it.
        let s = b.begin();
        b.finish(s, Ok(list("/home/me/src", "/home/me", &[])));
        assert_eq!(b.sel, None);
        assert_eq!(b.step(1), None);
        assert_eq!(b.use_target().as_deref(), Some("/home/me/src"));
    }

    #[test]
    fn a_typed_path_outside_the_files_roots() {
        let roots = vec!["/home/me/repo".to_string(), "/srv/notes".to_string()];
        let shown = Some("/home/me/repo");
        assert!(typed_outside("/home/me/", shown, &roots));
        assert!(!typed_outside("/home/me/repo", shown, &roots));
        assert!(!typed_outside("/home/me/repo/src", shown, &roots));
        assert!(!typed_outside("/srv/notes/2026", shown, &roots));
        assert!(!typed_outside("  ", shown, &roots));
    }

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

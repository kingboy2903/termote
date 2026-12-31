//! Files: a pane's folder (or a Place) as a tree and the file picked in it,
//! read only, as the PWA's Files panel shows them (files-view.tsx,
//! file-viewer.tsx) over /api/mux/panes/{id}/files/*. Built for speed the
//! way VS Code and Zed are: folders load one level at a time when opened,
//! the tree and the file's lines are virtual lists (only the rows on screen
//! are laid out), a file is split into lines off the UI thread, and syntax
//! colours are worked out only for the lines drawn (cached per line).
//! Ctrl+P finds a file by name (files/find, ranked by the server), Ctrl+F
//! finds in the file; a drag selects text and copies it when the Chat's
//! copy-on-select is on, Ctrl+C copies it otherwise. The other keys are VS
//! Code's (Go to line, the explorer's keys, back and forward, copy path,
//! Markdown preview): they are shortcuts Settings lists under Files
//! (shortcuts.rs), bound in the Files panel's key contexts only, so they
//! never take a key from the terminal or the Chat.

mod highlight;
mod nav;
pub mod open_with;
mod text;
mod tree;
mod view;

use crate::actions::sec;
use crate::markdown;
use crate::selectable_text::ChatSelection;
use crate::text_input::{TextInput, TextInputEvent};
use crate::theme::{RADIUS_CONTROL, Theme};
use crate::ui::{Kind, button, icon, icon_btn, icon_button, u};
use gpui::{
    AnyElement, App, ClipboardItem, Context, Entity, FocusHandle, Focusable, HighlightStyle, Image, ImageFormat, ImageSource, KeyBinding,
    ListHorizontalSizingBehavior, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Point, ScrollStrategy, SharedString, StyledText,
    Subscription, TextRun, UniformListScrollHandle, Window, actions, div, img, prelude::*, px, relative, uniform_list,
};
use highlight::{Lang, State, Token, lang_for, scan};
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};
use termote_client::Client;
use termote_client::files::{FileContent, FilesTarget, FindResult, Place, parent_path};
use text::{Doc, segments, size_label, word_at};
use open_with::Editor;
use termote_client::Target;
use tree::{Listing, Move, Row, RowKind, Step, Tree, step};

actions!(
    files,
    [
        TreeUp,
        TreeDown,
        TreeLeft,
        TreeRight,
        TreeFirst,
        TreeLast,
        TreeOpen,
        QuickOpen,
        FindInFile,
        FindNext,
        FindPrev,
        CloseFind,
        GotoLine,
        FocusTree,
        ToggleTree,
        TogglePreview,
        NavBack,
        NavForward,
        CopyPath,
        CopyRelativePath,
        OpenInEditor,
        CopyText,
        SelectAllText
    ]
);

/// The key contexts of Files' shortcuts (shortcuts.rs binds them): the
/// whole panel, and its tree while no text field in it has focus (the
/// tree's keys are bare keys: arrows, Enter, Space, Home, End).
pub const VIEW_CONTEXT: &str = "FilesView";
pub const TREE_CONTEXT: &str = "FilesTree && !TextInput";

/// The keys no one changes: Go to file's list, the find box's Shift+Enter,
/// Esc closing find from the file, the file's copy and select all, and the
/// arrows from the Filter box into the tree.
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("up", TreeUp, Some("QuickOpen")),
        KeyBinding::new("down", TreeDown, Some("QuickOpen")),
        KeyBinding::new("up", TreeUp, Some("FilesTree > TextInput")),
        KeyBinding::new("down", TreeDown, Some("FilesTree > TextInput")),
        KeyBinding::new("shift-enter", FindPrev, Some("FindBar")),
        KeyBinding::new("escape", CloseFind, Some("FileText")),
        KeyBinding::new(sec!("c"), CopyText, Some("FileText")),
        KeyBinding::new(sec!("a"), SelectAllText, Some("FileText")),
    ]);
}

/// At most this many matches of a find are kept (the count says "+").
const FIND_CAP: usize = 10_000;
/// A Markdown file larger than this opens as its source: the preview lays
/// out every block at once.
const PREVIEW_MAX: usize = 256 * 1024;
/// Typing in Go to file waits this long before asking (the PWA's).
const FIND_DEBOUNCE: Duration = Duration::from_millis(150);

enum Body {
    Loading,
    Text { doc: Arc<Doc>, lang: Option<&'static Lang>, markdown: Option<Arc<String>> },
    Image(Arc<Image>),
    NotShown { reason: String, size: u64 },
    Sensitive,
    Failed(String),
}

/// What the panel asks of the workspace.
pub enum FilesEvent {
    Close,
    ToggleMaximize,
}

impl gpui::EventEmitter<FilesEvent> for FilesView {}

struct OpenFile {
    path: String,
    size: Option<u64>,
    body: Body,
    seq: u64,
}

struct FindBar {
    input: Entity<TextInput>,
    matches: Vec<(usize, Range<usize>)>,
    current: usize,
}

/// The tree's right-click menu: where, the row's absolute path on the
/// server's host (None: one that cannot be opened), and whether Open
/// with's submenu shows.
struct RowMenu {
    pos: Point<Pixels>,
    path: Option<String>,
    sub: bool,
}

struct GoTo {
    input: Entity<TextInput>,
    results: Vec<FindResult>,
    at: usize,
    seq: u64,
    status: Option<String>,
}

pub struct FilesView {
    client: Client,
    target: FilesTarget,
    places: Vec<Place>,
    places_open: bool,
    root: String,
    tree: Tree,
    rows: Vec<Row>,
    cursor: Option<usize>,
    tree_scroll: UniformListScrollHandle,
    filter: Entity<TextInput>,
    /// The filter's text, kept as it changes.
    filter_cache: String,
    focus: FocusHandle,
    text_focus: FocusHandle,
    file: Option<OpenFile>,
    seq: u64,
    doc_scroll: UniformListScrollHandle,
    /// A line's height as last drawn.
    row_px_cached: Pixels,
    mono: SharedString,
    font_size: f32,
    copy_on_select: bool,
    maximized: bool,
    /// The selection: anchor and head, (line, byte in the shown line).
    sel: Option<((usize, usize), (usize, usize))>,
    selecting: bool,
    copied: Option<Instant>,
    find: Option<FindBar>,
    goto: Option<GoTo>,
    /// Go to line's box (Ctrl+G), while open.
    line_bar: Option<Entity<TextInput>>,
    /// The files opened in turn, for back and forward.
    history: nav::History,
    /// The tree column hidden while a file is open (Ctrl+B).
    tree_hidden: bool,
    /// The file side's focus, where keys go with the tree hidden and no
    /// text drawn (a Markdown preview, an image).
    view_focus: FocusHandle,
    /// The state each line starts in, worked out as far as drawn.
    states: Vec<State>,
    tokens: HashMap<usize, Vec<(Range<usize>, Token)>>,
    preview: bool,
    md_sel: Entity<ChatSelection>,
    /// The Termote the app reaches (where the files are) and the editor
    /// Open in uses first.
    host: Target,
    editor: Editor,
    row_menu: Option<RowMenu>,
    /// A short note under the tree (an editor not found, a path copied),
    /// its turn, and whether it warns.
    notice: Option<(String, Instant, bool)>,
    _subs: Vec<Subscription>,
}

/// A file opened by its name as an image (files/raw), not as text.
fn image_format(path: &str) -> Option<ImageFormat> {
    let ext = path.rsplit_once('.')?.1.to_ascii_lowercase();
    Some(match ext.as_str() {
        "png" => ImageFormat::Png,
        "jpg" | "jpeg" => ImageFormat::Jpeg,
        "gif" => ImageFormat::Gif,
        "webp" => ImageFormat::Webp,
        "svg" => ImageFormat::Svg,
        _ => return None,
    })
}

fn is_markdown(path: &str) -> bool {
    path.rsplit_once('.').is_some_and(|(_, e)| matches!(e.to_ascii_lowercase().as_str(), "md" | "markdown" | "mdx"))
}

/// The Lucide icon of a tree row.
fn row_icon(row: &Row) -> &'static str {
    match row.kind {
        RowKind::Dir { open: true } => "folder-open",
        RowKind::Dir { open: false } => "folder",
        _ if image_format(&row.name).is_some() => "file-image",
        _ if is_markdown(&row.name) || row.name.ends_with(".txt") => "file-text",
        _ if row.name.ends_with(".json") => "file-braces",
        _ if lang_for(&row.name).is_some() => "file-code",
        _ => "file",
    }
}

/// A short sentence for a failed files request (never the server's text
/// for an internal error, which it does not send).
fn failure(e: &termote_client::ApiError) -> String {
    match (e.status, e.code.as_deref()) {
        (0, _) => "Termote is unreachable.".into(),
        (403, Some("view_only")) | (404, Some("view_only")) => "A view-only device cannot read this.".into(),
        (404, _) => "Not found: it may have been moved or deleted.".into(),
        (429, _) => "The server is busy; try again.".into(),
        (400, _) if e.message.contains("outside root") => "This path leads outside the folder.".into(),
        (400, _) if e.message.contains("directory not available") => "The pane's folder is not available.".into(),
        (409, _) => "The pane's folder changed: refresh.".into(),
        (_, Some("too_large")) => "Too large to show.".into(),
        (_, Some("not_image")) => "Not an image this viewer shows.".into(),
        (_, Some("lfs_pointer")) => "A Git LFS pointer: the image itself is not checked out.".into(),
        _ => "Could not read this.".into(),
    }
}

impl FilesView {
    pub fn new(client: Client, pane: String, host: Target, mono: SharedString, font_size: f32, copy_on_select: bool, cx: &mut Context<Self>) -> Self {
        let filter = cx.new(|cx| TextInput::new(cx, "Filter", false));
        let subs = vec![cx.subscribe(&filter, |this: &mut Self, input, ev: &TextInputEvent, cx| match ev {
            TextInputEvent::Changed => {
                this.filter_cache = input.read(cx).text();
                this.rebuild_rows();
                cx.notify();
            }
            TextInputEvent::Cancel => {
                this.filter.update(cx, |f, cx| f.set_text("", cx));
                this.filter_cache.clear();
                this.rebuild_rows();
                cx.notify();
            }
            // Enter in the Filter opens the row under the cursor, else the
            // first one.
            TextInputEvent::Submit => {
                let at = this.cursor.or_else(|| match step(&this.rows, None, Move::Down) {
                    Some(Step::To(i)) => Some(i),
                    _ => None,
                });
                if let Some(i) = at {
                    this.activate(i, cx);
                }
            }
            TextInputEvent::Tab(_) | TextInputEvent::BackspaceEmpty => {}
        })];
        let focus = cx.focus_handle();
        let md_sel = cx.new(|_| ChatSelection::new(focus.clone()));
        let mut this = FilesView {
            client,
            target: FilesTarget { pane, place: None },
            places: Vec::new(),
            places_open: false,
            root: String::new(),
            tree: Tree::default(),
            rows: Vec::new(),
            cursor: None,
            tree_scroll: UniformListScrollHandle::new(),
            filter,
            filter_cache: String::new(),
            focus,
            text_focus: cx.focus_handle(),
            file: None,
            seq: 0,
            doc_scroll: UniformListScrollHandle::new(),
            row_px_cached: px(0.),
            mono,
            font_size,
            copy_on_select,
            maximized: false,
            sel: None,
            selecting: false,
            copied: None,
            find: None,
            goto: None,
            line_bar: None,
            history: nav::History::default(),
            tree_hidden: false,
            view_focus: cx.focus_handle(),
            states: vec![State::Normal],
            tokens: HashMap::new(),
            preview: true,
            md_sel,
            host,
            editor: Editor::Zed,
            row_menu: None,
            notice: None,
            _subs: subs,
        };
        this.load_wanted(false, cx);
        this.load_places(cx);
        this
    }

    /// The settings it draws with, and whether the panel fills the window.
    pub fn set_style(&mut self, mono: SharedString, font_size: f32, copy_on_select: bool, maximized: bool) {
        if font_size != self.font_size {
            self.tokens.clear();
        }
        self.mono = mono;
        self.font_size = font_size;
        self.copy_on_select = copy_on_select;
        self.maximized = maximized;
    }

    /// The editor Open in uses first (Settings → Default editor).
    pub fn set_editor(&mut self, editor: Editor) {
        self.editor = editor;
    }

    /// A file is open (the panel is wide enough for it beside the tree).
    pub fn has_file(&self) -> bool {
        self.file.is_some()
    }

    /// The tree's focus, which the keys move in.
    pub fn tree_focus(&self) -> FocusHandle {
        self.focus.clone()
    }

    // --- open with ---------------------------------------------------------------

    /// Right-click on row i: the cursor goes to it and its menu opens.
    fn open_row_menu(&mut self, i: usize, pos: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(i) else { return };
        if matches!(row.kind, RowKind::Note(_)) {
            return;
        }
        let path = open_with::full_path(&self.root, &row.path);
        self.cursor = Some(i);
        self.places_open = false;
        self.row_menu = Some(RowMenu { pos, path, sub: false });
        cx.notify();
    }

    fn open_in(&mut self, editor: Editor, cx: &mut Context<Self>) {
        let Some(menu) = self.row_menu.take() else { return };
        let r = match menu.path {
            Some(path) => open_with::open(editor, &self.host, &path),
            None => Err(open_with::Refused::BadPath),
        };
        if let Err(e) = r {
            self.show_notice(e.message(), true, cx);
        }
        cx.notify();
    }

    fn show_notice(&mut self, text: String, warn: bool, cx: &mut Context<Self>) {
        let turn = Instant::now();
        self.notice = Some((text, turn, warn));
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(5)).await;
            let _ = this.update(cx, |this, cx| {
                if this.notice.as_ref().is_some_and(|(_, n, _)| *n == turn) {
                    this.notice = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    // --- loading ---------------------------------------------------------------

    fn load_places(&mut self, cx: &mut Context<Self>) {
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            // A view-only device has none (and may be refused): no Places.
            let places = client.places().await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                this.places = places;
                cx.notify();
            });
        })
        .detach();
    }

    /// Asks for every open folder not loaded yet; now: the pane's root as
    /// it is now (Refresh).
    fn load_wanted(&mut self, now: bool, cx: &mut Context<Self>) {
        for dir in self.tree.wanted() {
            self.tree.set(&dir, Listing::Loading);
            let client = self.client.clone();
            let target = self.target.clone();
            cx.spawn(async move |this, cx| {
                let r = client.files_tree(&target, &dir, now && dir.is_empty()).await;
                let _ = this.update(cx, |this, cx| {
                    if this.target != target {
                        return;
                    }
                    match r {
                        Ok(t) => {
                            if !this.root.is_empty() && t.root != this.root {
                                // The pane moved: what was listed is another folder's.
                                this.root = t.root.clone();
                                this.tree.clear();
                                this.tree.set(&dir, Listing::Loaded { entries: t.entries, truncated: t.truncated });
                                this.load_wanted(false, cx);
                            } else {
                                this.root = t.root.clone();
                                this.tree.set(&dir, Listing::Loaded { entries: t.entries, truncated: t.truncated });
                            }
                        }
                        Err(e) => this.tree.set(&dir, Listing::Failed(failure(&e))),
                    }
                    this.rebuild_rows();
                    cx.notify();
                });
            })
            .detach();
        }
        self.rebuild_rows();
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.tree.clear();
        self.load_wanted(true, cx);
        if let Some(path) = self.file.as_ref().map(|f| f.path.clone()) {
            self.open_file(path, false, cx);
        }
        cx.notify();
    }

    fn set_place(&mut self, place: Option<String>, cx: &mut Context<Self>) {
        self.places_open = false;
        if self.target.place == place {
            cx.notify();
            return;
        }
        self.target.place = place;
        self.root.clear();
        self.tree = Tree::default();
        self.cursor = None;
        self.file = None;
        self.goto = None;
        self.find = None;
        self.line_bar = None;
        self.tree_hidden = false;
        self.history.clear();
        self.load_wanted(false, cx);
        cx.notify();
    }

    fn rebuild_rows(&mut self) {
        let filter = self.filter_text();
        let at = self.cursor.and_then(|i| self.rows.get(i)).map(|r| r.path.clone());
        self.rows = self.tree.rows(&filter);
        self.cursor = at.and_then(|p| self.rows.iter().position(|r| r.path == p));
    }

    fn filter_text(&self) -> String {
        self.filter_cache.clone()
    }

    fn toggle_dir(&mut self, path: String, cx: &mut Context<Self>) {
        if !self.tree.open.remove(&path) {
            self.tree.open.insert(path);
            self.load_wanted(false, cx);
        }
        self.rebuild_rows();
        cx.notify();
    }

    fn open_file(&mut self, path: String, reveal: bool, cx: &mut Context<Self>) {
        self.seq += 1;
        let seq = self.seq;
        let same = self.file.as_ref().is_some_and(|f| f.path == path);
        self.history.push(&path);
        if !same {
            self.sel = None;
            self.find = None;
            self.line_bar = None;
            self.preview = true;
            self.doc_scroll.scroll_to_item(0, ScrollStrategy::Top);
        }
        let size = self.size_of(&path);
        self.file = Some(OpenFile { path: path.clone(), size, body: Body::Loading, seq });
        self.states = vec![State::Normal];
        self.tokens.clear();
        let client = self.client.clone();
        let target = self.target.clone();
        cx.spawn(async move |this, cx| {
            let body = match image_format(&path) {
                Some(format) => match client.file_image(&target, &path, reveal).await {
                    Ok((bytes, _)) => Body::Image(Arc::new(Image::from_bytes(format, bytes))),
                    Err(e) if e.code.as_deref() == Some("sensitive") => Body::Sensitive,
                    Err(e) => Body::Failed(failure(&e)),
                },
                None => match client.file_content(&target, &path, reveal).await {
                    Ok(FileContent::Text(t)) => {
                        // Split off the UI thread: a 4 MiB file is many lines.
                        let md = is_markdown(&path) && t.text.len() <= PREVIEW_MAX;
                        let text = Arc::new(t.text);
                        let for_doc = text.clone();
                        let doc = cx.background_executor().spawn(async move { Doc::new(&for_doc) }).await;
                        Body::Text { doc: Arc::new(doc), lang: lang_for(&path), markdown: md.then_some(text) }
                    }
                    Ok(FileContent::NotShown { reason, size, .. }) => Body::NotShown { reason, size },
                    Ok(FileContent::Sensitive { .. }) => Body::Sensitive,
                    Err(e) => Body::Failed(failure(&e)),
                },
            };
            let _ = this.update(cx, |this, cx| {
                let Some(f) = this.file.as_mut().filter(|f| f.seq == seq) else { return };
                f.body = body;
                if this.find.is_some() {
                    this.run_find(cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// A file's size from the listing of its folder, if loaded.
    fn size_of(&self, path: &str) -> Option<u64> {
        let name = path.rsplit('/').next()?;
        match self.tree.dirs.get(parent_path(path))? {
            Listing::Loaded { entries, .. } => entries.iter().find(|e| e.name == name).map(|e| e.size),
            _ => None,
        }
    }

    // --- tree --------------------------------------------------------------------

    fn tree_move(&mut self, m: Move, cx: &mut Context<Self>) {
        match step(&self.rows, self.cursor, m) {
            Some(Step::To(i)) => {
                self.cursor = Some(i);
                self.tree_scroll.scroll_to_item(i, ScrollStrategy::Nearest);
            }
            Some(Step::Toggle(p)) => self.toggle_dir(p, cx),
            None => {}
        }
        cx.notify();
    }

    fn activate(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(i).cloned() else { return };
        self.cursor = Some(i);
        match row.kind {
            RowKind::Dir { .. } => self.toggle_dir(row.path, cx),
            RowKind::File => self.open_file(row.path, false, cx),
            RowKind::Note(_) => {}
        }
    }

    fn on_tree_up(&mut self, _: &TreeUp, _: &mut Window, cx: &mut Context<Self>) {
        self.tree_move(Move::Up, cx);
    }
    fn on_tree_down(&mut self, _: &TreeDown, _: &mut Window, cx: &mut Context<Self>) {
        self.tree_move(Move::Down, cx);
    }
    fn on_tree_left(&mut self, _: &TreeLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.tree_move(Move::Left, cx);
    }
    fn on_tree_right(&mut self, _: &TreeRight, _: &mut Window, cx: &mut Context<Self>) {
        self.tree_move(Move::Right, cx);
    }
    fn on_tree_first(&mut self, _: &TreeFirst, _: &mut Window, cx: &mut Context<Self>) {
        self.tree_move(Move::First, cx);
    }
    fn on_tree_last(&mut self, _: &TreeLast, _: &mut Window, cx: &mut Context<Self>) {
        self.tree_move(Move::Last, cx);
    }
    fn on_tree_open(&mut self, _: &TreeOpen, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(i) = self.cursor {
            self.activate(i, cx);
        }
    }

    /// Opens the folders leading to path, so the tree shows where it is, and
    /// puts the cursor on it.
    fn reveal(&mut self, path: &str, cx: &mut Context<Self>) {
        let mut dir = parent_path(path).to_string();
        while !dir.is_empty() {
            self.tree.open.insert(dir.clone());
            dir = parent_path(&dir).to_string();
        }
        self.load_wanted(false, cx);
        self.rebuild_rows();
        if let Some(i) = self.rows.iter().position(|r| r.path == path) {
            self.cursor = Some(i);
            self.tree_scroll.scroll_to_item(i, ScrollStrategy::Center);
        }
    }

    // --- VS Code's keys ------------------------------------------------------------

    /// Ctrl+Shift+E: the tree takes the keys (shown again if hidden), the
    /// cursor on a row.
    fn on_focus_tree(&mut self, _: &FocusTree, window: &mut Window, cx: &mut Context<Self>) {
        self.tree_hidden = false;
        if self.cursor.is_none()
            && let Some(Step::To(i)) = step(&self.rows, None, Move::Down)
        {
            self.cursor = Some(i);
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Ctrl+B: hides or shows the tree while a file is open (with none, the
    /// tree is all the panel shows). Hidden with the focus in it, the focus
    /// goes to the file, so keys never go to a tree not on screen.
    fn on_toggle_tree(&mut self, _: &ToggleTree, window: &mut Window, cx: &mut Context<Self>) {
        if self.file.is_none() {
            return;
        }
        self.tree_hidden = !self.tree_hidden;
        if self.tree_hidden && self.focus.contains_focused(window, cx) {
            let to = if self.showing_source() { self.text_focus.clone() } else { self.view_focus.clone() };
            window.focus(&to, cx);
        }
        cx.notify();
    }

    /// Ctrl+Shift+V: a Markdown file's preview or its source.
    fn on_toggle_preview(&mut self, _: &TogglePreview, _: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.file.as_ref().map(|f| &f.body), Some(Body::Text { markdown: Some(_), .. })) {
            self.preview = !self.preview;
            self.find = None;
            self.line_bar = None;
            cx.notify();
        }
    }

    fn on_back(&mut self, _: &NavBack, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(p) = self.history.back() {
            self.reveal(&p, cx);
            self.open_file(p, false, cx);
        }
    }

    fn on_forward(&mut self, _: &NavForward, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(p) = self.history.forward() {
            self.reveal(&p, cx);
            self.open_file(p, false, cx);
        }
    }

    /// The path (under the root) the path keys act on, see nav::subject.
    fn subject(&self, window: &Window, cx: &App) -> Option<String> {
        let cursor = self.cursor.and_then(|i| self.rows.get(i)).filter(|r| !matches!(r.kind, RowKind::Note(_))).map(|r| r.path.as_str());
        let file = self.file.as_ref().map(|f| f.path.as_str());
        nav::subject(self.focus.contains_focused(window, cx), cursor, file).map(str::to_string)
    }

    fn copy_path(&mut self, relative: bool, window: &Window, cx: &mut Context<Self>) {
        let Some(rel) = self.subject(window, cx) else { return };
        let text = if relative { Some(rel) } else { open_with::full_path(&self.root, &rel) };
        match text {
            Some(t) => {
                cx.write_to_clipboard(ClipboardItem::new_string(t.clone()));
                self.show_notice(format!("Copied {t}"), false, cx);
            }
            None => self.show_notice("This path cannot be copied.".into(), true, cx),
        }
        cx.notify();
    }

    fn on_copy_path(&mut self, _: &CopyPath, window: &mut Window, cx: &mut Context<Self>) {
        self.copy_path(false, window, cx);
    }

    fn on_copy_relative_path(&mut self, _: &CopyRelativePath, window: &mut Window, cx: &mut Context<Self>) {
        self.copy_path(true, window, cx);
    }

    /// Open in the default editor, as the row menu's first item does.
    fn on_open_in_editor(&mut self, _: &OpenInEditor, window: &mut Window, cx: &mut Context<Self>) {
        let Some(rel) = self.subject(window, cx) else { return };
        let r = match open_with::full_path(&self.root, &rel) {
            Some(path) => open_with::open(self.editor, &self.host, &path),
            None => Err(open_with::Refused::BadPath),
        };
        if let Err(e) = r {
            self.show_notice(e.message(), true, cx);
        }
        cx.notify();
    }

    /// Ctrl+G: Go to line's box, over the file's source.
    fn on_goto_line(&mut self, _: &GotoLine, window: &mut Window, cx: &mut Context<Self>) {
        let Some(n) = self.doc().map(|d| d.lines.len()) else { return };
        self.preview = false;
        self.find = None;
        if self.line_bar.is_none() {
            let input = cx.new(|cx| TextInput::new(cx, format!("Go to line (1 to {n})"), false));
            let sub = cx.subscribe_in(&input, window, |this: &mut Self, input, ev: &TextInputEvent, window, cx| match ev {
                TextInputEvent::Submit => {
                    let q = input.read(cx).text();
                    if let Some(line) = this.doc().and_then(|d| nav::goto_line(&q, d.lines.len()).map(|l| (l, d.lines[l].len()))) {
                        this.sel = Some(((line.0, 0), (line.0, line.1)));
                        this.doc_scroll.scroll_to_item(line.0, ScrollStrategy::Center);
                        this.line_bar = None;
                        window.focus(&this.text_focus, cx);
                    }
                    cx.notify();
                }
                TextInputEvent::Cancel => {
                    this.line_bar = None;
                    window.focus(&this.text_focus, cx);
                    cx.notify();
                }
                TextInputEvent::Changed | TextInputEvent::Tab(_) | TextInputEvent::BackspaceEmpty => {}
            });
            self._subs.push(sub);
            self.line_bar = Some(input);
        }
        if let Some(i) = &self.line_bar {
            window.focus(&i.focus_handle(cx), cx);
        }
        cx.notify();
    }

    // --- Go to file (Ctrl+P) -------------------------------------------------------

    fn on_quick_open(&mut self, _: &QuickOpen, window: &mut Window, cx: &mut Context<Self>) {
        if self.goto.is_none() {
            let input = cx.new(|cx| TextInput::new(cx, "Go to file by name…", false));
            let sub = cx.subscribe_in(&input, window, |this: &mut Self, _, ev: &TextInputEvent, window, cx| match ev {
                TextInputEvent::Changed => this.goto_search(cx),
                TextInputEvent::Submit => {
                    let pick = this.goto.as_ref().and_then(|g| g.results.get(g.at)).map(|r| r.path.clone());
                    if let Some(p) = pick {
                        this.goto_pick(p, window, cx);
                    }
                }
                TextInputEvent::Cancel => {
                    this.goto = None;
                    window.focus(&this.focus, cx);
                    cx.notify();
                }
                TextInputEvent::Tab(_) | TextInputEvent::BackspaceEmpty => {}
            });
            self._subs.push(sub);
            self.goto = Some(GoTo { input, results: Vec::new(), at: 0, seq: 0, status: None });
        }
        if let Some(g) = &self.goto {
            window.focus(&g.input.focus_handle(cx), cx);
        }
        cx.notify();
    }

    fn goto_search(&mut self, cx: &mut Context<Self>) {
        let Some(g) = self.goto.as_mut() else { return };
        g.seq += 1;
        let seq = g.seq;
        let q = g.input.read(cx).text();
        if q.trim().is_empty() {
            g.results.clear();
            g.status = None;
            cx.notify();
            return;
        }
        g.status = Some("Searching…".into());
        let client = self.client.clone();
        let target = self.target.clone();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(FIND_DEBOUNCE).await;
            let still = this.update(cx, |this, _| this.goto.as_ref().is_some_and(|g| g.seq == seq)).unwrap_or(false);
            if !still {
                return;
            }
            let r = client.find_files(&target, &q).await;
            let _ = this.update(cx, |this, cx| {
                let Some(g) = this.goto.as_mut().filter(|g| g.seq == seq) else { return };
                match r {
                    Ok(f) => {
                        g.status = match (f.results.is_empty(), f.truncated || f.incomplete) {
                            (true, _) => Some("No file matches.".into()),
                            (false, true) => Some("More files match: type more of the name.".into()),
                            (false, false) => None,
                        };
                        g.results = f.results;
                        g.at = 0;
                    }
                    Err(e) if e.status == 404 && e.code.is_none() => g.status = Some("This server cannot search files.".into()),
                    Err(e) => g.status = Some(failure(&e)),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn goto_pick(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        self.goto = None;
        self.reveal(&path, cx);
        self.open_file(path, false, cx);
        window.focus(&self.text_focus, cx);
    }

    fn goto_move(&mut self, down: bool, cx: &mut Context<Self>) {
        if let Some(g) = self.goto.as_mut().filter(|g| !g.results.is_empty()) {
            let n = g.results.len();
            g.at = if down { (g.at + 1) % n } else { (g.at + n - 1) % n };
            cx.notify();
        }
    }

    // --- find in file (Ctrl+F) -------------------------------------------------------

    fn doc(&self) -> Option<&Arc<Doc>> {
        match self.file.as_ref().map(|f| &f.body) {
            Some(Body::Text { doc, .. }) => Some(doc),
            _ => None,
        }
    }

    fn showing_source(&self) -> bool {
        match self.file.as_ref().map(|f| &f.body) {
            Some(Body::Text { markdown, .. }) => markdown.is_none() || !self.preview,
            _ => false,
        }
    }

    fn on_find(&mut self, _: &FindInFile, window: &mut Window, cx: &mut Context<Self>) {
        if self.doc().is_none() {
            return;
        }
        // Find works on the source.
        self.preview = false;
        self.line_bar = None;
        if self.find.is_none() {
            let input = cx.new(|cx| TextInput::new(cx, "Find in file", false));
            let sub = cx.subscribe_in(&input, window, |this: &mut Self, _, ev: &TextInputEvent, window, cx| match ev {
                TextInputEvent::Changed => this.run_find(cx),
                TextInputEvent::Submit => this.find_step(true, cx),
                TextInputEvent::Cancel => {
                    this.find = None;
                    window.focus(&this.text_focus, cx);
                    cx.notify();
                }
                TextInputEvent::Tab(_) | TextInputEvent::BackspaceEmpty => {}
            });
            self._subs.push(sub);
            self.find = Some(FindBar { input, matches: Vec::new(), current: 0 });
        }
        // A selection on one line is what to find.
        if let (Some((a, b)), Some(doc)) = (self.sel, self.doc()) {
            if a.0 == b.0 && a != b {
                let q = doc.text_between(a, b);
                if let Some(f) = &self.find {
                    f.input.update(cx, |i, cx| i.set_text(q, cx));
                }
                self.run_find(cx);
            }
        }
        if let Some(f) = &self.find {
            window.focus(&f.input.focus_handle(cx), cx);
        }
        cx.notify();
    }

    /// F3 (Enter in the find box): the next match; with no find open, the
    /// find box opens.
    fn on_find_next(&mut self, _: &FindNext, window: &mut Window, cx: &mut Context<Self>) {
        if self.find.is_some() && self.showing_source() {
            self.find_step(true, cx);
        } else {
            self.on_find(&FindInFile, window, cx);
        }
    }

    /// Shift+F3 (Shift+Enter in the find box): the match before.
    fn on_find_prev(&mut self, _: &FindPrev, window: &mut Window, cx: &mut Context<Self>) {
        if self.find.is_some() && self.showing_source() {
            self.find_step(false, cx);
        } else {
            self.on_find(&FindInFile, window, cx);
        }
    }

    /// Esc in the file: closes find or Go to line; with neither open, the
    /// key goes on to the workspace (its Esc).
    fn on_close_find(&mut self, _: &CloseFind, _: &mut Window, cx: &mut Context<Self>) {
        if self.find.is_none() && self.line_bar.is_none() {
            cx.propagate();
            return;
        }
        self.find = None;
        self.line_bar = None;
        cx.notify();
    }

    fn run_find(&mut self, cx: &mut Context<Self>) {
        let Some(doc) = self.doc().cloned() else { return };
        let Some(f) = self.find.as_mut() else { return };
        let q = f.input.read(cx).text();
        f.matches = doc.find(&q, FIND_CAP);
        // The first match at or below the top of the view.
        let top = self.doc_scroll.0.borrow().base_handle.offset().y;
        let row = self.row_px_cached;
        let first_line = if row > px(0.) { ((-top) / row).max(0.) as usize } else { 0 };
        f.current = f.matches.iter().position(|(l, _)| *l >= first_line).unwrap_or(0);
        if let Some((l, _)) = f.matches.get(f.current) {
            self.doc_scroll.scroll_to_item(*l, ScrollStrategy::Center);
        }
        cx.notify();
    }

    fn find_step(&mut self, next: bool, cx: &mut Context<Self>) {
        let Some(f) = self.find.as_mut().filter(|f| !f.matches.is_empty()) else { return };
        let n = f.matches.len();
        f.current = if next { (f.current + 1) % n } else { (f.current + n - 1) % n };
        let line = f.matches[f.current].0;
        self.doc_scroll.scroll_to_item(line, ScrollStrategy::Center);
        cx.notify();
    }

    // --- selection ------------------------------------------------------------------

    fn row_units(&self) -> f32 {
        (self.font_size * 1.5).round()
    }

    fn gutter_units(&self, lines: usize) -> f32 {
        let digits = lines.max(1).to_string().len().max(3) as f32;
        (digits * self.font_size * 0.62 + 24.).round()
    }

    /// The (line, byte) under a window position in the file's lines.
    fn hit(&self, pos: Point<Pixels>, window: &mut Window) -> Option<(usize, usize)> {
        let doc = self.doc()?.clone();
        let (bounds, offset) = {
            let st = self.doc_scroll.0.borrow();
            (st.base_handle.bounds(), st.base_handle.offset())
        };
        let rem = window.rem_size();
        let row = rem * (self.row_units() / 16.);
        let y = pos.y - bounds.top() - offset.y;
        let line = ((y / row).floor().max(0.) as usize).min(doc.lines.len().saturating_sub(1));
        let x = pos.x - bounds.left() - offset.x - rem * (self.gutter_units(doc.lines.len()) / 16.);
        let text = &doc.lines[line];
        if text.is_empty() || x <= px(0.) {
            return Some((line, 0));
        }
        let run = TextRun {
            len: text.len(),
            font: gpui::font(self.mono.clone()),
            color: gpui::black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let shaped = window.text_system().shape_line(SharedString::from(text.clone()), rem * (self.font_size / 16.), &[run], None);
        Some((line, shaped.closest_index_for_x(x)))
    }

    fn text_mouse_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.text_focus, cx);
        let Some(p) = self.hit(ev.position, window) else { return };
        let doc = self.doc().cloned();
        match (ev.click_count, doc) {
            (2, Some(doc)) => {
                let w = word_at(&doc.lines[p.0], p.1);
                self.sel = Some(((p.0, w.start), (p.0, w.end)));
                self.selecting = false;
                self.selection_done(cx);
            }
            (n, Some(doc)) if n >= 3 => {
                self.sel = Some(((p.0, 0), (p.0, doc.lines[p.0].len())));
                self.selecting = false;
                self.selection_done(cx);
            }
            _ => {
                self.sel = Some((p, p));
                self.selecting = true;
            }
        }
        cx.notify();
    }

    fn text_mouse_move(&mut self, ev: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.selecting {
            return;
        }
        if ev.pressed_button != Some(MouseButton::Left) {
            self.selecting = false;
            self.selection_done(cx);
            return;
        }
        if let (Some(p), Some((a, _))) = (self.hit(ev.position, window), self.sel) {
            self.sel = Some((a, p));
            cx.notify();
        }
    }

    fn text_mouse_up(&mut self, cx: &mut Context<Self>) {
        if self.selecting {
            self.selecting = false;
            self.selection_done(cx);
        }
    }

    fn selected_text(&self) -> Option<String> {
        let (a, b) = self.sel?;
        (a != b).then(|| self.doc().map(|d| d.text_between(a, b))).flatten()
    }

    /// A drag ended: copied when copy-on-select is on.
    fn selection_done(&mut self, cx: &mut Context<Self>) {
        if !self.copy_on_select {
            return;
        }
        if let Some(t) = self.selected_text() {
            cx.write_to_clipboard(ClipboardItem::new_string(t));
            self.copied = Some(Instant::now());
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(1300)).await;
                let _ = this.update(cx, |_, cx| cx.notify());
            })
            .detach();
        }
    }

    fn on_copy(&mut self, _: &CopyText, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(t) = self.selected_text() {
            cx.write_to_clipboard(ClipboardItem::new_string(t));
            self.copied = Some(Instant::now());
            cx.notify();
        }
    }

    fn on_select_all(&mut self, _: &SelectAllText, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(doc) = self.doc() {
            let last = doc.lines.len().saturating_sub(1);
            self.sel = Some(((0, 0), (last, doc.lines[last].len())));
            cx.notify();
        }
    }

    // --- syntax ---------------------------------------------------------------------

    fn line_tokens(&mut self, doc: &Doc, lang: &'static Lang, line: usize) -> Vec<(Range<usize>, Token)> {
        if let Some(t) = self.tokens.get(&line) {
            return t.clone();
        }
        // The state lines start in, worked out down to this one once.
        while self.states.len() <= line {
            let i = self.states.len() - 1;
            let (_, end) = scan(lang, &doc.lines[i], self.states[i]);
            self.states.push(end);
        }
        let (t, _) = scan(lang, &doc.lines[line], self.states[line]);
        if self.tokens.len() > 20_000 {
            self.tokens.clear();
        }
        self.tokens.insert(line, t.clone());
        t
    }
}

impl Focusable for FilesView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

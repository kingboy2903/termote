//! The Files panel's place in the workspace: the rail's Files button opens
//! or closes it, docked beside the rail (the PWA's side panel), one Files
//! per pane so each keeps its open folders and file, and only one of the
//! side panels (Files, Git) at a time, as the PWA shows them.

use super::Workspace;
use crate::files::{FilesEvent, FilesView};
use gpui::{AnyElement, AppContext, Context, Entity, IntoElement, ParentElement, SharedString, Styled, Window, div};
use std::collections::{HashMap, HashSet};

use crate::theme::Theme;

#[derive(Default)]
pub(super) struct FilesPanel {
    open: bool,
    maximized: bool,
    views: HashMap<String, Entity<FilesView>>,
    /// The Git panel showed at the last frame (it opening closes Files).
    git_was_open: bool,
}

impl Workspace {
    /// Files reads the pane's folder: it needs a pane and caps.files.
    pub(super) fn files_offered(&self) -> bool {
        self.current_pane().is_some() && self.snapshot.as_ref().is_some_and(|s| s.caps.files)
    }

    pub(super) fn files_open(&self) -> bool {
        self.files.open
    }

    /// Whether Files fills the room of the views (the terminal or Chat).
    pub(super) fn files_maximized(&self) -> bool {
        self.files.open && self.files.maximized && self.files_offered()
    }

    pub(super) fn toggle_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.files.open = !self.files.open;
        if self.files.open {
            // One side panel at a time.
            self.git_panel = None;
            self.close_thread(cx);
            if let Some(v) = self.files_view(cx) {
                let f = v.read(cx).tree_focus();
                window.focus(&f, cx);
            }
        } else {
            self.files.maximized = false;
        }
        cx.notify();
    }

    /// Another side panel takes its place.
    pub(super) fn close_files(&mut self) {
        self.files.open = false;
        self.files.maximized = false;
    }

    /// The current pane's Files, made the first time it is shown.
    fn files_view(&mut self, cx: &mut Context<Self>) -> Option<Entity<FilesView>> {
        let pane = self.current_pane()?;
        if let Some(v) = self.files.views.get(&pane) {
            return Some(v.clone());
        }
        // Forget the Files of panes that are gone.
        if let Some(s) = &self.snapshot {
            let live: HashSet<&str> = s.groups.iter().flat_map(|g| g.tabs.iter()).flat_map(|t| t.panes.iter()).map(|p| p.id.as_str()).collect();
            self.files.views.retain(|p, _| live.contains(p.as_str()));
        }
        let client = self.client.clone();
        let mono = SharedString::from(self.settings.font_family.clone());
        let (size, copy) = (self.settings.font_size, self.settings.chat_copy_on_select);
        let host = self.settings.target().unwrap_or(termote_client::Target::Local);
        let view = cx.new(|cx| FilesView::new(client, pane.clone(), host, mono, size, copy, cx));
        self._subs.push(cx.subscribe(&view, |this, _, ev: &FilesEvent, cx| {
            match ev {
                FilesEvent::Close => {
                    this.files.open = false;
                    this.files.maximized = false;
                }
                FilesEvent::ToggleMaximize => this.files.maximized = !this.files.maximized,
            }
            cx.notify();
        }));
        self.files.views.insert(pane, view.clone());
        Some(view)
    }

    /// The panel as it shows now: narrow with the tree alone, wider once a
    /// file is open, the whole room when maximized.
    pub(super) fn files_panel_view(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let git = self.git_panel.is_some();
        if git && !self.files.git_was_open {
            self.files.open = false;
            self.files.maximized = false;
        }
        self.files.git_was_open = git;
        if !self.files.open || !self.files_offered() {
            return None;
        }
        let view = self.files_view(cx)?;
        let maximized = self.files.maximized;
        let mono = SharedString::from(self.settings.font_family.clone());
        let (size, copy) = (self.settings.font_size, self.settings.chat_copy_on_select);
        let editor = crate::files::open_with::Editor::from_setting(&self.settings.default_editor);
        let has_file = view.update(cx, |v, _| {
            v.set_style(mono, size, copy, maximized);
            v.set_editor(editor);
            v.has_file()
        });
        let t = cx.global::<Theme>().clone();
        if maximized {
            return Some(div().h_full().min_w_0().flex_1().border_l_1().border_color(t.border).child(view).into_any_element());
        }
        let panel = div().size_full().min_w_0().border_l_1().border_color(t.border).child(view);
        Some(self.side_panel_frame("files-resize", crate::panel_resize::Slot::of_side_panel(has_file), panel, window, cx))
    }
}

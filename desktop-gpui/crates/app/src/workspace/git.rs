//! The Git panel's place in the workspace: the rail's git button opens or
//! closes it, and it follows the current pane, the device's role and the
//! terminal font.

use super::{Workspace, WorkspaceEvent};
use crate::git_panel::{GitPanel, GitPanelEvent};
use gpui::{AnyElement, AppContext, Context, SharedString, Window};

impl Workspace {
    /// The pane the panel reads, whether this device may change files, and
    /// whether a discard can keep the file in Termote's trash.
    fn git_context(&self) -> Option<(String, bool, bool)> {
        let pane = self.current_pane()?;
        let caps = &self.snapshot.as_ref()?.caps;
        let read_only = !caps.can_write();
        Some((pane, read_only, !read_only && caps.trash))
    }

    pub(super) fn toggle_git(&mut self, cx: &mut Context<Self>) {
        if self.git_panel.take().is_none() {
            let Some((pane, read_only, can_discard)) = self.git_context() else { return };
            self.close_thread(cx);
            let client = self.client.clone();
            let mono = SharedString::from(self.settings.font_family.clone());
            let panel = cx.new(|cx| GitPanel::new(client, pane, read_only, can_discard, mono, cx));
            self._subs.push(cx.subscribe(&panel, |this, _, ev: &GitPanelEvent, cx| match ev {
                GitPanelEvent::Close => {
                    this.git_panel = None;
                    cx.notify();
                }
                GitPanelEvent::Unauthorized => cx.emit(WorkspaceEvent::Unauthorized),
            }));
            self.git_panel = Some(panel);
        }
        cx.notify();
    }

    /// The panel, told the pane shown now (another pane reads its own
    /// repository); closed once no pane is shown.
    pub(super) fn git_panel_view(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let panel = self.git_panel.clone()?;
        let Some((pane, read_only, can_discard)) = self.git_context() else {
            self.git_panel = None;
            return None;
        };
        let mono = SharedString::from(self.settings.font_family.clone());
        let wide = panel.update(cx, |p, cx| {
            p.set_context(&pane, read_only, can_discard, mono, cx);
            p.has_diff()
        });
        Some(self.side_panel_frame("git-resize", crate::panel_resize::Slot::of_side_panel(wide), panel, window, cx))
    }
}

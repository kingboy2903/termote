//! The side panels' (Files, Git, a thread) frame in the workspace: the width they show
//! (panel_resize) and the handle on their left edge that drags it. A drag
//! keeps the panel's right edge where it was and sets the width from the
//! mouse; the workspace's own mouse handlers (shell.rs) follow it, and the
//! width is saved once, on mouse up.

use super::{Workspace, WorkspaceEvent};
use crate::panel_resize::{self, PanelDrag, Slot};
use crate::theme::Theme;
use gpui::{AnyElement, Context, InteractiveElement, IntoElement, MouseButton, MouseDownEvent, ParentElement, Window};

impl Workspace {
    /// px at 100% zoom: the window's width and the zoom.
    fn zoomed_width(&self, window: &Window) -> (f32, f32) {
        let scale = self.settings.ui_scale as f32 / 100.0;
        (f32::from(window.viewport_size().width) / scale, scale)
    }

    /// The zoomed width `slot`'s panel shares: the window's for Files and
    /// Git, what the sidebar and the rail leave for a thread and its Chat.
    pub(super) fn panel_room(&self, slot: Slot, window: &Window) -> f32 {
        let (window_w, _) = self.zoomed_width(window);
        let sidebar = if self.settings.sidebar { self.settings.sidebar_width } else { 0.0 };
        if slot == Slot::Thread { window_w - sidebar - panel_resize::RAIL } else { window_w }
    }

    fn saved_panel_width(&self, slot: Slot) -> f32 {
        match slot {
            Slot::Narrow => self.settings.side_panel_width,
            Slot::Wide => self.settings.side_panel_wide_width,
            Slot::Thread => self.settings.thread_panel_width,
        }
    }

    /// The panel's width now: the drag's while one goes on.
    fn side_panel_width(&self, slot: Slot, window: &Window) -> f32 {
        panel_resize::shown_width(self.saved_panel_width(slot), slot, self.panel_room(slot, window))
    }

    /// `panel` in its frame, as wide as its slot says.
    pub(super) fn side_panel_frame(&self, id: &'static str, slot: Slot, panel: impl IntoElement, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.global::<Theme>().clone();
        let width = self.side_panel_width(slot, window);
        let active = self.panel_drag.is_some_and(|d| d.slot == slot);
        panel_resize::frame(width)
            .child(panel)
            .child(panel_resize::handle(id, active, &t).on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    if ev.click_count >= 2 {
                        // Double-click: back to the default width.
                        this.panel_drag = None;
                        this.set_panel_width(slot, 0.0);
                        cx.emit(WorkspaceEvent::SettingsChanged(this.settings.clone()));
                    } else {
                        let (_, scale) = this.zoomed_width(window);
                        let width = this.side_panel_width(slot, window);
                        let mut drag = PanelDrag::start(f32::from(ev.position.x) / scale, width, slot);
                        drag.saved = this.saved_panel_width(slot);
                        this.panel_drag = Some(drag);
                    }
                    cx.notify();
                }),
            ))
            .into_any_element()
    }

    /// 0: back to the default.
    fn set_panel_width(&mut self, slot: Slot, w: f32) {
        let or = |default: f32| if w == 0.0 { default } else { w };
        match slot {
            Slot::Narrow => self.settings.side_panel_width = or(panel_resize::DEFAULT_NARROW),
            Slot::Wide => self.settings.side_panel_wide_width = w,
            Slot::Thread => self.settings.thread_panel_width = or(panel_resize::DEFAULT_THREAD),
        }
    }

    /// The mouse moved: the drag's width follows it (nothing to do without
    /// a drag). Returns whether a drag is going on.
    pub(super) fn panel_drag_move(&mut self, x: f32, pressed: bool, window: &Window, cx: &mut Context<Self>) -> bool {
        let Some(drag) = self.panel_drag else { return false };
        if !pressed {
            self.panel_drag_end(cx);
            return true;
        }
        let (_, scale) = self.zoomed_width(window);
        let w = drag.width_at(x / scale, self.panel_room(drag.slot, window));
        if w != self.saved_panel_width(drag.slot) {
            self.set_panel_width(drag.slot, w);
            cx.notify();
        }
        true
    }

    /// The drag ends: the width is saved, once.
    pub(super) fn panel_drag_end(&mut self, cx: &mut Context<Self>) {
        if let Some(drag) = self.panel_drag.take() {
            if self.saved_panel_width(drag.slot) != drag.saved {
                cx.emit(WorkspaceEvent::SettingsChanged(self.settings.clone()));
            }
            cx.notify();
        }
    }
}

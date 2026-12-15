//! The Files and Git panels' frame in the workspace: the width they show
//! (panel_resize) and the handle on their left edge that drags it. A drag
//! keeps the panel's right edge where it was and sets the width from the
//! mouse; the workspace's own mouse handlers (shell.rs) follow it, and the
//! width is saved once, on mouse up.

use super::{Workspace, WorkspaceEvent};
use crate::panel_resize::{self, PanelDrag};
use crate::theme::Theme;
use gpui::{AnyElement, Context, InteractiveElement, IntoElement, MouseButton, MouseDownEvent, ParentElement, Window};

impl Workspace {
    /// px at 100% zoom: the window's width and the zoom.
    fn zoomed_width(&self, window: &Window) -> (f32, f32) {
        let scale = self.settings.ui_scale as f32 / 100.0;
        (f32::from(window.viewport_size().width) / scale, scale)
    }

    fn saved_panel_width(&self, wide: bool) -> f32 {
        if wide { self.settings.side_panel_wide_width } else { self.settings.side_panel_width }
    }

    /// The panel's width now: the drag's while one goes on.
    pub(super) fn side_panel_width(&self, wide: bool, window: &Window) -> f32 {
        let (window_w, _) = self.zoomed_width(window);
        panel_resize::shown_width(self.saved_panel_width(wide), wide, window_w)
    }

    /// `panel` in its frame, `wide` while it shows a file or a diff.
    pub(super) fn side_panel_frame(&self, id: &'static str, wide: bool, panel: impl IntoElement, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.global::<Theme>().clone();
        let width = self.side_panel_width(wide, window);
        let active = self.panel_drag.is_some_and(|d| d.wide == wide);
        panel_resize::frame(width)
            .child(panel)
            .child(panel_resize::handle(id, active, &t).on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    if ev.click_count >= 2 {
                        // Double-click: back to the default width.
                        this.panel_drag = None;
                        this.set_panel_width(wide, 0.0);
                        cx.emit(WorkspaceEvent::SettingsChanged(this.settings.clone()));
                    } else {
                        let (_, scale) = this.zoomed_width(window);
                        let width = this.side_panel_width(wide, window);
                        let mut drag = PanelDrag::start(f32::from(ev.position.x) / scale, width, wide);
                        drag.saved = this.saved_panel_width(wide);
                        this.panel_drag = Some(drag);
                    }
                    cx.notify();
                }),
            ))
            .into_any_element()
    }

    fn set_panel_width(&mut self, wide: bool, w: f32) {
        let w = if !wide && w == 0.0 { panel_resize::DEFAULT_NARROW } else { w };
        if wide { self.settings.side_panel_wide_width = w } else { self.settings.side_panel_width = w }
    }

    /// The mouse moved: the drag's width follows it (nothing to do without
    /// a drag). Returns whether a drag is going on.
    pub(super) fn panel_drag_move(&mut self, x: f32, pressed: bool, window: &Window, cx: &mut Context<Self>) -> bool {
        let Some(drag) = self.panel_drag else { return false };
        if !pressed {
            self.panel_drag_end(cx);
            return true;
        }
        let (window_w, scale) = self.zoomed_width(window);
        let w = drag.width_at(x / scale, window_w);
        if w != self.saved_panel_width(drag.wide) {
            self.set_panel_width(drag.wide, w);
            cx.notify();
        }
        true
    }

    /// The drag ends: the width is saved, once.
    pub(super) fn panel_drag_end(&mut self, cx: &mut Context<Self>) {
        if let Some(drag) = self.panel_drag.take() {
            if self.saved_panel_width(drag.wide) != drag.saved {
                cx.emit(WorkspaceEvent::SettingsChanged(self.settings.clone()));
            }
            cx.notify();
        }
    }
}

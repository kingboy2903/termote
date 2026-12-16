//! The side panels' (Files, Git, a thread) width, dragged from their left
//! edge as the PWA's side panel (utils/side-panel-width.ts): one width for
//! Files and Git, kept in the settings, in this app a second one for while
//! the panel shows a file or a diff (the panel widens for it), and a third
//! for a Chat thread. Widths are px at 100% zoom, as the sidebar's.
//!
//! Cost: a drag only changes a number and redraws the workspace once per
//! mouse move (the panels' lists stay virtualized); the width is saved once,
//! on mouse up. The workspace's mouse handlers return at once when no drag
//! is going on.

use crate::theme::Theme;
use crate::ui::u;
use gpui::{Div, ElementId, InteractiveElement, ParentElement, Stateful, Styled, div, prelude::FluentBuilder, px};

/// The narrow panel's width before any drag (the PWA's is 440 at its zoom).
pub const DEFAULT_NARROW: f32 = 320.0;
pub const DEFAULT_THREAD: f32 = 440.0;
/// Narrowest a panel is dragged to: the tree, the wide panel's list beside
/// its file or diff, a thread.
pub const MIN_NARROW: f32 = 240.0;
pub const MIN_WIDE: f32 = 480.0;
pub const MIN_THREAD: f32 = 320.0;
/// The rail right of the panels.
pub const RAIL: f32 = 40.0;
/// Room the terminal or the Chat always keeps beside the panel (MAIN_MIN).
pub const MAIN_MIN: f32 = 360.0;
/// Widest width kept in the settings (SIDE_PANEL_SAVED_MAX).
pub const SAVED_MAX: f32 = 4096.0;

/// Which of the saved widths a panel has.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Slot {
    /// Files' tree or Git's list alone.
    Narrow,
    /// With a file or a diff open.
    Wide,
    Thread,
}

impl Slot {
    pub fn of_side_panel(wide: bool) -> Slot {
        if wide { Slot::Wide } else { Slot::Narrow }
    }
    fn min(self) -> f32 {
        match self {
            Slot::Narrow => MIN_NARROW,
            Slot::Wide => MIN_WIDE,
            Slot::Thread => MIN_THREAD,
        }
    }
}

/// Whether a thread and the Chat both fit in the room between the sidebar
/// and the rail; else the thread takes the Chat's place.
pub fn thread_fits(room: f32) -> bool {
    room - MIN_THREAD >= MAIN_MIN
}

/// The width a drag ends on: within the panel's minimum and what the
/// window leaves (at most 80% of it, and MAIN_MIN for the main area).
pub fn clamp_width(w: f32, slot: Slot, window_w: f32) -> f32 {
    let min = slot.min();
    let max = (window_w * 0.8).min(window_w - MAIN_MIN).max(min);
    if w.is_finite() { w.clamp(min, max) } else { min }
}

/// The width shown: the saved one (0 for the wide panel: none saved, 62% of
/// the window, at least 620, as before any drag), within the limits.
pub fn shown_width(saved: f32, slot: Slot, window_w: f32) -> f32 {
    let w = match slot {
        _ if saved > 0.0 && saved.is_finite() => saved,
        Slot::Wide => (window_w * 0.62).max(620.0),
        Slot::Narrow => DEFAULT_NARROW,
        Slot::Thread => DEFAULT_THREAD,
    };
    clamp_width(w, slot, window_w)
}

/// A saved width read back from the settings file: 0 (the wide one's "not
/// set") or a width within MIN_NARROW..SAVED_MAX; anything else is `default`.
pub fn checked_saved(w: f32, default: f32) -> f32 {
    if w == 0.0 || (w.is_finite() && (MIN_NARROW..=SAVED_MAX).contains(&w)) { w } else { default }
}

/// A drag going on: which width it sets and where the panel's right edge is
/// (px at 100% zoom), so the width is that edge less the mouse's x.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PanelDrag {
    pub slot: Slot,
    pub right: f32,
    /// The saved width when it started (the drag saves only a change).
    pub saved: f32,
}

impl PanelDrag {
    /// A drag started at `x` on the edge of a panel `width` wide.
    pub fn start(x: f32, width: f32, slot: Slot) -> PanelDrag {
        PanelDrag { slot, right: x + width, saved: f32::NAN }
    }

    pub fn width_at(&self, x: f32, window_w: f32) -> f32 {
        clamp_width(self.right - x, self.slot, window_w)
    }
}

/// The handle over a panel's left edge: 6 px to grab, a line lit while
/// hovered or dragged. The caller adds its mouse-down.
pub fn handle(id: impl Into<ElementId>, active: bool, t: &Theme) -> Stateful<Div> {
    let line = t.accent;
    div()
        .id(id)
        .absolute()
        .top_0()
        .bottom_0()
        .left(px(-3.))
        .w(px(6.))
        .flex()
        .justify_center()
        .cursor_col_resize()
        .child(div().w(px(2.)).h_full().when(active, |d| d.bg(line)))
        .hover(move |s| s.bg(line.opacity(0.4)))
}

/// The panel's frame: its width, and the handle on its left edge.
pub fn frame(width: f32) -> Div {
    div().relative().h_full().flex_none().w(u(width))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamps_to_the_window_and_the_minimums() {
        // 1600 wide: at most 1240 (MAIN_MIN) and 1280 (80%).
        assert_eq!(clamp_width(2000.0, Slot::Narrow, 1600.0), 1240.0);
        assert_eq!(clamp_width(100.0, Slot::Narrow, 1600.0), MIN_NARROW);
        assert_eq!(clamp_width(100.0, Slot::Wide, 1600.0), MIN_WIDE);
        // A window too narrow for both keeps the panel's minimum.
        assert_eq!(clamp_width(500.0, Slot::Narrow, 400.0), MIN_NARROW);
        assert_eq!(clamp_width(f32::NAN, Slot::Narrow, 1600.0), MIN_NARROW);
    }

    #[test]
    fn shown_width_falls_back_to_the_defaults() {
        assert_eq!(shown_width(0.0, Slot::Narrow, 1600.0), DEFAULT_NARROW);
        assert_eq!(shown_width(0.0, Slot::Wide, 1600.0), 1600.0 * 0.62);
        assert_eq!(shown_width(0.0, Slot::Wide, 1000.0), 620.0);
        assert_eq!(shown_width(500.0, Slot::Narrow, 1600.0), 500.0);
    }

    #[test]
    fn a_thread_shrinks_before_it_takes_the_chats_place() {
        assert_eq!(shown_width(0.0, Slot::Thread, 1300.0), DEFAULT_THREAD);
        assert_eq!(shown_width(440.0, Slot::Thread, 720.0), 360.0);
        assert_eq!(shown_width(440.0, Slot::Thread, 600.0), MIN_THREAD);
        assert!(thread_fits(680.0) && !thread_fits(679.0));
    }

    #[test]
    fn drag_follows_the_mouse_from_the_right_edge() {
        let d = PanelDrag::start(1000.0, 400.0, Slot::Narrow);
        assert_eq!(d.right, 1400.0);
        assert_eq!(d.width_at(900.0, 1600.0), 500.0);
        assert_eq!(d.width_at(1300.0, 1600.0), MIN_NARROW);
    }

    #[test]
    fn saved_widths_round_trip_and_bad_ones_fall_back() {
        assert_eq!(checked_saved(0.0, DEFAULT_NARROW), 0.0);
        assert_eq!(checked_saved(512.0, DEFAULT_NARROW), 512.0);
        assert_eq!(checked_saved(-5.0, DEFAULT_NARROW), DEFAULT_NARROW);
        assert_eq!(checked_saved(f32::INFINITY, 0.0), 0.0);
        assert_eq!(checked_saved(9999.0, DEFAULT_NARROW), DEFAULT_NARROW);
    }
}

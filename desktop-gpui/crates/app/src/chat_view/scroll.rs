//! How the Chat's list scrolls: it follows the newest message until the
//! reader scrolls up, keeps the reader's place when older messages load, and
//! has a scroll bar and a button that jumps back to the latest message.
//!
//! GPUI's ScrollHandle only knows last frame's offset and range, so whether
//! the list follows the bottom (`stick`) is decided by what the reader does
//! (the wheel, the bar, the button), never by comparing a stale offset with
//! a range that new content just grew.

use super::*;
use gpui::{MouseButton, Pixels, point};

/// Within this many px of the bottom counts as at the bottom.
pub(super) const AT_BOTTOM: f32 = 48.;
/// The thumb is never shorter than this, in px.
const MIN_THUMB: f32 = 24.;

/// The scroll state beside GPUI's handle.
#[derive(Default)]
pub(super) struct ListScroll {
    /// The reader moved the list since the last frame: `stick` is read
    /// again from where it ends up.
    pub(super) user_moved: bool,
    /// Older messages were put above: once laid out, the list moves down by
    /// what they added, so the reader stays on the same message. Holds the
    /// range before they came.
    pub(super) anchor: Option<Pixels>,
    /// Frames waited for that layout (it gives up after a few).
    anchor_frames: u8,
    /// Dragging the thumb: the pointer's y and the offset when it began.
    drag: Option<(Pixels, Pixels)>,
    /// Messages came while the reader was away from the bottom.
    pub(super) unseen: bool,
}

/// Whether an offset (0 at the top, -max at the bottom) is at the bottom.
pub(super) fn at_bottom(offset: f32, max: f32) -> bool {
    max <= 1. || -offset >= max - AT_BOTTOM
}

/// The thumb's height and top within a track as tall as the viewport, for
/// content `max` px taller than it; None when nothing overflows.
pub(super) fn thumb(viewport: f32, max: f32, offset: f32) -> Option<(f32, f32)> {
    if max <= 1. || viewport <= 0. {
        return None;
    }
    let total = viewport + max;
    let h = (viewport * viewport / total).max(MIN_THUMB).min(viewport);
    let top = ((-offset).clamp(0., max) / max) * (viewport - h);
    Some((h, top))
}

/// The offset a thumb drag of `dy` px gives, from the offset at its start.
pub(super) fn drag_offset(start: f32, dy: f32, viewport: f32, max: f32) -> f32 {
    let Some((h, _)) = thumb(viewport, max, start) else { return 0. };
    let room = (viewport - h).max(1.);
    (start - dy * max / room).clamp(-max, 0.)
}

/// The offset that keeps the reader on the same message once `added` px of
/// older messages sit above it.
pub(super) fn anchored(offset: f32, old_max: f32, new_max: f32) -> f32 {
    (offset - (new_max - old_max).max(0.)).clamp(-new_max.max(0.), 0.)
}

impl ChatView {
    /// Applies the frame's scroll decisions, before the list is built.
    pub(super) fn settle_scroll(&mut self, window: &mut Window) {
        let max = self.scroll.max_offset().y;
        if let Some(old) = self.list_scroll.anchor {
            // Laid out with the older messages once the range grew.
            if max > old {
                let y = anchored(f32::from(self.scroll.offset().y), f32::from(old), f32::from(max));
                self.scroll.set_offset(point(px(0.), px(y)));
                self.list_scroll.anchor = None;
                self.list_scroll.anchor_frames = 0;
            } else if self.list_scroll.anchor_frames < 4 {
                // Not laid out with them yet: look again next frame.
                self.list_scroll.anchor_frames += 1;
                window.request_animation_frame();
            } else {
                self.list_scroll.anchor = None;
                self.list_scroll.anchor_frames = 0;
            }
        }
        if self.list_scroll.user_moved {
            self.list_scroll.user_moved = false;
            self.stick = at_bottom(f32::from(self.scroll.offset().y), f32::from(max));
        }
        if self.stick {
            self.list_scroll.unseen = false;
            // Applied at this frame's layout, after anything the content
            // grew by: the list stays on the newest message.
            self.scroll.scroll_to_bottom();
        }
    }

    pub(super) fn jump_to_latest(&mut self, cx: &mut Context<Self>) {
        self.stick = true;
        self.list_scroll.unseen = false;
        self.scroll.scroll_to_bottom();
        cx.notify();
    }

    /// Back to the top of a new conversation's list, following its bottom.
    pub(super) fn reset_scroll(&mut self) {
        self.scroll.set_offset(point(px(0.), px(0.)));
        self.list_scroll = ListScroll::default();
        self.stick = true;
        self.scroll.scroll_to_bottom();
    }

    /// Ends a thumb drag; true when one was running.
    pub(super) fn end_bar_drag(&mut self) -> bool {
        self.list_scroll.drag.take().is_some()
    }

    /// Moves the list with a thumb drag; true when one is running.
    pub(super) fn bar_drag_to(&mut self, y: Pixels, cx: &mut Context<Self>) -> bool {
        let Some((y0, start)) = self.list_scroll.drag else { return false };
        let vp = f32::from(self.scroll.bounds().size.height);
        let max = f32::from(self.scroll.max_offset().y);
        let off = drag_offset(f32::from(start), f32::from(y - y0), vp, max);
        self.scroll.set_offset(point(px(0.), px(off)));
        self.stick = at_bottom(off, max);
        cx.notify();
        true
    }

    /// The scroll bar over the list's right edge, when the list overflows.
    pub(super) fn scrollbar(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let vp = f32::from(self.scroll.bounds().size.height);
        let max = f32::from(self.scroll.max_offset().y);
        let off = f32::from(self.scroll.offset().y);
        let (h, top) = thumb(vp, max, off)?;
        let dragging = self.list_scroll.drag.is_some();
        Some(
            div()
                .id("chat-scrollbar")
                .group("chat-scrollbar")
                .absolute()
                .top_0()
                .bottom_0()
                .right_0()
                .w(u(12.))
                // Blocks presses (no text selection starts here) but lets
                // the wheel through to the list.
                .block_mouse_except_scroll()
                // A press on the track pages towards it.
                .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                    let b = this.scroll.bounds();
                    let y = f32::from(ev.position.y - b.top());
                    let max = f32::from(this.scroll.max_offset().y);
                    let cur = f32::from(this.scroll.offset().y);
                    let vp = f32::from(b.size.height);
                    let Some((h, top)) = thumb(vp, max, cur) else { return };
                    if y >= top && y <= top + h {
                        return;
                    }
                    let page = if y < top { vp * 0.9 } else { -vp * 0.9 };
                    let off = (cur + page).clamp(-max, 0.);
                    this.scroll.set_offset(point(px(0.), px(off)));
                    this.stick = at_bottom(off, max);
                    cx.stop_propagation();
                    cx.notify();
                }))
                .child(
                    div()
                        .id("chat-scrollbar-thumb")
                        .absolute()
                        .top(px(top))
                        .right(u(2.))
                        .h(px(h))
                        .w(if dragging { u(8.) } else { u(5.) })
                        .rounded_full()
                        .bg(if dragging { t.muted } else { t.border_strong })
                        .group_hover("chat-scrollbar", |s| s.w(u(8.)).bg(t.muted))
                        .on_mouse_down(MouseButton::Left, cx.listener(|this, ev: &gpui::MouseDownEvent, _, cx| {
                            this.list_scroll.drag = Some((ev.position.y, this.scroll.offset().y));
                            cx.stop_propagation();
                            cx.notify();
                        })),
                )
                .into_any_element(),
        )
    }

    /// The round button that jumps to the latest message, while the reader
    /// is away from the bottom.
    pub(super) fn jump_button(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let max = f32::from(self.scroll.max_offset().y);
        if self.stick || at_bottom(f32::from(self.scroll.offset().y), max) {
            return None;
        }
        Some(
            div()
                .id("jump-latest")
                .absolute()
                .bottom(u(12.))
                .right(u(20.))
                .size(u(32.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .border_1()
                .border_color(t.border_strong)
                .bg(t.raised)
                .shadow_md()
                .occlude()
                .cursor_pointer()
                .hover(|s| s.bg(t.surface))
                .child(icon("arrow-down", 16., t.text))
                .when(self.list_scroll.unseen, |d| {
                    d.child(div().absolute().top(u(-1.)).right(u(-1.)).size(u(9.)).rounded_full().bg(t.accent).border_1().border_color(t.bg))
                })
                .on_click(cx.listener(|this, _, _, cx| this.jump_to_latest(cx)))
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bottom_threshold() {
        assert!(at_bottom(0., 0.));
        assert!(at_bottom(-1000., 1000.));
        assert!(at_bottom(-960., 1000.));
        assert!(!at_bottom(-900., 1000.));
        assert!(!at_bottom(0., 500.));
    }

    #[test]
    fn thumb_math() {
        assert_eq!(thumb(500., 0., 0.), None);
        // Content twice the viewport: half-height thumb at the top, then the bottom.
        assert_eq!(thumb(500., 500., 0.), Some((250., 0.)));
        assert_eq!(thumb(500., 500., -500.), Some((250., 250.)));
        // A very long list keeps a 24 px thumb.
        assert_eq!(thumb(500., 1_000_000., 0.).map(|t| t.0), Some(24.));
        // Dragging the thumb by its whole room scrolls the whole range.
        assert_eq!(drag_offset(0., 250., 500., 500.), -500.);
        assert_eq!(drag_offset(-500., -1000., 500., 500.), 0.);
    }

    #[test]
    fn anchor_keeps_place() {
        // 300 px of older messages came above: move down by 300.
        assert_eq!(anchored(-100., 1000., 1300.), -400.);
        assert_eq!(anchored(0., 0., 800.), -800.);
    }
}

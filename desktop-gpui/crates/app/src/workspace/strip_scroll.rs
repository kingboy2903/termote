//! A strip that scrolls sideways (the tab line, the row of tab groups):
//! confined to the room left of the side panels, it keeps its active item
//! in view until the user scrolls it themselves, and fades at an edge
//! with more beyond it.

use std::cell::{Cell, RefCell};

use gpui::{AnyElement, Hsla, Pixels, ScrollHandle, div, linear_color_stop, linear_gradient, prelude::*, px};

/// One strip's scroll and what it follows.
#[derive(Default)]
pub(super) struct StripScroll {
    pub(super) handle: ScrollHandle,
    /// The active item the strip last followed.
    key: RefCell<Option<String>>,
    /// The user scrolled it since: it stays where they left it.
    user: Cell<bool>,
}

/// What a draw does: whether the user's own scroll still holds, and
/// whether the active item is scrolled into view.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Follow {
    pub(super) user: bool,
    pub(super) scroll: bool,
}

/// Another active item (a tab picked, opened, the next one by key) takes
/// the strip back from the user's scroll; otherwise it is followed only
/// while the user has not scrolled (a resize, a side panel opened or
/// dragged keep it in view).
pub(super) fn follow(changed: bool, user: bool, has_active: bool) -> Follow {
    let user = user && !changed;
    Follow { user, scroll: has_active && !user }
}

impl StripScroll {
    /// At each draw: `key` names the active item, `child` its index among
    /// the strip's children. Only asks GPUI to scroll the least that shows
    /// it (in its prepaint), no measuring here.
    pub(super) fn follow(&self, key: Option<&str>, child: Option<usize>) {
        let changed = self.key.borrow().as_deref() != key;
        if changed {
            *self.key.borrow_mut() = key.map(str::to_owned);
        }
        let f = follow(changed, self.user.get(), child.is_some());
        self.user.set(f.user);
        if let (true, Some(i)) = (f.scroll, child) {
            self.handle.scroll_to_item(i);
        }
    }

    /// The user wheeled it: kept where they leave it, if there is anything
    /// to scroll at all.
    pub(super) fn user_scrolled(&self) {
        if self.handle.max_offset().x > Pixels::ZERO {
            self.user.set(true);
        }
    }

    /// A click on an item: follow the active one again.
    pub(super) fn refollow(&self) {
        self.user.set(false);
    }

    /// The fades over its edges where more lies beyond (as of the last
    /// layout; a scroll redraws the view).
    pub(super) fn fades(&self, bg: Hsla, width: f32) -> Vec<AnyElement> {
        let (x, max) = (self.handle.offset().x, self.handle.max_offset().x);
        let mut out = Vec::new();
        // The offset is 0 at the start and -max at the end.
        if x < px(-0.5) {
            out.push(fade(bg, width, true));
        }
        if max > px(0.5) && x > -max + px(0.5) {
            out.push(fade(bg, width, false));
        }
        out
    }
}

fn fade(bg: Hsla, width: f32, left: bool) -> AnyElement {
    let d = div().absolute().top_0().bottom_0().w(px(width));
    // Angle 90 runs left to right: solid at the edge, clear inward.
    let d = if left {
        d.left_0().bg(linear_gradient(90., linear_color_stop(bg, 0.), linear_color_stop(bg.opacity(0.), 1.)))
    } else {
        d.right_0().bg(linear_gradient(90., linear_color_stop(bg.opacity(0.), 0.), linear_color_stop(bg, 1.)))
    };
    d.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_until_the_user_scrolls() {
        assert_eq!(follow(false, false, true), Follow { user: false, scroll: true });
        assert_eq!(follow(false, true, true), Follow { user: true, scroll: false });
    }

    #[test]
    fn another_active_item_takes_it_back() {
        assert_eq!(follow(true, true, true), Follow { user: false, scroll: true });
    }

    #[test]
    fn nothing_active_scrolls_nothing() {
        assert_eq!(follow(true, false, false), Follow { user: false, scroll: false });
        assert_eq!(follow(false, true, false), Follow { user: true, scroll: false });
    }

    #[test]
    fn strip_keeps_the_users_scroll_until_the_key_changes() {
        let s = StripScroll::default();
        s.follow(Some("a"), Some(2));
        s.user.set(true);
        s.follow(Some("a"), Some(2));
        assert!(s.user.get());
        s.follow(Some("b"), Some(3));
        assert!(!s.user.get());
        s.user.set(true);
        s.refollow();
        assert!(!s.user.get());
    }

    #[test]
    fn no_fades_before_any_layout() {
        let s = StripScroll::default();
        assert!(s.fades(gpui::black(), 16.).is_empty());
    }
}

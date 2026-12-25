//! The copy button of the link under the mouse: a small icon just after the
//! link's end, as a message's own copy button shows on hover. It is built
//! only while a link is under the mouse (no element, no hitbox otherwise),
//! and it stays while the mouse goes from the link onto it.

use super::*;
use crate::selectable_text::ChatSelection;
use crate::ui::tip;
use gpui::{App, AvailableSpace, Bounds, DispatchPhase, ElementId, GlobalElementId, InspectorElementId, LayoutId, MouseMoveEvent, Pixels, Point, Size, Window, point};

/// The `copied` key of a link's copy button.
fn copied_key(url: &str) -> String {
    format!("\u{0}link:{url}")
}

/// The copy button's tooltip: a file link also says how it opens (a plain
/// click on it selects text, as on any text).
fn copy_tip(url: &str) -> &'static str {
    match crate::links::opens_on_plain_click(url) {
        true => "Copy link",
        false if cfg!(target_os = "macos") => "Copy path · Cmd+Click to open",
        false => "Copy path · Ctrl+Click to open",
    }
}

/// Where the button goes (its top left): after the link's last row, centred
/// on it, kept within the list. None while that row is out of the list.
fn after_link(last: Bounds<Pixels>, button: Size<Pixels>, list: Bounds<Pixels>, gap: Pixels) -> Option<Point<Pixels>> {
    if last.bottom() <= list.top() || last.top() >= list.bottom() {
        return None;
    }
    let x = (last.right() + gap).min(list.right() - button.width - gap).max(list.left());
    let y = last.top() + (last.size.height - button.height) / 2.;
    Some(point(x, y.max(list.top())))
}

/// Whether the mouse is still on the link or its button (the gap between
/// them, and a little around, counted in).
fn still_over(p: Point<Pixels>, rects: &[Bounds<Pixels>], button: Bounds<Pixels>, slack: Pixels) -> bool {
    let grow = |b: &Bounds<Pixels>| Bounds::from_corners(point(b.left() - slack, b.top() - slack), point(b.right() + slack, b.bottom() + slack));
    rects.iter().chain([&button]).any(|b| grow(b).contains(&p))
}

pub(super) struct LinkButton {
    sel: Entity<ChatSelection>,
    list: ListHandle,
    view: gpui::WeakEntity<ChatView>,
    copied: Option<(SharedString, Instant)>,
}

pub(super) struct Shown {
    button: AnyElement,
    rects: Vec<Bounds<Pixels>>,
    at: Bounds<Pixels>,
}

impl gpui::Element for LinkButton {
    type RequestLayoutState = ();
    type PrepaintState = Option<Shown>;

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        let style = gpui::Style { position: gpui::Position::Absolute, ..Default::default() };
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) -> Option<Shown> {
        let link = self.sel.read(cx).hovered_link()?;
        let last = *link.rects.last()?;
        let t = cx.global::<Theme>().clone();
        let key = copied_key(&link.url);
        let done = self.copied.as_ref().is_some_and(|(k, at)| k.as_ref() == key && at.elapsed() < Duration::from_millis(1500));
        let (view, url) = (self.view.clone(), link.url.clone());
        let mut button = div()
            .id("copy-link")
            .occlude()
            .flex()
            .items_center()
            .gap(u(4.))
            .h(u(22.))
            .px(u(4.))
            .rounded(u(RADIUS_CONTROL))
            .border_1()
            .border_color(t.border_strong)
            .bg(t.raised)
            .shadow_md()
            .text_size(u(11.))
            .line_height(relative(1.))
            .text_color(t.ok)
            .cursor_pointer()
            .hover(|s| s.border_color(t.accent))
            .child(icon(if done { "check" } else { "copy" }, 13., if done { t.ok } else { t.muted }))
            .when(done, |d| d.child("Copied"))
            .when(!done, |d| d.tooltip(tip(copy_tip(&link.url))))
            .on_click(move |_, _, cx| {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(url.clone()));
                let key = SharedString::from(copied_key(&url));
                let _ = view.update(cx, |this, cx| {
                    this.copied = Some((key, Instant::now()));
                    cx.notify();
                    cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(Duration::from_millis(1600)).await;
                        let _ = this.update(cx, |_, cx| cx.notify());
                    })
                    .detach();
                });
            })
            .into_any_element();
        let side = button.layout_as_root(AvailableSpace::min_size(), window, cx);
        let at = after_link(last, side, self.list.bounds(), window.rem_size() * 0.125)?;
        button.prepaint_at(at, window, cx);
        Some(Shown { button, rects: link.rects, at: Bounds::new(at, side) })
    }

    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut (), shown: &mut Option<Shown>, window: &mut Window, cx: &mut App) {
        let Some(shown) = shown.as_mut() else { return };
        shown.button.paint(window, cx);
        // Off the link and its button: the button goes.
        let (rects, at, sel, view) = (shown.rects.clone(), shown.at, self.sel.clone(), window.current_view());
        let slack = window.rem_size() * 0.25;
        window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
            if phase == DispatchPhase::Capture && !still_over(ev.position, &rects, at, slack) && sel.update(cx, |s, _| s.hover(None)) {
                cx.notify(view);
            }
        });
    }
}

impl ChatView {
    /// The copy button of the link under the mouse, if any.
    pub(super) fn link_button(&self, cx: &Context<Self>) -> LinkButton {
        LinkButton { sel: self.sel.clone(), list: self.scroll.clone(), view: cx.weak_entity(), copied: self.copied.clone() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{px, size};

    #[test]
    fn the_button_follows_the_link_inside_the_list() {
        let list = Bounds::new(point(px(0.), px(0.)), size(px(400.), px(300.)));
        let button = size(px(22.), px(22.));
        let link = Bounds::new(point(px(100.), px(50.)), size(px(120.), px(20.)));
        assert_eq!(after_link(link, button, list, px(2.)), Some(point(px(222.), px(49.))));
        // At the right edge: kept inside.
        let edge = Bounds::new(point(px(300.), px(50.)), size(px(100.), px(20.)));
        assert_eq!(after_link(edge, button, list, px(2.)).map(|p| p.x), Some(px(376.)));
        // Scrolled out: none.
        let gone = Bounds::new(point(px(0.), px(-40.)), size(px(100.), px(20.)));
        assert_eq!(after_link(gone, button, list, px(2.)), None);
    }

    #[test]
    fn the_button_stays_from_link_to_button() {
        let rects = [Bounds::new(point(px(100.), px(50.)), size(px(120.), px(20.)))];
        let button = Bounds::new(point(px(222.), px(49.)), size(px(22.), px(22.)));
        let over = |x: f32, y: f32| still_over(point(px(x), px(y)), &rects, button, px(4.));
        assert!(over(150., 60.));
        assert!(over(221., 60.));
        assert!(over(230., 60.));
        assert!(!over(260., 60.));
        assert!(!over(150., 90.));
    }

    #[test]
    fn a_file_link_says_how_it_opens() {
        assert_eq!(copy_tip("https://a.io"), "Copy link");
        assert!(copy_tip("/home/u/r.md").contains("+Click to open"));
    }

    #[test]
    fn a_links_copy_key_is_its_own() {
        assert_ne!(copied_key("https://a.io"), copied_key("https://b.io"));
        assert_ne!(copied_key("https://a.io"), SELECTION_COPIED);
    }
}

//! The context menus: a list of rows at the pointer, and a submenu beside a
//! row that holds one (a tab's Add to tab group). The open menu takes the
//! keys: Up/Down move, Right opens a submenu, Left closes it, Enter picks,
//! Esc closes (on_escape). Leaving a submenu's row for another closes it
//! after a moment, so the pointer can cross other rows on its way to it.

use super::{Menu, MenuItem, Workspace};
use crate::theme::{RADIUS_CONTROL, Theme};
use crate::ui::{icon, u};
use gpui::{
    AnyElement, App, Context, KeyDownEvent, MouseButton, SharedString, Window, div, prelude::*, px,
};
use std::time::Duration;

/// Sizes at 100% zoom.
const ROW: f32 = 30.0;
const DIVIDER: f32 = 9.0;
const PAD: f32 = 4.0;
const WIDTH: f32 = 200.0;
const SUB_WIDTH: f32 = 240.0;
/// A submenu scrolls past this many rows.
const SUB_ROWS: usize = 12;
/// A label longer than this is cut, its full text in a tooltip.
const LONG: usize = 32;
/// How long a submenu stays open once the pointer is on another row.
const SUB_GRACE: Duration = Duration::from_millis(300);

type Items = [(SharedString, MenuItem)];

fn row_h(item: &MenuItem) -> f32 {
    if matches!(item, MenuItem::Divider) { DIVIDER } else { ROW }
}

/// A list's height, at most `cap` rows of it shown.
fn list_height(items: &Items, cap: Option<usize>) -> f32 {
    let full: f32 = items.iter().map(|(_, i)| row_h(i)).sum();
    let shown = match cap {
        Some(n) => full.min(n as f32 * ROW),
        None => full,
    };
    shown + 2.0 * PAD
}

/// The top of row `i`, from the list's top.
fn row_top(items: &Items, i: usize) -> f32 {
    PAD + items[..i.min(items.len())].iter().map(|(_, it)| row_h(it)).sum::<f32>()
}

/// Where a menu of `w` x `h` opens for the point (px, py) in a viewport of
/// `vw` x `vh`: moved left to fit, above the point when it does not fit below.
fn menu_origin(px: f32, py: f32, w: f32, h: f32, vw: f32, vh: f32) -> (f32, f32) {
    let x = px.min(vw - w - 4.0).max(4.0);
    let y = if py + h > vh { (py - h).max(4.0) } else { py };
    (x, y)
}

/// Where a submenu of `w` x `h` opens beside its parent (at `parent_x`,
/// `parent_w` wide) for the row whose top is `row_y`: on the right, else on
/// the left; level with the row, moved up to fit.
fn submenu_origin(parent_x: f32, parent_w: f32, row_y: f32, w: f32, h: f32, vw: f32, vh: f32) -> (f32, f32) {
    let right = parent_x + parent_w - 4.0;
    let x = if right + w <= vw - 4.0 { right } else { (parent_x - w + 4.0).max(4.0) };
    let y = (row_y - PAD).min(vh - h - 4.0).max(4.0);
    (x, y)
}

/// A row the keys stop on: not a line, not the checked current group.
fn selectable(item: &MenuItem) -> bool {
    !matches!(item, MenuItem::Divider | MenuItem::Current)
}

/// The next row the keys stop on from `from`, `dir` +1 or -1, around the end.
fn step(items: &Items, from: Option<usize>, dir: isize) -> Option<usize> {
    let n = items.len() as isize;
    if n == 0 {
        return None;
    }
    let mut i = match from {
        Some(f) => f as isize,
        None if dir > 0 => -1,
        None => n,
    };
    for _ in 0..n {
        i = (i + dir).rem_euclid(n);
        if selectable(&items[i as usize].1) {
            return Some(i as usize);
        }
    }
    None
}

/// A submenu's rows, from the row that holds it.
fn sub_items(menu: &Menu) -> Option<&Vec<(SharedString, MenuItem)>> {
    match menu.items.get(menu.sub?) {
        Some((_, MenuItem::Submenu(items))) => Some(items),
        _ => None,
    }
}

impl Workspace {
    /// The open menu takes the keys; when it closes, the focus it took goes
    /// back where it was (unless something else, a dialog, took it since).
    pub(super) fn menu_focus_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu.is_some() {
            if !self.menu_focus.is_focused(window) {
                if self.menu_prev_focus.is_none() {
                    self.menu_prev_focus = window.focused(cx);
                }
                window.focus(&self.menu_focus, cx);
            }
        } else if let Some(prev) = self.menu_prev_focus.take() {
            if self.menu_focus.is_focused(window) {
                window.focus(&prev, cx);
            }
        }
    }

    fn close_menu(&mut self, cx: &mut Context<Self>) {
        self.menu = None;
        self.menu_sub_task = None;
        cx.notify();
    }

    /// The pointer is on row `i`: a submenu's row opens it at once; another
    /// row closes an open submenu after a moment, unless the pointer reaches it.
    fn menu_hover(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(m) = self.menu.as_mut() else { return };
        m.active = Some(i);
        if matches!(m.items.get(i), Some((_, MenuItem::Submenu(_)))) {
            if m.sub != Some(i) {
                m.sub = Some(i);
                m.sub_active = None;
            }
            self.menu_sub_task = None;
        } else if let Some(open) = m.sub {
            if self.menu_sub_task.is_none() {
                self.menu_sub_task = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(SUB_GRACE).await;
                    let _ = this.update(cx, |this, cx| {
                        this.menu_sub_task = None;
                        if let Some(m) = this.menu.as_mut() {
                            if m.sub == Some(open) && !m.in_sub && m.active != Some(open) {
                                m.sub = None;
                                m.sub_active = None;
                                cx.notify();
                            }
                        }
                    });
                }));
            }
        }
        cx.notify();
    }

    fn menu_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(m) = self.menu.as_mut() else { return };
        let sub = sub_items(m).cloned();
        let in_sub = sub.is_some() && m.sub_active.is_some();
        match ev.keystroke.key.as_str() {
            "down" | "up" => {
                let dir = if ev.keystroke.key == "down" { 1 } else { -1 };
                if in_sub {
                    m.sub_active = step(sub.as_deref().unwrap_or_default(), m.sub_active, dir);
                } else {
                    m.active = step(&m.items, m.active, dir);
                    m.sub = None;
                    m.sub_active = None;
                }
            }
            "right" => {
                if let Some(i) = m.active.filter(|&i| matches!(m.items.get(i), Some((_, MenuItem::Submenu(_))))) {
                    m.sub = Some(i);
                    let first = sub_items(m).and_then(|s| step(s, None, 1));
                    m.sub_active = first;
                } else {
                    return;
                }
            }
            "left" => {
                if m.sub.is_none() {
                    return;
                }
                m.sub = None;
                m.sub_active = None;
            }
            "enter" => {
                let pick = if in_sub {
                    sub.as_ref().zip(m.sub_active).and_then(|(s, j)| s.get(j)).map(|(_, it)| it.clone())
                } else {
                    m.active.and_then(|i| m.items.get(i)).map(|(_, it)| it.clone())
                };
                match pick {
                    Some(MenuItem::Submenu(items)) => {
                        m.sub = m.active;
                        m.sub_active = step(&items, None, 1);
                    }
                    Some(item) => {
                        cx.stop_propagation();
                        self.run_menu(item, window, cx);
                        return;
                    }
                    None => return,
                }
            }
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn menu_view(&self, menu: &Menu, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.global::<Theme>().clone();
        let s = self.settings.ui_scale as f32 / 100.0;
        let size = window.viewport_size();
        let (vw, vh) = (f32::from(size.width), f32::from(size.height));
        let (x, y) = menu_origin(
            f32::from(menu.pos.x),
            f32::from(menu.pos.y),
            WIDTH * s,
            list_height(&menu.items, None) * s,
            vw,
            vh,
        );
        let rows: Vec<_> = menu
            .items
            .iter()
            .enumerate()
            .map(|(i, (label, item))| {
                let on = menu.active == Some(i) || menu.sub == Some(i);
                self.menu_row(("menu-item", i), label, item, on, false, cx).on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                    if *hovered {
                        this.menu_hover(i, cx);
                    }
                }))
            })
            .collect();
        let sub = sub_items(menu).map(|items| {
            let i = menu.sub.unwrap_or_default();
            let h = list_height(items, Some(SUB_ROWS));
            let (sx, sy) = submenu_origin(x, WIDTH * s, y + row_top(&menu.items, i) * s, SUB_WIDTH * s, h * s, vw, vh);
            let rows: Vec<_> = items
                .iter()
                .enumerate()
                .map(|(j, (label, item))| {
                    let on = menu.sub_active == Some(j);
                    self.menu_row(("submenu-item", j), label, item, on, true, cx).on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        if *hovered {
                            if let Some(m) = this.menu.as_mut() {
                                m.sub_active = Some(j);
                            }
                            cx.notify();
                        }
                    }))
                })
                .collect();
            self.menu_box("submenu", px(sx), px(sy), SUB_WIDTH, &t)
                .max_h(u(h))
                .overflow_y_scroll()
                .on_hover(cx.listener(|this, hovered: &bool, _, _| {
                    if let Some(m) = this.menu.as_mut() {
                        m.in_sub = *hovered;
                    }
                    if *hovered {
                        this.menu_sub_task = None;
                    }
                }))
                .children(rows)
        });
        div()
            .id("menu-backdrop")
            .absolute()
            .inset_0()
            // While a menu is open, nothing under it scrolls or reacts.
            .occlude()
            .track_focus(&self.menu_focus)
            .on_key_down(cx.listener(Self::menu_key))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| this.close_menu(cx)))
            .on_mouse_down(MouseButton::Right, cx.listener(|this, _, _, cx| this.close_menu(cx)))
            .child(self.menu_box("menu", px(x), px(y), WIDTH, &t).children(rows))
            .children(sub)
            .into_any_element()
    }

    fn menu_box(&self, id: &'static str, x: gpui::Pixels, y: gpui::Pixels, w: f32, t: &Theme) -> gpui::Stateful<gpui::Div> {
        div()
            .id(id)
            .absolute()
            .left(x)
            .top(y)
            .w(u(w))
            .p(u(PAD))
            .flex()
            .flex_col()
            .rounded(u(10.))
            .border_1()
            .border_color(t.border)
            .bg(t.raised)
            .shadow_lg()
            .text_size(u(13.))
            .text_color(t.text)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
    }

    fn menu_row(
        &self,
        id: (&'static str, usize),
        label: &SharedString,
        item: &MenuItem,
        on: bool,
        in_sub: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let t = cx.global::<Theme>().clone();
        let row = div().id(id).flex_none();
        if matches!(item, MenuItem::Divider) {
            return row.h(u(DIVIDER)).flex().items_center().child(div().w_full().h(u(1.)).bg(t.border));
        }
        let current = matches!(item, MenuItem::Current);
        let row = row
            .h(u(ROW))
            .px(u(8.))
            .flex()
            .items_center()
            .gap(u(6.))
            .rounded(u(RADIUS_CONTROL - 2.))
            .when(in_sub, |d| d.child(div().w(u(14.)).flex_none().when(current, |d| d.child(icon("check", 14., t.accent)))))
            .child(div().flex_1().min_w_0().truncate().child(label.clone()))
            .when(label.chars().count() > LONG, |d| {
                let full = label.clone();
                d.tooltip(move |_, cx: &mut App| cx.new(|_| MenuTip(full.clone())).into())
            });
        if current {
            return row.text_color(t.muted);
        }
        let danger = label.starts_with("Close");
        let row = row
            .cursor_pointer()
            .when(danger, |d| d.text_color(t.danger))
            .when(on, |d| d.bg(t.accent_soft))
            .hover(|s| s.bg(t.accent_soft));
        match item {
            MenuItem::Submenu(_) => {
                let i = id.1;
                row.child(icon("chevron-right", 14., t.muted)).on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(m) = this.menu.as_mut() {
                        m.sub = Some(i);
                    }
                    this.menu_sub_task = None;
                    cx.notify();
                }))
            }
            _ => {
                let item = item.clone();
                row.on_click(cx.listener(move |this, _, w, cx| this.run_menu(item.clone(), w, cx)))
            }
        }
    }
}

/// A cut label's full text.
struct MenuTip(SharedString);

impl Render for MenuTip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.global::<Theme>();
        div()
            .px(u(8.))
            .py(u(4.))
            .rounded(u(6.))
            .border_1()
            .border_color(t.border)
            .bg(t.raised)
            .text_size(u(12.))
            .text_color(t.text)
            .shadow_md()
            .child(self.0.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn it(l: &str, i: MenuItem) -> (SharedString, MenuItem) {
        (SharedString::from(l.to_string()), i)
    }

    #[test]
    fn heights_and_row_tops() {
        let items = vec![it("a", MenuItem::Zoom), it("", MenuItem::Divider), it("b", MenuItem::Zoom)];
        assert_eq!(list_height(&items, None), 30.0 + 9.0 + 30.0 + 8.0);
        assert_eq!(row_top(&items, 2), 4.0 + 39.0);
        let many: Vec<_> = (0..20).map(|i| it(&i.to_string(), MenuItem::Zoom)).collect();
        assert_eq!(list_height(&many, Some(12)), 12.0 * 30.0 + 8.0);
    }

    #[test]
    fn menus_stay_in_the_window() {
        // Fits below and right of the point.
        assert_eq!(menu_origin(100., 100., 200., 300., 1000., 800.), (100., 100.));
        // Too far right: moved left; too low: above the point.
        assert_eq!(menu_origin(900., 700., 200., 300., 1000., 800.), (796., 400.));
        // A submenu on the right of its parent, level with its row.
        assert_eq!(submenu_origin(100., 200., 150., 240., 200., 1000., 800.), (296., 146.));
        // No room on the right: on the left.
        assert_eq!(submenu_origin(700., 200., 150., 240., 200., 1000., 800.), (464., 146.));
        // Near the bottom: moved up to fit.
        assert_eq!(submenu_origin(100., 200., 700., 240., 200., 1000., 800.), (296., 596.));
    }

    #[test]
    fn keys_skip_lines_and_the_current_group() {
        let items = vec![
            it("Current", MenuItem::Current),
            it("aws", MenuItem::Zoom),
            it("", MenuItem::Divider),
            it("New", MenuItem::Zoom),
        ];
        assert_eq!(step(&items, None, 1), Some(1));
        assert_eq!(step(&items, Some(1), 1), Some(3));
        assert_eq!(step(&items, Some(3), 1), Some(1));
        assert_eq!(step(&items, None, -1), Some(3));
        assert_eq!(step(&[it("", MenuItem::Divider)], None, 1), None);
    }
}

//! The Chat's list: it builds and draws only the rows on screen, so a frame
//! costs the same in a short conversation and a long one.
//!
//! GPUI's own `list` guesses the rows it has not drawn; here each row is laid
//! out once when it comes or changes (`Plan::hash`), which gives its height
//! and the text a selection may run over (selectable_text.rs), and then only
//! while it shows. So the range, the scroll bar and "the bottom" are exact.
//! After a change of width or text size a row off the screen keeps its old
//! height until it comes near: what the reader looks at stays where it is
//! (`Keep`), only the scroll bar moves a little.

use super::ChatView;
use crate::selectable_text::{ChatSelection, RowText};
use crate::theme::Theme;
use crate::ui::u;
use gpui::{
    AnyElement, App, AvailableSpace, Bounds, Element, ElementId, Entity, GlobalElementId, InspectorElementId, LayoutId, Pixels, Point, Position,
    Style, Window, div, point, prelude::*, px, size,
};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::rc::Rc;

/// Around the rows, and between two of them, in px at 100% zoom.
const PAD_X: f32 = 16.;
const PAD_Y: f32 = 12.;
const GAP: f32 = 12.;
/// Rows this near the screen are drawn too: a selection dragged past the
/// list's edge finds their text.
const NEAR: f32 = 200.;

/// What a row shows.
pub(super) enum What {
    /// A user's message, an answer or a note: the entry, its step, and the
    /// entries of the run before it.
    Entry { i: usize, step: usize, run: Option<(usize, usize)> },
    /// Steps, from an entry to another; the last one runs.
    Run { from: usize, to: usize, live: bool },
    /// Built for this frame. `always`: drawn off the screen too, for what it
    /// keeps from frame to frame (its own scrolling).
    Made { el: Option<AnyElement>, always: bool },
    /// A slash command's output read off the screen (slash_screen.rs).
    Output(usize),
}

/// A row of this frame.
pub(super) struct Plan {
    /// Names the row from frame to frame.
    pub key: u64,
    /// Over all its height depends on, but for the width and the text size.
    pub hash: u64,
    pub what: What,
    /// Drawn wherever it is, for "Show in chat" to find its place.
    pub find: bool,
}

/// A small hash (FxHash's step): it runs for each row of each frame.
pub(super) fn mix(h: u64, x: u64) -> u64 {
    (h.rotate_left(5) ^ x).wrapping_mul(0x517c_c1b7_2722_0a95)
}

pub(super) fn mix_str(h: u64, s: &str) -> u64 {
    s.bytes().fold(mix(h, s.len() as u64), |h, b| mix(h, b as u64))
}

/// A row as it was last laid out.
#[derive(Clone)]
struct Row {
    key: u64,
    hash: u64,
    /// The width and text size it was laid out with.
    look: u64,
    height: f32,
    text: RowText,
    /// A row of the conversation, which a reader reads.
    said: bool,
}

#[derive(Default)]
struct State {
    /// 0 at the top, negative below it, as ScrollHandle has it.
    offset: f32,
    max: f32,
    bounds: Bounds<Pixels>,
    to_bottom: bool,
    line_height: Pixels,
    rows: Vec<Row>,
}

/// Where the list is, read and moved as GPUI's ScrollHandle.
#[derive(Clone, Default)]
pub(super) struct ListHandle(Rc<RefCell<State>>);

impl ListHandle {
    pub fn offset(&self) -> Point<Pixels> {
        point(px(0.), px(self.0.borrow().offset))
    }
    pub fn set_offset(&self, at: Point<Pixels>) {
        let mut s = self.0.borrow_mut();
        s.offset = at.y.into();
        s.to_bottom = false;
    }
    pub fn max_offset(&self) -> Point<Pixels> {
        point(px(0.), px(self.0.borrow().max))
    }
    pub fn bounds(&self) -> Bounds<Pixels> {
        self.0.borrow().bounds
    }
    /// At the next frame, whatever came by then.
    pub fn scroll_to_bottom(&self) {
        self.0.borrow_mut().to_bottom = true;
    }
    /// Moves it by a turn of the wheel.
    pub fn wheel(&self, delta: gpui::ScrollDelta) {
        let mut s = self.0.borrow_mut();
        let d = delta.pixel_delta(s.line_height);
        let d = if d.y == px(0.) { d.x } else { d.y };
        s.offset = (s.offset + f32::from(d)).clamp(-s.max, 0.);
        s.to_bottom = false;
    }
    /// Another conversation.
    pub fn reset(&self) {
        let mut s = self.0.borrow_mut();
        (s.offset, s.max) = (0., 0.);
        s.rows.clear();
    }
}

/// Each row's top, and the height of all.
fn tops(heights: impl Iterator<Item = f32>, pad: f32, gap: f32) -> (Vec<f32>, f32) {
    let mut y = pad;
    let tops: Vec<f32> = heights
        .map(|h| {
            let top = y;
            y += h + gap;
            top
        })
        .collect();
    let all = if tops.is_empty() { 2. * pad } else { y - gap + pad };
    (tops, all)
}

/// The rows that touch a stretch of the list.
fn within(tops: &[f32], height: impl Fn(usize) -> f32, from: f32, to: f32) -> Range<usize> {
    let end = tops.partition_point(|t| *t < to);
    let mut start = tops.partition_point(|t| *t <= from).saturating_sub(1);
    if start < end && tops[start] + height(start) <= from {
        start += 1;
    }
    start.min(end)..end
}

/// What stays where it is when the rows change: a row, and how far its top is
/// under the top of the view.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Keep {
    row: usize,
    under: f32,
}

impl Keep {
    /// For the row's height now: one that got so short that it would be all
    /// above the view keeps its end in it.
    fn fit(&mut self, height: f32) {
        if self.under + height <= 0. {
            self.under = 1. - height;
        }
    }
}

/// The row the reader looks at, of those on screen: the first whose top can
/// be trusted, else the first that is still there. `find` gives a row's place
/// in the new list, and whether its top can (`steady`).
fn keep(old: &[Row], pad: f32, gap: f32, scroll: f32, view: f32, find: impl Fn(usize) -> Option<(usize, bool)>) -> Option<Keep> {
    let (tops, _) = tops(old.iter().map(|r| r.height), pad, gap);
    let mut first = None;
    for i in within(&tops, |i| old[i].height, scroll, scroll + view) {
        let Some((row, steady)) = find(i).filter(|_| old[i].said) else { continue };
        let k = Keep { row, under: tops[i] - scroll };
        if steady {
            return Some(k);
        }
        first = first.or(Some(k));
    }
    first
}

/// Whether what shows of a row stays in place with the row's top. A run or a
/// step that opens, and text that comes in, grow downwards from there. Not so
/// when the row is laid out for another width or text size, nor when it
/// changed as rows came above it (older messages may add to its start).
fn steady(width_changed: bool, changed: bool, moved: bool) -> bool {
    !width_changed && !(changed && moved)
}

/// Whether the scroll bar, which is drawn from the frame before, has to be
/// drawn again. Less than half a px doesn't count: a place worked out anew
/// each frame may differ by a rounding, and would ask for frames forever.
fn bar_is_late(drawn: (f32, f32, Bounds<Pixels>), now: (f32, f32, Bounds<Pixels>)) -> bool {
    (drawn.0 - now.0).abs() > 0.5 || (drawn.1 - now.1).abs() > 0.5 || drawn.2 != now.2
}

/// The list's rows, in a parent that clips them.
pub(super) struct Rows {
    pub view: Entity<ChatView>,
    pub handle: ListHandle,
    pub sel: Entity<ChatSelection>,
    pub plans: Vec<Plan>,
    /// The column's width (chat-width.ts).
    pub max_width: Option<f32>,
    /// Over the fonts and the text size.
    pub look: u64,
}

impl Rows {
    /// Builds row `i` and lays it out.
    fn lay_out(&mut self, i: usize, look: u64, width: Pixels, window: &mut Window, cx: &mut App) -> (Row, AnyElement) {
        self.sel.update(cx, |s, _| s.begin_row(i));
        let plan = &mut self.plans[i];
        let said = !matches!(plan.what, What::Made { .. });
        let el = match &mut plan.what {
            What::Made { el, .. } => el.take(),
            what => {
                let what = &*what;
                Some(self.view.update(cx, |this, cx| {
                    let t = cx.global::<Theme>().clone();
                    this.build_row(what, &t, cx)
                }))
            }
        };
        let mut el = div().w_full().flex().flex_col().children(el).into_any_element();
        let side = el.layout_as_root(size(AvailableSpace::Definite(width), AvailableSpace::MinContent), window, cx);
        let text = self.sel.update(cx, |s, _| s.end_row());
        (Row { key: plan.key, hash: plan.hash, look, height: side.height.into(), text, said }, el)
    }
}

impl Element for Rows {
    type RequestLayoutState = ();
    type PrepaintState = Vec<AnyElement>;

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        let style = Style { position: Position::Absolute, inset: gpui::Edges::all(px(0.).into()), ..Default::default() };
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
        let rem = window.rem_size();
        let at = |x: f32| f32::from(u(x).to_pixels(rem));
        let column = self.max_width.map_or(bounds.size.width, |m| bounds.size.width.min(px(at(m))));
        let width = column - px(2. * at(PAD_X));
        let view = f32::from(bounds.size.height);
        if width <= px(0.) || view <= 0. {
            return Vec::new();
        }
        let look = [f32::from(width), rem.into()].iter().fold(self.look, |h, x| mix(h, x.to_bits() as u64));
        let (pad, gap, near) = (at(PAD_Y), at(GAP), at(NEAR));
        let (old, offset, to_bottom, drawn_bar) = {
            let mut s = self.handle.0.borrow_mut();
            s.line_height = window.line_height();
            (std::mem::take(&mut s.rows), s.offset, std::mem::take(&mut s.to_bottom), (s.offset, s.max, s.bounds))
        };

        // Each row as it was, where it has not changed; the others are laid
        // out now. Rows mostly stay in place, or all move by a page loaded
        // above them: the map is only made when they don't.
        let mut rows: Vec<Row> = Vec::with_capacity(self.plans.len());
        let mut built: BTreeMap<usize, AnyElement> = BTreeMap::new();
        let mut map: Option<HashMap<u64, usize>> = None;
        let mut moved = 0isize;
        for i in 0..self.plans.len() {
            let (key, hash, made) = { let p = &self.plans[i]; (p.key, p.hash, matches!(p.what, What::Made { .. })) };
            if !made {
                let there = i.checked_add_signed(moved).filter(|j| old.get(*j).is_some_and(|r| r.key == key)).or_else(|| {
                    let map = map.get_or_insert_with(|| old.iter().enumerate().map(|(j, r)| (r.key, j)).collect());
                    map.get(&key).copied()
                });
                if let Some(j) = there {
                    moved = j as isize - i as isize;
                    if old[j].hash == hash {
                        rows.push(old[j].clone());
                        continue;
                    }
                }
            }
            let (row, el) = self.lay_out(i, look, width, window, cx);
            rows.push(row);
            if made {
                built.insert(i, el);
            }
        }

        // Only when something moves: most frames change no height.
        let still = rows.len() == old.len() && rows.iter().zip(&old).all(|(a, b)| a.key == b.key && a.height == b.height && a.look == look);
        let mut hold = (!to_bottom && !still)
            .then(|| {
                let place: HashMap<u64, usize> = rows.iter().enumerate().filter(|(_, r)| r.said).map(|(i, r)| (r.key, i)).collect();
                keep(&old, pad, gap, -offset, view, |j| {
                    let r = &old[j];
                    place.get(&r.key).map(|i| (*i, steady(r.look != look, rows[*i].hash != r.hash, *i != j)))
                })
            })
            .flatten();
        if let Some(k) = hold.as_mut() {
            k.fit(rows[k.row].height);
        }

        // The rows on screen are built, each by the width of now; one that
        // has another height than thought moves the others.
        let (tops, scroll, max, shown) = loop {
            let (tops, all) = tops(rows.iter().map(|r| r.height), pad, gap);
            let max = (all - view).max(0.);
            let scroll = match hold {
                _ if to_bottom => max,
                Some(k) => tops[k.row] - k.under,
                None => -offset,
            }
            .clamp(0., max);
            let shown = within(&tops, |i| rows[i].height, scroll - near, scroll + view + near);
            let found = self.plans.iter().enumerate().filter(|(_, p)| p.find).map(|(i, _)| i);
            let wanted: Vec<usize> = shown.clone().chain(found).filter(|i| !built.contains_key(i)).collect();
            let mut same = true;
            for i in wanted {
                let (row, el) = self.lay_out(i, look, width, window, cx);
                same = (row.height - rows[i].height).abs() < 0.01;
                rows[i] = row;
                built.insert(i, el);
                if !same {
                    break;
                }
            }
            if same {
                break (tops, scroll, max, shown);
            }
            // Never past the row it holds on to.
            if let Some(k) = hold.as_mut() {
                k.fit(rows[k.row].height);
            }
        };

        let text = rows.iter().map(|r| r.text.clone()).collect();
        self.sel.update(cx, |s, _| s.set_rows(text));
        {
            let mut s = self.handle.0.borrow_mut();
            (s.offset, s.max, s.bounds, s.rows) = (-scroll, max, bounds, rows);
        }
        if bar_is_late(drawn_bar, (-scroll, max, bounds)) {
            window.request_animation_frame();
        }
        // "Show in chat" may move the list from in here, for the next frame.
        let left = bounds.left() + (bounds.size.width - column) / 2. + px(at(PAD_X));
        let mut drawn = Vec::with_capacity(shown.len());
        for (i, mut el) in built {
            let p = &self.plans[i];
            if shown.contains(&i) || p.find || matches!(p.what, What::Made { always: true, .. }) {
                el.prepaint_at(point(left, bounds.top() + px(tops[i] - scroll)), window, cx);
                drawn.push(el);
            }
        }
        drawn
    }

    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut (), drawn: &mut Vec<AnyElement>, window: &mut Window, cx: &mut App) {
        for el in drawn {
            el.paint(window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(key: u64, height: f32) -> Row {
        Row { key, hash: 0, look: 0, height, text: Default::default(), said: key != 0 }
    }

    #[test]
    fn rows_one_under_another() {
        assert_eq!(tops([10., 20., 30.].into_iter(), 5., 2.), (vec![5., 17., 39.], 74.));
        assert_eq!(tops([].into_iter(), 5., 2.), (vec![], 10.));
    }

    #[test]
    fn only_the_rows_on_screen() {
        let h = [10., 20., 30.];
        let (t, _) = tops(h.into_iter(), 5., 2.);
        let on = |a, b| within(&t, |i| h[i], a, b);
        assert_eq!(on(0., 100.), 0..3);
        // 15 is where the first ends, 17 where the second starts.
        assert_eq!(on(15., 17.), 1..1);
        assert_eq!(on(14., 18.), 0..2);
        assert_eq!(on(38., 39.), 2..2);
        assert_eq!(on(40., 41.), 2..3);
        assert_eq!(on(-50., 2.), 0..0);
        assert_eq!(on(100., 200.), 3..3);
        assert_eq!(within(&[], |_| 0., 0., 10.), 0..0);
    }

    #[test]
    fn the_reader_stays_on_the_same_row() {
        let old = [row(0, 28.), row(1, 100.), row(2, 100.), row(3, 100.)];
        let at = |scroll, f: &dyn Fn(usize) -> Option<(usize, bool)>| keep(&old, 0., 0., scroll, 150., f);
        // A page loaded above, read from the top: the button there is no row
        // to stay on, the first message is.
        assert_eq!(at(0., &|i| Some((i + 10, true))), Some(Keep { row: 11, under: 28. }));
        assert_eq!(at(50., &|i| Some((i, true))), Some(Keep { row: 1, under: -22. }));
        // One whose top can be trusted goes before one that can't.
        assert_eq!(at(50., &|i| Some((i, i == 2))), Some(Keep { row: 2, under: 78. }));
        assert_eq!(at(50., &|i| Some((i, false))), Some(Keep { row: 1, under: -22. }));
        // Gone: the next one; all gone: none.
        assert_eq!(at(50., &|i| (i == 2).then_some((7, true))), Some(Keep { row: 7, under: 78. }));
        assert_eq!(at(50., &|_| None), None);
    }

    #[test]
    fn a_row_that_opens_grows_downwards() {
        // Clicked, or still being written: its top stays, be it the first on
        // screen or not.
        assert!(steady(false, true, false) && steady(false, false, false));
        // Older messages above: an unchanged row is a better hold.
        assert!(steady(false, false, true) && !steady(false, true, true));
        assert!(!steady(true, false, false));

        // A run with its header above the view (50 px of it), a step of it
        // opened: the rows under it move, not what shows of it.
        let old = [row(1, 100.), row(2, 100.)];
        let mut k = keep(&old, 0., 0., 50., 150., |i| Some((i, steady(false, i == 0, false)))).unwrap();
        assert_eq!(k, Keep { row: 0, under: -50. });
        k.fit(400.);
        assert_eq!(k.under, -50.);
        // Closed to less than what is above the view: its end shows.
        k.fit(30.);
        assert_eq!(k.under, -29.);
    }

    #[test]
    fn the_bar_is_drawn_again_only_when_it_moved() {
        let b = Bounds::default();
        assert!(bar_is_late((0., 0., b), (-500., 500., b)));
        assert!(bar_is_late((-500., 500., b), (-500., 520., b)));
        assert!(bar_is_late((0., 0., b), (0., 0., Bounds { size: size(px(1.), px(1.)), ..b })));
        assert!(!bar_is_late((-116128.5, 116128.5, b), (-116128.51, 116128.5, b)));
    }
}

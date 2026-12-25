//! Text the reader can select and copy, as a browser lets them in the PWA's
//! Chat. Each block of text (a paragraph, a code block, a bubble) is a
//! `SelectableText`; the blocks of one Chat share a `ChatSelection`, which
//! keeps where a selection starts and ends by block key and byte offset, so
//! a drag runs on from one block into the next and a selection survives the
//! transcript's polls. The blocks register themselves in the order they are
//! laid out: that order is the order of the text. A list that draws only the
//! rows on screen (chat_view/rows.rs) hands over the text of all its rows, so
//! a selection runs on over rows that are not drawn.

use crate::actions::sec;
use crate::theme::Theme;
use gpui::{
    App, AvailableSpace, Bounds, DispatchPhase, Element, ElementId, Entity, FocusHandle, GlobalElementId, HighlightStyle,
    Hitbox, HitboxBehavior, InspectorElementId, KeyBinding, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels,
    Point, SharedString, Size, Style, TextAlign, TextRun, TextStyle, Window, WrappedLine, actions, fill, point, px, size,
};
use gpui::CursorStyle;
use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use unicode_segmentation::UnicodeSegmentation;

actions!(chat_select, [CopySelection, SelectAllText]);

/// The Chat's own keys; the composer's text box binds its own Ctrl+C and
/// Ctrl+A deeper, so they win while it has the focus.
pub fn bind_keys(cx: &mut App) {
    let c = Some("ChatView");
    cx.bind_keys([
        KeyBinding::new(sec!("c"), CopySelection, c),
        KeyBinding::new("ctrl-insert", CopySelection, c),
        KeyBinding::new(sec!("a"), SelectAllText, c),
    ]);
}

/// A place in the Chat's text: a block and a byte offset in it.
#[derive(Clone, Debug, PartialEq)]
pub struct Pos {
    pub key: SharedString,
    pub offset: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Unit {
    #[default]
    Char,
    Word,
    Line,
}

struct Laid {
    start: usize,
    top: Pixels,
    line: WrappedLine,
}

/// Where a block is in the Chat's text: its row (LOOSE outside the rows), and
/// its number there.
type At = (usize, usize);

/// The row of the blocks outside a list's rows: after them all.
const LOOSE: usize = usize::MAX;

/// A block's text, drawn or not.
pub struct BlockText {
    key: SharedString,
    text: SharedString,
    /// Byte offsets of characters drawn only as spacing (inline code's
    /// padding): left out of what is copied.
    skip: Vec<usize>,
    /// The answer it is in, and its markdown block's number there.
    part: Option<(SharedString, usize)>,
    /// Its links: a double click in one takes a part of the link.
    links: Vec<Range<usize>>,
}

/// The text of a row's blocks, in order.
pub type RowText = Rc<Vec<BlockText>>;

/// A block this frame drew.
struct Block {
    at: At,
    /// Its text's length.
    len: usize,
    bounds: Bounds<Pixels>,
    lines: Rc<Vec<Laid>>,
    line_height: Pixels,
    links: Vec<(Range<usize>, String)>,
}

impl Block {
    /// Where the caret at an offset is in the window: its top and bottom.
    fn caret(&self, offset: usize) -> Option<(Point<Pixels>, Pixels)> {
        let l = self.lines.iter().rev().find(|l| l.start <= offset)?;
        let p = l.line.position_for_index(offset - l.start, self.line_height)?;
        let top = self.bounds.origin + point(p.x, p.y + l.top);
        Some((top, top.y + self.line_height))
    }

    /// The offset at a point relative to the block's top left.
    /// The rectangles (window coordinates) the text from `r` takes, one per
    /// row it is drawn on.
    fn rects(&self, r: &Range<usize>) -> Vec<Bounds<Pixels>> {
        let (lh, o, w) = (self.line_height, self.bounds.origin, self.bounds.size.width);
        let mut out = Vec::new();
        for l in self.lines.iter() {
            let end = l.start + l.line.len();
            if r.end <= l.start || r.start >= end {
                continue;
            }
            let (a, b) = (r.start.max(l.start) - l.start, r.end.min(end) - l.start);
            let (Some(pa), Some(pb)) = (l.line.position_for_index(a, lh), l.line.position_for_index(b, lh)) else { continue };
            let at = |p: Point<Pixels>| o + point(p.x, p.y + l.top);
            if pa.y == pb.y {
                out.push(Bounds::from_corners(at(pa), at(point(pb.x, pb.y + lh))));
                continue;
            }
            // Wrapped: to the end of its first row, whole rows, then the last.
            out.push(Bounds::from_corners(at(pa), at(point(w, pa.y + lh))));
            let mut y = pa.y + lh;
            while y < pb.y {
                out.push(Bounds::from_corners(at(point(px(0.), y)), at(point(w, y + lh))));
                y += lh;
            }
            out.push(Bounds::from_corners(at(point(px(0.), pb.y)), at(point(pb.x, pb.y + lh))));
        }
        out.retain(|b| b.size.width > px(0.));
        out
    }

    fn offset_at(&self, p: Point<Pixels>) -> usize {
        let Some(l) = self.lines.iter().rev().find(|l| l.top <= p.y).or(self.lines.first()) else { return 0 };
        let local = point(p.x.max(px(0.)), (p.y - l.top).max(px(0.)));
        let i = match l.line.closest_index_for_position(local, self.line_height) {
            Ok(i) | Err(i) => i,
        };
        (l.start + i).min(self.len)
    }
}

/// The block of a line shown with an answer that is none of its text (the
/// "Corrected message" line): selected with the answer, it is passed over.
pub const NOTE: usize = usize::MAX;

/// A selection inside one answer.
pub struct Picked {
    pub entry: SharedString,
    /// The answer's text in it.
    pub text: String,
    /// The markdown block it starts in.
    pub block: usize,
    /// Its end in the window: the top of that line, and its bottom.
    pub end: (Point<Pixels>, Pixels),
}

/// The answer that holds all of these parts, and the first one's block.
fn one_answer<'a>(parts: impl Iterator<Item = Option<&'a (SharedString, usize)>>) -> Option<(SharedString, usize)> {
    let (mut entry, mut first) = (None, None);
    for p in parts {
        let p = p?;
        if *entry.get_or_insert(&p.0) != &p.0 {
            return None;
        }
        first = first.or((p.1 != NOTE).then_some(p));
    }
    first.cloned()
}

/// The selection of one Chat, shared by its blocks.
pub struct ChatSelection {
    /// None in tests.
    focus: Option<FocusHandle>,
    texts: Texts,
    /// The blocks this frame drew, in order.
    drawn: Vec<Block>,
    /// What `ordered` last found: every block drawn asks it.
    found: RefCell<Option<Found>>,
    anchor: Option<Pos>,
    head: Option<Pos>,
    unit: Unit,
    /// The word or line a double or triple click took: a drag grows from it.
    origin: Option<(SharedString, Range<usize>)>,
    dragging: bool,
    down: Option<Pos>,
    moved: bool,
    down_link: Option<String>,
    /// Ctrl (Cmd on macOS) was held at the press.
    down_secondary: bool,
    /// The link under the mouse: its block's key and its number there.
    hover_link: Option<(SharedString, usize)>,
}

/// A click on a link: its target, and whether Ctrl (Cmd on macOS) was held.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkClick {
    pub url: String,
    pub secondary: bool,
}

impl LinkClick {
    /// What the click opens: an http(s) link on any click, a file only on
    /// Ctrl+Click (Cmd+Click on macOS); None for anything else.
    pub fn target(&self) -> Option<crate::links::Target> {
        let t = crate::links::classify(&self.url)?;
        match t {
            crate::links::Target::File(_) if !self.secondary => None,
            t => Some(t),
        }
    }
}

/// The link under the mouse, as this frame drew it.
pub struct HoveredLink {
    pub url: String,
    /// Where its text is, a rectangle per row (window coordinates).
    pub rects: Vec<Bounds<Pixels>>,
}

/// The text of the Chat's blocks, drawn or not.
#[derive(Default)]
struct Texts {
    /// The text of a list's rows, all of them.
    rows: Vec<RowText>,
    /// The text of the blocks outside it, this frame's.
    loose: Vec<BlockText>,
    /// The row being laid out, and its blocks so far.
    open: Option<(usize, Vec<BlockText>)>,
}

impl Texts {
    fn begin_row(&mut self, i: usize) {
        self.open = Some((i, Vec::new()));
    }

    fn end_row(&mut self) -> RowText {
        Rc::new(self.open.take().map(|(_, b)| b).unwrap_or_default())
    }

    fn register(&mut self, b: BlockText) -> At {
        let (row, blocks) = match &mut self.open {
            Some((i, blocks)) => (*i, blocks),
            None => (LOOSE, &mut self.loose),
        };
        blocks.push(b);
        (row, blocks.len() - 1)
    }

    fn row(&self, i: usize) -> &[BlockText] {
        if i == LOOSE { &self.loose } else { self.rows.get(i).map_or(&[], |r| r.as_slice()) }
    }

    fn block(&self, at: At) -> Option<&BlockText> {
        self.row(at.0).get(at.1)
    }

    /// The blocks from one to another, both included.
    fn between(&self, s: At, e: At) -> impl DoubleEndedIterator<Item = (At, &BlockText)> {
        let rows = (s.0..self.rows.len().min(e.0.saturating_add(1))).chain((e.0 == LOOSE).then_some(LOOSE));
        rows.flat_map(|r| self.row(r).iter().enumerate().map(move |(i, b)| ((r, i), b))).filter(move |(at, _)| *at >= s && *at <= e)
    }

    fn index(&self, key: &str) -> Option<At> {
        let rows = self.rows.iter().enumerate().map(|(i, r)| (i, r.as_slice())).chain([(LOOSE, self.loose.as_slice())]);
        rows.flat_map(|(r, blocks)| blocks.iter().enumerate().map(move |(i, b)| ((r, i), b))).find(|(_, b)| b.key.as_ref() == key).map(|(at, _)| at)
    }

    fn copy(&self, s: (At, usize), e: (At, usize)) -> String {
        let blocks: Vec<(&str, &[usize])> = self.between(s.0, e.0).map(|(_, b)| (b.text.as_ref(), b.skip.as_slice())).collect();
        let Some(last) = blocks.len().checked_sub(1) else { return String::new() };
        copy_text(&blocks, (0, s.1), (last, e.1))
    }
}

/// A selection's start and end as (block, offset), in order.
type Ends = ((At, usize), (At, usize));

/// The ends looked for, and where they are (None: gone).
type Found = (Pos, Pos, Option<Ends>);

impl ChatSelection {
    pub fn new(focus: FocusHandle) -> Self {
        ChatSelection {
            focus: Some(focus),
            texts: Texts::default(),
            drawn: Vec::new(),
            found: RefCell::new(None),
            anchor: None,
            head: None,
            unit: Unit::Char,
            origin: None,
            dragging: false,
            down: None,
            moved: false,
            down_link: None,
            down_secondary: false,
            hover_link: None,
        }
    }

    #[cfg(test)]
    fn detached() -> Self {
        ChatSelection {
            focus: None,
            texts: Texts::default(),
            drawn: Vec::new(),
            found: RefCell::new(None),
            anchor: None,
            head: None,
            unit: Unit::Char,
            origin: None,
            dragging: false,
            down: None,
            moved: false,
            down_link: None,
            down_secondary: false,
            hover_link: None,
        }
    }

    /// The link under the mouse, while no button is down and its block is
    /// drawn this frame.
    pub fn hovered_link(&self) -> Option<HoveredLink> {
        let (key, i) = self.hover_link.as_ref().filter(|_| !self.dragging)?;
        let b = self.drawn.iter().find(|b| self.texts.block(b.at).is_some_and(|t| t.key == *key))?;
        let (r, url) = b.links.get(*i)?;
        let rects = b.rects(r);
        (!rects.is_empty()).then(|| HoveredLink { url: url.clone(), rects })
    }

    /// The mouse is over link `i` of a block (None: over no link); whether
    /// that changed.
    pub fn hover(&mut self, link: Option<(SharedString, usize)>) -> bool {
        if self.hover_link == link {
            return false;
        }
        self.hover_link = link;
        true
    }

    /// A new frame: the blocks register again as they are drawn.
    pub fn begin_frame(&mut self) {
        self.texts.loose.clear();
        self.drawn.clear();
        self.found.take();
    }

    /// The blocks laid out until end_row are row `i`'s.
    pub fn begin_row(&mut self, i: usize) {
        self.texts.begin_row(i);
    }

    pub fn end_row(&mut self) -> RowText {
        self.texts.end_row()
    }

    /// The text of the list's rows, from this frame on.
    pub fn set_rows(&mut self, rows: Vec<RowText>) {
        self.texts.rows = rows;
        self.found.take();
    }

    pub fn clear(&mut self) {
        self.anchor = None;
        self.head = None;
        self.origin = None;
    }

    pub fn has_selection(&self) -> bool {
        self.ordered().is_some_and(|(a, b)| a != b)
    }

    /// The selection's start and end as (block, offset), in order.
    fn ordered(&self) -> Option<Ends> {
        let (a, h) = (self.anchor.as_ref()?, self.head.as_ref()?);
        if let Some((fa, fh, ends)) = self.found.borrow().as_ref()
            && fa == a
            && fh == h
        {
            return *ends;
        }
        let place = |p: &Pos| Some((self.texts.index(&p.key)?, p.offset));
        let ends = place(a).zip(place(h)).map(|(a, h)| if a <= h { (a, h) } else { (h, a) });
        *self.found.borrow_mut() = Some((a.clone(), h.clone(), ends));
        ends
    }

    /// What of a block `len` bytes long is selected.
    fn range_in(&self, at: At, len: usize) -> Option<Range<usize>> {
        let (s, e) = self.ordered()?;
        if s == e || at < s.0 || at > e.0 {
            return None;
        }
        let start = if at == s.0 { s.1.min(len) } else { 0 };
        let end = if at == e.0 { e.1.min(len) } else { len };
        Some(start..end)
    }

    /// Text may be selected, and not by a drag still going on (unlike
    /// has_selection, this does not need the blocks of a frame drawn).
    pub fn settled(&self) -> bool {
        self.anchor.is_some() && !self.dragging
    }

    pub fn dragging(&self) -> bool {
        self.dragging
    }

    /// The selection as this frame's blocks have it, when all of it is in one
    /// answer and its end is drawn.
    pub fn picked(&self) -> Option<Picked> {
        let (s, e) = self.ordered().filter(|_| self.settled())?;
        // A drag may end at the start of a block it takes nothing of.
        let parts = || self.texts.between(s.0, e.0).filter_map(|(at, b)| Some((at, b.part.as_ref(), self.range_in(at, b.text.len()).filter(|r| !r.is_empty())?)));
        let (entry, block) = one_answer(parts().map(|(_, p, _)| p))?;
        let mut said = parts().filter(|(_, p, _)| p.is_some_and(|p| p.1 != NOTE));
        let (first, _, r) = said.next()?;
        let (from, end) = (r.start, r.end);
        let (last, to) = said.last().map_or((first, end), |(at, _, r)| (at, r.end));
        let text = self.texts.copy((first, from), (last, to));
        if text.trim().is_empty() {
            return None;
        }
        // Its end is off the screen: there is no place for a button.
        let end = self.drawn.iter().find(|b| b.at == last)?.caret(to)?;
        Some(Picked { entry, text, block, end })
    }

    /// The selected text, a line break between blocks.
    pub fn selected_text(&self) -> String {
        self.ordered().map(|(s, e)| self.texts.copy(s, e)).unwrap_or_default()
    }

    pub fn select_all(&mut self) {
        let mut all = self.texts.between((0, 0), (LOOSE, usize::MAX));
        let Some((_, first)) = all.next() else { return };
        let last = all.next_back().map_or(first, |(_, b)| b);
        let (first, last) = (first.key.clone(), (last.key.clone(), last.text.len()));
        drop(all);
        self.anchor = Some(Pos { key: first, offset: 0 });
        self.head = Some(Pos { key: last.0, offset: last.1 });
        self.origin = None;
    }

    /// The drawn block and offset nearest a point of the window: the block
    /// under it, else the end of the last block above it, else the first
    /// start.
    fn hit(&self, p: Point<Pixels>) -> Option<(At, usize)> {
        let local = |b: &Block| point(p.x - b.bounds.left(), p.y - b.bounds.top());
        let across = self
            .drawn
            .iter()
            .filter(|b| p.y >= b.bounds.top() && p.y < b.bounds.bottom())
            .min_by(|a, b| {
                let d = |b: &Block| {
                    if p.x < b.bounds.left() {
                        b.bounds.left() - p.x
                    } else if p.x > b.bounds.right() {
                        p.x - b.bounds.right()
                    } else {
                        px(0.)
                    }
                };
                d(a).partial_cmp(&d(b)).unwrap_or(std::cmp::Ordering::Equal)
            });
        if let Some(b) = across {
            return Some((b.at, b.offset_at(local(b))));
        }
        let above = self.drawn.iter().filter(|b| b.bounds.bottom() <= p.y).max_by(|a, b| {
            a.bounds.bottom().partial_cmp(&b.bounds.bottom()).unwrap_or(std::cmp::Ordering::Equal)
        });
        match above {
            Some(b) => Some((b.at, b.len)),
            None => self.drawn.first().map(|b| (b.at, 0)),
        }
    }

    fn unit_range(&self, at: At, offset: usize) -> Range<usize> {
        let text = self.texts.block(at).map_or("", |b| b.text.as_ref());
        let link = self.texts.block(at).and_then(|b| b.links.iter().find(|r| r.start <= offset && offset <= r.end));
        match self.unit {
            Unit::Char => offset..offset,
            Unit::Word => match link {
                Some(r) => crate::links::url_word_range(text, r.clone(), offset),
                None => word_range(text, offset),
            },
            Unit::Line => line_range(text, offset),
        }
    }

    fn mouse_down(&mut self, key: &SharedString, p: Point<Pixels>, clicks: usize, shift: bool, secondary: bool) {
        // The block pressed is on screen.
        let Some(b) = self.drawn.iter().find(|b| self.texts.block(b.at).is_some_and(|t| t.key == *key)) else { return };
        let offset = b.offset_at(point(p.x - b.bounds.left(), p.y - b.bounds.top()));
        let link = b.links.iter().find(|(r, _)| r.contains(&offset)).map(|(_, u)| u.clone());
        self.press(key, b.at, offset, link, clicks, shift);
        self.down_secondary = secondary;
    }

    /// A press at `offset` of block `i` (`link`: the link there). Only a
    /// plain single click that ends where it began opens it: a drag, a
    /// double or triple click or a shift-click selects.
    fn press(&mut self, key: &SharedString, i: At, offset: usize, link: Option<String>, clicks: usize, shift: bool) {
        let pos = Pos { key: key.clone(), offset };
        self.dragging = true;
        self.moved = false;
        self.down = Some(pos.clone());
        self.down_link = None;
        if shift && self.anchor.is_some() && self.texts.index(&self.anchor.as_ref().map(|a| a.key.clone()).unwrap_or_default()).is_some() {
            self.unit = Unit::Char;
            self.origin = None;
            self.head = Some(pos);
            return;
        }
        self.unit = match clicks {
            0 | 1 => Unit::Char,
            2 => Unit::Word,
            _ => Unit::Line,
        };
        if self.unit == Unit::Char {
            self.down_link = link;
            self.anchor = Some(pos.clone());
            self.head = Some(pos);
            self.origin = None;
        } else {
            let r = self.unit_range(i, offset);
            self.anchor = Some(Pos { key: key.clone(), offset: r.start });
            self.head = Some(Pos { key: key.clone(), offset: r.end });
            self.origin = Some((key.clone(), r));
        }
    }

    /// Follows a drag; whether the selection changed.
    pub fn drag_to(&mut self, p: Point<Pixels>) -> bool {
        if !self.dragging {
            return false;
        }
        let Some((i, offset)) = self.hit(p) else { return false };
        self.drag_at(i, offset)
    }

    fn drag_at(&mut self, i: At, offset: usize) -> bool {
        let Some(key) = self.texts.block(i).map(|b| b.key.clone()) else { return false };
        let pos = Pos { key: key.clone(), offset };
        if self.down.as_ref() != Some(&pos) {
            self.moved = true;
        }
        let before = (self.anchor.clone(), self.head.clone());
        match (&self.origin, self.unit) {
            (Some((okey, orange)), Unit::Word | Unit::Line) => {
                let (okey, orange) = (okey.clone(), orange.clone());
                let r = self.unit_range(i, offset);
                let oi = self.texts.index(&okey).unwrap_or(i);
                if (i, r.start) < (oi, orange.start) {
                    self.anchor = Some(Pos { key: okey, offset: orange.end });
                    self.head = Some(Pos { key, offset: r.start });
                } else {
                    self.anchor = Some(Pos { key: okey, offset: orange.start });
                    self.head = Some(Pos { key, offset: r.end });
                }
            }
            _ => self.head = Some(pos),
        }
        (self.anchor.clone(), self.head.clone()) != before
    }

    /// The button is up, ending a gesture in the text: the link pressed (a
    /// click on one), and the text the gesture left selected (a drag, a
    /// double or triple click, a shift-click), for copy-on-select. Nothing
    /// when no gesture began in the text.
    pub fn end_gesture(&mut self) -> (Option<LinkClick>, Option<String>) {
        if !self.dragging {
            return (None, None);
        }
        let secondary = std::mem::take(&mut self.down_secondary);
        let link = self.mouse_up();
        let text = if link.is_none() && self.has_selection() { Some(self.selected_text()) } else { None };
        (link.map(|url| LinkClick { url, secondary }), text.filter(|t| !t.is_empty()))
    }

    /// The button is up: the link pressed, when it was a click on one.
    pub fn mouse_up(&mut self) -> Option<String> {
        if !self.dragging {
            return None;
        }
        self.dragging = false;
        let link = if self.moved { None } else { self.down_link.take() };
        if !self.has_selection() {
            self.anchor = None;
            self.head = None;
        }
        link
    }
}

/// The text from `start` to `end` over the blocks (text, offsets left out),
/// a line break between blocks.
pub fn copy_text(blocks: &[(&str, &[usize])], start: (usize, usize), end: (usize, usize)) -> String {
    let mut out = String::new();
    for (i, (text, skip)) in blocks.iter().enumerate().take(end.0 + 1).skip(start.0) {
        let a = if i == start.0 { start.1.min(text.len()) } else { 0 };
        let b = if i == end.0 { end.1.min(text.len()) } else { text.len() };
        if i > start.0 {
            out.push('\n');
        }
        for (o, c) in text.get(a..b).unwrap_or("").char_indices() {
            if !skip.contains(&(a + o)) {
                out.push(c);
            }
        }
    }
    out
}

/// The word (or run of spaces, or mark) at a byte offset.
pub fn word_range(text: &str, offset: usize) -> Range<usize> {
    let mut last = 0..0;
    for (i, w) in text.split_word_bound_indices() {
        let r = i..i + w.len();
        if r.contains(&offset) {
            return r;
        }
        last = r;
    }
    if offset >= text.len() { last } else { offset..offset }
}

/// The line between line breaks at a byte offset.
pub fn line_range(text: &str, offset: usize) -> Range<usize> {
    let offset = offset.min(text.len());
    let start = text[..offset].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let end = text[offset..].find('\n').map(|i| offset + i).unwrap_or(text.len());
    start..end
}

/// The runs of `len` bytes styled as `base`, then each highlight and font
/// override over its range (they may overlap).
fn runs(len: usize, base: &TextStyle, highlights: &[(Range<usize>, HighlightStyle)], fonts: &[(Range<usize>, SharedString)]) -> Vec<TextRun> {
    let mut cuts = vec![0, len];
    for r in highlights.iter().map(|(r, _)| r).chain(fonts.iter().map(|(r, _)| r)) {
        cuts.push(r.start.min(len));
        cuts.push(r.end.min(len));
    }
    cuts.sort_unstable();
    cuts.dedup();
    cuts.windows(2)
        .filter(|w| w[1] > w[0])
        .map(|w| {
            let mut s = base.clone();
            for (r, h) in highlights.iter().filter(|(r, _)| r.start <= w[0] && r.end >= w[1]) {
                let _ = r;
                s = s.highlight(*h);
            }
            if let Some((_, f)) = fonts.iter().rev().find(|(r, _)| r.start <= w[0] && r.end >= w[1]) {
                s.font_family = f.clone();
            }
            s.to_run(w[1] - w[0])
        })
        .collect()
}

/// One block of selectable text, wrapped to its width.
pub struct SelectableText {
    key: SharedString,
    text: SharedString,
    highlights: Vec<(Range<usize>, HighlightStyle)>,
    fonts: Vec<(Range<usize>, SharedString)>,
    links: Vec<(Range<usize>, String)>,
    skip: Vec<usize>,
    part: Option<(SharedString, usize)>,
    sel: Entity<ChatSelection>,
}

impl SelectableText {
    /// `key` must be unique in the Chat and the same from frame to frame.
    pub fn new(key: impl Into<SharedString>, text: impl Into<SharedString>, sel: &Entity<ChatSelection>) -> Self {
        SelectableText {
            key: key.into(),
            text: text.into(),
            highlights: Vec::new(),
            fonts: Vec::new(),
            links: Vec::new(),
            skip: Vec::new(),
            part: None,
            sel: sel.clone(),
        }
    }
    /// The answer and the numbered block (markdown::Blocks) it is in.
    pub fn part_of(mut self, part: Option<(SharedString, usize)>) -> Self {
        self.part = part;
        self
    }
    pub fn highlights(mut self, h: Vec<(Range<usize>, HighlightStyle)>) -> Self {
        self.highlights = h;
        self
    }
    pub fn fonts(mut self, f: Vec<(Range<usize>, SharedString)>) -> Self {
        self.fonts = f;
        self
    }
    /// Ranges a click opens (the caller checks the URLs are safe).
    pub fn links(mut self, l: Vec<(Range<usize>, String)>) -> Self {
        self.links = l;
        self
    }
    /// The bare http(s) links in the text (a user's message) as links.
    pub fn autolink(mut self, t: &Theme) -> Self {
        for r in crate::links::find_urls(&self.text) {
            self.highlights.push((r.clone(), crate::markdown::link_style(t)));
            self.links.push((r.clone(), self.text[r].to_string()));
        }
        self
    }
    pub fn skip(mut self, s: Vec<usize>) -> Self {
        self.skip = s;
        self
    }

    /// Lays the text out at width with the metrics read in request_layout.
    /// Never the window's text style here: the measure runs later, during
    /// the layout pass, when the card's style (its font size and line
    /// height) is no longer pushed, and a height measured with another
    /// style than the one painted lets wrapped lines spill out of the card.
    fn shape(&self, m: &Metrics, width: Option<Pixels>, window: &mut Window) -> (Vec<Laid>, Pixels, Pixels) {
        let (font_size, line_height) = (m.font_size, m.line_height);
        let runs = runs(self.text.len(), &m.style, &self.highlights, &self.fonts);
        let lines = window.text_system().shape_text(self.text.clone(), font_size, &runs, width, None).unwrap_or_default();
        let (mut out, mut start, mut top, mut w) = (Vec::new(), 0, px(0.), px(0.));
        for line in lines {
            let s = line.size(line_height);
            let len = line.len();
            w = w.max(s.width);
            out.push(Laid { start, top, line });
            top += s.height.max(line_height);
            start += len + 1;
        }
        (out, w.ceil(), top)
    }
}

/// The text style where the element sits, read once in request_layout.
#[derive(Clone)]
pub struct Metrics {
    style: TextStyle,
    font_size: Pixels,
    line_height: Pixels,
}

impl Metrics {
    fn read(window: &Window) -> Metrics {
        let style = window.text_style();
        let font_size = style.font_size.to_pixels(window.rem_size());
        Metrics { line_height: window.line_height(), font_size, style }
    }
}

/// The width a measure wraps at: the width taffy knows, else a definite
/// available one; none (one line per paragraph) for min- and max-content,
/// as GPUI's own text measures (elements/text.rs TextMeasure::measure).
fn wrap_width(known: Option<Pixels>, avail: AvailableSpace) -> Option<Pixels> {
    known.or(match avail {
        AvailableSpace::Definite(w) => Some(w),
        _ => None,
    })
}

pub struct Prepainted {
    hitbox: Hitbox,
    /// Over each row of each link: its number, its hitbox, and whether a
    /// plain click opens it (an http(s) link; a file wants Ctrl+Click).
    links: Vec<(usize, Hitbox, bool)>,
    lines: Rc<Vec<Laid>>,
    line_height: Pixels,
}

impl Element for SelectableText {
    type RequestLayoutState = (Metrics, At);
    type PrepaintState = Prepainted;

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, (Metrics, At)) {
        let metrics = Metrics::read(window);
        let links = self.links.iter().map(|(r, _)| r.clone()).collect();
        let text = BlockText { key: self.key.clone(), text: self.text.clone(), skip: std::mem::take(&mut self.skip), part: self.part.take(), links };
        let at = self.sel.update(cx, |s, _| s.texts.register(text));
        let m = metrics.clone();
        let me = SelectableText {
            key: self.key.clone(),
            text: self.text.clone(),
            highlights: self.highlights.clone(),
            fonts: self.fonts.clone(),
            links: Vec::new(),
            skip: Vec::new(),
            part: None,
            sel: self.sel.clone(),
        };
        let id = window.request_measured_layout(Style::default(), move |known: Size<Option<Pixels>>, avail: Size<AvailableSpace>, window, _| {
            let (_, w, h) = me.shape(&m, wrap_width(known.width, avail.width), window);
            size(known.width.unwrap_or(w), h)
        });
        (id, (metrics, at))
    }

    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, bounds: Bounds<Pixels>, (m, at): &mut (Metrics, At), window: &mut Window, cx: &mut App) -> Prepainted {
        let (lines, _, _) = self.shape(m, Some(bounds.size.width), window);
        let lines = Rc::new(lines);
        let line_height = m.line_height;
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let block = Block { at: *at, len: self.text.len(), bounds, lines: lines.clone(), line_height, links: std::mem::take(&mut self.links) };
        // After the block's own: the pointer wins over the text cursor there.
        let links = block
            .links
            .iter()
            .enumerate()
            .flat_map(|(i, (r, u))| {
                let plain = crate::links::opens_on_plain_click(u);
                block.rects(r).into_iter().map(move |b| (i, b, plain))
            })
            .collect::<Vec<_>>();
        let links = links.into_iter().map(|(i, b, plain)| (i, window.insert_hitbox(b, HitboxBehavior::Normal), plain)).collect();
        self.sel.update(cx, |s, _| s.drawn.push(block));
        Prepainted { hitbox, links, line_height, lines }
    }

    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, bounds: Bounds<Pixels>, (_, at): &mut (Metrics, At), state: &mut Prepainted, window: &mut Window, cx: &mut App) {
        window.set_cursor_style(CursorStyle::IBeam, &state.hitbox);
        // A file link is text until Ctrl (Cmd) is held: then it points.
        let secondary = window.modifiers().secondary(cx);
        for (_, h, plain) in &state.links {
            if *plain || secondary {
                window.set_cursor_style(CursorStyle::PointingHand, h);
            }
        }
        if !state.links.is_empty() {
            // The link under the mouse: the Chat shows its copy button.
            let links: Vec<(usize, Hitbox)> = state.links.iter().map(|(i, h, _)| (*i, h.clone())).collect();
            let (sel, key, view) = (self.sel.clone(), self.key.clone(), window.current_view());
            window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble || ev.pressed_button.is_some() {
                    return;
                }
                let Some(&(i, _)) = links.iter().find(|(_, h)| h.is_hovered(window)) else { return };
                if sel.update(cx, |s, _| s.hover(Some((key.clone(), i)))) {
                    cx.notify(view);
                }
            });
        }
        let lh = state.line_height;
        let o = bounds.origin;
        for l in state.lines.iter() {
            let _ = l.line.paint_background(o + point(px(0.), l.top), lh, TextAlign::Left, Some(bounds), window, cx);
        }
        // The selected part, painted under the text.
        let selected = self.sel.read(cx).range_in(*at, self.text.len());
        if let Some(r) = selected {
            let color = cx.global::<Theme>().selection;
            let w = bounds.size.width;
            for l in state.lines.iter() {
                let end = l.start + l.line.len();
                if r.end < l.start || r.start > end || (r.start == r.end) {
                    continue;
                }
                let a = r.start.max(l.start) - l.start;
                let b = r.end.min(end) - l.start;
                let (Some(pa), Some(pb)) = (l.line.position_for_index(a, lh), l.line.position_for_index(b, lh)) else { continue };
                // A selection running on past this line takes its break too.
                let tail = if r.end > end { lh * 0.4 } else { px(0.) };
                let at = |p: Point<Pixels>| o + point(p.x, p.y + l.top);
                if pa.y == pb.y {
                    if pb.x + tail > pa.x {
                        window.paint_quad(fill(Bounds::from_corners(at(pa), at(point(pb.x + tail, pb.y + lh))), color));
                    }
                } else {
                    window.paint_quad(fill(Bounds::from_corners(at(pa), at(point(w, pa.y + lh))), color));
                    if pb.y > pa.y + lh {
                        window.paint_quad(fill(Bounds::from_corners(at(point(px(0.), pa.y + lh)), at(point(w, pb.y))), color));
                    }
                    window.paint_quad(fill(Bounds::from_corners(at(point(px(0.), pb.y)), at(point(pb.x + tail, pb.y + lh))), color));
                }
            }
        }
        for l in state.lines.iter() {
            let _ = l.line.paint(o + point(px(0.), l.top), lh, TextAlign::Left, Some(bounds), window, cx);
        }
        let (sel, key, hitbox) = (self.sel.clone(), self.key.clone(), state.hitbox.clone());
        window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble || ev.button != MouseButton::Left || !hitbox.is_hovered(window) {
                return;
            }
            let secondary = ev.modifiers.secondary(cx);
            let focus = sel.update(cx, |s, _| {
                s.mouse_down(&key, ev.position, ev.click_count, ev.modifiers.shift, secondary);
                s.focus.clone()
            });
            if let Some(focus) = focus {
                window.focus(&focus, cx);
            }
            window.refresh();
            cx.stop_propagation();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measure_wraps_at_known_width() {
        assert_eq!(wrap_width(Some(px(300.)), AvailableSpace::MaxContent), Some(px(300.)));
        assert_eq!(wrap_width(None, AvailableSpace::Definite(px(500.))), Some(px(500.)));
        assert_eq!(wrap_width(None, AvailableSpace::MaxContent), None);
        assert_eq!(wrap_width(None, AvailableSpace::MinContent), None);
    }

    #[test]
    fn words_and_lines() {
        let t = "hello, wide world\nnext line";
        assert_eq!(&t[word_range(t, 1)], "hello");
        assert_eq!(&t[word_range(t, 8)], "wide");
        assert_eq!(&t[word_range(t, 5)], ",");
        assert_eq!(&t[word_range(t, t.len())], "line");
        assert_eq!(&t[line_range(t, 3)], "hello, wide world");
        assert_eq!(&t[line_range(t, 20)], "next line");
        assert_eq!(line_range("", 0), 0..0);
    }

    #[test]
    fn copies_across_blocks() {
        let pad = "a\u{2009}code\u{2009}b";
        let blocks: Vec<(&str, &[usize])> = vec![("first para", &[]), (pad, &[1, 8]), ("last", &[])];
        assert_eq!(copy_text(&blocks, (0, 6), (2, 2)), "para\nacodeb\nla");
        assert_eq!(copy_text(&blocks, (1, 0), (1, 1)), "a");
        assert_eq!(copy_text(&blocks, (2, 1), (2, 3)), "as");
    }

    #[test]
    fn text_runs_over_rows_not_drawn() {
        let text = |key: &str| BlockText { key: key.to_string().into(), text: format!("row {key}").into(), skip: Vec::new(), part: None, links: Vec::new() };
        let mut t = Texts::default();
        // Outside the list, laid out before it: still the last.
        assert_eq!(t.register(text("card")), (LOOSE, 0));
        let mut rows: Vec<RowText> = Vec::new();
        for (i, key) in ["a", "b", "c"].into_iter().enumerate() {
            t.begin_row(i);
            assert_eq!(t.register(text(key)), (i, 0));
            rows.push(t.end_row());
        }
        t.rows = rows.clone();
        let from_to = |t: &Texts, a, b| t.copy((t.index(a).unwrap(), 4), (t.index(b).unwrap(), 3));
        assert_eq!(from_to(&t, "a", "c"), "a\nrow b\nrow");
        assert_eq!(from_to(&t, "c", "card"), "c\nrow");
        // Older rows came above: the same text.
        t.begin_row(0);
        t.register(text("older"));
        rows.insert(0, t.end_row());
        t.rows = rows;
        assert_eq!(t.index("a"), Some((1, 0)));
        assert_eq!(from_to(&t, "a", "c"), "a\nrow b\nrow");
        assert_eq!(t.between((0, 0), (LOOSE, usize::MAX)).count(), 5);
        assert_eq!(t.index("gone"), None);
    }

    #[test]
    fn a_selection_is_one_answers_or_none() {
        let part = |e: &str, n| Some((SharedString::from(e.to_string()), n));
        let of = |l: &[Option<(SharedString, usize)>]| one_answer(l.iter().map(Option::as_ref));
        assert_eq!(of(&[part("a", 2), part("a", 2), part("a", 3)]), part("a", 2));
        assert_eq!(of(&[part("a", 2), part("b", 0)]), None);
        // A question, a step or a note in it is no answer's.
        assert_eq!(of(&[None, part("a", 0)]), None);
        assert_eq!(of(&[part("a", 0), None]), None);
        assert_eq!(of(&[]), None);
        // The line over the answer is passed over, another answer's is not.
        assert_eq!(of(&[part("a", NOTE), part("a", 0), part("a", 1)]), part("a", 0));
        assert_eq!(of(&[part("a", NOTE)]), None);
        assert_eq!(of(&[part("a", 3), part("b", NOTE)]), None);
    }

    /// A press and a release in a link's block, `moves` the offsets the
    /// mouse went over between them: the link it opens, if any.
    fn gesture(clicks: usize, shift: bool, moves: &[usize]) -> (Option<String>, String) {
        let text = "PR: https://github.com/framgia/toyoda-gosei/pull/2485 ok";
        let link = 4..text.len() - 3;
        let url = text[link.clone()].to_string();
        let mut s = ChatSelection::detached();
        let key = SharedString::from("b");
        let at = s.texts.register(BlockText { key: key.clone(), text: text.into(), skip: Vec::new(), part: None, links: vec![link.clone()] });
        let down = text.find("2485").unwrap() + 1;
        s.press(&key, at, down, Some(url), clicks, shift);
        for &o in moves {
            s.drag_at(at, o);
        }
        let opened = s.mouse_up();
        (opened, s.selected_text())
    }

    #[test]
    fn a_file_link_opens_only_on_ctrl_click() {
        use crate::links::Target;
        let click = |url: &str, secondary| LinkClick { url: url.into(), secondary }.target();
        let web = Some(Target::Web("https://a.io/x".into()));
        assert_eq!(click("https://a.io/x", false), web);
        assert_eq!(click("https://a.io/x", true), web);
        assert_eq!(click("/home/u/r.md", false), None);
        assert_eq!(click("/home/u/r.md", true), Some(Target::File("/home/u/r.md".into())));
        assert_eq!(click("javascript:alert(1)", true), None);
        // The press keeps whether Ctrl was held, until the release.
        let mut s = ChatSelection::detached();
        let key = SharedString::from("b");
        let text = "see report ok";
        let at = s.texts.register(BlockText { key: key.clone(), text: text.into(), skip: Vec::new(), part: None, links: vec![4..10] });
        s.press(&key, at, 6, Some("/r/report.md".into()), 1, false);
        s.down_secondary = true;
        let (link, selected) = s.end_gesture();
        assert_eq!(link, Some(LinkClick { url: "/r/report.md".into(), secondary: true }));
        assert_eq!(selected, None);
        assert!(!s.down_secondary);
    }

    #[test]
    fn only_a_plain_click_opens_a_link() {
        let url = "https://github.com/framgia/toyoda-gosei/pull/2485";
        assert_eq!(gesture(1, false, &[]), (Some(url.to_string()), String::new()));
        // A drag inside the link selects, it does not open.
        let text = "PR: https://github.com/framgia/toyoda-gosei/pull/2485 ok";
        let from = text.find("2485").unwrap() + 1;
        assert_eq!(gesture(1, false, &[from + 1, text.find(" ok").unwrap()]), (None, "485".to_string()));
        // A double click takes "2485" alone; Ctrl+C copies exactly that.
        assert_eq!(gesture(2, false, &[]), (None, "2485".to_string()));
        // A double click and drag runs on by the link's words.
        let back = text.find("pull").unwrap() + 1;
        assert_eq!(gesture(2, false, &[back]), (None, "pull/2485".to_string()));
        // A triple click takes the line.
        assert_eq!(gesture(3, false, &[]).0, None);
    }

    #[test]
    fn hover_is_one_link_at_a_time() {
        let mut s = ChatSelection::detached();
        assert!(s.hover(Some(("a".into(), 0))));
        assert!(!s.hover(Some(("a".into(), 0))));
        assert!(s.hover(Some(("a".into(), 1))));
        assert!(s.hover(None));
        // Not drawn this frame: no button.
        s.hover(Some(("a".into(), 0)));
        assert!(s.hovered_link().is_none());
    }

    #[test]
    fn runs_cover_text_with_overlaps() {
        let base = TextStyle::default();
        let h = HighlightStyle { font_weight: Some(gpui::FontWeight::BOLD), ..Default::default() };
        let r = runs(10, &base, &[(2..6, h)], &[(4..8, "Mono".into())]);
        assert_eq!(r.iter().map(|r| r.len).collect::<Vec<_>>(), vec![2, 2, 2, 2, 2]);
        assert_eq!(r[2].font.weight, gpui::FontWeight::BOLD);
        assert_eq!(r[2].font.family.as_ref(), "Mono");
        assert_eq!(r[3].font.family.as_ref(), "Mono");
        assert_ne!(r[3].font.weight, gpui::FontWeight::BOLD);
    }
}

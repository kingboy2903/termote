//! Threads on the answers of a main Chat (docs/chat-threads.md): the Reply in
//! thread button of the block under the mouse, the one by the text selected
//! in an answer, the chips of the blocks that have threads, and the highlight
//! of "Show in chat".
//!
//! Cost: a block is wrapped in an element that adds nothing to the layout and
//! builds its button and background only while the mouse is over it, so a mouse move costs
//! one comparison per block and a redraw only when it enters or leaves one.
//! Which block a thread hangs at is worked out when the threads or the
//! entries change (`placed`), never while drawing; an answer with no thread
//! costs one lookup in it. The selection's button is placed only while some
//! text is selected, from the blocks the frame has just laid out: it can't
//! show for a selection that is gone.

use super::*;
use crate::threads::Anchor;
use crate::ui::{ago, tip};
use crate::selectable_text::ChatSelection;
use gpui::{App, AvailableSpace, Bounds, DispatchPhase, ElementId, GlobalElementId, Hitbox, HitboxBehavior, InspectorElementId, LayoutId, MouseMoveEvent, Pixels, Point, Size, Window, fill, point, size};
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

/// How long "Show in chat" lights its block.
const LIT: Duration = Duration::from_secs(2);
/// Pages of earlier messages "Show in chat" reads to find its answer.
const REVEAL_PAGES: u8 = 20;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ThreadState {
    Starting,
    Working,
    Asking,
    Idle,
    Ended,
    /// Its first question did not go.
    Failed,
    /// It may have gone: the terminal shows.
    Unsure,
}

/// A thread as its answer shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub thread: String,
    pub anchor: Anchor,
    pub state: ThreadState,
    pub replies: usize,
    pub last_reply_at: i64,
    pub created_at: i64,
    /// It has a reply its panel has not shown.
    pub unseen: bool,
    /// The pane its conversation was last in, and whether the thread has one
    /// of its own to end.
    pub parent_pane: String,
    pub running: bool,
}

impl Mark {
    pub(super) fn color(&self, t: &Theme) -> gpui::Hsla {
        match self.state {
            ThreadState::Asking | ThreadState::Failed | ThreadState::Unsure => t.danger,
            ThreadState::Starting | ThreadState::Working => t.warn,
            ThreadState::Idle => t.accent_text_sel,
            ThreadState::Ended => t.muted,
        }
    }

    /// A new reply is said once it is whole: not while the agent works on,
    /// nor over what it asks.
    pub(super) fn dot(&self) -> bool {
        self.unseen && matches!(self.state, ThreadState::Idle | ThreadState::Ended)
    }
}

/// The dot of a new reply.
pub(super) fn new_dot(t: &Theme) -> gpui::Div {
    div().size(u(6.)).flex_none().rounded_full().bg(t.accent)
}

/// The marks of each conversation (session id).
pub type Marks = HashMap<String, Vec<Mark>>;

/// The chip's text.
pub(super) fn chip_text(m: &Mark, now: i64) -> String {
    let replies = match m.replies {
        0 => "No reply yet".to_string(),
        1 => "1 reply".into(),
        n => format!("{n} replies"),
    };
    match m.state {
        ThreadState::Starting => "Starting…".into(),
        ThreadState::Working => "Working…".into(),
        ThreadState::Asking => "Needs your answer".into(),
        ThreadState::Failed => "Not sent".into(),
        ThreadState::Unsure => "Check the terminal".into(),
        ThreadState::Ended => format!("{replies} · ended"),
        ThreadState::Idle if m.last_reply_at > 0 && m.replies > 0 => format!("{replies} · {}", ago(now - m.last_reply_at)),
        ThreadState::Idle => replies,
    }
}

/// What "Show in chat" looks for, then lights.
struct Reveal {
    anchor: Anchor,
    /// Its block, once its answer is loaded (None inside: the whole answer).
    at: Option<Option<usize>>,
    /// Scrolled to.
    done: Rc<Cell<bool>>,
    pages: u8,
}

#[derive(Default)]
pub(super) struct Threads {
    /// Threads can be started here.
    offered: bool,
    pub(super) marks: Rc<Marks>,
    /// The marks of each answer that has some, with the block each is at
    /// (None: its block is gone, the end of the answer).
    placed: HashMap<String, Vec<(Option<usize>, Mark)>>,
    reveal: Option<Reveal>,
    /// The header's list of them (chat_view/thread_list.rs).
    pub(super) list: super::thread_list::ThreadList,
}

/// The plain text of an answer's blocks, numbered as agent_card draws them.
fn answer_blocks(e: &Entry) -> Vec<String> {
    let texts = e.parts.iter().filter(|p| p.kind == "text");
    texts.enumerate().flat_map(|(i, p)| markdown::block_texts(if i == 0 { corrected::split_corrected(&p.text).1 } else { &p.text })).collect()
}

/// Draws around an answer's blocks; None when there is nothing to draw.
pub(super) struct BlockTools<'a> {
    entry: &'a str,
    placed: Option<&'a Vec<(Option<usize>, Mark)>>,
    reveal: Option<&'a Reveal>,
    offered: bool,
    /// Text is being selected: no button gets in the way of the drag.
    dragging: bool,
    view: gpui::WeakEntity<ChatView>,
    scroll: &'a ListHandle,
    t: &'a Theme,
}

impl BlockTools<'_> {
    /// The answer's id, when a selection in it can start a thread.
    pub(super) fn selectable(&self) -> Option<SharedString> {
        self.offered.then(|| self.entry.to_string().into())
    }

    pub(super) fn wrap(&self, n: usize, el: AnyElement) -> AnyElement {
        let button = (self.offered && !self.dragging).then(|| -> Button {
            let (view, entry) = (self.view.clone(), self.entry.to_string());
            Box::new(move |cx| {
                let t = cx.global::<Theme>().clone();
                let (view, entry) = (view.clone(), entry.clone());
                div()
                    .id(SharedString::from(format!("reply-{entry}-{n}")))
                    .occlude()
                    .size(u(26.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(u(RADIUS_CONTROL))
                    .border_1()
                    .border_color(t.border_strong)
                    .bg(t.raised)
                    .shadow_md()
                    .cursor_pointer()
                    .hover(|s| s.border_color(t.accent))
                    .child(icon("message-square", 14., t.text))
                    .tooltip(tip("Reply in thread"))
                    .on_click(move |_, _, cx| {
                        let _ = view.update(cx, |this, cx| this.reply_in_thread(&entry, n, cx));
                    })
                    .into_any_element()
            })
        });
        let (lit, scroll) = self.lit(Some(n));
        let block = Block { child: el, button, lit, scroll }.into_any_element();
        let chips = self.chips(Some(n));
        if chips.is_empty() {
            return block;
        }
        div().flex().flex_col().gap(u(4.)).child(block).child(div().flex().flex_wrap().gap(u(6.)).children(chips)).into_any_element()
    }

    /// The chips whose block is no longer in the answer.
    pub(super) fn last_chips(&self) -> Option<AnyElement> {
        let chips = self.chips(None);
        (!chips.is_empty()).then(|| div().flex().flex_wrap().gap(u(6.)).children(chips).into_any_element())
    }

    /// The whole answer, when it is what "Show in chat" shows.
    pub(super) fn card(&self, el: AnyElement) -> AnyElement {
        match self.lit(None) {
            (None, _) => el,
            (lit, scroll) => Block { child: el, button: None, lit, scroll }.into_any_element(),
        }
    }

    fn lit(&self, at: Option<usize>) -> (Option<gpui::Hsla>, Option<(ListHandle, Rc<Cell<bool>>)>) {
        match self.reveal {
            Some(r) if r.at == Some(at) => (Some(self.t.accent.opacity(0.22)), (!r.done.get()).then(|| (self.scroll.clone(), r.done.clone()))),
            _ => (None, None),
        }
    }

    fn chips(&self, at: Option<usize>) -> Vec<AnyElement> {
        let Some(placed) = self.placed else { return Vec::new() };
        let now = crate::threads::now();
        let t = self.t;
        placed
            .iter()
            .filter(|(b, _)| *b == at)
            .map(|(_, m)| {
                let color = m.color(t);
                let (view, id) = (self.view.clone(), m.thread.clone());
                div()
                    .id(SharedString::from(format!("thread-{}", m.thread)))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(u(6.))
                    .px(u(8.))
                    .h(u(24.))
                    .rounded_full()
                    .border_1()
                    .border_color(t.border)
                    .bg(t.raised)
                    .text_size(u(12.))
                    .line_height(relative(1.))
                    .text_color(color)
                    .cursor_pointer()
                    .hover(|s| s.border_color(t.accent))
                    .child(icon("message-square", 12., color))
                    .child(chip_text(m, now))
                    .when(m.dot(), |d| d.child(new_dot(t)))
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_, _, cx| {
                        let _ = view.update(cx, |_, cx| cx.emit(ChatEvent::OpenThread(id.clone())));
                    })
                    .into_any_element()
            })
            .collect()
    }
}

type Button = Box<dyn Fn(&mut App) -> AnyElement>;

/// One block of an answer: laid out as the block alone; its button is made
/// only while the mouse is over it.
struct Block {
    child: AnyElement,
    button: Option<Button>,
    lit: Option<gpui::Hsla>,
    /// Scrolls the list to the block, once.
    scroll: Option<(ListHandle, Rc<Cell<bool>>)>,
}

/// Room right of a block (the card's padding) that counts as the block, and
/// that its button goes into.
const EDGE: f32 = 12.;
/// How far the hovered block's background goes left of it.
const LEAD: f32 = 6.;

/// The part of the block on screen, with its button's room.
fn hot(bounds: Bounds<Pixels>, mask: Bounds<Pixels>, rem: Pixels) -> Bounds<Pixels> {
    let wide = Bounds::new(bounds.origin, size(bounds.size.width + rem * (EDGE / 16.), bounds.size.height));
    wide.intersect(&mask)
}

/// The list's offset that shows `top` (a block's, on screen now) a fifth of
/// the list down.
fn reveal_offset(top: f32, view_top: f32, view_h: f32, offset: f32, max: f32) -> f32 {
    (offset - (top - view_top - view_h * 0.2)).clamp(-max.max(0.), 0.)
}

impl gpui::Element for Block {
    type RequestLayoutState = ();
    /// The button (prepainted while the mouse is in the block's area) and
    /// the area's hitbox: whether the block is really under the mouse is
    /// read from it at paint, so a modal over the Chat (Settings, a
    /// dialog, the image viewer) covers it as it covers everything else.
    type PrepaintState = (Option<AnyElement>, Option<Hitbox>);

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) -> Self::PrepaintState {
        self.child.prepaint(window, cx);
        if let Some((scroll, done)) = self.scroll.take() {
            let (view, max) = (scroll.bounds(), f32::from(scroll.max_offset().y));
            let y = reveal_offset(bounds.top().into(), view.top().into(), view.size.height.into(), scroll.offset().y.into(), max);
            scroll.set_offset(point(px(0.), px(y)));
            done.set(true);
            window.request_animation_frame();
        }
        let Some(make) = self.button.as_ref() else { return (None, None) };
        let rem = window.rem_size();
        let area = hot(bounds, window.content_mask().bounds, rem);
        let button = area.contains(&window.mouse_position()).then(|| {
            let mut button = make(cx);
            let side = button.layout_as_root(AvailableSpace::min_size(), window, cx);
            // Centred on the block's line, at the top of a taller one.
            let room = bounds.size.height.min(rem * 2.5) - side.height;
            button.prepaint_at(point(area.right() - side.width, (bounds.top() + room / 2.).max(area.top())), window, cx);
            button
        });
        // After the button: a Normal hitbox over it blocks nothing, so the
        // block stays under the mouse while the mouse is on its button.
        (button, Some(window.insert_hitbox(area, HitboxBehavior::Normal)))
    }

    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), state: &mut Self::PrepaintState, window: &mut Window, cx: &mut App) {
        let (button, hitbox) = state;
        if let Some(color) = self.lit {
            window.paint_quad(fill(bounds, color));
        }
        // Under the mouse with nothing over it. should_handle_scroll, not
        // is_hovered: the same hit test, without forgetting the block the
        // moment a key is typed.
        let over = |h: &Hitbox, window: &Window| h.should_handle_scroll(window);
        let shown = button.is_some() && hitbox.as_ref().is_some_and(|h| over(h, window));
        // The block the button is for.
        if shown {
            let area = hot(bounds, window.content_mask().bounds, window.rem_size());
            let left = (area.left() - window.rem_size() * (LEAD / 16.)).max(window.content_mask().bounds.left());
            let block = Bounds::from_corners(point(left, area.top()), area.bottom_right());
            window.paint_quad(fill(block, cx.global::<Theme>().accent_soft).corner_radii(px(4.)));
        }
        self.child.paint(window, cx);
        if let Some(b) = button.as_mut().filter(|_| shown) {
            b.paint(window, cx);
        }
        if let Some(hitbox) = hitbox.clone() {
            let view = window.current_view();
            window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture && (hitbox.bounds.contains(&ev.position) && over(&hitbox, window)) != shown {
                    cx.notify(view);
                }
            });
        }
    }
}

/// Where the selection's button goes (its top left): under the selection's
/// end, over that line at the list's foot, kept within the list. None while
/// the end is scrolled out of it.
fn beside_selection(end: (Point<Pixels>, Pixels), button: Size<Pixels>, list: Bounds<Pixels>, gap: Pixels) -> Option<Point<Pixels>> {
    let (top, bottom) = end;
    if bottom <= list.top() || top.y >= list.bottom() {
        return None;
    }
    let under = bottom + gap;
    let y = if under + button.height <= list.bottom() { under } else { top.y - gap - button.height };
    let x = top.x.min(list.right() - button.width - gap).max(list.left());
    Some(point(x, y.max(list.top())))
}

/// The Reply in thread button of the text selected in one answer. It comes
/// after the list in the tree, so its blocks are this frame's.
pub(super) struct SelectionButton {
    sel: Entity<ChatSelection>,
    list: ListHandle,
    view: gpui::WeakEntity<ChatView>,
}

impl gpui::Element for SelectionButton {
    type RequestLayoutState = ();
    type PrepaintState = Option<AnyElement>;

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

    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) -> Option<AnyElement> {
        let end = self.sel.read(cx).picked()?.end;
        let t = cx.global::<Theme>().clone();
        let view = self.view.clone();
        let mut button = div()
            .id("reply-selection")
            .occlude()
            .h(u(28.))
            .px(u(8.))
            .flex()
            .items_center()
            .gap(u(6.))
            .rounded(u(RADIUS_CONTROL))
            .border_1()
            .border_color(t.border_strong)
            .bg(t.raised)
            .shadow_md()
            .text_size(u(12.))
            .line_height(relative(1.))
            .text_color(t.text)
            .cursor_pointer()
            .hover(|s| s.border_color(t.accent))
            .child(icon("message-square", 14., t.text))
            .child("Reply in thread")
            .on_click(move |_, _, cx| {
                let _ = view.update(cx, |this, cx| this.reply_to_selection(cx));
            })
            .into_any_element();
        let side = button.layout_as_root(AvailableSpace::min_size(), window, cx);
        let at = beside_selection(end, side, self.list.bounds(), window.rem_size() * 0.25)?;
        button.prepaint_at(at, window, cx);
        Some(button)
    }

    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut (), button: &mut Option<AnyElement>, window: &mut Window, cx: &mut App) {
        if let Some(b) = button.as_mut() {
            b.paint(window, cx);
        }
    }
}

impl ChatView {
    /// Whether threads can be started from this Chat, and those it has.
    pub fn set_threads(&mut self, offered: bool, marks: &Rc<Marks>, cx: &mut Context<Self>) {
        if self.threads.offered != offered {
            self.threads.offered = offered;
            cx.notify();
        }
        if !Rc::ptr_eq(&self.threads.marks, marks) {
            self.threads.marks = marks.clone();
            self.place_threads();
            cx.notify();
        }
    }

    /// Finds the block of each thread of this conversation: after the
    /// threads, the session or the entries changed.
    pub(super) fn place_threads(&mut self) {
        self.threads.placed.clear();
        self.list_threads();
        let all = self.threads.marks.clone();
        let Some(marks) = all.get(&self.update.session) else { return };
        for e in &self.entries {
            if !marks.iter().any(|m| m.anchor.entry == e.id) {
                continue;
            }
            let blocks = answer_blocks(e);
            let here = marks.iter().filter(|m| m.anchor.entry == e.id).map(|m| (m.anchor.place(&blocks), m.clone())).collect();
            self.threads.placed.insert(e.id.clone(), here);
        }
    }

    /// Threads can be started from this Chat's answers.
    pub(super) fn threads_offered(&self) -> bool {
        self.threads.offered && self.thread.is_none() && !self.update.session.is_empty()
    }

    /// The answer "Show in chat" is yet to scroll to: its row is drawn
    /// wherever it is, to find the block.
    pub(super) fn threads_find(&self) -> Option<&str> {
        self.threads.reveal.as_ref().filter(|r| r.at.is_some() && !r.done.get()).map(|r| r.anchor.entry.as_str())
    }

    /// `hash` with what an answer's chips add to its height (rows.rs).
    pub(super) fn threads_hash(&self, entry: &str, hash: u64) -> u64 {
        let Some(placed) = self.threads.placed.get(entry) else { return hash };
        placed.iter().fold(hash, |h, (at, m)| {
            let h = super::rows::mix(h, at.map_or(0, |n| n as u64 + 1));
            super::rows::mix(super::rows::mix(h, m.state as u64), m.replies as u64)
        })
    }

    /// What agent_card draws around this answer's blocks.
    pub(super) fn block_tools<'a>(&'a self, e: &'a Entry, t: &'a Theme, cx: &Context<Self>) -> Option<BlockTools<'a>> {
        let offered = self.threads_offered() && !e.id.is_empty();
        let placed = self.threads.placed.get(&e.id);
        let reveal = self.threads.reveal.as_ref().filter(|r| r.anchor.entry == e.id);
        (offered || placed.is_some() || reveal.is_some()).then(|| BlockTools {
            entry: &e.id,
            placed,
            reveal,
            offered,
            dragging: self.sel.read(cx).dragging(),
            view: cx.weak_entity(),
            scroll: &self.scroll,
            t,
        })
    }

    /// Block `n`'s button: its thread, or a new one's panel.
    fn reply_in_thread(&mut self, entry: &str, n: usize, cx: &mut Context<Self>) {
        let Some((e, anchor)) = self.anchor_at(entry, n) else { return };
        // The block may also have threads about text selected in it: its own
        // comes first.
        let here = || self.threads.placed.get(entry).into_iter().flatten().filter(|(b, _)| *b == Some(n));
        let there = here().find(|(_, m)| m.anchor.quote == anchor.quote).or_else(|| here().next());
        match there {
            Some((_, m)) => cx.emit(ChatEvent::OpenThread(m.thread.clone())),
            None => self.start_thread(e, anchor, cx),
        }
    }

    /// The button by the text selected in one answer: the thread about just
    /// that text, or a new one's panel.
    fn reply_to_selection(&mut self, cx: &mut Context<Self>) {
        let sel = self.sel.read(cx);
        let Some(p) = sel.picked() else { return };
        self.sel.update(cx, |s, _| s.clear());
        cx.notify();
        let Some((e, anchor)) = self.anchor_at(&p.entry, p.block) else { return };
        let anchor = anchor.selecting(&p.text);
        let mut here = self.threads.placed.get(p.entry.as_ref()).into_iter().flatten();
        match here.find(|(b, m)| *b == Some(p.block) && m.anchor.quote == anchor.quote) {
            Some((_, m)) => cx.emit(ChatEvent::OpenThread(m.thread.clone())),
            None => self.start_thread(e, anchor, cx),
        }
    }

    /// The button of the selection, while some text may be.
    pub(super) fn selection_button(&self, cx: &Context<Self>) -> Option<SelectionButton> {
        let shown = self.threads.offered && self.thread.is_none() && self.sel.read(cx).settled();
        shown.then(|| SelectionButton { sel: self.sel.clone(), list: self.scroll.clone(), view: cx.weak_entity() })
    }

    fn anchor_at(&self, entry: &str, n: usize) -> Option<(&Entry, Anchor)> {
        let e = self.entries.iter().find(|e| e.id == entry)?;
        let blocks = answer_blocks(e);
        let text = blocks.get(n).filter(|b| !b.is_empty())?;
        Some((e, Anchor::new(entry, n, text)))
    }

    fn start_thread(&self, e: &Entry, anchor: Anchor, cx: &mut Context<Self>) {
        let texts: Vec<&str> = e.parts.iter().filter(|p| p.kind == "text").map(|p| p.text.as_str()).collect();
        let answer = texts.iter().enumerate().map(|(i, p)| if i == 0 { corrected::split_corrected(p).1 } else { p }).collect::<Vec<_>>().join("\n\n");
        cx.emit(ChatEvent::NewThread {
            agent: self.agent.clone(),
            session: self.update.session.clone(),
            anchor,
            answer,
        });
    }

    /// "Show in chat": scrolls to the thread's block and lights it.
    pub fn reveal(&mut self, anchor: Anchor, cx: &mut Context<Self>) {
        self.threads.reveal = Some(Reveal { anchor, at: None, done: Rc::default(), pages: 0 });
        self.reveal_step(cx);
    }

    /// Finds the answer to show, reading earlier pages until it is there.
    pub(super) fn reveal_step(&mut self, cx: &mut Context<Self>) {
        let Some(r) = self.threads.reveal.as_mut().filter(|r| r.at.is_none()) else { return };
        if let Some(e) = self.entries.iter().find(|e| e.id == r.anchor.entry) {
            r.at = Some(r.anchor.place(&answer_blocks(e)));
            let done = r.done.clone();
            self.stick = false;
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(LIT).await;
                let _ = this.update(cx, |this, cx| {
                    // Not one asked for since.
                    if this.threads.reveal.as_ref().is_some_and(|r| Rc::ptr_eq(&r.done, &done)) {
                        this.threads.reveal = None;
                        cx.notify();
                    }
                });
            })
            .detach();
            cx.notify();
        } else if !self.cursor.is_empty() && !self.loading_older {
            if self.before.is_empty() || r.pages >= REVEAL_PAGES {
                self.threads.reveal = None;
                self.error = Some("That answer is no longer in this conversation.".into());
                cx.notify();
            } else {
                r.pages += 1;
                self.load_older(cx);
            }
        }
    }

    /// Another conversation is read: nothing to show in it.
    pub(super) fn stop_reveal(&mut self) {
        self.threads.reveal = None;
    }

    /// A page could not be read: "Show in chat" stops looking.
    pub(super) fn reveal_failed(&mut self) {
        if self.threads.reveal.take_if(|r| r.at.is_none()).is_some() {
            self.error = Some("Could not read the earlier messages.".into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mark(state: ThreadState, replies: usize) -> Mark {
        Mark {
            thread: "t".into(),
            anchor: Anchor::default(),
            state,
            replies,
            last_reply_at: 1000,
            created_at: 900,
            unseen: false,
            parent_pane: String::new(),
            running: true,
        }
    }

    #[test]
    fn a_dot_marks_a_whole_new_reply() {
        let new = |state| Mark { unseen: true, ..mark(state, 1) };
        assert!(new(ThreadState::Idle).dot() && new(ThreadState::Ended).dot());
        assert!(!new(ThreadState::Working).dot() && !new(ThreadState::Asking).dot() && !mark(ThreadState::Idle, 1).dot());
    }

    #[test]
    fn the_selections_button_stays_in_the_list() {
        let list = Bounds::new(point(px(100.), px(50.)), size(px(400.), px(300.)));
        let side = size(px(120.), px(28.));
        let at = |x: f32, top: f32| beside_selection((point(px(x), px(top)), px(top + 20.)), side, list, px(4.)).map(|p| (f32::from(p.x), f32::from(p.y)));
        assert_eq!(at(200., 100.), Some((200., 124.)));
        // At the right edge, and at the list's foot: over the line.
        assert_eq!(at(490., 100.), Some((376., 124.)));
        assert_eq!(at(200., 325.), Some((200., 293.)));
        // Scrolled out of the list.
        assert_eq!((at(200., 20.), at(200., 360.)), (None, None));
    }

    #[test]
    fn chips_say_the_state() {
        assert_eq!(chip_text(&mark(ThreadState::Idle, 2), 1180), "2 replies · 3 min ago");
        assert_eq!(chip_text(&mark(ThreadState::Idle, 1), 1000), "1 reply · just now");
        assert_eq!(chip_text(&mark(ThreadState::Idle, 0), 1000), "No reply yet");
        assert_eq!(chip_text(&mark(ThreadState::Ended, 2), 1180), "2 replies · ended");
        assert_eq!(chip_text(&mark(ThreadState::Asking, 2), 1180), "Needs your answer");
    }

    #[test]
    fn blocks_run_over_the_answers_parts_without_the_correction() {
        let part = |kind: &str, text: &str| Part { kind: kind.into(), text: text.into(), ..Default::default() };
        let e = Entry {
            parts: vec![part("text", "**Corrected message:** \"hi\"\n\nOne\n\n- two"), part("tool", "x"), part("text", "three")],
            ..Default::default()
        };
        assert_eq!(answer_blocks(&e), ["One", "- two", "three"]);
    }

    #[test]
    fn reveal_scrolls_within_the_range() {
        // A block 900 px below the top of a 500 px list, scrolled by 100.
        assert_eq!(reveal_offset(1000., 100., 500., -100., 2000.), -900.);
        assert_eq!(reveal_offset(120., 100., 500., 0., 2000.), 0.);
        assert_eq!(reveal_offset(5000., 100., 500., 0., 2000.), -2000.);
    }
}

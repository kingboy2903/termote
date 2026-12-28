//! A multi-line text box that wraps, for the Chat's composer: the editing of
//! text_input.rs (from GPUI's `examples/input.rs`, Apache-2.0, Copyright Zed
//! Industries) over several lines. Ctrl+Enter submits; Enter adds a line, as
//! the PWA's default send key does.

use std::ops::Range;

use crate::actions::sec;
use gpui::{
    App, AvailableSpace, Bounds, ClipboardItem, Context, CursorStyle, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, EventEmitter, FocusHandle, Focusable, GlobalElementId, KeyBinding, LayoutId, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point, ScrollHandle, SharedString, Size, Style, TextAlign,
    TextRun, UTF16Selection, UnderlineStyle, Window, WrappedLine, actions, div, fill, point, prelude::*, px, size,
};
use unicode_segmentation::*;

actions!(
    text_area,
    [
        Backspace,
        Delete,
        Left,
        Right,
        Up,
        Down,
        SelectLeft,
        SelectRight,
        SelectUp,
        SelectDown,
        SelectAll,
        Home,
        End,
        Paste,
        Cut,
        Copy,
        Newline,
        LineBreak,
        Submit,
        Cancel,
        Tab,
    ]
);

pub fn bind_keys(cx: &mut App) {
    let c = Some("TextArea");
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, c),
        KeyBinding::new("delete", Delete, c),
        KeyBinding::new("left", Left, c),
        KeyBinding::new("right", Right, c),
        KeyBinding::new("up", Up, c),
        KeyBinding::new("down", Down, c),
        KeyBinding::new("shift-left", SelectLeft, c),
        KeyBinding::new("shift-right", SelectRight, c),
        KeyBinding::new("shift-up", SelectUp, c),
        KeyBinding::new("shift-down", SelectDown, c),
        KeyBinding::new(sec!("a"), SelectAll, c),
        KeyBinding::new(sec!("v"), Paste, c),
        KeyBinding::new("shift-insert", Paste, c),
        KeyBinding::new(sec!("c"), Copy, c),
        KeyBinding::new(sec!("x"), Cut, c),
        KeyBinding::new("home", Home, c),
        KeyBinding::new("end", End, c),
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-left", Home, c),
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-right", End, c),
        KeyBinding::new("enter", Newline, c),
        KeyBinding::new("shift-enter", LineBreak, c),
        KeyBinding::new("ctrl-enter", Submit, c),
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-enter", Submit, c),
        KeyBinding::new("escape", Cancel, c),
        KeyBinding::new("tab", Tab, c),
    ]);
}

pub enum TextAreaEvent {
    Submit,
    Cancel,
    Changed,
    /// Tab or → pressed while the box is empty (the Chat takes the agent's
    /// suggestion, as Claude Code's terminal input does).
    TabEmpty,
    /// An image pasted (Ctrl+V) into a box that takes images
    /// (set_accepts_images): the owner uploads it and calls insert_image_token.
    PasteImage(gpui::Image),
    /// Up on the first line, Down on the last (set_history_keys): the owner
    /// walks its history.
    HistoryUp,
    HistoryDown,
    /// Up, Down, and Enter or Tab while the owner shows a list over the box
    /// (set_menu_keys): the owner moves in it or picks the row.
    MenuUp,
    MenuDown,
    MenuPick,
}

/// One drawn paragraph (a line between newlines), wrapped, with where it
/// starts in the text and its top.
struct Laid {
    start: usize,
    top: Pixels,
    line: WrappedLine,
}

pub struct TextArea {
    focus_handle: FocusHandle,
    content: String,
    placeholder: SharedString,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    last_layout: Vec<Laid>,
    last_bounds: Option<Bounds<Pixels>>,
    /// The placeholder, wrapped, while the box is empty.
    placeholder_layout: Vec<Laid>,
    line_height: Pixels,
    is_selecting: bool,
    /// Enter submits and a pasted line break becomes a space: for a typed
    /// answer, which the agent takes on one line.
    single_line: bool,
    /// Ctrl+V of an image emits PasteImage instead of pasting text.
    accepts_images: bool,
    /// Enter sends and Shift+Enter adds a line (the Chat's "Enter to send").
    enter_sends: bool,
    /// Up on the first line and Down on the last emit HistoryUp/HistoryDown.
    history_keys: bool,
    /// Up, Down, Enter and Tab go to the owner's list (MenuUp, …).
    menu_keys: bool,
    /// The scroll box around the text, when its owner tracks it with
    /// `track_scroll(&area.scroll_handle())`: after an edit or a caret move,
    /// it scrolls just enough for the caret's line to show.
    scroll: ScrollHandle,
    /// The selection and length the caret was last kept in view for: any
    /// other means an edit or a caret move to follow, while a scroll by the
    /// wheel changes neither and is left alone.
    revealed: Option<(Range<usize>, usize)>,
}

impl EventEmitter<TextAreaEvent> for TextArea {}

impl TextArea {
    pub fn new(cx: &mut Context<Self>, placeholder: impl Into<SharedString>) -> TextArea {
        TextArea {
            focus_handle: cx.focus_handle(),
            content: String::new(),
            placeholder: placeholder.into(),
            selected_range: 0..0,
            selection_reversed: false,
            marked_range: None,
            last_layout: Vec::new(),
            last_bounds: None,
            placeholder_layout: Vec::new(),
            line_height: px(20.),
            is_selecting: false,
            single_line: false,
            accepts_images: false,
            enter_sends: false,
            history_keys: false,
            menu_keys: false,
            scroll: ScrollHandle::new(),
            revealed: None,
        }
    }

    /// The handle the owner's scroll box around this text tracks, so that the
    /// caret stays in view as the text grows past the box's height.
    pub fn scroll_handle(&self) -> ScrollHandle {
        self.scroll.clone()
    }

    /// While on, Up, Down, Enter and Tab emit MenuUp, MenuDown, MenuPick.
    pub fn set_menu_keys(&mut self, on: bool) {
        self.menu_keys = on;
    }

    /// The caret's offset, None while text is selected.
    pub fn caret(&self) -> Option<usize> {
        self.selected_range.is_empty().then(|| self.cursor_offset())
    }

    /// Replaces the text and puts the caret at `caret` (clamped).
    pub fn set_text_caret(&mut self, text: impl Into<String>, caret: usize, cx: &mut Context<Self>) {
        self.content = text.into();
        let mut c = caret.min(self.content.len());
        while !self.content.is_char_boundary(c) {
            c -= 1;
        }
        self.selected_range = c..c;
        self.selection_reversed = false;
        self.marked_range = None;
        cx.emit(TextAreaEvent::Changed);
        cx.notify();
    }

    /// Changes the grey text shown while the box is empty.
    pub fn set_placeholder(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        let text = text.into();
        if text != self.placeholder {
            self.placeholder = text;
            cx.notify();
        }
    }

    pub fn set_enter_sends(&mut self, on: bool) {
        self.enter_sends = on;
    }

    pub fn set_single_line(&mut self, on: bool) {
        self.single_line = on;
    }

    pub fn set_accepts_images(&mut self, on: bool) {
        self.accepts_images = on;
    }

    pub fn set_history_keys(&mut self, on: bool) {
        self.history_keys = on;
    }

    /// Puts image n's "[Image #n]" token where the caret (or selection) is,
    /// apart from the words around it, the caret after it.
    pub fn insert_image_token(&mut self, n: u32, cx: &mut Context<Self>) {
        let r = self.marked_range.clone().unwrap_or(self.selected_range.clone());
        let (text, caret) = crate::image_tokens::insert_image_token(&self.content, r.start, r.end, n);
        self.content = text;
        self.selected_range = caret..caret;
        self.selection_reversed = false;
        self.marked_range = None;
        cx.emit(TextAreaEvent::Changed);
        cx.notify();
    }

    pub fn text(&self) -> String {
        self.content.clone()
    }

    pub fn set_text(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.content = text.into();
        self.selected_range = self.content.len()..self.content.len();
        self.marked_range = None;
        cx.emit(TextAreaEvent::Changed);
        cx.notify();
    }

    fn cursor_offset(&self) -> usize {
        if self.selection_reversed { self.selected_range.start } else { self.selected_range.end }
    }

    fn move_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        self.selected_range = offset..offset;
        self.selection_reversed = false;
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify()
    }

    fn select_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        if self.selection_reversed {
            self.selected_range.start = offset
        } else {
            self.selected_range.end = offset
        };
        if self.selected_range.end < self.selected_range.start {
            self.selection_reversed = !self.selection_reversed;
            self.selected_range = self.selected_range.end..self.selected_range.start;
        }
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify()
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        self.content.grapheme_indices(true).rev().find_map(|(i, _)| (i < offset).then_some(i)).unwrap_or(0)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        self.content.grapheme_indices(true).find_map(|(i, _)| (i > offset).then_some(i)).unwrap_or(self.content.len())
    }

    /// Where an offset is drawn, relative to the text's top left.
    fn position_for(&self, offset: usize) -> Option<Point<Pixels>> {
        let laid = self.last_layout.iter().rev().find(|l| l.start <= offset)?;
        let p = laid.line.position_for_index(offset - laid.start, self.line_height)?;
        Some(point(p.x, p.y + laid.top))
    }

    /// The offset at a point relative to the text's top left.
    fn offset_at(&self, p: Point<Pixels>) -> usize {
        let Some(laid) = self.last_layout.iter().rev().find(|l| l.top <= p.y).or(self.last_layout.first()) else {
            return 0;
        };
        let local = point(p.x.max(px(0.)), (p.y - laid.top).max(px(0.)));
        let i = match laid.line.closest_index_for_position(local, self.line_height) {
            Ok(i) | Err(i) => i,
        };
        (laid.start + i).min(self.content.len())
    }

    fn index_for_mouse_position(&self, position: Point<Pixels>) -> usize {
        let Some(bounds) = self.last_bounds else { return 0 };
        if position.y < bounds.top() {
            return 0;
        }
        if position.y > bounds.bottom() {
            return self.content.len();
        }
        self.offset_at(point(position.x - bounds.left(), position.y - bounds.top()))
    }

    /// The offset one line up or down from the cursor, at the same x.
    fn vertical(&self, down: bool) -> usize {
        let cur = self.cursor_offset();
        let Some(p) = self.position_for(cur) else { return cur };
        let y = if down { p.y + self.line_height * 1.5 } else { p.y - self.line_height * 0.5 };
        if y < px(0.) {
            return 0;
        }
        let bottom = self.last_layout.last().map(|l| l.top + l.line.size(self.line_height).height).unwrap_or(px(0.));
        if y >= bottom {
            return self.content.len();
        }
        self.offset_at(point(p.x, y))
    }

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let prev = self.previous_boundary(self.cursor_offset());
            self.select_to(prev, window, cx)
        }
        self.replace_text_in_range(None, "", window, cx)
    }
    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let next = self.next_boundary(self.cursor_offset());
            self.select_to(next, window, cx)
        }
        self.replace_text_in_range(None, "", window, cx)
    }
    fn left(&mut self, _: &Left, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.previous_boundary(self.cursor_offset()), window, cx);
        } else {
            self.move_to(self.selected_range.start, window, cx)
        }
    }
    fn right(&mut self, _: &Right, window: &mut Window, cx: &mut Context<Self>) {
        // An empty box has nowhere to move: → takes the suggestion instead.
        if self.content.is_empty() && self.marked_range.is_none() {
            cx.emit(TextAreaEvent::TabEmpty);
            return;
        }
        if self.selected_range.is_empty() {
            self.move_to(self.next_boundary(self.selected_range.end), window, cx);
        } else {
            self.move_to(self.selected_range.end, window, cx)
        }
    }
    fn up(&mut self, _: &Up, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu_keys && self.marked_range.is_none() {
            cx.emit(TextAreaEvent::MenuUp);
            return;
        }
        if self.history_keys && self.marked_range.is_none() && !self.content[..self.cursor_offset()].contains('\n') {
            cx.emit(TextAreaEvent::HistoryUp);
            return;
        }
        self.move_to(self.vertical(false), window, cx)
    }
    fn down(&mut self, _: &Down, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu_keys && self.marked_range.is_none() {
            cx.emit(TextAreaEvent::MenuDown);
            return;
        }
        if self.history_keys && self.marked_range.is_none() && !self.content[self.cursor_offset()..].contains('\n') {
            cx.emit(TextAreaEvent::HistoryDown);
            return;
        }
        self.move_to(self.vertical(true), window, cx)
    }
    fn select_left(&mut self, _: &SelectLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.previous_boundary(self.cursor_offset()), window, cx);
    }
    fn select_right(&mut self, _: &SelectRight, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.next_boundary(self.cursor_offset()), window, cx);
    }
    fn select_up(&mut self, _: &SelectUp, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.vertical(false), window, cx);
    }
    fn select_down(&mut self, _: &SelectDown, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.vertical(true), window, cx);
    }
    fn select_all(&mut self, _: &SelectAll, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, window, cx);
        self.select_to(self.content.len(), window, cx)
    }
    /// The start or end of the current paragraph.
    fn home(&mut self, _: &Home, window: &mut Window, cx: &mut Context<Self>) {
        let cur = self.cursor_offset();
        let start = self.content[..cur].rfind('\n').map(|i| i + 1).unwrap_or(0);
        self.move_to(start, window, cx);
    }
    fn end(&mut self, _: &End, window: &mut Window, cx: &mut Context<Self>) {
        let cur = self.cursor_offset();
        let end = self.content[cur..].find('\n').map(|i| cur + i).unwrap_or(self.content.len());
        self.move_to(end, window, cx);
    }
    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        let item = cx.read_from_clipboard();
        // Text wins over an image copied with it (upload-image.ts
        // imageFromClipboard): Office, Teams and some browsers put a picture
        // of the copied text beside it, which would otherwise paste as an
        // image instead of the text.
        let has_text = item.as_ref().and_then(|i| i.text()).is_some_and(|t| !t.trim().is_empty());
        if self.accepts_images && !has_text {
            let image = item.as_ref().and_then(|i| {
                i.entries().iter().find_map(|e| match e {
                    gpui::ClipboardEntry::Image(img) => Some(img.clone()),
                    _ => None,
                })
            });
            if let Some(image) = image {
                cx.emit(TextAreaEvent::PasteImage(image));
                return;
            }
        }
        if let Some(text) = item.and_then(|item| item.text()) {
            let text = text.replace("\r\n", "\n");
            let text = if self.single_line { text.replace(['\n', '\r'], " ") } else { text };
            self.replace_text_in_range(None, &text, window, cx);
        }
    }
    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(self.content[self.selected_range.clone()].to_string()));
        }
    }
    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(self.content[self.selected_range.clone()].to_string()));
            self.replace_text_in_range(None, "", window, cx)
        }
    }
    fn newline(&mut self, _: &Newline, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu_keys && self.marked_range.is_none() {
            cx.emit(TextAreaEvent::MenuPick);
            return;
        }
        if self.single_line || self.enter_sends {
            if self.marked_range.is_none() {
                cx.emit(TextAreaEvent::Submit);
            }
            return;
        }
        // Not while the IME composes: Enter ends the composition.
        if self.marked_range.is_none() {
            self.replace_text_in_range(None, "\n", window, cx)
        }
    }
    /// Shift+Enter: always a new line, except in a one-line box (it sends).
    fn line_break(&mut self, _: &LineBreak, window: &mut Window, cx: &mut Context<Self>) {
        if self.single_line {
            if self.marked_range.is_none() {
                cx.emit(TextAreaEvent::Submit);
            }
        } else if self.marked_range.is_none() {
            self.replace_text_in_range(None, "\n", window, cx)
        }
    }
    fn submit(&mut self, _: &Submit, _: &mut Window, cx: &mut Context<Self>) {
        if self.marked_range.is_none() {
            cx.emit(TextAreaEvent::Submit);
        }
    }
    /// Only an empty box answers Tab; otherwise the key is left alone.
    fn tab(&mut self, _: &Tab, _: &mut Window, cx: &mut Context<Self>) {
        if self.menu_keys && self.marked_range.is_none() {
            cx.emit(TextAreaEvent::MenuPick);
            return;
        }
        if self.content.is_empty() && self.marked_range.is_none() {
            cx.emit(TextAreaEvent::TabEmpty);
        } else {
            cx.propagate();
        }
    }
    fn cancel(&mut self, _: &Cancel, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(TextAreaEvent::Cancel);
    }

    fn on_mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.is_selecting = true;
        let i = self.index_for_mouse_position(event.position);
        if event.modifiers.shift { self.select_to(i, window, cx) } else { self.move_to(i, window, cx) }
    }
    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.is_selecting = false;
    }
    fn on_mouse_move(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_selecting {
            self.select_to(self.index_for_mouse_position(event.position), window, cx);
        }
    }

    fn offset_from_utf16(&self, offset: usize) -> usize {
        let (mut u8o, mut u16o) = (0, 0);
        for ch in self.content.chars() {
            if u16o >= offset {
                break;
            }
            u16o += ch.len_utf16();
            u8o += ch.len_utf8();
        }
        u8o
    }
    fn offset_to_utf16(&self, offset: usize) -> usize {
        let (mut u16o, mut u8o) = (0, 0);
        for ch in self.content.chars() {
            if u8o >= offset {
                break;
            }
            u8o += ch.len_utf8();
            u16o += ch.len_utf16();
        }
        u16o
    }
    fn range_to_utf16(&self, r: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(r.start)..self.offset_to_utf16(r.end)
    }
    fn range_from_utf16(&self, r: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(r.start)..self.offset_from_utf16(r.end)
    }
}

impl EntityInputHandler for TextArea {
    fn text_for_range(&mut self, r: Range<usize>, actual: &mut Option<Range<usize>>, _: &mut Window, _: &mut Context<Self>) -> Option<String> {
        let range = self.range_from_utf16(&r);
        actual.replace(self.range_to_utf16(&range));
        Some(self.content[range].to_string())
    }
    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: self.range_to_utf16(&self.selected_range), reversed: self.selection_reversed })
    }
    fn set_selected_text_range(&mut self, r: Range<usize>, window: &mut Window, cx: &mut Context<Self>) {
        self.selected_range = self.range_from_utf16(&r);
        self.selection_reversed = false;
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }
    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.content.encode_utf16().count())
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked_range.as_ref().map(|r| self.range_to_utf16(r))
    }
    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.marked_range = None;
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }
    fn replace_text_in_range(&mut self, r: Option<Range<usize>>, new_text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let range = r
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());
        self.content = self.content[..range.start].to_owned() + new_text + &self.content[range.end..];
        self.selected_range = range.start + new_text.len()..range.start + new_text.len();
        self.selection_reversed = false;
        self.marked_range = None;
        window.notify_text_input_changed(&self.focus_handle);
        cx.emit(TextAreaEvent::Changed);
        cx.notify();
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        new_text: &str,
        new_selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = r
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());
        self.content = self.content[..range.start].to_owned() + new_text + &self.content[range.end..];
        self.marked_range = (!new_text.is_empty()).then(|| range.start..range.start + new_text.len());
        let start16 = self.offset_to_utf16(range.start);
        let len16 = new_text.encode_utf16().count();
        self.selected_range = new_selected
            .map(|s| self.range_from_utf16(&(start16 + s.start.min(len16)..start16 + s.end.min(len16))))
            .unwrap_or_else(|| range.start + new_text.len()..range.start + new_text.len());
        self.selection_reversed = false;
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }
    fn bounds_for_range(&mut self, r: Range<usize>, bounds: Bounds<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        let range = self.range_from_utf16(&r);
        let a = self.position_for(range.start)?;
        let b = self.position_for(range.end).unwrap_or(a);
        Some(Bounds::from_corners(
            point(bounds.left() + a.x, bounds.top() + a.y),
            point(bounds.left() + b.x.max(a.x + px(1.)), bounds.top() + b.y.max(a.y) + self.line_height),
        ))
    }
    fn character_index_for_point(&mut self, p: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        let b = self.last_bounds?;
        Some(self.offset_to_utf16(self.offset_at(point(p.x - b.left(), p.y - b.top()))))
    }
}

/// Lays the text out at `width`: each paragraph wrapped.
fn lay_out(text: &str, runs_for: impl Fn(usize, usize) -> Vec<TextRun>, font_size: Pixels, line_height: Pixels, width: Pixels, window: &mut Window) -> Vec<Laid> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut top = px(0.);
    for para in text.split('\n') {
        let runs = runs_for(start, para.len());
        let shaped = window
            .text_system()
            .shape_text(SharedString::from(para.to_string()), font_size, &runs, Some(width), None)
            .ok()
            .and_then(|mut v| if v.is_empty() { None } else { Some(v.remove(0)) });
        if let Some(line) = shaped {
            let h = line.size(line_height).height.max(line_height);
            out.push(Laid { start, top, line });
            top += h;
        }
        start += para.len() + 1;
    }
    out
}

/// How far a scroll box should be scrolled (down from its top, 0..=max) for
/// the caret's line, `line_top..line_bottom` in the box's content, to show in
/// its `view_h` high view: unchanged while it shows, else moved the least. On
/// the text's first line the space above the text (`text_top`) shows too, and
/// on its last line, an empty one after a trailing line break included, the
/// space under it (`text_bottom` to the content's end).
fn reveal_scroll(scroll: f32, view_h: f32, max: f32, line_top: f32, line_bottom: f32, text_top: f32, text_bottom: f32) -> f32 {
    let max = max.max(0.);
    let top = if line_top - text_top < 0.5 { 0. } else { line_top };
    let bottom = if text_bottom - line_bottom < 0.5 { view_h + max } else { line_bottom };
    let to = if top < scroll {
        top
    } else if bottom > scroll + view_h {
        // A line taller than the view shows its top.
        (bottom - view_h).min(top)
    } else {
        scroll
    };
    to.clamp(0., max)
}

struct AreaElement {
    area: Entity<TextArea>,
}

impl Element for AreaElement {
    type RequestLayoutState = ();
    /// The selection, the caret and the bounds drawn in (moved by a scroll
    /// that keeps the caret in view this frame).
    type PrepaintState = (Vec<PaintQuad>, Option<PaintQuad>, Bounds<Pixels>);

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&gpui::InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        let area = self.area.read(cx);
        let text = if area.content.is_empty() { area.placeholder.to_string() } else { area.content.clone() };
        let style = window.text_style();
        let font = style.font();
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line_height = window.line_height();
        let mut s = Style::default();
        s.size.width = gpui::relative(1.).into();
        let id = window.request_measured_layout(s, move |known: Size<Option<Pixels>>, avail: Size<AvailableSpace>, window, _| {
            let width = known.width.unwrap_or(match avail.width {
                AvailableSpace::Definite(w) => w,
                _ => px(600.),
            });
            let run = |_: usize, len: usize| {
                vec![TextRun { len, font: font.clone(), color: gpui::black(), background_color: None, underline: None, strikethrough: None }]
            };
            let laid = lay_out(&text, run, font_size, line_height, width, window);
            let h = laid.last().map(|l| l.top + l.line.size(line_height).height.max(line_height)).unwrap_or(line_height);
            size(width, h)
        });
        (id, ())
    }

    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&gpui::InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) -> Self::PrepaintState {
        let theme = cx.global::<crate::theme::Theme>().clone();
        let style = window.text_style();
        let font = style.font();
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line_height = window.line_height();
        let area = self.area.read(cx);
        let empty = area.content.is_empty();
        let text = if empty { area.placeholder.to_string() } else { area.content.clone() };
        let color = if empty { theme.subtle } else { style.color };
        let marked = area.marked_range.clone();
        let runs_for = |start: usize, len: usize| -> Vec<TextRun> {
            let base = TextRun { len, font: font.clone(), color, background_color: None, underline: None, strikethrough: None };
            let Some(m) = marked.as_ref().filter(|m| m.start < start + len && m.end > start) else { return vec![base] };
            let a = m.start.max(start) - start;
            let b = m.end.min(start + len) - start;
            [
                TextRun { len: a, ..base.clone() },
                TextRun { len: b - a, underline: Some(UnderlineStyle { color: Some(color), thickness: px(1.), wavy: false }), ..base.clone() },
                TextRun { len: len - b, ..base },
            ]
            .into_iter()
            .filter(|r| r.len > 0)
            .collect()
        };
        let laid = lay_out(&text, runs_for, font_size, line_height, bounds.size.width, window);
        let sel = area.selected_range.clone();
        let cursor = area.cursor_offset();
        let len = area.content.len();
        let follow = area.revealed.as_ref() != Some(&(sel.clone(), len));
        let mut bounds = bounds;
        self.area.update(cx, |a, _| {
            if empty {
                a.last_layout = Vec::new();
                a.placeholder_layout = laid;
            } else {
                a.last_layout = laid;
                a.placeholder_layout = Vec::new();
            }
            a.line_height = line_height;
            if follow {
                a.revealed = Some((sel.clone(), len));
                // The scroll box laid its child out with its offset already:
                // the new one moves this frame's drawing, and the box takes it
                // from the next frame on.
                let p = if empty { Some(point(px(0.), px(0.))) } else { a.position_for(cursor) };
                let view = a.scroll.bounds();
                if let Some(p) = p.filter(|_| view.size.height > px(0.)) {
                    let offset = a.scroll.offset();
                    let content_top = view.top() + offset.y;
                    let max = a.scroll.max_offset().y;
                    let line_top = bounds.top() + p.y - content_top;
                    let to = reveal_scroll(
                        f32::from(-offset.y),
                        f32::from(view.size.height),
                        f32::from(max),
                        f32::from(line_top),
                        f32::from(line_top + line_height),
                        f32::from(bounds.top() - content_top),
                        f32::from(bounds.bottom() - content_top),
                    );
                    if (to + f32::from(offset.y)).abs() > 0.01 {
                        let y = px(-to);
                        a.scroll.set_offset(point(offset.x, y));
                        bounds.origin.y += y - offset.y;
                    }
                }
            }
            a.last_bounds = Some(bounds);
        });
        let area = self.area.read(cx);
        let mut quads = Vec::new();
        if !sel.is_empty() {
            if let (Some(a), Some(b)) = (area.position_for(sel.start), area.position_for(sel.end)) {
                let o = bounds.origin;
                if a.y == b.y {
                    quads.push(fill(Bounds::from_corners(o + a, o + point(b.x, b.y + line_height)), theme.selection));
                } else {
                    let w = bounds.size.width;
                    quads.push(fill(Bounds::from_corners(o + a, o + point(w, a.y + line_height)), theme.selection));
                    if b.y > a.y + line_height {
                        quads.push(fill(Bounds::from_corners(o + point(px(0.), a.y + line_height), o + point(w, b.y)), theme.selection));
                    }
                    quads.push(fill(Bounds::from_corners(o + point(px(0.), b.y), o + point(b.x, b.y + line_height)), theme.selection));
                }
            }
        }
        let caret = if sel.is_empty() {
            let p = if empty { point(px(0.), px(0.)) } else { area.position_for(cursor).unwrap_or(point(px(0.), px(0.))) };
            Some(fill(Bounds::new(bounds.origin + p, size(px(2.), line_height)), theme.accent))
        } else {
            None
        };
        (quads, caret, bounds)
    }

    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&gpui::InspectorElementId>, _: Bounds<Pixels>, _: &mut (), state: &mut Self::PrepaintState, window: &mut Window, cx: &mut App) {
        let bounds = state.2;
        let focus = self.area.read(cx).focus_handle.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.area.clone()), cx);
        for q in state.0.drain(..) {
            window.paint_quad(q);
        }
        let line_height = window.line_height();
        let area = self.area.read(cx);
        if area.content.is_empty() {
            // The placeholder, wrapped as prepaint laid it out.
            let laid = self.area.update(cx, |a, _| std::mem::take(&mut a.placeholder_layout));
            for l in &laid {
                let _ = l.line.paint(bounds.origin + point(px(0.), l.top), line_height, TextAlign::Left, Some(bounds), window, cx);
            }
            self.area.update(cx, |a, _| a.placeholder_layout = laid);
        } else {
            // Taken out while it paints (painting needs the App), then put back.
            let laid = self.area.update(cx, |a, _| std::mem::take(&mut a.last_layout));
            for l in &laid {
                let _ = l.line.paint(bounds.origin + point(px(0.), l.top), line_height, TextAlign::Left, Some(bounds), window, cx);
            }
            self.area.update(cx, |a, _| a.last_layout = laid);
        }
        if focus.is_focused(window) {
            if let Some(c) = state.1.take() {
                window.paint_quad(c);
            }
        }
    }
}

impl Render for TextArea {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .key_context("TextArea")
            .track_focus(&self.focus_handle)
            .cursor(CursorStyle::IBeam)
            .w_full()
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_up))
            .on_action(cx.listener(Self::select_down))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::newline))
            .on_action(cx.listener(Self::line_break))
            .on_action(cx.listener(Self::submit))
            .on_action(cx.listener(Self::cancel))
            .on_action(cx.listener(Self::tab))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .child(AreaElement { area: cx.entity() })
    }
}

impl Focusable for TextArea {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

#[cfg(test)]
mod reveal_tests {
    use super::reveal_scroll;

    // A 100px high view over 300px of content: 12px above the text, lines of
    // 20px from 12 to 292, 8px under it.
    const VIEW: f32 = 100.;
    const MAX: f32 = 200.;
    const TOP: f32 = 12.;
    const BOTTOM: f32 = 292.;

    fn at(scroll: f32, line: f32) -> f32 {
        let top = TOP + line * 20.;
        reveal_scroll(scroll, VIEW, MAX, top, top + 20., TOP, BOTTOM)
    }

    #[test]
    fn a_caret_in_view_keeps_the_scroll() {
        assert_eq!(at(0., 2.), 0.);
        assert_eq!(at(50., 3.), 50.);
        // Its line just fits at the bottom.
        assert_eq!(at(0., 3.), 0.);
    }

    #[test]
    fn a_caret_under_the_view_scrolls_down_the_least() {
        // Line 5 spans 112..132: the view ends at 132.
        assert_eq!(at(0., 5.), 32.);
        assert_eq!(at(10., 6.), 52.);
    }

    #[test]
    fn a_caret_above_the_view_scrolls_up_to_its_line() {
        assert_eq!(at(150., 4.), 92.);
        assert_eq!(at(150., 2.), 52.);
    }

    #[test]
    fn the_first_line_shows_the_space_above_the_text() {
        assert_eq!(at(150., 0.), 0.);
        assert_eq!(at(5., 0.), 0.);
    }

    #[test]
    fn the_last_line_after_a_trailing_line_break_shows_the_bottom() {
        // Line 13 (272..292) is the empty line after the last break.
        assert_eq!(at(0., 13.), MAX);
        assert_eq!(at(100., 13.), MAX);
    }

    #[test]
    fn a_box_that_does_not_scroll_stays_put() {
        assert_eq!(reveal_scroll(0., 100., 0., 12., 32., 12., 32.), 0.);
        assert_eq!(reveal_scroll(0., 100., -3., 40., 60., 12., 80.), 0.);
    }

    #[test]
    fn a_line_taller_than_the_view_shows_its_top() {
        assert_eq!(reveal_scroll(0., 30., 200., 100., 140., 12., 200.), 100.);
    }
}

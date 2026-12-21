//! The terminal of one stream: alacritty_terminal's grid fed with the
//! stream's bytes, what to draw of it, and the bytes a key sends. No UI here.

mod choices;
pub use choices::{Choices, screen_choices};
mod confirm;
pub use confirm::{Confirm, confirm_screen};
mod screen_view;
pub use screen_view::{Hint, LIVE_MAX, LineKind, RowTarget, ScreenCheck, ScreenView, Step, ViewLine, command_echoes, command_output, footer_hints, live_fingerprint, live_lines, panel_footer, screen_view, view_step};
use alacritty_terminal::event::{Event, EventListener};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Config, Term, TermMode};
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor, Processor, Rgb};
use std::sync::{Arc, Mutex};

/// A colour as 0xRRGGBB.
pub type Rgb24 = u32;

/// The colours the terminal draws with.
#[derive(Clone, Debug, PartialEq)]
pub struct Palette {
    pub fg: Rgb24,
    pub bg: Rgb24,
    pub cursor: Rgb24,
    pub ansi: [Rgb24; 16],
}

impl Palette {
    /// Colour n of the 256-colour palette.
    pub fn indexed(&self, n: u8) -> Rgb24 {
        match n {
            0..=15 => self.ansi[n as usize],
            16..=231 => {
                let n = n - 16;
                let step = |v: u8| if v == 0 { 0 } else { 55 + v as u32 * 40 };
                (step(n / 36) << 16) | (step((n / 6) % 6) << 8) | step(n % 6)
            }
            _ => {
                let v = 8 + (n - 232) as u32 * 10;
                (v << 16) | (v << 8) | v
            }
        }
    }
}

fn rgb24(c: Rgb) -> Rgb24 {
    ((c.r as u32) << 16) | ((c.g as u32) << 8) | c.b as u32
}

/// c at about two thirds of its brightness.
fn dim(c: Rgb24) -> Rgb24 {
    let f = |v: u32| v * 2 / 3;
    (f(c >> 16 & 0xff) << 16) | (f(c >> 8 & 0xff) << 8) | f(c & 0xff)
}

/// What the terminal asks of the app: bytes to write back (answers to
/// queries), the title.
#[derive(Clone, Default)]
pub struct Listener {
    inner: Arc<Mutex<Pending>>,
}

#[derive(Default)]
struct Pending {
    writes: Vec<u8>,
    title: Option<String>,
    bell: bool,
}

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        let mut p = self.inner.lock().unwrap();
        match event {
            Event::PtyWrite(s) => p.writes.extend_from_slice(s.as_bytes()),
            Event::Title(t) => p.title = Some(t),
            Event::ResetTitle => p.title = Some(String::new()),
            Event::Bell => p.bell = true,
            _ => {}
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Size {
    cols: usize,
    rows: usize,
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.rows
    }
    fn screen_lines(&self) -> usize {
        self.rows
    }
    fn columns(&self) -> usize {
        self.cols
    }
}

/// One cell as drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CellView {
    pub c: char,
    pub fg: Rgb24,
    /// None: the terminal's background.
    pub bg: Option<Rgb24>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    /// The cell holds the first half of a double-width character.
    pub wide: bool,
    /// The cell is the second half of one: draw nothing.
    pub spacer: bool,
    pub selected: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CursorView {
    Block,
    Underline,
    Beam,
    Hollow,
}

/// What to draw: rows of cells and the cursor.
#[derive(Clone, Debug)]
pub struct Frame {
    pub cols: usize,
    pub rows: Vec<Vec<CellView>>,
    /// (column, row, shape), None when hidden or scrolled away.
    pub cursor: Option<(usize, usize, CursorView)>,
    pub scrolled: bool,
}

pub struct Terminal {
    term: Term<Listener>,
    parser: Processor,
    listener: Listener,
    size: Size,
    /// Counts what changes the screen: output, a resize, scrolling.
    changes: u64,
}

/// Where every terminal's changes are counted from: a number is never two
/// screens, of one terminal or of two.
static CHANGES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn next_change() -> u64 {
    CHANGES.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

impl Terminal {
    pub fn new(cols: u16, rows: u16) -> Terminal {
        let size = Size { cols: cols.max(1) as usize, rows: rows.max(1) as usize };
        let listener = Listener::default();
        let config = Config { scrolling_history: 5000, ..Config::default() };
        Terminal { term: Term::new(config, &size, listener.clone()), parser: Processor::new(), listener, size, changes: next_change() }
    }

    pub fn cols(&self) -> u16 {
        self.size.cols as u16
    }

    pub fn rows(&self) -> u16 {
        self.size.rows as u16
    }

    /// Feeds the stream's output.
    pub fn feed(&mut self, bytes: &[u8]) {
        self.parser.advance(&mut self.term, bytes);
        self.changes = next_change();
    }

    /// A number that changes whenever what the screen shows may have: what
    /// was read of it at the same number is still what it shows.
    pub fn changes(&self) -> u64 {
        self.changes
    }

    /// The bytes the terminal answers with (device status, colours), to
    /// send back on the stream.
    pub fn take_writes(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.listener.inner.lock().unwrap().writes)
    }

    /// A new title, when the program set one.
    pub fn take_title(&mut self) -> Option<String> {
        self.listener.inner.lock().unwrap().title.take()
    }

    pub fn take_bell(&mut self) -> bool {
        std::mem::take(&mut self.listener.inner.lock().unwrap().bell)
    }

    pub fn resize(&mut self, cols: u16, rows: u16) -> bool {
        let size = Size { cols: cols.max(1) as usize, rows: rows.max(1) as usize };
        if size.cols == self.size.cols && size.rows == self.size.rows {
            return false;
        }
        self.size = size;
        self.term.resize(size);
        self.changes = next_change();
        true
    }

    pub fn mode(&self) -> TermMode {
        *self.term.mode()
    }

    pub fn app_cursor(&self) -> bool {
        self.term.mode().contains(TermMode::APP_CURSOR)
    }

    pub fn bracketed_paste(&self) -> bool {
        self.term.mode().contains(TermMode::BRACKETED_PASTE)
    }

    /// Whether the program wants mouse events.
    pub fn mouse_mode(&self) -> bool {
        self.term.mode().intersects(TermMode::MOUSE_MODE)
    }

    pub fn sgr_mouse(&self) -> bool {
        self.term.mode().contains(TermMode::SGR_MOUSE)
    }

    pub fn alt_screen(&self) -> bool {
        self.term.mode().contains(TermMode::ALT_SCREEN)
    }

    pub fn set_focused(&mut self, on: bool) {
        self.term.is_focused = on;
    }

    /// Scrolls the local history by lines (positive: back).
    pub fn scroll(&mut self, lines: i32) {
        self.term.scroll_display(Scroll::Delta(lines));
        self.changes = next_change();
    }

    pub fn scroll_to_bottom(&mut self) {
        self.term.scroll_display(Scroll::Bottom);
        self.changes = next_change();
    }

    fn point(&self, col: usize, row: usize) -> Point {
        let offset = self.term.grid().display_offset() as i32;
        Point::new(Line(row as i32 - offset), Column(col.min(self.size.cols - 1)))
    }

    /// Starts a selection at a cell; words with 2 clicks, lines with 3.
    pub fn select_start(&mut self, col: usize, row: usize, right_half: bool, clicks: usize) {
        let ty = match clicks {
            2 => SelectionType::Semantic,
            3.. => SelectionType::Lines,
            _ => SelectionType::Simple,
        };
        let side = if right_half { Side::Right } else { Side::Left };
        self.term.selection = Some(Selection::new(ty, self.point(col, row), side));
    }

    pub fn select_update(&mut self, col: usize, row: usize, right_half: bool) {
        let point = self.point(col, row);
        let side = if right_half { Side::Right } else { Side::Left };
        if let Some(sel) = self.term.selection.as_mut() {
            sel.update(point, side);
        }
    }

    pub fn select_clear(&mut self) {
        self.term.selection = None;
    }

    pub fn select_all(&mut self) {
        let last = Point::new(Line(self.size.rows as i32 - 1), Column(self.size.cols - 1));
        let first = Point::new(Line(-(self.term.grid().history_size() as i32)), Column(0));
        let mut sel = Selection::new(SelectionType::Simple, first, Side::Left);
        sel.update(last, Side::Right);
        self.term.selection = Some(sel);
    }

    pub fn selected_text(&self) -> Option<String> {
        self.term.selection_to_string().filter(|s| !s.is_empty())
    }

    pub fn has_selection(&self) -> bool {
        self.term.selection.as_ref().is_some_and(|s| !s.is_empty())
    }

    /// The visible screen as text (for copying all, or tests).
    pub fn screen_text(&self) -> String {
        let frame = self.frame(&Palette { fg: 0, bg: 0, cursor: 0, ansi: [0; 16] });
        frame
            .rows
            .iter()
            .map(|r| r.iter().filter(|c| !c.spacer).map(|c| c.c).collect::<String>().trim_end().to_string())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// What to draw now.
    pub fn frame(&self, palette: &Palette) -> Frame {
        let content = self.term.renderable_content();
        let colors = content.colors;
        let offset = content.display_offset as i32;
        let resolve = |c: Color, bold: bool| -> Rgb24 {
            match c {
                Color::Spec(rgb) => rgb24(rgb),
                Color::Indexed(n) => {
                    let n = if bold && n < 8 { n + 8 } else { n };
                    colors[n as usize].map(rgb24).unwrap_or_else(|| palette.indexed(n))
                }
                Color::Named(named) => {
                    let i = named as usize;
                    let i = if bold && i < 8 { i + 8 } else { i };
                    if let Some(c) = colors[i] {
                        return rgb24(c);
                    }
                    match named {
                        NamedColor::Foreground | NamedColor::BrightForeground => palette.fg,
                        NamedColor::Background => palette.bg,
                        NamedColor::Cursor => palette.cursor,
                        NamedColor::DimForeground => dim(palette.fg),
                        NamedColor::DimBlack
                        | NamedColor::DimRed
                        | NamedColor::DimGreen
                        | NamedColor::DimYellow
                        | NamedColor::DimBlue
                        | NamedColor::DimMagenta
                        | NamedColor::DimCyan
                        | NamedColor::DimWhite => dim(palette.ansi[(named as usize - NamedColor::DimBlack as usize) & 7]),
                        _ => palette.ansi[i & 15],
                    }
                }
            }
        };
        let blank = CellView {
            c: ' ',
            fg: palette.fg,
            bg: None,
            bold: false,
            italic: false,
            underline: false,
            strike: false,
            wide: false,
            spacer: false,
            selected: false,
        };
        let mut rows = vec![vec![blank; self.size.cols]; self.size.rows];
        for item in content.display_iter {
            let row = item.point.line.0 + offset;
            let col = item.point.column.0;
            if row < 0 || row as usize >= self.size.rows || col >= self.size.cols {
                continue;
            }
            let cell = item.cell;
            let f = cell.flags;
            let bold = f.contains(Flags::BOLD);
            let mut fg = resolve(cell.fg, bold);
            let bg_color = resolve(cell.bg, false);
            let mut bg = if matches!(cell.bg, Color::Named(NamedColor::Background)) && colors[NamedColor::Background as usize].is_none() {
                None
            } else {
                Some(bg_color)
            };
            if f.contains(Flags::DIM) {
                fg = dim(fg);
            }
            if f.contains(Flags::INVERSE) {
                let b = bg.unwrap_or(palette.bg);
                bg = Some(fg);
                fg = b;
            }
            if f.contains(Flags::HIDDEN) {
                fg = bg.unwrap_or(palette.bg);
            }
            let selected = content.selection.is_some_and(|s| s.contains(item.point));
            rows[row as usize][col] = CellView {
                c: if cell.c == '\0' || cell.c == '\t' { ' ' } else { cell.c },
                fg,
                bg,
                bold,
                italic: f.contains(Flags::ITALIC),
                underline: f.intersects(Flags::ALL_UNDERLINES),
                strike: f.contains(Flags::STRIKEOUT),
                wide: f.contains(Flags::WIDE_CHAR),
                spacer: f.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER),
                selected,
            };
        }
        let cursor = if content.mode.contains(TermMode::SHOW_CURSOR) && content.cursor.shape != CursorShape::Hidden {
            let row = content.cursor.point.line.0 + offset;
            let shape = match content.cursor.shape {
                CursorShape::Underline => CursorView::Underline,
                CursorShape::Beam => CursorView::Beam,
                CursorShape::HollowBlock => CursorView::Hollow,
                _ => CursorView::Block,
            };
            (row >= 0 && (row as usize) < self.size.rows).then(|| (content.cursor.point.column.0, row as usize, shape))
        } else {
            None
        };
        Frame { cols: self.size.cols, rows, cursor, scrolled: offset > 0 }
    }
}

/// The keys the app hands the terminal, as GPUI names them.
#[derive(Clone, Debug, Default)]
pub struct Key<'a> {
    /// "enter", "up", "f5", "a", ... (lower case).
    pub key: &'a str,
    /// The character the key types with the layout and shift, if any.
    pub key_char: Option<&'a str>,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

/// The bytes a key sends, or None when it types text (which comes through
/// the text input, so an IME works).
pub fn key_bytes(k: &Key<'_>, app_cursor: bool) -> Option<Vec<u8>> {
    let m = 1 + k.shift as u8 + 2 * k.alt as u8 + 4 * k.ctrl as u8;
    let csi_mod = |final_: &str, n: &str| -> Vec<u8> {
        if m == 1 {
            format!("\x1b[{n}{final_}").into_bytes()
        } else {
            format!("\x1b[{};{m}{final_}", if n.is_empty() { "1" } else { n }).into_bytes()
        }
    };
    let esc = |mut b: Vec<u8>| -> Vec<u8> {
        if k.alt {
            b.insert(0, 0x1b);
        }
        b
    };
    let cursor = |c: char| -> Vec<u8> {
        if m == 1 {
            if app_cursor { format!("\x1bO{c}") } else { format!("\x1b[{c}") }.into_bytes()
        } else {
            format!("\x1b[1;{m}{c}").into_bytes()
        }
    };
    let tilde = |n: u8| -> Vec<u8> {
        if m == 1 { format!("\x1b[{n}~").into_bytes() } else { format!("\x1b[{n};{m}~").into_bytes() }
    };
    Some(match k.key {
        "enter" => esc(vec![b'\r']),
        "tab" if k.shift => b"\x1b[Z".to_vec(),
        "tab" => esc(vec![b'\t']),
        "backspace" if k.ctrl => esc(vec![0x08]),
        "backspace" => esc(vec![0x7f]),
        "escape" => esc(vec![0x1b]),
        "space" if k.ctrl => esc(vec![0]),
        "space" if k.alt => b"\x1b ".to_vec(),
        "space" => return None,
        "up" => cursor('A'),
        "down" => cursor('B'),
        "right" => cursor('C'),
        "left" => cursor('D'),
        "home" => cursor('H'),
        "end" => cursor('F'),
        "insert" => tilde(2),
        "delete" => tilde(3),
        "pageup" => tilde(5),
        "pagedown" => tilde(6),
        "f1" | "f2" | "f3" | "f4" => {
            let c = (b'P' + (k.key.as_bytes()[1] - b'1')) as char;
            if m == 1 { format!("\x1bO{c}").into_bytes() } else { csi_mod(&c.to_string(), "1") }
        }
        "f5" => tilde(15),
        "f6" => tilde(17),
        "f7" => tilde(18),
        "f8" => tilde(19),
        "f9" => tilde(20),
        "f10" => tilde(21),
        "f11" => tilde(23),
        "f12" => tilde(24),
        key if k.ctrl => {
            let mut chars = key.chars();
            let (Some(c), None) = (chars.next(), chars.next()) else { return None };
            // Ctrl+Alt is AltGr on many layouts: let it type its character.
            if k.alt && k.key_char.is_some_and(|t| t != key) {
                return None;
            }
            let b = match c {
                'a'..='z' => c as u8 - b'a' + 1,
                '@' | '2' => 0,
                '[' | '3' => 0x1b,
                '\\' | '4' => 0x1c,
                ']' | '5' => 0x1d,
                '^' | '6' => 0x1e,
                '_' | '-' | '/' | '7' => 0x1f,
                '8' | '?' => 0x7f,
                _ => return None,
            };
            esc(vec![b])
        }
        _ if k.alt => {
            let text = k.key_char.unwrap_or(k.key);
            if text.chars().count() != 1 {
                return None;
            }
            esc(text.as_bytes().to_vec())
        }
        _ => return None,
    })
}

/// A mouse report for button (0 left, 1 middle, 2 right, 64/65 wheel up and
/// down, +32 for motion) at a cell, 1-based. None when the legacy encoding
/// cannot carry the position.
pub fn mouse_report(sgr: bool, button: u8, col: usize, row: usize, pressed: bool) -> Option<Vec<u8>> {
    let (x, y) = (col + 1, row + 1);
    if sgr {
        return Some(format!("\x1b[<{button};{x};{y}{}", if pressed { 'M' } else { 'm' }).into_bytes());
    }
    if x > 223 || y > 223 {
        return None;
    }
    let b = if pressed { button } else { 3 };
    Some(vec![0x1b, b'[', b'M', 32 + b, 32 + x as u8, 32 + y as u8])
}

/// What a paste sends: bracketed when the program asked for it, with line
/// breaks as CR, and never the bracket's own end inside.
pub fn paste_bytes(text: &str, bracketed: bool) -> Vec<u8> {
    let text = text.replace("\r\n", "\r").replace('\n', "\r");
    if bracketed {
        let text = text.replace("\x1b[201~", "");
        format!("\x1b[200~{text}\x1b[201~").into_bytes()
    } else {
        text.into_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn k(key: &str) -> Key<'_> {
        Key { key, ..Default::default() }
    }

    #[test]
    fn changes_count_what_the_screen_shows() {
        let mut a = Terminal::new(20, 4);
        let b = Terminal::new(20, 4);
        // Two terminals never share a number.
        assert_ne!(a.changes(), b.changes());
        let first = a.changes();
        a.feed(b"hi");
        let fed = a.changes();
        assert_ne!(fed, first);
        // Nothing new: the same number, what was read of it still holds.
        assert_eq!(a.changes(), fed);
        assert!(a.resize(30, 4));
        assert_ne!(a.changes(), fed);
        let sized = a.changes();
        assert!(!a.resize(30, 4));
        assert_eq!(a.changes(), sized);
        a.scroll(1);
        assert_ne!(a.changes(), sized);
    }

    #[test]
    fn named_keys() {
        assert_eq!(key_bytes(&k("enter"), false).unwrap(), b"\r");
        assert_eq!(key_bytes(&k("up"), false).unwrap(), b"\x1b[A");
        assert_eq!(key_bytes(&k("up"), true).unwrap(), b"\x1bOA");
        assert_eq!(key_bytes(&Key { ctrl: true, ..k("right") }, false).unwrap(), b"\x1b[1;5C");
        assert_eq!(key_bytes(&k("f1"), false).unwrap(), b"\x1bOP");
        assert_eq!(key_bytes(&k("f5"), false).unwrap(), b"\x1b[15~");
        assert_eq!(key_bytes(&Key { shift: true, ..k("delete") }, false).unwrap(), b"\x1b[3;2~");
        assert_eq!(key_bytes(&Key { shift: true, ..k("tab") }, false).unwrap(), b"\x1b[Z");
        assert_eq!(key_bytes(&k("backspace"), false).unwrap(), [0x7f]);
    }

    #[test]
    fn ctrl_and_alt() {
        assert_eq!(key_bytes(&Key { ctrl: true, ..k("c") }, false).unwrap(), [3]);
        assert_eq!(key_bytes(&Key { ctrl: true, ..k("[") }, false).unwrap(), [0x1b]);
        assert_eq!(key_bytes(&Key { alt: true, key_char: Some("x"), ..k("x") }, false).unwrap(), b"\x1bx");
        assert_eq!(key_bytes(&Key { ctrl: true, alt: true, ..k("c") }, false).unwrap(), [0x1b, 3]);
        // AltGr+q typing @ on a German layout.
        assert_eq!(key_bytes(&Key { ctrl: true, alt: true, key_char: Some("@"), ..k("q") }, false), None);
        assert_eq!(key_bytes(&Key { ctrl: true, alt: true, key_char: Some("€"), ..k("e") }, false), None);
        assert_eq!(key_bytes(&Key { ctrl: true, alt: true, key_char: Some("{"), ..k("7") }, false), None);
        // Plain text goes through the text input.
        assert_eq!(key_bytes(&Key { key_char: Some("a"), ..k("a") }, false), None);
        assert_eq!(key_bytes(&k("space"), false), None);
    }

    #[test]
    fn feeds_and_draws() {
        let mut t = Terminal::new(20, 4);
        t.feed(b"hello \x1b[31mred\x1b[0m\r\nxin ch\xc3\xa0o");
        let text = t.screen_text();
        assert!(text.starts_with("hello red\nxin chào"), "{text:?}");
        let pal = Palette { fg: 0xffffff, bg: 0, cursor: 0xffffff, ansi: [0x111111; 16] };
        let f = t.frame(&pal);
        assert_eq!(f.rows[0][6].fg, 0x111111);
        assert_eq!(f.rows[0][0].fg, 0xffffff);
        assert_eq!(f.cursor.map(|c| (c.0, c.1)), Some((8, 1)));
    }

    #[test]
    fn answers_queries() {
        let mut t = Terminal::new(10, 3);
        t.feed(b"\x1b[6n");
        assert_eq!(t.take_writes(), b"\x1b[1;1R");
    }

    #[test]
    fn selects_text() {
        let mut t = Terminal::new(20, 2);
        t.feed(b"copy me please");
        t.select_start(0, 0, false, 1);
        t.select_update(6, 0, true);
        assert_eq!(t.selected_text().as_deref(), Some("copy me"));
    }

    #[test]
    fn wide_chars() {
        let mut t = Terminal::new(10, 2);
        t.feed("日本".as_bytes());
        let f = t.frame(&Palette { fg: 1, bg: 0, cursor: 1, ansi: [0; 16] });
        assert!(f.rows[0][0].wide && f.rows[0][1].spacer && f.rows[0][2].c == '本');
    }

    #[test]
    fn paste_and_mouse() {
        assert_eq!(paste_bytes("a\nb", true), b"\x1b[200~a\rb\x1b[201~");
        assert_eq!(paste_bytes("x\x1b[201~y", true), b"\x1b[200~xy\x1b[201~");
        assert_eq!(mouse_report(true, 64, 4, 2, true).unwrap(), b"\x1b[<64;5;3M");
        assert_eq!(mouse_report(false, 0, 0, 0, true).unwrap(), [0x1b, b'[', b'M', 32, 33, 33]);
    }

    #[test]
    fn palette_cube() {
        let p = Palette { fg: 0, bg: 0, cursor: 0, ansi: [0; 16] };
        assert_eq!(p.indexed(196), 0xff0000);
        assert_eq!(p.indexed(232), 0x080808);
    }
}

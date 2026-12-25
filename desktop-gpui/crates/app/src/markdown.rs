//! An agent's markdown as GPUI elements, as the PWA's Chat draws it
//! (pwa/src/components/chat-message.tsx, chat-cards.css): GFM paragraphs,
//! headings, lists, quotes, fenced code, tables, inline code, links. The
//! text is the agent's: no HTML runs (it shows as text), no image loads (an
//! image is a "[image: host]" link), and only http(s) links open on a click;
//! a link to a file path opens on Ctrl+Click, read only (chat_view/doc.rs). Every
//! block of text is selectable (selectable_text.rs).

use crate::links::{find_urls, is_link};
use crate::selectable_text::{ChatSelection, SelectableText};
use crate::theme::{RADIUS_CONTROL, Theme};
use crate::ui::u;
use gpui::{
    AnyElement, Entity, FontStyle, FontWeight, HighlightStyle, SharedString, StrikethroughStyle, UnderlineStyle, div,
    prelude::*, px,
};
use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use std::ops::Range;

/// What the text drawn from one markdown string looks like.
pub struct Style {
    pub theme: Theme,
    /// The monospace font of code.
    pub mono: SharedString,
    /// The body's size in px at 100% zoom.
    pub size: f32,
    /// The Chat's selection, which the blocks join.
    pub sel: Entity<ChatSelection>,
}

#[derive(Default)]
struct Inline {
    text: String,
    highlights: Vec<(Range<usize>, HighlightStyle)>,
    code: Vec<Range<usize>>,
    links: Vec<(Range<usize>, String)>,
    /// The thin spaces padding inline code: not copied.
    pads: Vec<usize>,
    bold: u32,
    italic: u32,
    strike: u32,
    link: Option<(usize, String)>,
}

enum Container {
    Root,
    Quote,
    List(Option<u64>),
    /// An item's marker, and how many of its children come before its first
    /// nested block with a number of its own (a list, code, a table).
    Item(String, Option<usize>),
    Table(Vec<(Option<usize>, Vec<AnyElement>)>),
    Row(Vec<AnyElement>),
    Cell,
}

/// Draws something around each numbered block.
pub struct Blocks<'a> {
    /// The number of the next block: blocks are numbered over the whole
    /// answer, which may hold several texts.
    pub next: usize,
    pub wrap: &'a dyn Fn(usize, AnyElement) -> AnyElement,
    /// The answer, when a selection in it is to name its blocks.
    pub entry: Option<SharedString>,
}

/// Which parts of a text are its blocks, numbered from `next` in the order
/// they are drawn: a heading, a paragraph, a list item (its own text; a
/// nested item is another block), a table row, code and a quote (whole).
/// render and block_texts both number with it, so a number names the same
/// block in both.
#[derive(Default)]
struct Numbers {
    next: usize,
    quotes: usize,
    items: usize,
}

impl Numbers {
    fn start(&mut self, tag: &Tag) -> Option<usize> {
        let quoted = self.quotes > 0;
        let block = match tag {
            Tag::BlockQuote(_) => {
                self.quotes += 1;
                self.items == 0
            }
            Tag::Item => {
                self.items += 1;
                true
            }
            Tag::Heading { .. } | Tag::Paragraph => self.items == 0,
            Tag::CodeBlock(_) | Tag::TableHead | Tag::TableRow => true,
            _ => false,
        };
        if quoted || !block {
            return None;
        }
        self.next += 1;
        Some(self.next - 1)
    }

    fn end(&mut self, tag: &TagEnd) {
        match tag {
            TagEnd::BlockQuote(_) => self.quotes = self.quotes.saturating_sub(1),
            TagEnd::Item => self.items = self.items.saturating_sub(1),
            _ => {}
        }
    }
}

fn options() -> Options {
    Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS
}

/// The plain text of each of the text's blocks, by number: what a thread
/// quotes, and what its anchor is checked against.
pub fn block_texts(text: &str) -> Vec<String> {
    let mut numbers = Numbers::default();
    let mut out: Vec<String> = Vec::new();
    // For each open tag, the block its text goes to.
    let mut open: Vec<Option<usize>> = Vec::new();
    let mut lists: Vec<Option<u64>> = Vec::new();
    for ev in Parser::new_ext(text, options()) {
        let at = open.last().copied().flatten();
        // How the block ends so far: None while empty.
        let end = at.and_then(|i| out.get(i)).and_then(|b| b.chars().last());
        let mut add = |s: &str| {
            if let Some(b) = at.and_then(|i| out.get_mut(i)) {
                b.push_str(s);
            }
        };
        match ev {
            Event::Start(tag) => {
                let n = numbers.start(&tag);
                match &tag {
                    Tag::List(start) => lists.push(*start),
                    Tag::TableCell if end.is_some() => add(" | "),
                    // A second paragraph (or an item of a quoted list) of
                    // the same block.
                    Tag::Paragraph | Tag::Item | Tag::Heading { .. } | Tag::CodeBlock(_)
                        if n.is_none() && end.is_some_and(|c| c != ' ') =>
                    {
                        add("\n")
                    }
                    _ => {}
                }
                if n.is_some() {
                    out.push(match (&tag, lists.last_mut()) {
                        (Tag::Item, Some(Some(i))) => {
                            *i += 1;
                            format!("{}. ", *i - 1)
                        }
                        (Tag::Item, _) => "- ".into(),
                        _ => String::new(),
                    });
                }
                open.push(n.or(at));
            }
            Event::End(tag) => {
                numbers.end(&tag);
                open.pop();
                if matches!(tag, TagEnd::List(_)) {
                    lists.pop();
                }
            }
            Event::Text(s) | Event::Code(s) | Event::Html(s) | Event::InlineHtml(s) => add(&s),
            Event::SoftBreak => add(" "),
            Event::HardBreak => add("\n"),
            _ => {}
        }
    }
    out.iter_mut().for_each(|b| *b = b.trim().to_string());
    out
}

/// A container being built, its children so far and its block number.
type Open = (Container, Vec<AnyElement>, Option<usize>);

struct Builder<'a> {
    style: &'a Style,
    id: String,
    n: usize,
    inline: Inline,
    stack: Vec<Open>,
    heading: Option<HeadingLevel>,
    code: Option<(String, String)>,
    /// The number of the paragraph, heading or code being read.
    block: Option<usize>,
    wrap: Option<&'a dyn Fn(usize, AnyElement) -> AnyElement>,
    entry: Option<SharedString>,
}

/// The style of a link's text.
pub fn link_style(t: &Theme) -> HighlightStyle {
    HighlightStyle {
        color: Some(t.accent),
        underline: Some(UnderlineStyle { thickness: px(1.), color: Some(t.accent), wavy: false }),
        ..Default::default()
    }
}

/// The bare http(s) links of a block's text (links.rs) as links, except in
/// inline code or inside a markdown link. Nothing allocated for a text
/// without "://".
fn bare_links(
    text: &str,
    code: &[(Range<usize>, SharedString)],
    links: &mut Vec<(Range<usize>, String)>,
    highlights: &mut Vec<(Range<usize>, HighlightStyle)>,
    t: &Theme,
) {
    let found = find_urls(text);
    if found.is_empty() {
        return;
    }
    let overlaps = |a: &Range<usize>, b: &Range<usize>| a.start < b.end && b.start < a.end;
    let mut added = false;
    for r in found {
        if code.iter().any(|(c, _)| overlaps(c, &r)) || links.iter().any(|(l, _)| overlaps(l, &r)) {
            continue;
        }
        highlights.push((r.clone(), link_style(t)));
        links.push((r.clone(), text[r].to_string()));
        added = true;
    }
    if added {
        links.sort_by_key(|(r, _)| r.start);
    }
}

fn host(url: &str) -> String {
    url.split("://").nth(1).unwrap_or(url).split(['/', '?', '#']).next().unwrap_or("").to_string()
}

impl Builder<'_> {
    fn push_text(&mut self, s: &str) {
        let t = &self.style.theme;
        let start = self.inline.text.len();
        self.inline.text.push_str(s);
        let end = self.inline.text.len();
        let mut h = HighlightStyle::default();
        let mut any = false;
        if self.inline.bold > 0 {
            h.font_weight = Some(FontWeight::SEMIBOLD);
            any = true;
        }
        if self.inline.italic > 0 {
            h.font_style = Some(FontStyle::Italic);
            any = true;
        }
        if self.inline.strike > 0 {
            h.strikethrough = Some(StrikethroughStyle { thickness: px(1.), color: None });
            any = true;
        }
        if self.inline.link.is_some() {
            let l = link_style(t);
            (h.color, h.underline) = (l.color, l.underline);
            any = true;
        }
        if any && end > start {
            self.inline.highlights.push((start..end, h));
        }
    }

    fn push_code(&mut self, s: &str) {
        let t = &self.style.theme;
        // Thin spaces stand for the PWA's padding around inline code.
        self.inline.pads.push(self.inline.text.len());
        self.inline.text.push('\u{2009}');
        let start = self.inline.text.len();
        self.inline.text.push_str(s);
        let end = self.inline.text.len();
        self.inline.pads.push(end);
        self.inline.text.push('\u{2009}');
        if end > start {
            let h = HighlightStyle { background_color: Some(t.text.opacity(0.08)), color: Some(t.text), ..Default::default() };
            self.inline.highlights.push((start..end, h));
            self.inline.code.push(start..end);
        }
    }

    /// The inline text so far as one block element, if there is any.
    fn flush(&mut self) -> Option<AnyElement> {
        let inline = std::mem::take(&mut self.inline);
        let text = inline.text.trim_end_matches(['\n', ' ']).to_string();
        if text.trim().is_empty() {
            return None;
        }
        let len = text.len();
        let mut highlights: Vec<_> = inline.highlights.into_iter().filter(|(r, _)| r.end <= len).collect();
        let code: Vec<_> = inline.code.into_iter().filter(|r| r.end <= len).map(|r| (r, self.style.mono.clone())).collect();
        let mut links: Vec<_> = inline.links.into_iter().filter(|(r, u)| r.end <= len && is_link(u)).collect();
        bare_links(&text, &code, &mut links, &mut highlights, &self.style.theme);
        let pads: Vec<_> = inline.pads.into_iter().filter(|p| *p < len).collect();
        Some(
            SelectableText::new(self.next_key(), text, &self.style.sel)
                .part_of(self.part())
                .highlights(highlights)
                .fonts(code)
                .links(links)
                .skip(pads)
                .into_any_element(),
        )
    }

    /// The answer and the block that the text being read belongs to: its own,
    /// else the one around it, as block_texts adds it.
    fn part(&self) -> Option<(SharedString, usize)> {
        let block = self.block.or_else(|| self.stack.iter().rev().find_map(|(.., n)| *n))?;
        Some((self.entry.clone()?, block))
    }

    /// A key for the next block: the same for the same text from frame to frame.
    fn next_key(&mut self) -> SharedString {
        self.n += 1;
        SharedString::from(format!("{}-{}", self.id, self.n))
    }

    fn add(&mut self, el: AnyElement) {
        if let Some((_, children, _)) = self.stack.last_mut() {
            children.push(el);
        }
    }

    /// `el` as block `n` of the answer, when the caller draws around blocks.
    fn wrapped(&self, n: Option<usize>, el: AnyElement) -> AnyElement {
        match (n, self.wrap) {
            (Some(n), Some(wrap)) => wrap(n, el),
            _ => el,
        }
    }

    fn flush_into_block(&mut self) {
        let el = self.flush();
        let n = self.block.take();
        if let Some(el) = el {
            let el = self.wrapped(n, el);
            self.add(el);
        }
    }

    /// A block with a number of its own starts: what the item holding it
    /// has so far is the item's own part.
    fn nested_block(&mut self) {
        if let Some((Container::Item(_, own), children, _)) = self.stack.last_mut() {
            own.get_or_insert(children.len());
        }
    }

    fn end_container(&mut self) {
        self.flush_into_block();
        let t = self.style.theme.clone();
        let Some((kind, mut children, n)) = self.stack.pop() else { return };
        let el: Option<AnyElement> = match kind {
            Container::Root => None,
            Container::Quote => {
                let quote = div()
                    .flex()
                    .flex_col()
                    .gap(u(8.))
                    .pl(u(12.))
                    .border_l_4()
                    .border_color(t.border_strong)
                    .text_color(t.muted)
                    .children(children)
                    .into_any_element();
                Some(self.wrapped(n, quote))
            }
            Container::List(_) => Some(div().flex().flex_col().gap(u(4.)).children(children).into_any_element()),
            Container::Item(marker, own) => {
                // The item is its own text; what is nested in it follows.
                let own = own.unwrap_or(children.len());
                if n.is_some() && self.wrap.is_some() && own > 0 {
                    let rest = children.split_off(own);
                    let lead = div().flex().flex_col().gap(u(4.)).children(children).into_any_element();
                    children = vec![self.wrapped(n, lead)];
                    children.extend(rest);
                }
                Some(
                    div()
                        .flex()
                        .gap(u(6.))
                        .child(div().flex_none().min_w(u(14.)).text_color(t.muted).child(marker))
                        .child(div().flex_1().min_w_0().flex().flex_col().gap(u(4.)).children(children))
                        .into_any_element(),
                )
            }
            Container::Cell => {
                // A cell is put in its row by the row.
                let cell = div().flex_1().min_w_0().px(u(10.)).py(u(6.)).children(children).into_any_element();
                if let Some((Container::Row(cells), ..)) = self.stack.last_mut() {
                    cells.push(cell);
                }
                None
            }
            Container::Row(cells) => {
                if let Some((Container::Table(rows), ..)) = self.stack.last_mut() {
                    rows.push((n, cells));
                }
                None
            }
            Container::Table(rows) => Some(
                div()
                    .flex()
                    .flex_col()
                    .rounded(u(RADIUS_CONTROL))
                    .border_1()
                    .border_color(t.border)
                    .bg(t.code_bg)
                    .overflow_hidden()
                    .text_size(u(self.style.size - 2.))
                    .children(rows.into_iter().enumerate().map(|(i, (n, cells))| {
                        let row = div().flex().children(cells).into_any_element();
                        div()
                            .when(i > 0, |d| d.border_t_1().border_color(t.border))
                            .when(i == 0, |d| d.bg(t.text.opacity(0.05)).font_weight(FontWeight::SEMIBOLD))
                            .child(self.wrapped(n, row))
                    }))
                    .into_any_element(),
            ),
        };
        if let Some(el) = el {
            self.add(el);
        }
    }

    fn code_block(&mut self, lang: String, code: String) {
        let t = self.style.theme.clone();
        let code = code.trim_end_matches('\n').to_string();
        let el = div()
            .flex()
            .flex_col()
            .rounded(u(RADIUS_CONTROL))
            .border_1()
            .border_color(t.border)
            .bg(t.code_bg)
            .overflow_hidden()
            .when(!lang.is_empty(), |d| {
                d.child(
                    div()
                        .px(u(12.))
                        .py(u(4.))
                        .bg(t.code_head_bg)
                        .border_b_1()
                        .border_color(t.border)
                        .text_size(u(11.))
                        .text_color(t.muted)
                        .child(lang),
                )
            })
            .child(
                div()
                    .p(u(12.))
                    .font_family(self.style.mono.clone())
                    .text_size(u(12.))
                    .line_height(relative_lh(1.6))
                    .text_color(t.text)
                    .child(SelectableText::new(self.next_key(), code, &self.style.sel).part_of(self.part())),
            );
        let n = self.block.take();
        let el = self.wrapped(n, el.into_any_element());
        self.add(el);
    }
}

fn relative_lh(x: f32) -> gpui::DefiniteLength {
    gpui::relative(x)
}

/// The markdown `text` as block elements; `id` keeps link ids apart.
/// `blocks`: what to draw around each block, numbered on from its `next`.
pub fn render(text: &str, style: &Style, id: &str, mut blocks: Option<&mut Blocks>) -> Vec<AnyElement> {
    let mut numbers = Numbers { next: blocks.as_ref().map_or(0, |b| b.next), ..Default::default() };
    let mut b = Builder {
        style,
        id: id.to_string(),
        n: 0,
        inline: Inline::default(),
        stack: vec![(Container::Root, Vec::new(), None)],
        heading: None,
        code: None,
        block: None,
        wrap: blocks.as_ref().map(|b| b.wrap),
        entry: blocks.as_ref().and_then(|b| b.entry.clone()),
    };
    let t = style.theme.clone();
    for ev in Parser::new_ext(text, options()) {
        // The block this tag starts, if any.
        let n = match &ev {
            Event::Start(tag) => numbers.start(tag),
            Event::End(tag) => {
                numbers.end(tag);
                None
            }
            _ => None,
        };
        if let Some((_, code)) = b.code.as_mut() {
            match ev {
                Event::Text(s) => {
                    code.push_str(&s);
                    continue;
                }
                Event::End(TagEnd::CodeBlock) => {
                    let (lang, code) = b.code.take().unwrap_or_default();
                    b.code_block(lang, code);
                    continue;
                }
                _ => continue,
            }
        }
        match ev {
            Event::Start(tag) => match tag {
                Tag::Paragraph => {
                    b.flush_into_block();
                    b.block = n;
                }
                Tag::Heading { level, .. } => {
                    b.flush_into_block();
                    b.block = n;
                    b.heading = Some(level);
                }
                Tag::BlockQuote(_) => {
                    b.flush_into_block();
                    b.stack.push((Container::Quote, Vec::new(), n));
                }
                Tag::CodeBlock(kind) => {
                    b.flush_into_block();
                    b.nested_block();
                    b.block = n;
                    let lang = match kind {
                        CodeBlockKind::Fenced(l) => l.split_whitespace().next().unwrap_or("").to_string(),
                        CodeBlockKind::Indented => String::new(),
                    };
                    b.code = Some((lang, String::new()));
                }
                Tag::List(start) => {
                    b.flush_into_block();
                    b.nested_block();
                    b.stack.push((Container::List(start), Vec::new(), None));
                }
                Tag::Item => {
                    b.flush_into_block();
                    let marker = match b.stack.last_mut() {
                        Some((Container::List(Some(i)), ..)) => {
                            let m = format!("{i}.");
                            *i += 1;
                            m
                        }
                        _ => "•".to_string(),
                    };
                    b.stack.push((Container::Item(marker, None), Vec::new(), n));
                }
                Tag::Table(_) => {
                    b.flush_into_block();
                    b.nested_block();
                    b.stack.push((Container::Table(Vec::new()), Vec::new(), None));
                }
                Tag::TableHead | Tag::TableRow => b.stack.push((Container::Row(Vec::new()), Vec::new(), n)),
                Tag::TableCell => b.stack.push((Container::Cell, Vec::new(), None)),
                Tag::Emphasis => b.inline.italic += 1,
                Tag::Strong => b.inline.bold += 1,
                Tag::Strikethrough => b.inline.strike += 1,
                Tag::Link { dest_url, .. } => b.inline.link = Some((b.inline.text.len(), dest_url.to_string())),
                Tag::Image { dest_url, .. } => {
                    let label = format!("[image: {}]", host(&dest_url));
                    b.inline.link = Some((b.inline.text.len(), dest_url.to_string()));
                    b.push_text(&label);
                    if let Some((start, url)) = b.inline.link.take() {
                        let end = b.inline.text.len();
                        b.inline.links.push((start..end, url));
                    }
                    // Its alt text follows as text events: dropped.
                    b.inline.italic += 1000;
                }
                _ => {}
            },
            Event::End(end) => match end {
                TagEnd::Paragraph => b.flush_into_block(),
                TagEnd::Heading(_) => {
                    let level = b.heading.take();
                    let el = b.flush();
                    let n = b.block.take();
                    if let Some(el) = el {
                        let em = match level {
                            Some(HeadingLevel::H1) => 1.3,
                            Some(HeadingLevel::H2) => 1.18,
                            _ => 1.06,
                        };
                        let el = div()
                            .text_size(u(style.size * em))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text)
                            .child(el)
                            .into_any_element();
                        let el = b.wrapped(n, el);
                        b.add(el);
                    }
                }
                TagEnd::BlockQuote(_) | TagEnd::List(_) | TagEnd::Item | TagEnd::Table | TagEnd::TableHead | TagEnd::TableRow
                | TagEnd::TableCell => b.end_container(),
                TagEnd::Emphasis => b.inline.italic = b.inline.italic.saturating_sub(1),
                TagEnd::Strong => b.inline.bold = b.inline.bold.saturating_sub(1),
                TagEnd::Strikethrough => b.inline.strike = b.inline.strike.saturating_sub(1),
                TagEnd::Link => {
                    if let Some((start, url)) = b.inline.link.take() {
                        let end = b.inline.text.len();
                        if end > start && is_link(&url) {
                            b.inline.links.push((start..end, url));
                        }
                    }
                }
                TagEnd::Image => b.inline.italic = b.inline.italic.saturating_sub(1000),
                _ => {}
            },
            Event::Text(s) => {
                if b.inline.italic < 1000 {
                    b.push_text(&s)
                }
            }
            Event::Code(s) => b.push_code(&s),
            Event::Html(s) | Event::InlineHtml(s) => b.push_text(&s),
            Event::SoftBreak => b.push_text(" "),
            Event::HardBreak => b.push_text("\n"),
            Event::Rule => {
                b.flush_into_block();
                b.add(div().h(px(1.)).bg(t.border).into_any_element());
            }
            Event::TaskListMarker(done) => b.push_text(if done { "☑ " } else { "☐ " }),
            _ => {}
        }
    }
    while b.stack.len() > 1 {
        b.end_container();
    }
    b.flush_into_block();
    if let Some(blocks) = blocks.as_mut() {
        blocks.next = numbers.next;
    }
    b.stack.pop().map(|(_, c, _)| c).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bare_links_skip_code_and_markdown_links() {
        let t = Theme::new(true, "#3b82f6");
        let text = "see https://a.com/x, \u{2009}https://code.io\u{2009} [https://b.io](https://b.io) và http://c.vn.";
        let code_at = text.find("https://code.io").unwrap();
        let code = vec![(code_at..code_at + "https://code.io".len(), SharedString::from("Mono"))];
        let b_at = text.find("[https://b.io]").unwrap() + 1;
        let mut links = vec![(b_at..b_at + "https://b.io".len(), "https://b.io".to_string())];
        let mut highlights = Vec::new();
        bare_links(text, &code, &mut links, &mut highlights, &t);
        let urls: Vec<&str> = links.iter().map(|(_, u)| u.as_str()).collect();
        assert_eq!(urls, ["https://a.com/x", "https://b.io", "http://c.vn"]);
        assert!(links.iter().all(|(r, u)| &text[r.clone()] == u));
        assert_eq!(highlights.len(), 2);
        // No "://": nothing found, nothing added.
        let (mut l, mut h) = (Vec::new(), Vec::new());
        bare_links("plain text", &[], &mut l, &mut h, &t);
        assert!(l.is_empty() && h.is_empty() && l.capacity() == 0);
    }

    #[test]
    fn blocks_are_numbered_in_drawing_order() {
        let md = "# Title\n\nFirst *para*\nwraps.\n\n2. pressed_at `NULL`?\n   - nested\n\n     more\n3. next\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n```rs\nlet x;\n```\n\n> quoted\n>\n> - twice\n\nend";
        assert_eq!(
            block_texts(md),
            ["Title", "First para wraps.", "2. pressed_at NULL?", "- nested\nmore", "3. next", "a | b", "1 | 2", "let x;", "quoted\ntwice", "end"]
        );
        // A quote inside an item belongs to the item; code there is its own.
        assert_eq!(block_texts("- one\n\n  > q\n\n  ```\n  c\n  ```\n"), ["- one\nq", "c"]);
        assert!(block_texts("").is_empty());
    }
}

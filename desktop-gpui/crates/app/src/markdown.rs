//! An agent's markdown as GPUI elements, as the PWA's Chat draws it
//! (pwa/src/components/chat-message.tsx, chat-cards.css): GFM paragraphs,
//! headings, lists, quotes, fenced code, tables, inline code, links. The
//! text is the agent's: no HTML runs (it shows as text), no image loads (an
//! image is a "[image: host]" link), and only http(s) links open. Every
//! block of text is selectable (selectable_text.rs).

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
    Item(String),
    Table(Vec<Vec<AnyElement>>, bool),
    Row(Vec<AnyElement>),
    Cell,
}

struct Builder<'a> {
    style: &'a Style,
    id: String,
    n: usize,
    inline: Inline,
    stack: Vec<(Container, Vec<AnyElement>)>,
    heading: Option<HeadingLevel>,
    code: Option<(String, String)>,
}

/// Whether a link may open: http(s) only.
fn safe_url(url: &str) -> bool {
    let l = url.to_ascii_lowercase();
    l.starts_with("https://") || l.starts_with("http://")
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
            h.color = Some(t.accent);
            h.underline = Some(UnderlineStyle { thickness: px(1.), color: Some(t.accent), wavy: false });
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
        let highlights: Vec<_> = inline.highlights.into_iter().filter(|(r, _)| r.end <= len).collect();
        let code: Vec<_> = inline.code.into_iter().filter(|r| r.end <= len).map(|r| (r, self.style.mono.clone())).collect();
        let links: Vec<_> = inline.links.into_iter().filter(|(r, u)| r.end <= len && safe_url(u)).collect();
        let pads: Vec<_> = inline.pads.into_iter().filter(|p| *p < len).collect();
        Some(
            SelectableText::new(self.next_key(), text, &self.style.sel)
                .highlights(highlights)
                .fonts(code)
                .links(links)
                .skip(pads)
                .into_any_element(),
        )
    }

    /// A key for the next block: the same for the same text from frame to frame.
    fn next_key(&mut self) -> SharedString {
        self.n += 1;
        SharedString::from(format!("{}-{}", self.id, self.n))
    }

    fn add(&mut self, el: AnyElement) {
        if let Some((_, children)) = self.stack.last_mut() {
            children.push(el);
        }
    }

    fn flush_into_block(&mut self) {
        if let Some(el) = self.flush() {
            self.add(el);
        }
    }

    fn end_container(&mut self) {
        self.flush_into_block();
        let t = self.style.theme.clone();
        let Some((kind, children)) = self.stack.pop() else { return };
        let el: Option<AnyElement> = match kind {
            Container::Root => None,
            Container::Quote => Some(
                div()
                    .flex()
                    .flex_col()
                    .gap(u(8.))
                    .pl(u(12.))
                    .border_l_4()
                    .border_color(t.border_strong)
                    .text_color(t.muted)
                    .children(children)
                    .into_any_element(),
            ),
            Container::List(_) => Some(div().flex().flex_col().gap(u(4.)).children(children).into_any_element()),
            Container::Item(marker) => Some(
                div()
                    .flex()
                    .gap(u(6.))
                    .child(div().flex_none().min_w(u(14.)).text_color(t.muted).child(marker))
                    .child(div().flex_1().min_w_0().flex().flex_col().gap(u(4.)).children(children))
                    .into_any_element(),
            ),
            Container::Cell => {
                // A cell is put in its row by the row.
                let cell = div().flex_1().min_w_0().px(u(10.)).py(u(6.)).children(children).into_any_element();
                if let Some((Container::Row(cells), _)) = self.stack.last_mut() {
                    cells.push(cell);
                }
                None
            }
            Container::Row(cells) => {
                let n = self.stack.len();
                if let Some((Container::Table(rows, _), _)) = self.stack.get_mut(n - 1) {
                    rows.push(cells);
                }
                let _ = children;
                None
            }
            Container::Table(rows, _) => Some(
                div()
                    .flex()
                    .flex_col()
                    .rounded(u(RADIUS_CONTROL))
                    .border_1()
                    .border_color(t.border)
                    .bg(t.bg)
                    .overflow_hidden()
                    .text_size(u(self.style.size - 2.))
                    .children(rows.into_iter().enumerate().map(|(i, cells)| {
                        div()
                            .flex()
                            .when(i > 0, |d| d.border_t_1().border_color(t.border))
                            .when(i == 0, |d| d.bg(t.text.opacity(0.05)).font_weight(FontWeight::SEMIBOLD))
                            .children(cells)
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
            .bg(t.bg)
            .overflow_hidden()
            .when(!lang.is_empty(), |d| {
                d.child(
                    div()
                        .px(u(12.))
                        .py(u(4.))
                        .bg(t.surface)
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
                    .child(SelectableText::new(self.next_key(), code, &self.style.sel)),
            );
        self.add(el.into_any_element());
    }
}

fn relative_lh(x: f32) -> gpui::DefiniteLength {
    gpui::relative(x)
}

/// The markdown `text` as block elements; `id` keeps link ids apart.
pub fn render(text: &str, style: &Style, id: &str) -> Vec<AnyElement> {
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    opts.insert(Options::ENABLE_TASKLISTS);
    let mut b = Builder {
        style,
        id: id.to_string(),
        n: 0,
        inline: Inline::default(),
        stack: vec![(Container::Root, Vec::new())],
        heading: None,
        code: None,
    };
    let t = style.theme.clone();
    for ev in Parser::new_ext(text, opts) {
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
                Tag::Paragraph => b.flush_into_block(),
                Tag::Heading { level, .. } => {
                    b.flush_into_block();
                    b.heading = Some(level);
                }
                Tag::BlockQuote(_) => {
                    b.flush_into_block();
                    b.stack.push((Container::Quote, Vec::new()));
                }
                Tag::CodeBlock(kind) => {
                    b.flush_into_block();
                    let lang = match kind {
                        CodeBlockKind::Fenced(l) => l.split_whitespace().next().unwrap_or("").to_string(),
                        CodeBlockKind::Indented => String::new(),
                    };
                    b.code = Some((lang, String::new()));
                }
                Tag::List(start) => {
                    b.flush_into_block();
                    b.stack.push((Container::List(start), Vec::new()));
                }
                Tag::Item => {
                    b.flush_into_block();
                    let marker = match b.stack.last_mut() {
                        Some((Container::List(Some(n)), _)) => {
                            let m = format!("{n}.");
                            *n += 1;
                            m
                        }
                        _ => "•".to_string(),
                    };
                    b.stack.push((Container::Item(marker), Vec::new()));
                }
                Tag::Table(_) => {
                    b.flush_into_block();
                    b.stack.push((Container::Table(Vec::new(), true), Vec::new()));
                }
                Tag::TableHead | Tag::TableRow => b.stack.push((Container::Row(Vec::new()), Vec::new())),
                Tag::TableCell => b.stack.push((Container::Cell, Vec::new())),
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
                    if let Some(el) = b.flush() {
                        let em = match level {
                            Some(HeadingLevel::H1) => 1.3,
                            Some(HeadingLevel::H2) => 1.18,
                            _ => 1.06,
                        };
                        b.add(
                            div()
                                .text_size(u(style.size * em))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.text)
                                .child(el)
                                .into_any_element(),
                        );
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
                        if end > start && safe_url(&url) {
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
    b.stack.pop().map(|(_, c)| c).unwrap_or_default()
}

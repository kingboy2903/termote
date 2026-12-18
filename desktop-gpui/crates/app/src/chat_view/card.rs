//! The frame a question card is drawn in (prompt-card.tsx's BOX and
//! PromptBody): at most 70% of the window's height, its header and actions
//! pinned while its middle scrolls, with a scroll bar, and a long body in a
//! box of its own that "Show all" opens. Nothing in the middle shrinks
//! below its content, so a question's text is never squeezed to a sliver.

use super::*;
use super::prompt::visible_lines;
use super::scroll::thumb;
use gpui::{Pixels, point};

/// The body box's height while shut (the PWA's max-h-40).
const BODY_SHUT: f32 = 160.;

/// The columns a body with a table drawn in lines needs: wrapped, its cells
/// would not line up. None for any other.
fn table_columns(body: &str) -> Option<usize> {
    let wide = |c: char| if ('\u{1100}'..='\u{ffdc}').contains(&c) && !('\u{2000}'..='\u{2e7f}').contains(&c) { 2 } else { 1 };
    body.contains('│').then(|| body.lines().map(|l| l.chars().map(wide).sum()).max().unwrap_or(0))
}

/// Whether a body is likely taller than its shut box, so "Show all" is
/// offered: more lines than fit, counting a long line as the lines it wraps
/// to at about `per_line` characters.
pub(super) fn body_is_long(body: &str, per_line: usize) -> bool {
    let per_line = per_line.max(1);
    let lines: usize = body.lines().map(|l| l.chars().count().div_ceil(per_line).max(1)).sum();
    lines > 9
}

impl ChatView {
    /// A card's frame: `head` pinned on top, `middle` scrolling below it
    /// with a scroll bar, `actions` pinned at the bottom.
    pub(super) fn card_frame(&self, id: &'static str, max_h: Pixels, head: Vec<AnyElement>, middle: Vec<AnyElement>, actions: AnyElement, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let scroll = self.ask.card_scroll.clone();
        let vp = f32::from(scroll.bounds().size.height);
        let max = f32::from(scroll.max_offset().y);
        let off = f32::from(scroll.offset().y);
        let bar = thumb(vp, max, off).map(|(h, top)| {
            div().absolute().top(px(top)).right(u(-8.)).h(px(h)).w(u(5.)).rounded_full().bg(t.border_strong)
        });
        div()
            .id(id)
            .mx(u(16.))
            .my(u(8.))
            .p(u(12.))
            .flex()
            .flex_col()
            .gap(u(10.))
            .max_h(max_h)
            .rounded(u(10.))
            .border_1()
            .border_color(t.accent.opacity(0.6))
            .bg(t.raised)
            .children(head.into_iter().map(|e| div().flex_none().child(e)))
            .child(
                div()
                    .relative()
                    .min_h_0()
                    .flex_shrink(1.)
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .id(SharedString::from(format!("{id}-middle")))
                            .min_h_0()
                            .flex_shrink(1.)
                            .overflow_y_scroll()
                            .track_scroll(&scroll)
                            .on_scroll(cx.listener(|_, _, _, cx| cx.notify()))
                            .flex()
                            .flex_col()
                            .gap(u(10.))
                            .pr(u(6.))
                            .children(middle.into_iter().map(|e| div().flex_none().child(e))),
                    )
                    .children(bar),
            )
            .child(div().flex_none().child(actions))
            .into_any_element()
    }

    /// A dialog's body (a command, a question's text): its line breaks kept,
    /// long lines wrapped, in a box that scrolls while shut and "Show all"
    /// opens.
    pub(super) fn body_box(&self, key: String, body: &str, mono: bool, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let open = self.ask.body_open;
        let columns = if mono { table_columns(body) } else { None };
        let long = body_is_long(body, if mono { 90 } else { 110 });
        div()
            .flex()
            .flex_col()
            .gap(u(4.))
            .child(
                div()
                    .id(SharedString::from(format!("{key}-box")))
                    .when(long && !open, |d| d.max_h(u(BODY_SHUT)).overflow_y_scroll())
                    .when(columns.is_some(), |d| d.overflow_x_scroll())
                    .px(u(10.))
                    .py(u(8.))
                    .rounded(u(RADIUS_CONTROL))
                    .border_1()
                    .border_color(t.border)
                    .bg(t.code_bg)
                    .when(mono, |d| d.font_family(self.mono.clone()).text_size(u(12.)))
                    .when(!mono, |d| d.text_size(u(13.)))
                    .text_color(t.text)
                    .child(div().when_some(columns, |d, n| d.min_w(u((n + 1) as f32 * 7.4))).child(self.text(key.clone(), visible_lines(body)))),
            )
            .when(long, |d| {
                d.child(div().flex().child(button(SharedString::from(format!("{key}-all")), if open { "Show less" } else { "Show all" }, Kind::Ghost, cx).on_click(cx.listener(|this, _, _, cx| {
                    this.ask.body_open = !this.ask.body_open;
                    this.ask.card_scroll.set_offset(point(px(0.), px(0.)));
                    cx.notify();
                }))))
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drawn_table_keeps_its_width() {
        assert_eq!(table_columns("a long line of plain text"), None);
        assert_eq!(table_columns("┌──┐\n│ab│\n│表│"), Some(4));
    }

    #[test]
    fn long_bodies_get_show_all() {
        assert!(!body_is_long("one line", 90));
        assert!(!body_is_long(&"line\n".repeat(9), 90));
        assert!(body_is_long(&"line\n".repeat(10), 90));
        // One paragraph that wraps to many lines.
        assert!(body_is_long(&"word ".repeat(400), 90));
        assert!(!body_is_long(&"x".repeat(300), 90));
    }
}

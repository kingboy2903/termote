//! The "Corrected message" line some users ask their agent to start every
//! answer with (a CLAUDE.md rule): split off the answer's first paragraph so
//! the Chat shows it as a small muted note above the answer, not as part of it.

use super::*;

/// What the agent's first paragraph starts with.
const PREFIX: &str = "**Corrected message:**";

/// The corrected message the agent wrote.
#[derive(Debug, PartialEq)]
pub(super) enum Corrected<'a> {
    /// "(no changes)": the message was already correct.
    NoChanges,
    /// The corrected text, without the quotes around it.
    Text(&'a str),
}

/// Splits a leading `**Corrected message:** …` paragraph off an answer's
/// text: the correction and the rest. Text that does not start with it comes
/// back whole. It only compares a prefix and returns slices, so it is cheap
/// enough to run while the card is drawn.
pub(super) fn split_corrected(text: &str) -> (Option<Corrected<'_>>, &str) {
    let start = text.trim_start();
    let Some(after) = start.strip_prefix(PREFIX) else {
        return (None, text);
    };
    let (para, rest) = match [after.find("\n\n"), after.find("\r\n\r\n")].into_iter().flatten().min() {
        Some(n) => (&after[..n], after[n..].trim_start()),
        None => (after, ""),
    };
    let para = para.trim();
    let corrected = if para.eq_ignore_ascii_case("(no changes)") {
        Corrected::NoChanges
    } else {
        Corrected::Text(unquote(para))
    };
    (Some(corrected), rest)
}

/// The text inside a pair of straight or curly double quotes.
fn unquote(s: &str) -> &str {
    for (open, close) in [('"', '"'), ('\u{201c}', '\u{201d}')] {
        if let Some(inner) = s.strip_prefix(open).and_then(|r| r.strip_suffix(close)) {
            return inner;
        }
    }
    s
}

impl ChatView {
    /// The note above an answer: "Corrected message", then the text or a
    /// "no changes" pill, with a line under it. `entry`: its answer, when a
    /// selection there can start a thread. `boxed`: the answer is cut into
    /// boxes (reply_parts.rs), and the note is a quiet box of its own, with a
    /// dashed edge and no line.
    pub(super) fn corrected_note(&self, key: String, c: &Corrected<'_>, entry: Option<SharedString>, boxed: bool, t: &Theme) -> AnyElement {
        let label = div().text_size(u(11.)).font_weight(FontWeight::SEMIBOLD).text_color(t.subtle).child("Corrected message");
        let head = div().flex().items_center().gap(u(8.)).child(label).when(*c == Corrected::NoChanges, |d| {
            d.child(
                div()
                    .px(u(8.))
                    .rounded_full()
                    .border_1()
                    .border_color(t.border)
                    .text_size(u(11.))
                    .text_color(t.subtle)
                    .child("no changes"),
            )
        });
        let text = match c {
            Corrected::Text(s) if !s.is_empty() => Some(*s),
            _ => None,
        };
        div()
            .flex()
            .flex_col()
            .gap(u(2.))
            .map(|d| {
                if boxed {
                    d.max_w_full().min_w(u(288.)).px(u(16.)).py(u(8.)).border_1().border_dashed().border_color(t.border_strong).rounded(u(18.))
                } else {
                    d.pb(u(8.)).border_b_1().border_color(t.border)
                }
            })
            .child(head)
            .when_some(text, |d, s| {
                d.child(
                    div()
                        .text_size(u((self.text_size - 1.).max(11.)))
                        .text_color(t.muted)
                        .child(self.text(key, s.to_string()).part_of(entry.map(|e| (e, crate::selectable_text::NOTE)))),
                )
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_changes() {
        let (c, rest) = split_corrected("**Corrected message:** (no changes)\n\nĐây là câu trả lời.");
        assert_eq!(c, Some(Corrected::NoChanges));
        assert_eq!(rest, "Đây là câu trả lời.");
    }

    #[test]
    fn quoted_correction() {
        let (c, rest) = split_corrected("  **Corrected message:** \"I want to change the model.\"\n\n## Answer\n\nText");
        assert_eq!(c, Some(Corrected::Text("I want to change the model.")));
        assert_eq!(rest, "## Answer\n\nText");
        let (c, _) = split_corrected("**Corrected message:** \u{201c}curly\u{201d}");
        assert_eq!(c, Some(Corrected::Text("curly")));
    }

    #[test]
    fn not_at_start() {
        let text = "Answer first.\n\n**Corrected message:** (no changes)";
        assert_eq!(split_corrected(text), (None, text));
    }

    #[test]
    fn multi_line() {
        let (c, rest) = split_corrected("**Corrected message:** \"line one\nline two\"\r\n\r\nrest\n\nmore");
        assert_eq!(c, Some(Corrected::Text("line one\nline two")));
        assert_eq!(rest, "rest\n\nmore");
        let (c, rest) = split_corrected("**Corrected message:** (no changes)");
        assert_eq!(c, Some(Corrected::NoChanges));
        assert_eq!(rest, "");
    }

    #[test]
    fn no_bold() {
        let text = "Corrected message: (no changes)\n\nAnswer";
        assert_eq!(split_corrected(text), (None, text));
    }
}

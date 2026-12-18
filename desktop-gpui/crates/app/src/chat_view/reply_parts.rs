//! An agent's reply cut where its subject changes, each part drawn as a box
//! of its own (the PWA's chat-sections.ts `splitReply`, chat-cards.css): after
//! a leading "Corrected message: …", at a heading, at a short lead-in that ends
//! with ":" ("What's still needed:", the list or table under it going with
//! it), and before a closing question. Paragraphs of one subject stay
//! together, and a code block is never cut, whatever blank lines it holds.
//!
//! A cut is only kept where the parts read as the same blocks as the whole
//! text (markdown::block_texts), so the blocks keep their numbers: a thread's
//! mark stays on its block, and a selection names the same one.

use super::rows::mix_str;
use crate::markdown;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

/// A lead-in's longest row, in characters.
const LEAD_MAX: usize = 120;

/// Replies cut so far, by their text: answers on screen are drawn every frame.
const CACHED: usize = 256;

fn is_fence(row: &str) -> bool {
    let r = row.trim_start();
    r.starts_with("```") || r.starts_with("~~~")
}

/// The leading "Corrected message" of a reply (bold or not).
fn is_corrected(row: &str) -> bool {
    let r = row.trim();
    let r = r.strip_prefix("**").or_else(|| r.strip_prefix("__")).unwrap_or(r);
    let head = "corrected message";
    r.get(..head.len()).is_some_and(|h| h.eq_ignore_ascii_case(head)) && !r[head.len()..].chars().next().is_some_and(|c| c.is_alphanumeric() || c == '_')
}

fn is_heading(row: &str) -> bool {
    let r = row.trim();
    let hashes = r.bytes().take_while(|b| *b == b'#').count();
    (1..=6).contains(&hashes) && r[hashes..].chars().next().is_some_and(char::is_whitespace)
}

/// A block's rows, by their byte ranges in the text.
type Block = Vec<Range<usize>>;

/// The blocks of a Markdown text: runs of rows between blank rows, a fenced
/// block whole.
fn blocks(text: &str) -> Vec<Block> {
    let mut out = Vec::new();
    let mut cur: Block = Vec::new();
    let mut fence = false;
    let mut at = 0;
    for row in text.split('\n') {
        // A row's "\r" of a CRLF text is no part of it.
        let r = at..at + row.trim_end_matches('\r').len();
        at += row.len() + 1;
        if is_fence(row) {
            fence = !fence;
        }
        if !fence && row.trim().is_empty() {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(r);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// One row, short, ending with ":" (bold or not).
fn is_lead(text: &str, b: &Block) -> bool {
    let [row] = b.as_slice() else { return false };
    let row = &text[row.clone()];
    let end = row.trim_end();
    let end = end.strip_suffix("**").or_else(|| end.strip_suffix("__")).unwrap_or(end);
    row.trim().chars().count() <= LEAD_MAX && end.ends_with(':')
}

/// A short block that ends with a question, not code.
fn is_question(text: &str, b: &Block) -> bool {
    b.len() <= 3 && !is_fence(&text[b[0].clone()]) && b.last().is_some_and(|r| text[r.clone()].trim_end().ends_with('?'))
}

/// The text as one part.
fn whole(text: &str) -> Vec<Range<usize>> {
    std::iter::once(0..text.len()).collect()
}

/// Where the reply is cut: the byte range of each part, in order (the whole
/// text when it is not cut).
pub(super) fn split_reply(text: &str) -> Vec<Range<usize>> {
    let bs = blocks(text);
    if bs.len() < 2 {
        return whole(text);
    }
    let corrected = is_corrected(&text[bs[0][0].clone()]);
    let mut parts: Vec<Range<usize>> = Vec::new();
    let mut start = bs[0][0].start;
    for (i, b) in bs.iter().enumerate().skip(1) {
        let cut = (i == 1 && corrected) || is_heading(&text[b[0].clone()]) || is_lead(text, b) || (i == bs.len() - 1 && is_question(text, b));
        if cut {
            parts.push(start..bs[i - 1].last().map_or(start, |r| r.end));
            start = b[0].start;
        }
    }
    parts.push(start..bs[bs.len() - 1].last().map_or(start, |r| r.end));
    parts
}

/// The cuts of split_reply that leave every block as it is in the whole
/// text: one that would change how the Markdown reads (a paragraph of a list
/// item, a link's definition) is not made.
fn reply_parts(text: &str) -> Vec<Range<usize>> {
    let parts = split_reply(text);
    if parts.len() < 2 {
        return whole(text);
    }
    let all = markdown::block_texts(text);
    let same = |ranges: &[Range<usize>]| ranges.iter().flat_map(|r| markdown::block_texts(&text[r.clone()])).eq(all.iter().cloned());
    // Each cut by itself, then all that are kept together.
    let mut kept: Vec<Range<usize>> = vec![parts[0].clone()];
    for p in &parts[1..] {
        if same(&[0..p.start, p.start..text.len()]) {
            kept.push(p.clone());
        } else if let Some(last) = kept.last_mut() {
            last.end = p.end;
        }
    }
    if kept.len() < 2 || !same(&kept) {
        return whole(text);
    }
    kept
}

/// The parts of the replies drawn, by their text.
#[derive(Default)]
pub(super) struct Cache(RefCell<HashMap<u64, Rc<[Range<usize>]>>>);

impl Cache {
    pub(super) fn get(&self, text: &str) -> Rc<[Range<usize>]> {
        let key = mix_str(0, text);
        let mut map = self.0.borrow_mut();
        if let Some(parts) = map.get(&key) {
            return parts.clone();
        }
        if map.len() >= CACHED {
            map.clear();
        }
        let parts: Rc<[Range<usize>]> = reply_parts(text).into();
        map.insert(key, parts.clone());
        parts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn split(text: &str) -> Vec<&str> {
        split_reply(text).into_iter().map(|r| &text[r]).collect()
    }

    fn parts(text: &str) -> Vec<&str> {
        reply_parts(text).into_iter().map(|r| &text[r]).collect()
    }

    const REPLY: &str = "Corrected message: \"Do we need the BrSE to confirm?\"

The BrSE doesn't need to confirm. #2214 already is that task.

Why the BrSE doesn't need to confirm:

- Both answers are backend rules.
- #2214 already names who decides.

What's still needed:

| Work | Ticket |
| --- | --- |
| Code OQ-11 | #2214 |

The only new ticket is the OQ-13 one. Should I comment on #2214?";

    #[test]
    fn cuts_at_the_correction_each_lead_in_and_the_closing_question() {
        let want = [
            "Corrected message: \"Do we need the BrSE to confirm?\"",
            "The BrSE doesn't need to confirm. #2214 already is that task.",
            "Why the BrSE doesn't need to confirm:\n\n- Both answers are backend rules.\n- #2214 already names who decides.",
            "What's still needed:\n\n| Work | Ticket |\n| --- | --- |\n| Code OQ-11 | #2214 |",
            "The only new ticket is the OQ-13 one. Should I comment on #2214?",
        ];
        assert_eq!(split(REPLY), want);
        assert_eq!(parts(REPLY), want);
    }

    #[test]
    fn keeps_paragraphs_of_one_subject_together() {
        assert_eq!(split("One.\n\nTwo.\n\nThree."), ["One.\n\nTwo.\n\nThree."]);
        assert_eq!(split("Alone"), ["Alone"]);
        assert_eq!(split(""), [""]);
    }

    #[test]
    fn cuts_at_a_heading_never_inside_a_code_block() {
        let text = "Intro.\n\n```sh\na\n\nWhat:\n```\n\n## Next\n\nMore.";
        assert_eq!(split(text), ["Intro.\n\n```sh\na\n\nWhat:\n```", "## Next\n\nMore."]);
        assert_eq!(parts(text), split(text));
        // Seven hashes are no heading.
        assert_eq!(split("Intro.\n\n####### no"), ["Intro.\n\n####### no"]);
    }

    #[test]
    fn takes_a_bold_lead_in() {
        assert_eq!(split("Done.\n\n**Left to do:**\n\n- docs"), ["Done.", "**Left to do:**\n\n- docs"]);
        assert_eq!(split("Done.\n\n__Left to do:__\n\n- docs"), ["Done.", "__Left to do:__\n\n- docs"]);
    }

    #[test]
    fn a_long_row_or_a_long_question_is_no_cut() {
        let long = format!("Intro.\n\n{}:", "x".repeat(LEAD_MAX + 1));
        assert_eq!(split(&long).len(), 1);
        // Four rows: no closing question.
        assert_eq!(split("Intro.\n\na\nb\nc\nd?").len(), 1);
        // A question that does not close the reply.
        assert_eq!(split("Why?\n\nBecause.").len(), 1);
    }

    #[test]
    fn crlf_rows() {
        assert_eq!(split("Done.\r\n\r\n## Next\r\nMore."), ["Done.", "## Next\r\nMore."]);
    }

    #[test]
    fn a_cut_that_changes_the_blocks_is_not_made() {
        // "More:" is a paragraph of the item: cut off, it would be a block
        // of its own, and the thread marks after it would move.
        let text = "- item\n\n  More:\n\n  - sub\n\n## Next\n\nEnd.";
        assert_eq!(split(text).len(), 3);
        assert_eq!(parts(text), ["- item\n\n  More:\n\n  - sub", "## Next\n\nEnd."]);
        let all = markdown::block_texts(text);
        let cut: Vec<String> = parts(text).iter().flat_map(|p| markdown::block_texts(p)).collect();
        assert_eq!(cut, all);
    }

    #[test]
    fn the_cache_gives_the_same_parts() {
        let c = Cache::default();
        assert_eq!(&*c.get(REPLY), reply_parts(REPLY).as_slice());
        assert_eq!(&*c.get(REPLY), reply_parts(REPLY).as_slice());
        assert_eq!(&*c.get("Alone"), whole("Alone").as_slice());
    }
}

//! The "[Image #n]" tokens that place a message's images in its text, as
//! Claude Code shows a pasted image: the server pastes each image where its
//! token was. Ported from the PWA's utils/chat-image-tokens.ts.

use std::collections::HashSet;
use termote_client::types::Part;

pub fn image_token(n: u32) -> String {
    format!("[Image #{n}]")
}

/// Each "[Image #n]" in text: its byte range and n.
fn tokens(text: &str) -> Vec<(std::ops::Range<usize>, u32)> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(i) = text[from..].find("[Image #") {
        let start = from + i;
        let digits_at = start + "[Image #".len();
        let digits = text[digits_at..].bytes().take_while(u8::is_ascii_digit).count();
        let end = digits_at + digits;
        if digits > 0
            && text[end..].starts_with(']')
            && let Ok(n) = text[digits_at..end].parse()
        {
            out.push((start..end + 1, n));
            from = end + 1;
            continue;
        }
        from = digits_at;
    }
    out
}

/// Puts image n's token in place of text[start..end), apart from the words
/// around it: the text and the caret (a byte offset) after the token.
pub fn insert_image_token(text: &str, start: usize, end: usize, n: u32) -> (String, usize) {
    let (before, after) = (&text[..start], &text[end..]);
    let lead = if before.is_empty() || before.ends_with(char::is_whitespace) { "" } else { " " };
    let trail = if after.is_empty() || after.starts_with(char::is_whitespace) { "" } else { " " };
    let token = format!("{lead}{}{trail}", image_token(n));
    (format!("{before}{token}{after}"), start + token.len())
}

/// Takes image n's token out of text, with one space beside it so the words
/// around it do not end up two spaces apart.
pub fn remove_image_token(text: &str, n: u32) -> String {
    let token = image_token(n);
    let Some(i) = text.find(&token) else { return text.to_string() };
    let (mut start, mut end) = (i, i + token.len());
    if text[end..].starts_with(' ') {
        end += 1;
    } else if start > 0 && text[..start].ends_with(' ') {
        start -= 1;
    }
    format!("{}{}", &text[..start], &text[end..])
}

/// The numbers of the image tokens in text.
pub fn image_tokens_in(text: &str) -> HashSet<u32> {
    tokens(text).into_iter().map(|(_, n)| n).collect()
}

/// The message as the server takes it: text without the tokens of images,
/// their upload ids in the order of their tokens, and where each goes, a
/// UTF-8 byte offset into that text. A token of no image stays text; an
/// image without a token goes at the end.
pub fn message_with_images(text: &str, images: &[(u32, String)]) -> (String, Vec<String>, Vec<usize>) {
    let mut left: Vec<(u32, String)> = images.to_vec();
    let (mut out, mut last) = (String::new(), 0);
    let (mut ids, mut at) = (Vec::new(), Vec::new());
    for (range, n) in tokens(text) {
        let Some(i) = left.iter().position(|(m, _)| *m == n) else { continue };
        let (_, id) = left.remove(i);
        out.push_str(&text[last..range.start]);
        last = range.end;
        ids.push(id);
        at.push(out.len());
    }
    out.push_str(&text[last..]);
    for (_, id) in left {
        ids.push(id);
        at.push(out.len());
    }
    (out, ids, at)
}

/// A piece of a message's text: words, or the image a token placed there.
#[derive(Clone, Debug, PartialEq)]
pub enum Segment<'a> {
    Text(&'a str),
    Image(u32),
}

/// text cut at the tokens of the images it has, each image where its token
/// was, as Claude Code places a pasted image: a token of no image, or one
/// said again, stays text. The whitespace beside an image goes with its
/// token, and a text left empty with it. (The PWA's imageSegments.)
pub fn image_segments(text: &str, has: impl Fn(u32) -> bool) -> Vec<Segment<'_>> {
    let mut out: Vec<Segment<'_>> = Vec::new();
    let mut used = HashSet::new();
    let mut last = 0;
    for (range, n) in tokens(text) {
        if !has(n) || !used.insert(n) {
            continue;
        }
        if range.start > last {
            out.push(Segment::Text(&text[last..range.start]));
        }
        out.push(Segment::Image(n));
        last = range.end;
    }
    if last < text.len() {
        out.push(Segment::Text(&text[last..]));
    }
    let image_at = |i: Option<usize>| i.and_then(|i| out.get(i)).is_some_and(|s| matches!(s, Segment::Image(_)));
    let mut trimmed = Vec::with_capacity(out.len());
    for (i, s) in out.iter().enumerate() {
        match s {
            Segment::Image(n) => trimmed.push(Segment::Image(*n)),
            Segment::Text(t) => {
                let mut t = *t;
                if image_at(i.checked_sub(1)) {
                    t = t.trim_start();
                }
                if image_at(Some(i + 1)) {
                    t = t.trim_end();
                }
                if !t.trim().is_empty() {
                    trimmed.push(Segment::Text(t));
                }
            }
        }
    }
    trimmed
}

/// The number each image part of a message shows: its "[Image #n]" token
/// when the text names one per image (Claude Code keeps counting across a
/// session), else its place among several; None for a lone image without a
/// token. None for the other parts. (The PWA's imageNumbers.)
pub fn image_numbers(parts: &[Part]) -> Vec<Option<u32>> {
    let named: Vec<u32> = parts.iter().filter(|p| p.kind == "text").flat_map(|p| tokens(&p.text).into_iter().map(|(_, n)| n)).collect();
    let count = parts.iter().filter(|p| p.kind == "image").count();
    let mut i = 0;
    parts
        .iter()
        .map(|p| {
            if p.kind != "image" {
                return None;
            }
            let k = i;
            i += 1;
            if named.len() == count {
                Some(named[k])
            } else if count > 1 {
                Some(k as u32 + 1)
            } else {
                None
            }
        })
        .collect()
}

/// What a user's message shows, in order.
#[derive(Clone, Debug, PartialEq)]
pub enum UserRun {
    Text(String),
    /// Images next to each other: their part indices.
    Images(Vec<usize>),
}

/// A user message's parts in the order shown: each image where its
/// "[Image #n]" token is in the text, the token not shown (Claude Code
/// writes the images after the text, the tokens marking their places), and
/// the images next to each other in one run. An image no token places keeps
/// its own place. (The PWA's userRuns, without its tool runs.)
pub fn user_runs(parts: &[Part], numbers: &[Option<u32>]) -> Vec<UserRun> {
    // Only when the text names each image by its own token (image_numbers
    // took them): a number by order may not be the one a token means.
    let named = parts.iter().filter(|p| p.kind == "text").map(|p| tokens(&p.text).len()).sum::<usize>();
    let images = parts.iter().filter(|p| p.kind == "image").count();
    let mut by_n: std::collections::HashMap<u32, usize> = std::collections::HashMap::new();
    if named == images {
        for (i, p) in parts.iter().enumerate() {
            if let (true, Some(n)) = (p.kind == "image", numbers.get(i).copied().flatten()) {
                by_n.entry(n).or_insert(i);
            }
        }
    }
    let mut placed: HashSet<u32> = HashSet::new();
    let texts: Vec<Vec<Segment<'_>>> = parts
        .iter()
        .map(|p| {
            if p.kind != "text" {
                return Vec::new();
            }
            let segs = image_segments(&p.text, |n| by_n.contains_key(&n) && !placed.contains(&n));
            for s in &segs {
                if let Segment::Image(n) = s {
                    placed.insert(*n);
                }
            }
            segs
        })
        .collect();
    let mut runs: Vec<UserRun> = Vec::new();
    let add_image = |runs: &mut Vec<UserRun>, i: usize| match runs.last_mut() {
        Some(UserRun::Images(list)) => list.push(i),
        _ => runs.push(UserRun::Images(vec![i])),
    };
    for (i, p) in parts.iter().enumerate() {
        match p.kind.as_str() {
            "image" => {
                let n = numbers.get(i).copied().flatten();
                if n.is_none_or(|n| !placed.contains(&n) || by_n.get(&n) != Some(&i)) {
                    add_image(&mut runs, i);
                }
            }
            "text" => {
                for s in &texts[i] {
                    match s {
                        Segment::Text(t) => runs.push(UserRun::Text(t.to_string())),
                        Segment::Image(n) => add_image(&mut runs, by_n[n]),
                    }
                }
            }
            _ => {}
        }
    }
    runs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(t: &str) -> Part {
        Part { kind: "text".into(), text: t.into(), ..Default::default() }
    }

    fn image() -> Part {
        Part { kind: "image".into(), image: "ref".into(), ..Default::default() }
    }

    #[test]
    fn segments_place_images_at_their_tokens() {
        let has = |n| n == 1 || n == 2;
        assert_eq!(
            image_segments("look [Image #1] and [Image #2] [Image #9] end", has),
            [Segment::Text("look"), Segment::Image(1), Segment::Text("and"), Segment::Image(2), Segment::Text("[Image #9] end")]
        );
        // Said again: the second stays text; whitespace alone goes.
        assert_eq!(image_segments("[Image #1]  [Image #1]", has), [Segment::Image(1), Segment::Text("[Image #1]")]);
        assert_eq!(image_segments(" [Image #1] ", has), [Segment::Image(1)]);
        assert_eq!(image_segments("plain", has), [Segment::Text("plain")]);
    }

    #[test]
    fn numbers_by_token_else_by_order() {
        let parts = [text("a [Image #3] b [Image #4]"), image(), image()];
        assert_eq!(image_numbers(&parts), [None, Some(3), Some(4)]);
        // Tokens that do not match the images: by order when several.
        let parts = [text("a [Image #3]"), image(), image()];
        assert_eq!(image_numbers(&parts), [None, Some(1), Some(2)]);
        // A lone image without a token has no number.
        let parts = [text("a"), image()];
        assert_eq!(image_numbers(&parts), [None, None]);
    }

    #[test]
    fn user_runs_put_images_at_tokens() {
        let parts = [text("before [Image #1] middle [Image #2][Image #3] after"), image(), image(), image()];
        let numbers = image_numbers(&parts);
        assert_eq!(
            user_runs(&parts, &numbers),
            [
                UserRun::Text("before".into()),
                UserRun::Images(vec![1]),
                UserRun::Text("middle".into()),
                UserRun::Images(vec![2, 3]),
                UserRun::Text("after".into()),
            ]
        );
    }

    #[test]
    fn user_runs_keep_unplaced_images_after_the_text() {
        // No token: the image goes where its part is, after the text.
        let parts = [text("see this"), image()];
        let numbers = image_numbers(&parts);
        assert_eq!(user_runs(&parts, &numbers), [UserRun::Text("see this".into()), UserRun::Images(vec![1])]);
        // Fewer tokens than images: none placed, the tokens stay text.
        let parts = [text("a [Image #1]"), image(), image()];
        let numbers = image_numbers(&parts);
        assert_eq!(user_runs(&parts, &numbers), [UserRun::Text("a [Image #1]".into()), UserRun::Images(vec![1, 2])]);
    }

    #[test]
    fn inserts_apart_from_words() {
        assert_eq!(insert_image_token("", 0, 0, 1), ("[Image #1]".into(), 10));
        assert_eq!(insert_image_token("see this", 3, 3, 2), ("see [Image #2] this".into(), 14));
        assert_eq!(insert_image_token("ab", 1, 1, 1).0, "a [Image #1] b");
        assert_eq!(insert_image_token("a xy b", 2, 4, 3).0, "a [Image #3] b");
    }

    #[test]
    fn removes_with_one_space() {
        assert_eq!(remove_image_token("a [Image #1] b", 1), "a b");
        assert_eq!(remove_image_token("a [Image #1]", 1), "a");
        assert_eq!(remove_image_token("[Image #1]", 1), "");
        assert_eq!(remove_image_token("a b", 1), "a b");
    }

    #[test]
    fn finds_tokens() {
        assert_eq!(image_tokens_in("[Image #1] x [Image #12] [Image #] [Image #3"), HashSet::from([1, 12]));
    }

    #[test]
    fn message_places_images_by_byte_offset() {
        let imgs = vec![(1, "a".to_string()), (2, "b".to_string()), (3, "c".to_string())];
        let (text, ids, at) = message_with_images("é [Image #2] then [Image #1] [Image #9]", &imgs);
        assert_eq!(text, "é  then  [Image #9]");
        assert_eq!(ids, ["b", "a", "c"]);
        // "é " is 3 bytes; " then " adds 6; image 3 (no token) goes at the end
        assert_eq!(at, [3, 9, text.len()]);
        let (text, ids, at) = message_with_images("hi", &[]);
        assert_eq!((text.as_str(), ids.len(), at.len()), ("hi", 0, 0));
    }
}

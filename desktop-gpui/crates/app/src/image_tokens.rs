//! The "[Image #n]" tokens that place a message's images in its text, as
//! Claude Code shows a pasted image: the server pastes each image where its
//! token was. Ported from the PWA's utils/chat-image-tokens.ts.

use std::collections::HashSet;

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

#[cfg(test)]
mod tests {
    use super::*;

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

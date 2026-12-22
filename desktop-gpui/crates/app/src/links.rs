//! Links written as bare text in a message ("… pass: https://github.com/…"):
//! where they are, which ones may open, and the words of a link a double
//! click selects. A hand-written scanner, run when a block of text is built
//! (markdown.rs flush, a user's bubble): it looks for "://" first, so a text
//! without one costs one substring search and no allocation.

use std::ops::Range;

/// Whether a link may open: http(s) only, and nothing a shell or a browser
/// would read as more than one argument (no whitespace, no control
/// characters).
pub fn safe_url(url: &str) -> bool {
    let scheme = url.get(..8).is_some_and(|s| s.eq_ignore_ascii_case("https://")) || url.get(..7).is_some_and(|s| s.eq_ignore_ascii_case("http://"));
    scheme && !url.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// A character that ends a bare link: whitespace, what quotes or brackets
/// it in text or HTML, and CJK/fullwidth punctuation.
fn ends_link(c: char) -> bool {
    c.is_whitespace()
        || c.is_control()
        || matches!(c, '<' | '>' | '"' | '`' | '{' | '}' | '|' | '\\' | '^')
        || ('\u{3000}'..='\u{303F}').contains(&c)
        || ('\u{FF00}'..='\u{FFEF}').contains(&c)
}

/// The bare http(s) links in `text`, as byte ranges, in order. A link ends
/// at whitespace; punctuation after it (".,;:!?'\"" and a closing bracket
/// it does not open) is the sentence's, not the link's.
pub fn find_urls(text: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let b = text.as_bytes();
    let mut from = 0;
    while let Some(i) = text.get(from..).and_then(|t| t.find("://")).map(|i| from + i) {
        from = i + 3;
        let start = if i >= 5 && b[i - 5..i].eq_ignore_ascii_case(b"https") {
            i - 5
        } else if i >= 4 && b[i - 4..i].eq_ignore_ascii_case(b"http") {
            i - 4
        } else {
            continue;
        };
        // "xhttp://" is no link; a non-ASCII letter before it (Vietnamese
        // without a space) is taken as a boundary.
        if start > 0 && (b[start - 1].is_ascii_alphanumeric() || b[start - 1] == b'_') {
            continue;
        }
        let rest = &text[from..];
        let mut end = from + rest.find(ends_link).unwrap_or(rest.len());
        end = trim_end(text, from, end);
        // A host: something other than punctuation right after "://".
        if text[from..end].chars().next().is_none_or(|c| !c.is_alphanumeric()) {
            continue;
        }
        out.push(start..end);
        from = end;
    }
    out
}

/// Where a link running from `body` to `end` really ends, its trailing
/// punctuation and unbalanced closing brackets left out.
fn trim_end(text: &str, body: usize, mut end: usize) -> usize {
    loop {
        let Some(c) = text[body..end].chars().next_back() else { return end };
        let drop = match c {
            '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '"' | '*' => true,
            ')' | ']' => {
                let open = if c == ')' { '(' } else { '[' };
                let s = &text[body..end];
                s.matches(c).count() > s.matches(open).count()
            }
            _ => false,
        };
        if !drop {
            return end;
        }
        end -= c.len_utf8();
    }
}

/// What ends a word inside a link for a double click: so "2485" of
/// ".../pull/2485" or "toyoda" of "toyoda-gosei" is one word.
fn url_delimiter(c: char) -> bool {
    matches!(c, '/' | '.' | '?' | '#' | '=' | '&' | '-' | ':')
}

/// The word of a link at a byte offset of `text` (the link is `link`): the
/// run between two delimiters, or the delimiter itself. An offset at the
/// link's end takes the word before it.
pub fn url_word_range(text: &str, link: Range<usize>, offset: usize) -> Range<usize> {
    let s = &text[link.clone()];
    let at = offset.clamp(link.start, link.end) - link.start;
    let at = if at == s.len() { s[..at].char_indices().next_back().map_or(0, |(i, _)| i) } else { at };
    let Some(c) = s.get(at..).and_then(|r| r.chars().next()) else { return offset..offset };
    if url_delimiter(c) {
        return link.start + at..link.start + at + c.len_utf8();
    }
    let a = s[..at].rfind(url_delimiter).map_or(0, |i| i + 1);
    let e = s[at..].find(url_delimiter).map_or(s.len(), |i| at + i);
    link.start + a..link.start + e
}

#[cfg(test)]
mod tests {
    use super::*;

    fn urls(t: &str) -> Vec<&str> {
        find_urls(t).into_iter().map(|r| &t[r]).collect()
    }

    #[test]
    fn finds_a_bare_link_in_vietnamese_text() {
        let t = "PR đã mở và mọi check CI đều pass: https://github.com/framgia/toyoda-gosei/pull/2485";
        assert_eq!(urls(t), ["https://github.com/framgia/toyoda-gosei/pull/2485"]);
        assert_eq!(urls("xem tại:https://ví-dụ.vn/trang, rồi tiếp"), ["https://ví-dụ.vn/trang"]);
        assert_eq!(urls("link（https://a.jp/x）です"), ["https://a.jp/x"]);
    }

    #[test]
    fn leaves_trailing_punctuation_and_keeps_balanced_brackets() {
        assert_eq!(urls("See https://a.com/x."), ["https://a.com/x"]);
        assert_eq!(urls("(see https://a.com/x), then"), ["https://a.com/x"]);
        assert_eq!(urls("https://en.wikipedia.org/wiki/Rust_(programming_language)!"), ["https://en.wikipedia.org/wiki/Rust_(programming_language)"]);
        assert_eq!(urls("[https://a.com/a[1]]"), ["https://a.com/a[1]"]);
        assert_eq!(urls("\"https://a.com/?q=1&r=2\";"), ["https://a.com/?q=1&r=2"]);
        assert_eq!(urls("<https://a.com/x>"), ["https://a.com/x"]);
        assert_eq!(urls("HTTP://A.COM/Up?"), ["HTTP://A.COM/Up"]);
    }

    #[test]
    fn finds_several_and_ignores_other_schemes() {
        assert_eq!(urls("a http://x.io b https://y.io/z c"), ["http://x.io", "https://y.io/z"]);
        assert!(urls("file:///etc/passwd javascript://x ftp://h.com xhttps://a.com").is_empty());
        assert!(urls("https:// and https://. and http://").is_empty());
        assert!(urls("no links here, only text: và tiếng Việt").is_empty());
    }

    #[test]
    fn only_http_links_open() {
        assert!(safe_url("https://github.com/x"));
        assert!(safe_url("HTTP://x.io"));
        for bad in ["file:///etc/passwd", "javascript:alert(1)", "data:text/html,x", "ms-settings:", "https://a.com/ b", "https://a\u{0}", "http:/x"] {
            assert!(!safe_url(bad), "{bad}");
        }
        // What the scanner finds may always open.
        let t = "a https://a.com/x?y=1#z b http://b.io";
        assert!(find_urls(t).into_iter().all(|r| safe_url(&t[r])));
    }

    #[test]
    fn a_double_click_takes_one_part_of_a_link() {
        let t = "pass: https://github.com/framgia/toyoda-gosei/pull/2485.";
        let link = find_urls(t)[0].clone();
        let at = |w: &str| t.find(w).unwrap();
        let word = |o: usize| &t[url_word_range(t, link.clone(), o)];
        assert_eq!(word(at("2485") + 1), "2485");
        // Right of its last digit: the offset is the link's end.
        assert_eq!(word(link.end), "2485");
        assert_eq!(word(at("toyoda") + 2), "toyoda");
        assert_eq!(word(at("gosei")), "gosei");
        assert_eq!(word(at("github")), "github");
        assert_eq!(word(at("https")), "https");
        assert_eq!(word(at("/pull")), "/");
        let t = "https://ví.dụ/trang?q=tiếng";
        let w = &t[url_word_range(t, 0..t.len(), t.find("tiếng").unwrap() + 1)];
        assert_eq!(w, "tiếng");
    }

    /// 200 KB of a reply: found once per block built, it must stay far
    /// under a frame (16 ms) even in a debug build.
    #[test]
    fn scans_a_large_message_quickly() {
        let line = "Đã kiểm tra xong, xem PR https://github.com/framgia/toyoda-gosei/pull/2485 và log.\n";
        let with: String = line.repeat(200_000 / line.len() + 1);
        let without: String = "Không có link nào trong dòng này, chỉ là văn bản dài.\n".repeat(200_000 / 60 + 1);
        let time = |t: &str| {
            let at = std::time::Instant::now();
            let n = find_urls(t).len();
            (n, at.elapsed())
        };
        let (n, took) = time(&with);
        assert!(n > 2000);
        let (none, took_none) = time(&without);
        assert_eq!(none, 0);
        // What a frame already pays for the same text: parsing its markdown.
        let at = std::time::Instant::now();
        let events = pulldown_cmark::Parser::new(&with).count();
        let parse = at.elapsed();
        eprintln!("find_urls 200KB: {n} links in {took:?}; none in {took_none:?}; markdown parse {parse:?} ({events} events)");
        assert!(took.as_millis() < 50 && took_none.as_millis() < 20, "{took:?} {took_none:?}");
    }
}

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

/// What a link in a message leads to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// An http(s) URL (safe_url): the browser opens it.
    Web(String),
    /// A file path, absolute or relative, as the agent wrote it (decoded,
    /// its line suffix left out): the Chat opens it read only through the
    /// server, never the OS.
    File(String),
}

/// What a link's target is; None for anything else (another scheme such as
/// javascript: or data:, another host's file, a same-page anchor).
pub fn classify(url: &str) -> Option<Target> {
    if safe_url(url) {
        return Some(Target::Web(url.to_string()));
    }
    file_path(url).map(Target::File)
}

/// Whether a markdown link's target is one the Chat draws as a link.
pub fn is_link(url: &str) -> bool {
    classify(url).is_some()
}

/// Whether a target opens on a plain click (an http(s) link, as before);
/// a file opens only on Ctrl+Click (Cmd+Click on macOS).
pub fn opens_on_plain_click(url: &str) -> bool {
    safe_url(url)
}

/// The most a path may be (the server's files/mentioned bound).
const MAX_PATH: usize = 4096;

/// Whether `s` starts with a Windows drive ("C:\", "C:/").
fn has_drive(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'/' || b[2] == b'\\')
}

/// Whether a path is absolute: "/" or a drive at its start.
pub fn is_absolute(path: &str) -> bool {
    path.starts_with('/') || path.starts_with('\\') || has_drive(path)
}

/// "%xx" escapes decoded; None for a bad escape, bytes that are not UTF-8,
/// or one that decodes to a control character.
fn percent_decode(s: &str) -> Option<String> {
    if !s.contains('%') {
        return Some(s.to_string());
    }
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = s.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// A line suffix after a path (":12", ":12:5", ":12-20"), left out.
fn strip_line(s: &str) -> &str {
    let Some((head, tail)) = s.rsplit_once(':') else { return s };
    let digits = |t: &str| !t.is_empty() && t.bytes().all(|c| c.is_ascii_digit());
    if digits(tail) || tail.split_once('-').is_some_and(|(a, b)| digits(a) && digits(b)) {
        // ":12:5": the column, then the line.
        let head = match head.rsplit_once(':') {
            Some((h, l)) if digits(l) && !h.is_empty() => h,
            _ => head,
        };
        // "C:" alone is a drive, not a path with a line.
        if head.is_empty() || (head.len() == 1 && head.as_bytes()[0].is_ascii_alphabetic()) {
            return s;
        }
        return head;
    }
    s
}

/// A link's target as a file path, as the PWA's fileRefFromHref reads one
/// (pwa/src/utils/chat-file-links.ts): an absolute or relative path, or a
/// file:// URL of this host; its query, "#L12" fragment and line suffix
/// left out, its escapes decoded. None for a URL of any other scheme,
/// another host ("//host/x", a "\\\\share"), a home path ("~/x"), an
/// anchor, or a path holding a control character.
pub fn file_path(url: &str) -> Option<String> {
    let s = url.trim();
    if s.is_empty() || s.len() > MAX_PATH || s.starts_with('#') || s.chars().any(char::is_control) {
        return None;
    }
    let s = match s.get(..7).filter(|h| h.eq_ignore_ascii_case("file://")) {
        Some(_) => {
            // file:///x and file://localhost/x name this host; any other
            // host is another machine's.
            let rest = &s[7..];
            let rest = match rest.get(..9).filter(|h| h.eq_ignore_ascii_case("localhost")) {
                Some(_) => &rest[9..],
                None => rest,
            };
            if !rest.starts_with('/') {
                return None;
            }
            // file:///C:/x: the drive, without the slash before it.
            if has_drive(&rest[1..]) { &rest[1..] } else { rest }
        }
        None => {
            // A scheme ("https:", "javascript:", "mailto:"), but not a drive.
            let scheme = s.find(':').is_some_and(|i| {
                i > 0 && s[..i].chars().next().is_some_and(|c| c.is_ascii_alphabetic()) && s[..i].chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
            });
            if scheme && !has_drive(s) && !s.split_once(':').is_some_and(|(_, l)| l.bytes().next().is_some_and(|c| c.is_ascii_digit())) {
                return None;
            }
            s
        }
    };
    if s.starts_with("//") || s.starts_with("\\\\") || s.starts_with('~') {
        return None;
    }
    let s = s.split('#').next().unwrap_or("");
    let s = s.split('?').next().unwrap_or("");
    let s = percent_decode(s)?;
    if s.chars().any(char::is_control) || s.starts_with("//") || s.starts_with("\\\\") {
        return None;
    }
    let s = strip_line(&s).to_string();
    (!s.is_empty() && !s.ends_with('/')).then_some(s)
}

/// `path` under `root`, "/"-separated ("" for the root itself), as the
/// PWA's underRoot: None when it is elsewhere or steps out of it. A
/// relative path is taken from the root. On Windows (a root with a drive)
/// "\\" and "/" are the same and case does not matter.
pub fn under_root(path: &str, root: &str) -> Option<String> {
    let p = path.replace('\\', "/");
    let mut rest = p.as_str();
    if is_absolute(path) {
        let r = root.replace('\\', "/");
        let r = r.trim_end_matches('/');
        if r.is_empty() {
            return None;
        }
        let windows = has_drive(&format!("{r}/"));
        let same = |a: &str, b: &str| if windows { a.eq_ignore_ascii_case(b) } else { a == b };
        if same(&p, r) {
            return Some(String::new());
        }
        let head = p.get(..r.len() + 1)?;
        if !same(head, &format!("{r}/")) {
            return None;
        }
        rest = &p[r.len() + 1..];
    }
    let mut parts: Vec<&str> = Vec::new();
    for seg in rest.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            _ => parts.push(seg),
        }
    }
    Some(parts.join("/"))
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

    #[test]
    fn classifies_link_targets() {
        let web = |u: &str| Some(Target::Web(u.to_string()));
        let file = |p: &str| Some(Target::File(p.to_string()));
        assert_eq!(classify("https://github.com/x"), web("https://github.com/x"));
        assert_eq!(classify("/home/u/w/tyd/manage/sprint3-ticket-check-2026-12-25.md"), file("/home/u/w/tyd/manage/sprint3-ticket-check-2026-12-25.md"));
        assert_eq!(classify("docs/report.md"), file("docs/report.md"));
        assert_eq!(classify("./a b.md"), file("./a b.md"));
        assert_eq!(classify("../notes/x.md"), file("../notes/x.md"));
        assert_eq!(classify("report.md"), file("report.md"));
        assert_eq!(classify("/tmp/a%20b.md"), file("/tmp/a b.md"));
        assert_eq!(classify("src/main.rs:12"), file("src/main.rs"));
        assert_eq!(classify("src/main.rs:12:5"), file("src/main.rs"));
        assert_eq!(classify("src/main.rs#L3-L9"), file("src/main.rs"));
        assert_eq!(classify("Makefile:3"), file("Makefile"));
        assert_eq!(classify("file:///home/u/r.md"), file("/home/u/r.md"));
        assert_eq!(classify("FILE://localhost/home/u/r.md"), file("/home/u/r.md"));
        assert_eq!(classify("file:///C:/Users/u/r.md"), file("C:/Users/u/r.md"));
        assert_eq!(classify("C:\\Users\\u\\r.md"), file("C:\\Users\\u\\r.md"));
        assert_eq!(classify("C:/x.md:4"), file("C:/x.md"));
    }

    #[test]
    fn other_targets_are_no_links() {
        for bad in [
            "",
            "#section",
            "javascript:alert(1)",
            "JavaScript:alert(1)",
            "data:text/html,x",
            "mailto:a@b.c",
            "vscode://file/x",
            "ms-settings:",
            "file://otherhost/share/x.md",
            "file:relative",
            "//host/share/x",
            "\\\\host\\share\\x.exe",
            "~/notes.md",
            "/tmp/a%0a.md",
            "/tmp/a%zz.md",
            "/tmp/a\u{0}b",
            "/tmp/dir/",
            "%2F%2Fhost/x",
        ] {
            assert_eq!(classify(bad), None, "{bad:?}");
        }
        assert!(!is_link("javascript:x") && is_link("/a.md") && is_link("https://a.io"));
        assert!(opens_on_plain_click("https://a.io") && !opens_on_plain_click("/a.md"));
        assert_eq!(file_path(&format!("/{}", "a".repeat(5000))), None);
    }

    #[test]
    fn paths_under_the_root() {
        assert_eq!(under_root("/home/u/w/a/b.md", "/home/u/w").as_deref(), Some("a/b.md"));
        assert_eq!(under_root("/home/u/w", "/home/u/w/").as_deref(), Some(""));
        assert_eq!(under_root("/home/u/wx/b.md", "/home/u/w"), None);
        assert_eq!(under_root("/etc/passwd", "/home/u/w"), None);
        assert_eq!(under_root("a/./b/../c.md", "/r").as_deref(), Some("a/c.md"));
        assert_eq!(under_root("../x.md", "/r"), None);
        assert_eq!(under_root("/r/a/../../x.md", "/r"), None);
        assert_eq!(under_root("c:\\Users\\U\\w\\a.md", "C:\\Users\\u\\w").as_deref(), Some("a.md"));
        assert_eq!(under_root("/R/a.md", "/r"), None);
        assert!(is_absolute("/a") && is_absolute("C:\\a") && !is_absolute("a/b") && !is_absolute("C:a"));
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

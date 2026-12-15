//! A text file as the viewer holds it: its lines (split once, off the UI
//! thread), the widest one (which sizes the list's horizontal scroll), the
//! matches of a find and the text a selection covers. Lines are shown with
//! tabs expanded; selection columns are byte offsets into the shown line.

use std::ops::Range;

pub const TAB: usize = 4;

pub struct Doc {
    /// The lines as shown: tabs expanded, no line ending.
    pub lines: Vec<String>,
    /// The line with the most characters (the list measures it).
    pub widest: usize,
}

/// A line with each tab expanded to the next stop.
pub fn expand_tabs(line: &str) -> String {
    if !line.contains('\t') {
        return line.to_string();
    }
    let mut out = String::with_capacity(line.len() + 8);
    let mut col = 0;
    for c in line.chars() {
        if c == '\t' {
            let n = TAB - col % TAB;
            out.extend(std::iter::repeat_n(' ', n));
            col += n;
        } else {
            out.push(c);
            col += 1;
        }
    }
    out
}

impl Doc {
    pub fn new(text: &str) -> Doc {
        let mut lines: Vec<String> = text.split('\n').map(|l| expand_tabs(l.strip_suffix('\r').unwrap_or(l))).collect();
        // A file ending in a newline has no empty last line to show.
        if lines.len() > 1 && lines.last().is_some_and(|l| l.is_empty()) {
            lines.pop();
        }
        let widest = lines.iter().enumerate().max_by_key(|(_, l)| l.chars().count()).map(|(i, _)| i).unwrap_or(0);
        Doc { lines, widest }
    }

    /// Where `q` occurs (case folded when it has no capital), at most
    /// `cap` matches: (line, byte range).
    pub fn find(&self, q: &str, cap: usize) -> Vec<(usize, Range<usize>)> {
        if q.is_empty() {
            return Vec::new();
        }
        let fold = !q.chars().any(char::is_uppercase);
        let needle = if fold { q.to_lowercase() } else { q.to_string() };
        let mut out = Vec::new();
        for (i, line) in self.lines.iter().enumerate() {
            // Lowercasing can change byte lengths (rare letters): such a
            // line is searched as it is.
            let lower;
            let hay = if fold {
                lower = line.to_lowercase();
                if lower.len() == line.len() { lower.as_str() } else { line.as_str() }
            } else {
                line.as_str()
            };
            let mut from = 0;
            while let Some(p) = hay[from..].find(&needle) {
                let s = from + p;
                out.push((i, s..s + needle.len()));
                if out.len() >= cap {
                    return out;
                }
                from = s + needle.len().max(1);
            }
        }
        out
    }

    /// The text from `a` to `b` ((line, byte), either order), lines joined
    /// with "\n".
    pub fn text_between(&self, a: (usize, usize), b: (usize, usize)) -> String {
        let (s, e) = if a <= b { (a, b) } else { (b, a) };
        if self.lines.is_empty() {
            return String::new();
        }
        let clamp = |(l, c): (usize, usize)| {
            let l = l.min(self.lines.len() - 1);
            let line = &self.lines[l];
            let mut c = c.min(line.len());
            while !line.is_char_boundary(c) {
                c -= 1;
            }
            (l, c)
        };
        let (s, e) = (clamp(s), clamp(e));
        if s.0 == e.0 {
            return self.lines[s.0][s.1..e.1].to_string();
        }
        let mut out = self.lines[s.0][s.1..].to_string();
        for l in &self.lines[s.0 + 1..e.0] {
            out.push('\n');
            out.push_str(l);
        }
        out.push('\n');
        out.push_str(&self.lines[e.0][..e.1]);
        out
    }

    /// The selected bytes of line `l` for a selection from `a` to `b`.
    pub fn selected_in(&self, l: usize, a: (usize, usize), b: (usize, usize)) -> Option<Range<usize>> {
        let (s, e) = if a <= b { (a, b) } else { (b, a) };
        if s == e || l < s.0 || l > e.0 {
            return None;
        }
        let len = self.lines.get(l)?.len();
        let start = if l == s.0 { s.1.min(len) } else { 0 };
        let end = if l == e.0 { e.1.min(len) } else { len };
        // An empty line inside the selection still shows it (one space).
        (start < end || (l != e.0)).then_some(start..end)
    }
}

/// Layers of styled ranges (each layer may overlap the others) as the
/// sorted, disjoint ranges a text run list takes, a later layer merged over
/// an earlier one where they overlap.
pub fn segments<T: Clone>(layers: &[(Range<usize>, T)], merge: impl Fn(&T, &T) -> T) -> Vec<(Range<usize>, T)> {
    let mut cuts: Vec<usize> = layers.iter().filter(|(r, _)| r.start < r.end).flat_map(|(r, _)| [r.start, r.end]).collect();
    cuts.sort_unstable();
    cuts.dedup();
    let mut out: Vec<(Range<usize>, T)> = Vec::new();
    for w in cuts.windows(2) {
        let (s, e) = (w[0], w[1]);
        let mut style: Option<T> = None;
        for (r, t) in layers {
            if r.start <= s && e <= r.end {
                style = Some(match style {
                    Some(prev) => merge(&prev, t),
                    None => t.clone(),
                });
            }
        }
        if let Some(t) = style {
            out.push((s..e, t));
        }
    }
    out
}

/// The word around byte `c` of `line` (a double click).
pub fn word_at(line: &str, c: usize) -> Range<usize> {
    let is_word = |ch: char| ch.is_alphanumeric() || ch == '_';
    let c = c.min(line.len());
    let start = line[..c].char_indices().rev().take_while(|(_, ch)| is_word(*ch)).last().map(|(i, _)| i).unwrap_or(c);
    let end = line[c..].char_indices().find(|(_, ch)| !is_word(*ch)).map(|(i, _)| c + i).unwrap_or(line.len());
    start..end
}

/// "1.2 MB" for a byte count.
pub fn size_label(n: u64) -> String {
    match n {
        n if n < 1024 => format!("{n} B"),
        n if n < 1024 * 1024 => format!("{:.1} KB", n as f64 / 1024.0),
        n => format!("{:.1} MB", n as f64 / (1024.0 * 1024.0)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_lines_and_expands_tabs() {
        let d = Doc::new("a\tb\r\n\tccc\nwide line here\n");
        assert_eq!(d.lines, ["a   b", "    ccc", "wide line here"]);
        assert_eq!(d.widest, 2);
        assert_eq!(Doc::new("").lines, [""]);
        assert_eq!(expand_tabs("ab\tc"), "ab  c");
    }

    #[test]
    fn finds_matches_case_folded_unless_capitals() {
        let d = Doc::new("Foo foo\nbar FOO");
        assert_eq!(d.find("foo", 100), vec![(0, 0..3), (0, 4..7), (1, 4..7)]);
        assert_eq!(d.find("Foo", 100), vec![(0, 0..3)]);
        assert_eq!(d.find("foo", 2).len(), 2);
        assert!(d.find("", 10).is_empty());
    }

    #[test]
    fn copies_a_selection() {
        let d = Doc::new("hello\nwörld\nend");
        assert_eq!(d.text_between((0, 1), (0, 4)), "ell");
        assert_eq!(d.text_between((1, 5), (0, 3)), "lo\nwörl");
        assert_eq!(d.text_between((1, 99), (0, 3)), "lo\nwörld");
        assert_eq!(d.text_between((0, 0), (2, 99)), "hello\nwörld\nend");
        // A byte inside ö is moved to its start.
        assert_eq!(d.text_between((1, 0), (1, 2)), "w");
        assert_eq!(d.selected_in(1, (0, 3), (2, 1)), Some(0..6));
        assert_eq!(d.selected_in(2, (0, 3), (2, 1)), Some(0..1));
        assert_eq!(d.selected_in(0, (1, 0), (2, 1)), None);
    }

    #[test]
    fn merges_overlapping_layers() {
        let layers = vec![(0..10, "k"), (2..4, "m"), (3..12, "s")];
        let got = segments(&layers, |a, b| if a.len() >= b.len() { a } else { b });
        assert_eq!(got.iter().map(|(r, _)| r.clone()).collect::<Vec<_>>(), [0..2, 2..3, 3..4, 4..10, 10..12]);
        let cat = segments(&[(0..4, "a".to_string()), (2..6, "b".to_string())], |a, b| format!("{a}{b}"));
        assert_eq!(cat, vec![(0..2, "a".into()), (2..4, "ab".into()), (4..6, "b".into())]);
        assert!(segments::<u8>(&[(3..3, 1)], |a, _| *a).is_empty());
    }

    #[test]
    fn words_and_sizes() {
        assert_eq!(word_at("let foo_bar = 1", 6), 4..11);
        assert_eq!(word_at("a  b", 2), 2..2);
        assert_eq!(size_label(10), "10 B");
        assert_eq!(size_label(2048), "2.0 KB");
        assert_eq!(size_label(5 * 1024 * 1024), "5.0 MB");
    }
}

//! What Files' VS Code keys work out, apart from drawing: the files opened
//! in turn (Alt+Left/Alt+Right go back and forward through them) and the
//! line Go to line (Ctrl+G) reads, and what the path keys act on.

/// At most this many files are kept to go back to.
const HISTORY_CAP: usize = 50;

/// The files opened, oldest first, and which one is shown.
#[derive(Default, Debug)]
pub struct History {
    paths: Vec<String>,
    at: usize,
}

impl History {
    /// A file opened. Opening the file shown is no step; one opened after
    /// going back drops the files ahead of it, as in VS Code.
    pub fn push(&mut self, path: &str) {
        if self.paths.get(self.at).is_some_and(|p| p == path) {
            return;
        }
        if !self.paths.is_empty() {
            self.paths.truncate(self.at + 1);
        }
        self.paths.push(path.to_string());
        if self.paths.len() > HISTORY_CAP {
            self.paths.remove(0);
        }
        self.at = self.paths.len() - 1;
    }

    /// The file before the one shown, now the one shown.
    pub fn back(&mut self) -> Option<String> {
        if self.at == 0 || self.paths.is_empty() {
            return None;
        }
        self.at -= 1;
        self.paths.get(self.at).cloned()
    }

    /// The file after the one shown (after going back), now the one shown.
    pub fn forward(&mut self) -> Option<String> {
        if self.at + 1 >= self.paths.len() {
            return None;
        }
        self.at += 1;
        self.paths.get(self.at).cloned()
    }

    /// Forgets every file (another folder is shown).
    pub fn clear(&mut self) {
        self.paths.clear();
        self.at = 0;
    }
}

/// The line (0-based) Go to line goes to: "42", or "42:7" as VS Code takes
/// it (the column is ignored: the viewer has no caret). Past the end means
/// the last line; 0 or nothing a number: None.
pub fn goto_line(input: &str, lines: usize) -> Option<usize> {
    let line = input.trim().trim_start_matches(':').split([':', ',']).next()?.trim();
    let n: usize = line.parse().ok()?;
    (n >= 1 && lines > 0).then(|| (n - 1).min(lines - 1))
}

/// The file or folder Copy path, Copy relative path and Open in editor act
/// on: the tree's row under the cursor while the tree has focus, else the
/// open file; either one when the other is not there.
pub fn subject<'a>(tree_focused: bool, cursor: Option<&'a str>, file: Option<&'a str>) -> Option<&'a str> {
    if tree_focused { cursor.or(file) } else { file.or(cursor) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn back_and_forward_walk_the_opened_files() {
        let mut h = History::default();
        assert_eq!(h.back(), None);
        h.push("a.rs");
        h.push("b.rs");
        h.push("b.rs");
        h.push("c.rs");
        assert_eq!(h.back().as_deref(), Some("b.rs"));
        // Opening what back showed is no new step.
        h.push("b.rs");
        assert_eq!(h.back().as_deref(), Some("a.rs"));
        assert_eq!(h.back(), None);
        assert_eq!(h.forward().as_deref(), Some("b.rs"));
        assert_eq!(h.forward().as_deref(), Some("c.rs"));
        assert_eq!(h.forward(), None);
        // A file opened after going back drops what was ahead.
        h.back();
        h.push("d.rs");
        assert_eq!(h.forward(), None);
        assert_eq!(h.back().as_deref(), Some("b.rs"));
        h.clear();
        assert_eq!(h.back(), None);
        assert_eq!(h.forward(), None);
    }

    #[test]
    fn history_keeps_the_last_files_only() {
        let mut h = History::default();
        for i in 0..HISTORY_CAP + 10 {
            h.push(&format!("f{i}"));
        }
        let mut n = 0;
        while h.back().is_some() {
            n += 1;
        }
        assert_eq!(n, HISTORY_CAP - 1);
        assert_eq!(h.paths[0], "f10");
    }

    #[test]
    fn the_subject_follows_focus() {
        assert_eq!(subject(true, Some("src"), Some("a.rs")), Some("src"));
        assert_eq!(subject(false, Some("src"), Some("a.rs")), Some("a.rs"));
        assert_eq!(subject(false, Some("src"), None), Some("src"));
        assert_eq!(subject(true, None, Some("a.rs")), Some("a.rs"));
        assert_eq!(subject(true, None, None), None);
    }

    #[test]
    fn go_to_line_reads_a_line_number() {
        assert_eq!(goto_line("1", 10), Some(0));
        assert_eq!(goto_line(" 7 ", 10), Some(6));
        assert_eq!(goto_line("7:12", 10), Some(6));
        assert_eq!(goto_line(":7", 10), Some(6));
        assert_eq!(goto_line("99", 10), Some(9));
        assert_eq!(goto_line("0", 10), None);
        assert_eq!(goto_line("x", 10), None);
        assert_eq!(goto_line("", 10), None);
        assert_eq!(goto_line("-3", 10), None);
        assert_eq!(goto_line("3", 0), None);
    }
}

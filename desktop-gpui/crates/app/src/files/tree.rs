//! The Files tree as rows: folders load when opened (files/tree, one level
//! at a time) and the open ones are flattened into the rows a virtual list
//! draws, so only the rows on screen cost anything.

use std::collections::{HashMap, HashSet};
use termote_client::files::{FileEntry, join_path};

/// One folder's listing as it stands.
#[derive(Clone, Debug, Default)]
pub enum Listing {
    #[default]
    Loading,
    Loaded { entries: Vec<FileEntry>, truncated: bool },
    Failed(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum RowKind {
    Dir { open: bool },
    File,
    /// A folder still loading, or one that failed (its message).
    Note(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// The path under the root ("/"-separated).
    pub path: String,
    pub name: String,
    pub depth: usize,
    pub kind: RowKind,
    pub sensitive: bool,
}

#[derive(Default)]
pub struct Tree {
    pub dirs: HashMap<String, Listing>,
    pub open: HashSet<String>,
}

/// Folders first, then names as people sort them (case folded).
pub fn sort_entries(entries: &mut [FileEntry]) {
    entries.sort_by(|a, b| b.is_dir().cmp(&a.is_dir()).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())).then_with(|| a.name.cmp(&b.name)));
}

impl Tree {
    /// Forgets every listing (the root moved, or the user refreshed); the
    /// open folders stay open and load again.
    pub fn clear(&mut self) {
        self.dirs.clear();
    }

    pub fn set(&mut self, dir: &str, mut listing: Listing) {
        if let Listing::Loaded { entries, .. } = &mut listing {
            sort_entries(entries);
        }
        self.dirs.insert(dir.to_string(), listing);
    }

    /// The folders open but not yet asked for: the caller loads them.
    pub fn wanted(&self) -> Vec<String> {
        let mut out: Vec<String> = std::iter::once(String::new()).chain(self.open.iter().cloned()).filter(|d| !self.dirs.contains_key(d)).collect();
        out.sort();
        out
    }

    /// The rows to draw. filter: only names containing it (case folded),
    /// with the folders leading to them, among what is loaded.
    pub fn rows(&self, filter: &str) -> Vec<Row> {
        let filter = filter.trim().to_lowercase();
        let mut out = Vec::new();
        self.walk("", 0, &filter, &mut out);
        out
    }

    /// Adds dir's rows; true when any matched the filter.
    fn walk(&self, dir: &str, depth: usize, filter: &str, out: &mut Vec<Row>) -> bool {
        let entries = match self.dirs.get(dir) {
            Some(Listing::Loaded { entries, truncated }) => {
                let mut any = false;
                for e in entries {
                    let path = join_path(dir, &e.name);
                    let hit = filter.is_empty() || e.name.to_lowercase().contains(filter);
                    if e.is_dir() {
                        let open = self.open.contains(&path) || (!filter.is_empty() && self.dirs.contains_key(&path));
                        let at = out.len();
                        out.push(Row { path: path.clone(), name: e.name.clone(), depth, kind: RowKind::Dir { open }, sensitive: e.sensitive });
                        let inner = open && self.walk(&path, depth + 1, filter, out);
                        if !(hit || inner) {
                            out.truncate(at);
                        }
                        any |= hit || inner;
                    } else if hit {
                        out.push(Row { path, name: e.name.clone(), depth, kind: RowKind::File, sensitive: e.sensitive });
                        any = true;
                    }
                }
                if *truncated && filter.is_empty() {
                    out.push(Row {
                        path: join_path(dir, "\u{0}more"),
                        name: String::new(),
                        depth,
                        kind: RowKind::Note("Only the first 5000 entries are listed.".into()),
                        sensitive: false,
                    });
                }
                return any;
            }
            Some(Listing::Failed(msg)) => msg.clone(),
            Some(Listing::Loading) | None => "Loading…".to_string(),
        };
        if filter.is_empty() {
            out.push(Row { path: join_path(dir, "\u{0}note"), name: String::new(), depth, kind: RowKind::Note(entries), sensitive: false });
        }
        false
    }
}

/// What a key does to the tree's cursor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Move {
    Up,
    Down,
    Left,
    Right,
    /// The first row (Home).
    First,
    /// The last row (End).
    Last,
}

/// What happens when the cursor (at `at`, if any) moves.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// The cursor goes to this row.
    To(usize),
    /// This folder opens or closes (the cursor stays).
    Toggle(String),
}

pub fn step(rows: &[Row], at: Option<usize>, m: Move) -> Option<Step> {
    let selectable = |i: usize| !matches!(rows[i].kind, RowKind::Note(_));
    let Some(at) = at.filter(|&i| i < rows.len()) else {
        return (0..rows.len()).find(|&i| selectable(i)).map(Step::To);
    };
    match m {
        Move::Down => (at + 1..rows.len()).find(|&i| selectable(i)).map(Step::To),
        Move::Up => (0..at).rev().find(|&i| selectable(i)).map(Step::To),
        Move::First => (0..rows.len()).find(|&i| selectable(i)).filter(|&i| i != at).map(Step::To),
        Move::Last => (0..rows.len()).rev().find(|&i| selectable(i)).filter(|&i| i != at).map(Step::To),
        Move::Right => match rows[at].kind {
            RowKind::Dir { open: false } => Some(Step::Toggle(rows[at].path.clone())),
            RowKind::Dir { open: true } => (at + 1 < rows.len() && rows[at + 1].depth > rows[at].depth && selectable(at + 1)).then_some(Step::To(at + 1)),
            _ => None,
        },
        Move::Left => match rows[at].kind {
            RowKind::Dir { open: true } => Some(Step::Toggle(rows[at].path.clone())),
            _ => (0..at).rev().find(|&i| rows[i].depth + 1 == rows[at].depth && matches!(rows[i].kind, RowKind::Dir { .. })).map(Step::To),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, dir: bool) -> FileEntry {
        FileEntry { name: name.into(), kind: if dir { "dir" } else { "file" }.into(), target: None, size: 0, sensitive: false }
    }

    fn sample() -> Tree {
        let mut t = Tree::default();
        t.set("", Listing::Loaded { entries: vec![entry("b.rs", false), entry("src", true), entry("A.md", false), entry("docs", true)], truncated: false });
        t.set("src", Listing::Loaded { entries: vec![entry("main.rs", false), entry("ui", true)], truncated: false });
        t.open.insert("src".into());
        t
    }

    fn names(rows: &[Row]) -> Vec<String> {
        rows.iter().map(|r| format!("{}{}", "  ".repeat(r.depth), if r.name.is_empty() { "…" } else { &r.name })).collect()
    }

    #[test]
    fn folders_first_and_open_ones_expanded() {
        let t = sample();
        assert_eq!(names(&t.rows("")), ["docs", "src", "  ui", "  main.rs", "A.md", "b.rs"]);
        // A folder opened but not loaded shows a loading row and is wanted.
        let mut t = sample();
        t.open.insert("docs".into());
        assert_eq!(names(&t.rows(""))[..2], ["docs".to_string(), "  …".to_string()]);
        assert_eq!(t.wanted(), ["docs"]);
    }

    #[test]
    fn filter_keeps_the_path_to_a_match() {
        let t = sample();
        assert_eq!(names(&t.rows("MAIN")), ["src", "  main.rs"]);
        assert_eq!(names(&t.rows("zzz")), Vec::<String>::new());
    }

    #[test]
    fn keys_move_open_and_close() {
        let t = sample();
        let rows = t.rows("");
        assert_eq!(step(&rows, None, Move::Down), Some(Step::To(0)));
        assert_eq!(step(&rows, Some(0), Move::Down), Some(Step::To(1)));
        assert_eq!(step(&rows, Some(0), Move::Up), None);
        // docs is closed: Right opens it; src is open: Right enters it, Left closes it.
        assert_eq!(step(&rows, Some(0), Move::Right), Some(Step::Toggle("docs".into())));
        assert_eq!(step(&rows, Some(1), Move::Right), Some(Step::To(2)));
        assert_eq!(step(&rows, Some(1), Move::Left), Some(Step::Toggle("src".into())));
        // Left on a file inside src goes to src.
        assert_eq!(step(&rows, Some(3), Move::Left), Some(Step::To(1)));
        // Left on a top-level file has no parent to go to.
        assert_eq!(step(&rows, Some(4), Move::Left), None);
        // Right on a file does nothing.
        assert_eq!(step(&rows, Some(3), Move::Right), None);
    }

    #[test]
    fn home_and_end_skip_notes() {
        let mut t = sample();
        // docs open but loading: its note row is not a place for the cursor.
        t.open.insert("docs".into());
        let rows = t.rows("");
        assert_eq!(step(&rows, Some(3), Move::First), Some(Step::To(0)));
        assert_eq!(step(&rows, Some(0), Move::First), None);
        assert_eq!(step(&rows, Some(0), Move::Last), Some(Step::To(rows.len() - 1)));
        assert_eq!(step(&rows, Some(rows.len() - 1), Move::Last), None);
        // With no cursor, any key puts it on the first row.
        assert_eq!(step(&rows, None, Move::Last), Some(Step::To(0)));
        // An open folder whose first row is a note: Right stays.
        assert_eq!(step(&rows, Some(0), Move::Right), None);
        // A filter leaves only the path to the match.
        let rows = t.rows("main");
        assert_eq!(step(&rows, Some(0), Move::Last), Some(Step::To(1)));
    }
}

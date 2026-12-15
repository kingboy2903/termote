//! The Git panel's pure part: the Changes list's groups and rows, what each
//! side offers, a diff flattened into drawn lines, and the PWA's wording
//! (changes-view.tsx, change-status.tsx, discard-change-dialog.tsx,
//! diff-viewer.tsx and their English messages).

use termote_client::git::{ChangeAction, ChangeEntry, FileDiff};

/// A side of a changed file: what a diff is opened for.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Side {
    pub path: String,
    pub orig: Option<String>,
    pub staged: bool,
}

impl Side {
    pub fn of(e: &ChangeEntry, staged: bool) -> Side {
        Side { path: e.path.clone(), orig: e.orig.clone(), staged }
    }
}

/// The entry of a side, matched as the server matches it (findEntry).
pub fn find_entry<'a>(entries: &'a [ChangeEntry], s: &Side) -> Option<&'a ChangeEntry> {
    entries.iter().find(|e| {
        e.path == s.path && e.orig == s.orig && if s.staged { !e.staged.is_empty() } else { !e.unstaged.is_empty() || e.conflict }
    })
}

/// A row of the list: a group's heading, or one side of a file under it.
#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    Group { label: &'static str, count: usize },
    Item { entry: usize, staged: bool, code: String },
}

/// The groups as the PWA shows them: Conflicts, Staged, Changes, Untracked
/// (a file staged and changed again shows in both, each opening its own
/// side); empty groups are left out. filter keeps entries whose path (or a
/// rename's source) holds it, without case.
pub fn rows(entries: &[ChangeEntry], filter: &str) -> Vec<Row> {
    let needle = filter.trim().to_lowercase();
    let keep = |e: &ChangeEntry| {
        needle.is_empty() || e.path.to_lowercase().contains(&needle) || e.orig.as_ref().is_some_and(|o| o.to_lowercase().contains(&needle))
    };
    let mut groups: [(&'static str, Vec<Row>); 4] =
        [("Conflicts", Vec::new()), ("Staged", Vec::new()), ("Changes", Vec::new()), ("Untracked", Vec::new())];
    for (i, e) in entries.iter().enumerate().filter(|(_, e)| keep(e)) {
        if e.conflict {
            groups[0].1.push(Row::Item { entry: i, staged: false, code: "U".into() });
            continue;
        }
        if !e.staged.is_empty() {
            groups[1].1.push(Row::Item { entry: i, staged: true, code: e.staged.clone() });
        }
        if e.unstaged == "?" {
            groups[3].1.push(Row::Item { entry: i, staged: false, code: "?".into() });
        } else if !e.unstaged.is_empty() {
            groups[2].1.push(Row::Item { entry: i, staged: false, code: e.unstaged.clone() });
        }
    }
    let mut out = Vec::new();
    for (label, items) in groups {
        if !items.is_empty() {
            out.push(Row::Group { label, count: items.len() });
            out.extend(items);
        }
    }
    out
}

/// Past this many entries the list gets a filter box.
pub const FILTER_MIN: usize = 15;

/// What a side offers: only what the server takes for its letter (no
/// conflict, type change or intent to add), nothing to a view-only device;
/// discard only where the server keeps a trash.
pub fn actions_of(e: &ChangeEntry, staged: bool, read_only: bool, can_discard: bool) -> Vec<ChangeAction> {
    if read_only || e.conflict {
        return Vec::new();
    }
    if staged {
        return if !e.staged.is_empty() && "MADRC".contains(e.staged.as_str()) { vec![ChangeAction::Unstage] } else { Vec::new() };
    }
    if e.unstaged.is_empty() || !"MD?".contains(e.unstaged.as_str()) {
        return Vec::new();
    }
    if can_discard { vec![ChangeAction::Stage, ChangeAction::Discard] } else { vec![ChangeAction::Stage] }
}

/// The tone of a status letter, as change-status.tsx colours it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Ok,
    Danger,
    Warn,
    Info,
}

pub fn tone(code: &str) -> Tone {
    match code {
        "A" | "?" => Tone::Ok,
        "D" => Tone::Danger,
        "U" => Tone::Warn,
        _ => Tone::Info,
    }
}

/// The file's directory and name ("a/b/c.rs" → ("a/b", "c.rs")).
pub fn split_path(path: &str) -> (&str, &str) {
    match path.rfind('/') {
        Some(i) => (&path[..i], &path[i + 1..]),
        None => ("", path),
    }
}

/// A line of a drawn diff.
#[derive(Clone, Debug, PartialEq)]
pub enum LineKind {
    /// A hunk's header; its index among the diff's hunks.
    Hunk(usize),
    Ctx,
    Add,
    Del,
    /// "(no newline at end of file)" after the line that has none.
    NoNewline,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DrawnLine {
    pub kind: LineKind,
    pub old: Option<u32>,
    pub new: Option<u32>,
    pub text: String,
}

/// A diff as drawn: one line per row (a list draws only the rows shown), its
/// hunks' ids for their actions, and the longest row (the list's width).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DrawnDiff {
    pub lines: Vec<DrawnLine>,
    pub hunk_ids: Vec<Option<String>>,
    pub longest: usize,
}

/// Tabs as 4 columns, and characters that hide or reorder text shown
/// (bidi controls, zero-width marks) as ⟨U+…⟩, like every text of a file.
fn shown_text(s: &str) -> String {
    let s = s.replace('\t', "    ");
    crate::chat_view::visible_unsafe(s.trim_end_matches(['\r', '\n']))
}

/// Flattens a diff's hunks into drawn lines.
pub fn draw_diff(d: &FileDiff) -> DrawnDiff {
    let mut out = DrawnDiff::default();
    let mut longest = 0usize;
    for (i, h) in d.hunks.iter().flatten().enumerate() {
        out.hunk_ids.push(h.id.clone());
        out.lines.push(DrawnLine { kind: LineKind::Hunk(i), old: None, new: None, text: h.header.clone() });
        for l in &h.lines {
            let kind = match l.kind.as_str() {
                "add" => LineKind::Add,
                "del" => LineKind::Del,
                _ => LineKind::Ctx,
            };
            let text = shown_text(&l.text);
            let width = text.chars().count();
            if width > longest {
                longest = width;
                out.longest = out.lines.len();
            }
            out.lines.push(DrawnLine { kind, old: l.old, new: l.new, text });
            if l.no_newline {
                out.lines.push(DrawnLine { kind: LineKind::NoNewline, old: None, new: None, text: "(no newline at end of file)".into() });
            }
        }
    }
    out
}

/// Why a diff shows no lines, or what to say above them, as the PWA says it.
pub fn diff_notes(d: &FileDiff) -> Vec<&'static str> {
    let mut notes = Vec::new();
    if d.conflict {
        notes.push("Unresolved conflict: the file as it is now");
    }
    match d.reason.as_deref() {
        Some("too-large") => notes.push("Too large to preview"),
        Some(_) => notes.push("Not previewable (special file or larger than 1 MiB)"),
        None => {}
    }
    if d.binary {
        notes.push("Binary file changed");
    } else if d.reason.is_none() && d.hunks.as_ref().is_none_or(|h| h.is_empty()) {
        notes.push("No content changes");
    }
    if d.truncated {
        notes.push("Diff truncated at 1 MiB");
    }
    notes
}

/// Why the server would not stage, unstage or discard it, by its code
/// (APPLY_REFUSED).
pub fn apply_refused(code: &str) -> Option<&'static str> {
    Some(match code {
        "stale_hunk" => "The file changed since the diff was read; it was read again",
        "changed" => "The file changed since it was read",
        "not_changed" => "No longer changed",
        "index_locked" => "Another git command holds the index. Try again",
        "filtered" => "This file goes through a git filter (such as LFS); use the terminal",
        "conflict" => "Resolve the conflict in the terminal first",
        "unsupported" => "This change can't be applied here; use the terminal",
        "hunk_unsupported" => "This change can only be applied to the whole file",
        "too_large" => "Too large to discard here; use the terminal",
        "busy" => "Too many writes at once. Try again",
        "sensitive" => "This file may contain secrets",
        "view_only" => "View only",
        "trash_unavailable" => "Discarding is not available on this server",
        "not_editable" => "This file can't be written from here",
        "permission" => "The server can't write this file",
        "not_directory" => "A folder on that path is now a file",
        "storage_full" => "The host's disk or quota is full",
        _ => return None,
    })
}

/// The codes after which the list and the diff are read again: what the
/// user saw is not what is there (APPLY_STALE).
pub fn apply_stale(code: &str) -> bool {
    matches!(code, "stale_hunk" | "changed" | "not_changed")
}

/// Why the list could not be read (filesError, changesError).
pub fn changes_error(status: u16, code: Option<&str>) -> &'static str {
    match status {
        503 => "git took too long; trying again",
        501 => "Not supported by this backend",
        404 => "Directory not found",
        403 if code == Some("view_only") => "View only: files show in a git repository only",
        403 => "This directory can't be shown",
        _ => "Could not read the changes",
    }
}

/// Why a diff could not be read.
pub fn diff_error(status: u16) -> &'static str {
    match status {
        404 => "No longer changed",
        403 => "This file can't be shown",
        _ => "Could not load the diff",
    }
}

/// The discard box's wording: its title, what happens, and its button
/// (discard-change-dialog.tsx).
pub fn discard_words(e: &ChangeEntry, hunk: bool) -> (String, &'static str, &'static str) {
    let name = split_path(&e.path).1;
    let untracked = e.unstaged == "?";
    let deleted = e.unstaged == "D";
    let title = if hunk {
        "Discard this change?".to_string()
    } else if untracked {
        format!("Delete {name}?")
    } else if deleted {
        format!("Restore {name}?")
    } else {
        format!("Discard changes in {name}?")
    };
    let what = if deleted {
        "The file comes back as the index has it."
    } else if untracked {
        "The file goes to Termote's trash; Undo puts it back."
    } else {
        "The current file goes to Termote's trash; Undo puts it back."
    };
    let button = if untracked {
        "Delete"
    } else if deleted {
        "Restore"
    } else {
        "Discard"
    };
    (title, what, button)
}

/// Whether a discard of the whole file sends the file's hash: a hunk or a
/// deleted file is checked by the server against the file itself.
pub fn discard_needs_hash(e: &ChangeEntry, hunk: bool) -> bool {
    !hunk && e.unstaged != "D"
}

/// The notice after a discard: (text, offers Undo).
pub fn discarded_notice(e: &ChangeEntry, trash_id: Option<&str>, permanent: bool) -> (String, bool) {
    let name = split_path(&e.path).1;
    if permanent {
        (format!("Deleted {name} permanently"), false)
    } else if trash_id.is_none() {
        (format!("Restored {name}"), false)
    } else if e.unstaged == "?" {
        (format!("Deleted {name}"), true)
    } else {
        (format!("Discarded changes in {name}"), true)
    }
}

/// The label of a side's action on the whole file, a hunk (from 1) or a
/// named row.
pub fn action_label(a: ChangeAction, hunk: Option<usize>) -> String {
    match (a, hunk) {
        (ChangeAction::Stage, None) => "Stage file".into(),
        (ChangeAction::Unstage, None) => "Unstage file".into(),
        (ChangeAction::Discard, None) => "Discard file".into(),
        (ChangeAction::Stage, Some(n)) => format!("Stage change {n}"),
        (ChangeAction::Unstage, Some(n)) => format!("Unstage change {n}"),
        (ChangeAction::Discard, Some(n)) => format!("Discard change {n}"),
    }
}

/// How often the list is read while the panel shows, and after n failures
/// in a row (5 s · 2^(n-1), at most a minute).
pub fn poll_delay_ms(failures: u32) -> u64 {
    if failures == 0 { 5000 } else { (5000u64 << (failures - 1).min(4)).min(60_000) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use termote_client::git::{DiffHunk, DiffLine};

    fn e(path: &str, staged: &str, unstaged: &str) -> ChangeEntry {
        ChangeEntry { path: path.into(), staged: staged.into(), unstaged: unstaged.into(), ..Default::default() }
    }

    #[test]
    fn groups_and_filter() {
        let mut c = e("c.rs", "U", "U");
        c.conflict = true;
        let entries = vec![e("a.rs", "M", "M"), e("new.txt", "", "?"), e("src/b.rs", "", "D"), c];
        let r = rows(&entries, "");
        let labels: Vec<_> = r.iter().filter_map(|r| if let Row::Group { label, count } = r { Some((*label, *count)) } else { None }).collect();
        assert_eq!(labels, [("Conflicts", 1), ("Staged", 1), ("Changes", 2), ("Untracked", 1)]);
        // a.rs shows staged and not staged, each its own side.
        assert_eq!(r[3], Row::Item { entry: 0, staged: true, code: "M".into() });
        assert!(r.contains(&Row::Item { entry: 0, staged: false, code: "M".into() }));
        let f = rows(&entries, " SRC/ ");
        assert_eq!(f, [Row::Group { label: "Changes", count: 1 }, Row::Item { entry: 2, staged: false, code: "D".into() }]);
        assert!(rows(&entries, "zzz").is_empty());
        assert_eq!(find_entry(&entries, &Side::of(&entries[0], true)).map(|e| e.path.as_str()), Some("a.rs"));
        assert!(find_entry(&entries, &Side { path: "new.txt".into(), orig: None, staged: true }).is_none());
    }

    #[test]
    fn actions_follow_the_letter_and_role() {
        use ChangeAction::*;
        assert_eq!(actions_of(&e("a", "M", ""), true, false, true), [Unstage]);
        assert_eq!(actions_of(&e("a", "", "M"), false, false, true), [Stage, Discard]);
        assert_eq!(actions_of(&e("a", "", "?"), false, false, false), [Stage]);
        assert!(actions_of(&e("a", "", "T"), false, false, true).is_empty());
        assert!(actions_of(&e("a", "", "M"), false, true, true).is_empty());
        let mut c = e("a", "U", "U");
        c.conflict = true;
        assert!(actions_of(&c, false, false, true).is_empty());
    }

    #[test]
    fn diff_lines_numbers_and_notes() {
        let d = FileDiff {
            hunks: Some(vec![DiffHunk {
                header: "@@ -1,2 +1,2 @@".into(),
                id: Some("h1".into()),
                lines: vec![
                    DiffLine { kind: "ctx".into(), old: Some(1), new: Some(1), text: "a\tb".into(), no_newline: false },
                    DiffLine { kind: "del".into(), old: Some(2), new: None, text: "old".into(), no_newline: false },
                    DiffLine { kind: "add".into(), old: None, new: Some(2), text: "a much longer line\u{202e}".into(), no_newline: true },
                ],
            }]),
            ..Default::default()
        };
        let dd = draw_diff(&d);
        assert_eq!(dd.lines.len(), 5);
        assert_eq!(dd.lines[0].kind, LineKind::Hunk(0));
        assert_eq!(dd.lines[1].text, "a    b");
        assert_eq!((dd.lines[2].kind.clone(), dd.lines[2].old, dd.lines[2].new), (LineKind::Del, Some(2), None));
        assert_eq!(dd.lines[3].text, "a much longer line⟨U+202E⟩");
        assert_eq!(dd.lines[4].kind, LineKind::NoNewline);
        assert_eq!((dd.longest, dd.hunk_ids.clone()), (3, vec![Some("h1".to_string())]));
        assert!(diff_notes(&d).is_empty());
        let b = FileDiff { binary: true, truncated: true, ..Default::default() };
        assert_eq!(diff_notes(&b), ["Binary file changed", "Diff truncated at 1 MiB"]);
        let t = FileDiff { reason: Some("too-large".into()), ..Default::default() };
        assert_eq!(diff_notes(&t), ["Too large to preview"]);
        assert_eq!(diff_notes(&FileDiff { hunks: Some(vec![]), ..Default::default() }), ["No content changes"]);
    }

    #[test]
    fn wording_and_backoff() {
        assert_eq!(discard_words(&e("x/a.rs", "", "?"), false), ("Delete a.rs?".into(), "The file goes to Termote's trash; Undo puts it back.", "Delete"));
        assert_eq!(discard_words(&e("a.rs", "", "D"), false).2, "Restore");
        assert_eq!(discard_words(&e("a.rs", "", "M"), true).0, "Discard this change?");
        assert!(discard_needs_hash(&e("a", "", "M"), false) && !discard_needs_hash(&e("a", "", "D"), false) && !discard_needs_hash(&e("a", "", "M"), true));
        assert_eq!(discarded_notice(&e("a.rs", "", "M"), Some("t"), false), ("Discarded changes in a.rs".into(), true));
        assert_eq!(discarded_notice(&e("a.rs", "", "D"), None, false), ("Restored a.rs".into(), false));
        assert_eq!(apply_refused("index_locked"), Some("Another git command holds the index. Try again"));
        assert!(apply_refused("nope").is_none() && apply_stale("changed"));
        assert_eq!(changes_error(403, Some("view_only")), "View only: files show in a git repository only");
        assert_eq!((poll_delay_ms(0), poll_delay_ms(1), poll_delay_ms(2), poll_delay_ms(9)), (5000, 5000, 10000, 60000));
        assert_eq!(action_label(ChangeAction::Discard, Some(2)), "Discard change 2");
        assert_eq!(split_path("a/b/c.rs"), ("a/b", "c.rs"));
    }
}

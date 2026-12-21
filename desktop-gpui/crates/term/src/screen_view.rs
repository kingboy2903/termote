//! A full-screen view an agent opens for a slash command (Claude Code's
//! /mcp, /hooks, /permissions, /config, /status…), read off the screen's
//! text so the Chat can show it: its title, its lines and rows, the row the
//! pointer is on and the keys its footer names. Also the output a command
//! prints under its own line (/context, /agents…), and the part of the
//! screen a live copy shows.
//!
//! Only a view the agent waits on is one: under Claude Code's frame (a row
//! of '▔' across the pane), ending with a line of key hints that says what
//! Esc does, and nothing after it. Output in the conversation has no such
//! frame and no such footer.

/// A view on screen.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScreenView {
    pub title: String,
    /// The tabs a tabbed view lists beside its title ("Status", "Config"…).
    pub tabs: Vec<String>,
    /// The lines under the title, blank ones kept (one for a run of them).
    pub lines: Vec<ViewLine>,
    /// The line of the row the pointer is on, when exactly one is marked.
    pub selected: Option<usize>,
    /// The footer's hints, in order.
    pub hints: Vec<Hint>,
    /// A search box: what is typed goes to it, in the terminal.
    pub search: bool,
    /// Rows above or below are off the screen ("↓ 18 more").
    pub more: bool,
}

/// One line of a view.
#[derive(Clone, Debug, PartialEq)]
pub struct ViewLine {
    pub kind: LineKind,
    /// The mark a row starts with (✔, ✘, →…), apart from its text.
    pub mark: Option<char>,
    /// A box to tick ("[ ]", "[✔]"): Enter or Space changes something.
    pub checkbox: bool,
    /// Its text in its columns (what the screen parts with two spaces or
    /// more): a name, then what is said of it.
    pub cells: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LineKind {
    Blank,
    Text,
    /// A group's name in a list (mcp's "claude.ai", hooks' "PreToolUse").
    Header,
    /// A row the pointer can be on.
    Row,
    /// A row's wrapped or second line, further in.
    Detail,
}

/// "enter to view" → { key: "enter", action: "view" }.
#[derive(Clone, Debug, PartialEq)]
pub struct Hint {
    pub key: String,
    pub action: String,
}

/// Which row a click is for: the view's title, the row's text and which of
/// the rows with that text it is.
#[derive(Clone, Debug, PartialEq)]
pub struct RowTarget {
    pub title: String,
    pub text: String,
    pub nth: usize,
}

/// What to do next to bring the pointer to a row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Arrived,
    Up,
    Down,
    /// The view or the row is gone: nothing more is sent.
    Lost,
}

impl ViewLine {
    /// The row's text as the screen shows it, without the mark.
    pub fn text(&self) -> String {
        self.cells.join("  ")
    }
}

impl ScreenView {
    /// What a key does here, as the footer says it.
    pub fn action(&self, key: &str) -> Option<&str> {
        self.hints.iter().find(|h| h.key == key || h.key.split('/').any(|k| k == key)).map(|h| h.action.as_str())
    }

    /// What Esc does ("close", "go back", "cancel").
    pub fn esc(&self) -> &str {
        self.action("esc").unwrap_or("close")
    }

    /// The rows, by their lines, in order.
    pub fn rows(&self) -> Vec<usize> {
        (0..self.lines.len()).filter(|&i| self.lines[i].kind == LineKind::Row).collect()
    }

    /// A click on the row at line `i` moves the pointer there and presses
    /// Enter: only in the views known to only show something there, never
    /// on a row whose text someone wrote and Enter acts on (a session to
    /// resume, a point to rewind to). Where Enter views (Claude Code's
    /// "enter to view"): the MCP servers' list, a server's tools and the
    /// hooks. Where it selects: a server's page, and there only its rows
    /// "View tools" and "Back", as they are written. A row that changes a
    /// setting, signs out or ticks a box is not clicked from the Chat.
    pub fn opens(&self, i: usize) -> bool {
        let Some(line) = self.lines.get(i).filter(|l| l.kind == LineKind::Row && !l.checkbox) else { return false };
        if self.selected.is_none() {
            return false;
        }
        match self.action("enter") {
            Some("view" | "view details" | "expand") => self.views_only(),
            Some("select") => self.mcp_server_page() && line.mark.is_none() && matches!(line.text().as_str(), "View tools" | "Back"),
            _ => false,
        }
    }

    /// A view where Enter only shows what a row is: Claude Code's MCP
    /// servers, a server's tools, its hooks.
    fn views_only(&self) -> bool {
        self.title == "MCP servers" || self.title.starts_with("Tools for ") || self.title == "Hooks"
    }

    /// An MCP server's page: "MCP server" under its name, then its status.
    fn mcp_server_page(&self) -> bool {
        let mut text = self.lines.iter().filter(|l| l.kind == LineKind::Text);
        text.next().is_some_and(|l| l.text() == "MCP server") && self.lines.iter().any(|l| l.kind == LineKind::Text && l.cells.first().is_some_and(|c| c == "Status:"))
    }

    /// The target of a click on the row at line `i`.
    pub fn target(&self, i: usize) -> Option<RowTarget> {
        let line = self.lines.get(i).filter(|l| l.kind == LineKind::Row)?;
        let key = row_key(line);
        let nth = self.rows().into_iter().take_while(|&j| j != i).filter(|&j| row_key(&self.lines[j]) == key).count();
        Some(RowTarget { title: self.title.clone(), text: key, nth })
    }

    /// The same view: what moving the pointer changes is not looked at.
    pub fn same_view(&self, other: &ScreenView) -> bool {
        self.title == other.title && self.tabs == other.tabs && self.hints == other.hints
    }

    /// The text of the row the pointer is on.
    pub fn selected_text(&self) -> Option<String> {
        self.selected.and_then(|i| self.lines.get(i)).map(row_key)
    }
}

/// What a key button's key needs the screen to still show when it goes:
/// the same view (its title, tabs and footer) with the pointer on the same
/// row, or, for a live copy, the same lines. Anything else and the key is
/// not sent.
#[derive(Clone, Debug, PartialEq)]
pub enum ScreenCheck {
    View { title: String, tabs: Vec<String>, hints: Vec<Hint>, selected: Option<String> },
    Live(u64),
    /// A numbered menu (the model picker's effort keys): the same question,
    /// wherever its cursor is and whatever its effort line says.
    Menu(crate::Choices),
    /// A screen waiting for Enter only: the same lines.
    Confirm(crate::Confirm),
}

impl ScreenCheck {
    pub fn of_view(v: &ScreenView) -> ScreenCheck {
        ScreenCheck::View { title: v.title.clone(), tabs: v.tabs.clone(), hints: v.hints.clone(), selected: v.selected_text() }
    }

    /// The screen still shows what the card showed.
    pub fn matches(&self, screen: &str) -> bool {
        match (self, screen_view(screen)) {
            (ScreenCheck::View { title, tabs, hints, selected }, Some(v)) => &v.title == title && &v.tabs == tabs && &v.hints == hints && &v.selected_text() == selected,
            (ScreenCheck::Live(fp), None) => live_fingerprint(screen) == *fp,
            (ScreenCheck::Menu(menu), _) => crate::screen_choices(screen).is_some_and(|c| c.same_question(menu)),
            (ScreenCheck::Confirm(c), _) => crate::confirm_screen(screen).as_ref() == Some(c),
            _ => false,
        }
    }
}

fn row_key(l: &ViewLine) -> String {
    match l.mark {
        Some(m) => format!("{m} {}", l.text()),
        None => l.text(),
    }
}

/// The next key towards `want` on the view as it is now.
pub fn view_step(now: &ScreenView, want: &RowTarget) -> Step {
    if now.title != want.title {
        return Step::Lost;
    }
    let rows = now.rows();
    let Some(at) = now.selected.and_then(|s| rows.iter().position(|&r| r == s)) else { return Step::Lost };
    let Some(to) = rows.iter().enumerate().filter(|(_, r)| row_key(&now.lines[**r]) == want.text).nth(want.nth).map(|(i, _)| i) else {
        return Step::Lost;
    };
    match to.cmp(&at) {
        std::cmp::Ordering::Equal => Step::Arrived,
        std::cmp::Ordering::Less => Step::Up,
        std::cmp::Ordering::Greater => Step::Down,
    }
}

/// The mark of a pointer row.
const POINTER: char = '❯';

/// The marks a row's state starts with.
/// (mcp's "→ Show unused connectors" turns "↓" once they show.)
const STATE_MARKS: &[char] = &['✔', '✓', '✘', '✗', '×', '◯', '○', '●', '◉', '△', '⚠', '→', '↓', '↑', '▸', '▾', '★', '◐', '◌', '⏸'];

/// A key's name as hints start with one.
fn is_key(word: &str) -> bool {
    let w = word.to_lowercase();
    ["ctrl+", "shift+", "alt+", "cmd+", "opt+"].iter().any(|m| w.starts_with(m) && w.len() > m.len())
        || matches!(w.as_str(), "enter" | "esc" | "escape" | "tab" | "space" | "backspace" | "/" | "?" | "pgup" | "pgdn" | "home" | "end")
        || (!w.is_empty() && w.chars().all(|c| matches!(c, '↑' | '↓' | '←' | '→' | '/' | 'j' | 'k' | 'h' | 'l')) && w.chars().any(|c| matches!(c, '↑' | '↓' | '←' | '→')))
        || (w.chars().count() == 1 && w.chars().all(|c| c.is_ascii_alphanumeric()))
        || (w.len() <= 3 && w.starts_with('f') && w[1..].chars().all(|c| c.is_ascii_digit()) && w.len() > 1)
}

/// The footer of a view: hints parted by " · ", each a key then what it
/// does ("↑/↓ to navigate · enter to view · esc to close"), Esc among them.
pub fn footer_hints(line: &str) -> Option<Vec<Hint>> {
    let line = line.trim();
    if line.is_empty() || line.chars().count() > 200 {
        return None;
    }
    let mut hints = Vec::new();
    for part in line.split(" · ").map(str::trim) {
        let part = part.strip_prefix("press ").unwrap_or(part);
        let mut words = part.split_whitespace();
        let key = words.next()?;
        if !is_key(key) {
            return None;
        }
        let rest: Vec<&str> = words.collect();
        let rest = if rest.first() == Some(&"to") { &rest[1..] } else { &rest[..] };
        if rest.is_empty() || rest.len() > 8 {
            return None;
        }
        let key = match key.to_lowercase().as_str() {
            "escape" => "esc".to_string(),
            k => k.to_string(),
        };
        hints.push(Hint { key, action: rest.join(" ") });
    }
    hints.iter().any(|h| h.key == "esc").then_some(hints)
}

/// A line drawn with `mark` only, at least 8 of it.
fn drawn_with(line: &str, mark: char) -> bool {
    let l = line.trim();
    l.chars().count() >= 8 && l.chars().all(|c| c == mark)
}

/// The columns of a line: parted by two spaces or more.
fn cells(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut spaces = 0;
    for c in text.trim().chars() {
        if c == ' ' {
            spaces += 1;
            continue;
        }
        if spaces >= 2 && !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        } else if spaces == 1 {
            cur.push(' ');
        }
        spaces = 0;
        cur.push(c);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn indent(line: &str) -> usize {
    line.chars().take_while(|c| *c == ' ').count()
}

/// A row's text without its mark: (mark, checkbox, rest).
fn split_mark(text: &str) -> (Option<char>, bool, &str) {
    let t = text.trim_start();
    let mut chars = t.chars();
    match chars.next() {
        Some('[') => {
            // "[ ]", "[x]", "[✔]": a box; "[Plugin]": a mark of a kind.
            let inner: String = t.chars().skip(1).take_while(|c| *c != ']').collect();
            if inner.chars().count() == 1 {
                let rest = t[t.find(']').map_or(t.len(), |i| i + 1)..].trim_start();
                return (None, true, rest);
            }
            (Some('['), false, t)
        }
        Some(c) if STATE_MARKS.contains(&c) && chars.next() == Some(' ') => (Some(c), false, t[c.len_utf8()..].trim_start()),
        Some(c) if matches!(c, '☐' | '☑' | '☒' | '◻' | '◼') => (None, true, t[c.len_utf8()..].trim_start()),
        _ => (None, false, t),
    }
}

/// Claude Code's full-screen view, when the screen ends with one: the last
/// '▔' rule, a title under it, and a footer of key hints, Esc among them, as
/// the last line. A view with no pointer row (/status, /help) has lines
/// only; one with more than one pointer (/memory's) has no row a click can
/// pick.
pub fn screen_view(screen: &str) -> Option<ScreenView> {
    let lines: Vec<&str> = screen.trim_end().lines().collect();
    let footer = lines.len().checked_sub(1)?;
    let hints = footer_hints(lines[footer])?;
    let from = footer.saturating_sub(80);
    let top = (from..footer).rev().find(|&i| drawn_with(lines[i], '▔'))?;
    // The frame starts at the pane's left edge.
    if lines[top].starts_with(' ') {
        return None;
    }
    let body = &lines[top + 1..footer];
    let first = body.iter().position(|l| !l.trim().is_empty())?;
    let title_line = body[first].trim();
    let mut title_cells = cells(title_line);
    let (title, tabs) = if title_cells.len() >= 3 { (title_cells.remove(0), title_cells) } else { (title_line.to_string(), Vec::new()) };
    let rest = &body[first + 1..];
    let pointers: Vec<usize> = (0..rest.len()).filter(|&i| rest[i].trim_start().starts_with(POINTER)).collect();
    let mut view = ScreenView { title, tabs, hints, ..Default::default() };
    // The columns rows start at: right of the pointer, and right of a mark
    // where rows have one and the others leave its place blank.
    let mut row_cols: Vec<usize> = Vec::new();
    let mut marked = false;
    if let [p] = pointers.as_slice() {
        let line = rest[*p];
        let col = indent(line) + 2;
        let after = line.trim_start()[POINTER.len_utf8()..].trim_start_matches([' ', '\u{a0}']);
        let (mark, _, _) = split_mark(after);
        // Rows with marks: the pointer's has one, or most at its column do.
        let at_col: Vec<&str> = rest.iter().filter(|l| indent(l) == col).map(|l| l.trim_start()).collect();
        let with_mark = at_col.iter().filter(|l| split_mark(l).0.is_some()).count();
        marked = mark.is_some() || after.starts_with('[') || (at_col.len() >= 2 && with_mark * 2 > at_col.len());
        row_cols.push(col);
        if marked {
            row_cols.push(col + 2);
        }
    }
    for (i, raw) in rest.iter().enumerate() {
        let text = raw.trim_end();
        let trimmed = text.trim_start();
        if trimmed.is_empty() {
            if view.lines.last().is_some_and(|l| l.kind != LineKind::Blank) {
                view.lines.push(ViewLine { kind: LineKind::Blank, mark: None, checkbox: false, cells: Vec::new() });
            }
            continue;
        }
        // "↓ 18 more", "↑ 3 more", a scroll mark at a line's end.
        if (trimmed.starts_with('↓') || trimmed.starts_with('↑')) && trimmed.contains("more") && trimmed.chars().count() < 24 {
            view.more = true;
            continue;
        }
        let (text, cut) = match text.strip_suffix(['↓', '↑']) {
            Some(t) if t.ends_with("  ") || t.trim().is_empty() => (t.trim_end(), true),
            _ => (text, false),
        };
        view.more |= cut;
        let trimmed = text.trim_start();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with('⌕') {
            view.search = true;
            continue;
        }
        if trimmed.chars().all(|c| matches!(c, '─' | '━' | '╌' | '═')) {
            continue;
        }
        let pointer = pointers.len() == 1 && pointers[0] == i;
        let at = indent(text);
        let content = if trimmed.starts_with(POINTER) { trimmed[POINTER.len_utf8()..].trim_start_matches([' ', '\u{a0}']) } else { trimmed };
        let (mark, checkbox, plain) = split_mark(content);
        let kind = if pointer {
            LineKind::Row
        } else if row_cols.contains(&at) {
            if marked && at == row_cols[0] && mark.is_none() && !checkbox { LineKind::Header } else { LineKind::Row }
        } else if row_cols.first().is_some_and(|c| at > *c) && view.lines.iter().rev().find(|l| l.kind != LineKind::Blank).is_some_and(|l| matches!(l.kind, LineKind::Row | LineKind::Detail)) {
            LineKind::Detail
        } else {
            LineKind::Text
        };
        let (mark, checkbox, plain) = if matches!(kind, LineKind::Row) { (mark, checkbox, plain) } else { (None, false, content) };
        if pointer {
            view.selected = Some(view.lines.len());
        }
        view.lines.push(ViewLine { kind, mark: mark.filter(|m| *m != '['), checkbox, cells: cells(plain) });
    }
    while view.lines.last().is_some_and(|l| l.kind == LineKind::Blank) {
        view.lines.pop();
    }
    Some(view)
}

/// A line that is `command` as Claude Code shows it sent ("❯ /context").
fn is_echo(line: &str, command: &str) -> bool {
    let l = line.trim_end();
    l.strip_prefix(POINTER).map(|r| r.trim_start_matches([' ', '\u{a0}'])) == Some(command)
}

/// How many lines on the screen are `command` as sent: an earlier run's
/// still there, before a new one is drawn.
pub fn command_echoes(screen: &str, command: &str) -> usize {
    let command = command.trim();
    screen.lines().filter(|l| is_echo(l, command)).count()
}

/// The output Claude Code printed under the last line that is `command` as
/// sent ("❯ /context", then "⎿  Context usage" and the lines under it), once
/// all of it is on the screen and it is the conversation's last: the input
/// box's top edge follows it. None while it is not, under a later message,
/// or for a command that printed nothing there.
pub fn command_output(screen: &str, command: &str) -> Option<String> {
    let command = command.trim();
    if command.is_empty() || command.contains('\n') {
        return None;
    }
    let lines: Vec<&str> = screen.lines().collect();
    let at = lines.iter().rposition(|l| is_echo(l, command))?;
    let first = lines.get(at + 1)?.strip_prefix("  ⎿")?;
    let mut out = vec![first.trim_start_matches([' ', '\u{a0}']).trim_end().to_string()];
    let mut ended = false;
    for l in &lines[at + 2..] {
        if !l.is_empty() && !l.starts_with(' ') {
            // The input box's top edge: nothing came after it.
            ended = l.starts_with('─');
            break;
        }
        let spaces = indent(l).min(5);
        out.push(l[spaces..].trim_end().to_string());
    }
    while out.last().is_some_and(|l| l.is_empty()) {
        out.pop();
    }
    let text = out.join("\n");
    (ended && !text.trim().is_empty()).then_some(text)
}

/// Another agent's panel (Codex's /status, a side panel): the screen's last
/// line is a footer of key hints with Esc among them and two hints or more,
/// and no composer line ("› ") is in the last lines. Only a live copy is
/// shown of it.
pub fn panel_footer(screen: &str) -> bool {
    let lines: Vec<&str> = screen.trim_end().lines().collect();
    let Some(last) = lines.last() else { return false };
    // A side panel draws its footer at the right of a column rule.
    let tail = last.rsplit('│').next().unwrap_or(last);
    let hints = footer_hints(tail).is_some_and(|h| h.len() >= 2);
    let composer = lines.iter().rev().take(8).any(|l| l.trim_start().starts_with("› ") || l.trim() == "›");
    hints && !composer
}

/// The lines of a live copy, as one number: a key button's key goes only
/// while the screen still shows them (ScreenCheck::Live).
pub fn live_fingerprint(screen: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let lines: Vec<String> = screen.lines().map(|l| l.trim_end().to_string()).collect();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    lines[live_lines(&lines, LIVE_MAX)].hash(&mut h);
    h.finish()
}

/// The most lines a live copy shows.
pub const LIVE_MAX: usize = 40;

/// The lines a live copy of the screen shows: from Claude Code's frame
/// down, else the last `max` lines, without blank ones at either end.
pub fn live_lines(screen: &[String], max: usize) -> std::ops::Range<usize> {
    let mut end = screen.len();
    while end > 0 && screen[end - 1].trim().is_empty() {
        end -= 1;
    }
    let from = end.saturating_sub(max.max(1));
    let mut start = (from..end).rev().find(|&i| drawn_with(&screen[i], '▔')).map_or(from, |i| i + 1);
    while start < end && screen[start].trim().is_empty() {
        start += 1;
    }
    start..end
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> String {
        std::fs::read_to_string(format!("{}/fixtures/slash/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
    }

    fn texts(v: &ScreenView, kind: LineKind) -> Vec<String> {
        v.lines.iter().filter(|l| l.kind == kind).map(|l| l.text()).collect()
    }

    #[test]
    fn mcp_list() {
        for name in ["mcp.txt", "mcp-narrow.txt"] {
            let v = screen_view(&fixture(name)).unwrap();
            assert_eq!(v.title, "MCP servers", "{name}");
            assert_eq!(v.esc(), "close");
            assert_eq!(v.action("enter"), Some("view"));
            assert_eq!(texts(&v, LineKind::Header), ["sample.io", "Other MCPs"], "{name}");
            let rows = v.rows();
            assert_eq!(rows.len(), 12, "{name}");
            let sel = &v.lines[v.selected.unwrap()];
            assert_eq!(sel.mark, Some('✔'));
            assert!(sel.cells[0].starts_with("sample.io Ledger D"), "{:?}", sel.cells);
            assert!(sel.cells[1].ends_with("tools"));
            // The row with the arrow, and the counts of each.
            let unused = v.lines.iter().find(|l| l.mark == Some('→')).unwrap();
            assert!(unused.cells[0].starts_with("Show unused connect") && unused.cells[1] == "15 hidden", "{:?}", unused.cells);
            assert!(rows.iter().all(|&r| v.opens(r)));
            assert!(!v.search);
        }
        let wide = screen_view(&fixture("mcp.txt")).unwrap();
        assert_eq!(wide.lines[0].text(), "26 servers");
        assert!(wide.lines.iter().any(|l| l.kind == LineKind::Text && l.text().starts_with("Learn more")));
        assert_eq!(wide.hints[0], Hint { key: "↑/↓".into(), action: "navigate".into() });
    }

    #[test]
    fn mcp_unused_connectors_shown() {
        let v = screen_view(&fixture("mcp-unused.txt")).unwrap();
        assert_eq!(texts(&v, LineKind::Header), ["sample.io", "Other MCPs"]);
        assert_eq!(v.rows().len(), 27);
        let sel = &v.lines[v.selected.unwrap()];
        assert_eq!((sel.mark, sel.cells[0].as_str()), (Some('↓'), "Show unused connectors"));
        assert_eq!(v.lines.iter().filter(|l| l.mark == Some('⚠')).count(), 15);
    }

    #[test]
    fn mcp_server_and_its_tools() {
        for name in ["mcp-server.txt", "mcp-server-narrow.txt"] {
            let v = screen_view(&fixture(name)).unwrap();
            assert_eq!(v.title, "sample.io Ledger Docs");
            assert_eq!(v.esc(), "go back");
            let rows: Vec<String> = v.rows().iter().map(|&r| v.lines[r].text()).collect();
            assert_eq!(rows, ["View tools", "Clear authentication", "Reconnect", "Disable in this project", "Back"], "{name}");
            // Enter selects: only the rows that show or go back are clicked.
            let opens: Vec<bool> = v.rows().iter().map(|&r| v.opens(r)).collect();
            assert_eq!(opens, [true, false, false, false, true]);
            assert!(v.lines.iter().any(|l| l.kind == LineKind::Text && l.cells == ["Status:", "✔ connected"]));
        }
        for name in ["mcp-tools.txt", "mcp-tools-narrow.txt"] {
            let v = screen_view(&fixture(name)).unwrap();
            assert_eq!(v.title, "Tools for sample.io Ledger Docs");
            assert_eq!(v.rows().len(), 9);
            assert_eq!(v.lines[v.rows()[1]].cells, ["Read content", "read-only"]);
            assert!(v.rows().iter().all(|&r| v.opens(r)));
        }
    }

    #[test]
    fn hooks_groups_and_rows() {
        let v = screen_view(&fixture("hooks.txt")).unwrap();
        assert_eq!(v.title, "Hooks");
        let headers = texts(&v, LineKind::Header);
        assert_eq!(headers[0], "PreToolUse  before tool execution");
        assert!(headers.contains(&"All events".to_string()));
        assert_eq!(v.rows().len(), 6);
        assert!(v.lines[v.selected.unwrap()].cells[0].starts_with("[Plugin] node"));
    }

    #[test]
    fn views_without_rows_to_click() {
        // Tabs, lines only.
        let s = screen_view(&fixture("status.txt")).unwrap();
        assert_eq!((s.title.as_str(), s.tabs.as_slice()), ("Settings", ["Status", "Config", "Usage", "Stats"].map(String::from).as_slice()));
        assert_eq!(s.selected, None);
        assert!(s.lines.iter().any(|l| l.cells == ["Email:", "user@example.com"]));
        assert_eq!(s.action("←/→"), Some("switch"));
        let h = screen_view(&fixture("help.txt")).unwrap();
        assert_eq!(h.title, "Help");
        assert!(h.rows().is_empty());
        // Two pointers (a toggle and the list): no row is clicked.
        let m = screen_view(&fixture("memory.txt")).unwrap();
        assert_eq!(m.selected, None);
        assert!(m.lines.iter().all(|l| l.kind != LineKind::Row));
        // Settings: Enter toggles; no row opens.
        let c = screen_view(&fixture("config.txt")).unwrap();
        assert!(c.more && c.search);
        assert!(c.rows().iter().all(|&r| !c.opens(r)));
        assert_eq!(c.lines[c.selected.unwrap()].cells, ["Auto-compact", "on"]);
        // Boxes to tick: plugins to install.
        let p = screen_view(&fixture("plugin.txt")).unwrap();
        assert!(p.more && p.search && !p.rows().is_empty());
        assert!(p.rows().iter().all(|&r| p.lines[r].checkbox && !p.opens(r)));
        for name in ["permissions.txt", "resume.txt", "theme.txt", "export.txt", "effort.txt", "tasks.txt", "ide.txt"] {
            let v = screen_view(&fixture(name)).unwrap_or_else(|| panic!("{name}"));
            assert!(v.rows().iter().all(|&r| !v.opens(r)), "{name}");
        }
        assert_eq!(screen_view(&fixture("export.txt")).unwrap().rows().len(), 2);
        // A theme's rows leave its mark's place blank.
        let t = screen_view(&fixture("theme.txt")).unwrap();
        assert_eq!(t.rows().len(), 8);
        assert!(t.search == false && t.lines.iter().any(|l| l.kind == LineKind::Text && l.text().starts_with("Syntax theme")));
    }

    #[test]
    fn a_hook_shown() {
        let v = screen_view(&fixture("hook-detail.txt")).unwrap();
        assert_eq!((v.title.as_str(), v.esc()), ("Command hook", "go back"));
        assert!(v.rows().is_empty() && v.selected.is_none());
        assert!(v.lines.iter().any(|l| l.text() == "node ${CLAUDE_PLUGIN_ROOT}/hooks/sample-start.mjs"));
        assert!(!v.lines.iter().any(|l| l.text().starts_with('╌')));
    }

    #[test]
    fn a_view_taller_than_the_pane_has_no_footer() {
        // /usage scrolled: its footer is off the screen.
        assert_eq!(screen_view(&fixture("usage.txt")), None);
        assert_eq!(screen_view(&fixture("release-notes.txt")), None);
    }

    #[test]
    fn output_and_other_screens_are_no_view() {
        for name in ["out-agents.txt", "out-context.txt", "out-diff.txt", "out-copy.txt", "out-color.txt", "codex-status.txt", "codex-mcp.txt", "codex-permissions.txt"] {
            assert_eq!(screen_view(&fixture(name)), None, "{name}");
        }
        let mcp = fixture("mcp.txt");
        // Anything under the footer: the view is not the last thing.
        assert_eq!(screen_view(&format!("{mcp}\n● Done.\n")), None);
        assert_eq!(screen_view(&format!("{mcp}\n──────\n❯ \n──────\n")), None);
        // No frame, or one indented (a quote of it in the conversation).
        assert_eq!(screen_view(&mcp.replace('▔', "")), None);
        assert_eq!(screen_view(&mcp.replace("▔▔▔▔▔▔▔▔▔▔", "  ▔▔▔▔▔▔▔▔")), None);
        // A footer that is no row of keys, or says nothing of Esc.
        assert_eq!(screen_view(&mcp.replace("esc to close", "and then close")), None);
        assert_eq!(screen_view(&mcp.replace(" · esc to close", "")), None);
        assert_eq!(screen_view("▔▔▔▔▔▔▔▔▔▔\n  Title\n  text\n  The tea is ready · esc to close\n"), None);
    }

    #[test]
    fn footers() {
        assert!(footer_hints("↑/↓ to navigate · enter to view · esc to close").is_some());
        assert!(footer_hints("ctrl+a to show all projects · ctrl+b to only show current branch · esc to close").is_some());
        assert!(footer_hints("esc to close").is_some());
        assert!(footer_hints("←/→ tabs · ↑/↓/j/k select · c copy all · u usage settings · esc close").is_some());
        assert!(footer_hints("↓ to navigate · ←/→ to switch · / to search · esc to close").is_some());
        assert!(footer_hints("Press enter to continue").is_none());
        assert!(footer_hints("Bought milk · esc to close").is_none());
        assert!(footer_hints("enter to view").is_none());
    }

    /// A list Claude Code draws under its frame: `title`, rows the user
    /// wrote, and `footer`.
    fn list(title: &str, rows: &[&str], footer: &str) -> String {
        let mut s = format!("● Done.\n\n{}\n  {title}\n\n", "▔".repeat(40));
        for (i, r) in rows.iter().enumerate() {
            s.push_str(&format!("  {} {r}\n", if i == 0 { '❯' } else { ' ' }));
        }
        s.push_str(&format!("\n  {footer}\n"));
        s
    }

    #[test]
    fn rows_someone_wrote_are_never_clicked() {
        // Sessions to resume, points to rewind to: Enter acts on them,
        // whatever their text says.
        for footer in ["↑/↓ to navigate · enter to select · esc to cancel", "↑/↓ to navigate · enter to view · esc to close"] {
            for title in ["Resume Session", "Rewind", "Background tasks", "Tools", "MCP server"] {
                let v = screen_view(&list(title, &["Show me the failing tests", "View the logs again", "Back", "View tools"], footer)).unwrap();
                assert_eq!(v.rows().len(), 4, "{title}");
                assert!(v.rows().iter().all(|&r| !v.opens(r)), "{title} / {footer}");
            }
        }
        // The known views stay clickable.
        assert!(screen_view(&list("MCP servers", &["✔ a  3 tools", "✔ b  2 tools"], "↑/↓ to navigate · enter to view · esc to close")).is_some_and(|v| v.rows().iter().all(|&r| v.opens(r))));
        // A server's page: only "View tools" and "Back", as written.
        let page = fixture("mcp-server.txt").replace("View tools", "View tools now").replace("    Back", "    Back to the list");
        let v = screen_view(&page).unwrap();
        assert!(v.rows().iter().all(|&r| !v.opens(r)));
        // Its "Back" on a page that is no server's: not clicked.
        let other = fixture("mcp-server.txt").replace("  MCP server\n", "  A session\n");
        let v = screen_view(&other).unwrap();
        assert!(v.rows().iter().all(|&r| !v.opens(r)));
    }

    #[test]
    fn a_key_goes_only_to_the_screen_the_card_shows() {
        let mcp = fixture("mcp.txt");
        let v = screen_view(&mcp).unwrap();
        let check = ScreenCheck::of_view(&v);
        assert!(check.matches(&mcp));
        // The pointer moved meanwhile: the key would act on another row.
        let rows = v.rows();
        let second = v.lines[rows[1]].cells[0].clone();
        let mut lines: Vec<String> = mcp.replacen("  ❯ ✔", "    ✔", 1).lines().map(String::from).collect();
        let row = lines.iter().position(|l| l.contains(&second)).unwrap();
        lines[row] = lines[row].replacen("    ✔", "  ❯ ✔", 1);
        assert!(!check.matches(&lines.join("\n")));
        // Another view with the same title (/status's and /config's are
        // both "Settings"): its tabs or footer differ.
        let status = fixture("status.txt");
        let config = fixture("config.txt");
        let (sv, cv) = (screen_view(&status).unwrap(), screen_view(&config).unwrap());
        assert_eq!(sv.title, cv.title);
        assert!(!ScreenCheck::of_view(&sv).matches(&config));
        assert!(!ScreenCheck::of_view(&cv).matches(&status));
        // The view closed.
        assert!(!check.matches(&fixture("out-context.txt")));
        // A live copy: the same lines only, and no view.
        let usage = fixture("usage.txt");
        let live = ScreenCheck::Live(live_fingerprint(&usage));
        assert!(live.matches(&usage));
        assert!(!live.matches(&format!("{usage}\n● Working…")));
        assert!(!live.matches(&mcp));
        assert!(!ScreenCheck::Live(live_fingerprint(&mcp)).matches(&mcp), "a view is checked as a view");
    }

    #[test]
    fn echoes_of_a_command() {
        let s = fixture("out-color.txt");
        assert_eq!(command_echoes(&s, "/color"), 1);
        assert_eq!(command_echoes(&format!("{s}\n❯ /color\n"), " /color "), 2);
        assert_eq!(command_echoes(&s, "/context"), 0);
        assert_eq!(command_echoes("❯ please run /color\n", "/color"), 0);
    }

    #[test]
    fn steps_to_a_row() {
        let v = screen_view(&fixture("mcp.txt")).unwrap();
        let rows = v.rows();
        let target = v.target(rows[3]).unwrap();
        assert_eq!(view_step(&v, &target), Step::Down);
        assert_eq!(view_step(&v, &v.target(rows[0]).unwrap()), Step::Arrived);
        // The pointer moved there in the terminal.
        let moved = fixture("mcp.txt").replacen("  ❯ ✔", "    ✔", 1);
        let mut lines: Vec<String> = moved.lines().map(String::from).collect();
        let row = lines.iter().position(|l| l.contains(&v.lines[rows[3]].cells[0])).unwrap();
        lines[row] = lines[row].replacen("    ✔", "  ❯ ✔", 1);
        let moved = screen_view(&lines.join("\n")).unwrap();
        assert_eq!(view_step(&moved, &target), Step::Arrived);
        assert_eq!(view_step(&moved, &v.target(rows[0]).unwrap()), Step::Up);
        // Another view: lost, nothing sent.
        let other = screen_view(&fixture("mcp-server.txt")).unwrap();
        assert_eq!(view_step(&other, &target), Step::Lost);
        assert!(v.target(0).is_none(), "a line of text is no target");
    }

    #[test]
    fn command_outputs() {
        let ctx = command_output(&fixture("out-context.txt"), "/context").unwrap();
        assert!(ctx.starts_with("Context usage\n"), "{ctx}");
        assert!(ctx.contains("Free space") && ctx.ends_with("/context all to expand"), "{ctx}");
        let agents = command_output(&fixture("out-agents.txt"), "/agents").unwrap();
        assert!(agents.starts_with("The /agents wizard has been removed.\n\nAsk Claude"), "{agents}");
        assert!(agents.contains("\n  • .claude/agents/"), "{agents}");
        assert_eq!(command_output(&fixture("out-color.txt"), "/color").unwrap(), "Session color set to: orange");
        assert!(command_output(&fixture("out-diff.txt"), "/diff").unwrap().starts_with("The diff panel shows git changes"));
        assert!(command_output(&fixture("out-copy.txt"), "/copy").unwrap().contains("\nAlso written to /tmp/claude/response.md"));
        // Another command, or its output still printing (nothing under it yet).
        assert_eq!(command_output(&fixture("out-context.txt"), "/agents"), None);
        let s = fixture("out-color.txt");
        let cut = &s[..s.find("────").unwrap()];
        assert_eq!(command_output(cut, "/color"), None);
        // The command typed in a message, not run.
        assert_eq!(command_output("❯ please run /color\n  ⎿  Session color set to: orange\n───\n", "/color"), None);
        // A view open: no output.
        assert_eq!(command_output(&fixture("mcp.txt"), "/mcp"), None);
        // An earlier run, under a later message.
        let later = fixture("out-color.txt").replacen("────", "● Sure.\n\n────", 1);
        assert_eq!(command_output(&later, "/color"), None);
    }

    #[test]
    fn panels() {
        assert!(panel_footer(&fixture("codex-status.txt")));
        assert!(!panel_footer(&fixture("codex-mcp.txt")));
        assert!(!panel_footer(&fixture("out-context.txt")));
        assert!(panel_footer(&fixture("mcp.txt")));
    }

    #[test]
    fn live_copy_lines() {
        let s: Vec<String> = fixture("mcp.txt").lines().map(String::from).collect();
        let r = live_lines(&s, 40);
        assert_eq!(s[r.start].trim(), "MCP servers");
        assert!(s[r.end - 1].contains("esc to close"));
        let plain: Vec<String> = (1..=50).map(|i| format!("line {i}")).chain(["".into(), "".into()]).collect();
        assert_eq!(live_lines(&plain, 30), 20..50);
    }
}

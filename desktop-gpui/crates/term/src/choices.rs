//! The numbered menu a terminal program draws (an agent's question, a
//! trust or sign-in screen), read off the screen's text so a click can pick
//! an option: what the server's dialog reader does for the dialogs it
//! knows, for any other numbered menu.

/// A menu on screen: its question, its options in order and the one the
/// program has highlighted.
#[derive(Clone, Debug, PartialEq)]
pub struct Choices {
    pub title: String,
    pub options: Vec<String>,
    /// The option the cursor is on (0-based), when the screen marks one.
    pub selected: Option<usize>,
}

/// The marks a menu draws before the highlighted option.
const MARKS: [char; 7] = ['›', '>', '❯', '▶', '→', '●', '➜'];

/// "  › 2. No, exit" → (true, 2, "No, exit"); a line that is no option → None.
fn option_line(line: &str) -> Option<(bool, u32, String)> {
    let s = strip_frame(line);
    let (marked, s) = match s.chars().next() {
        Some(c) if MARKS.contains(&c) => (true, s[c.len_utf8()..].trim_start()),
        _ => (false, s),
    };
    let digits: String = s.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() || digits.len() > 2 {
        return None;
    }
    let rest = &s[digits.len()..];
    let rest = rest.strip_prefix('.').or_else(|| rest.strip_prefix(')'))?;
    if !rest.starts_with(' ') {
        return None;
    }
    let label = rest.trim();
    if label.is_empty() {
        return None;
    }
    Some((marked, digits.parse().ok()?, label.to_string()))
}

/// A line without the box a dialog is drawn in.
fn strip_frame(line: &str) -> &str {
    line.trim().trim_matches(|c: char| matches!(c, '│' | '┃' | '|' | '║')).trim()
}

/// The last numbered menu on screen: options 1, 2, 3… in order (other
/// lines, such as an option's wrapped text, may sit between them), at
/// least two of them, within the screen's last 40 lines.
pub fn screen_choices(screen: &str) -> Option<Choices> {
    let lines: Vec<&str> = screen.lines().collect();
    let from = lines.len().saturating_sub(40);
    let mut best: Option<(usize, Vec<(usize, bool, String)>)> = None;
    let mut run: Vec<(usize, bool, String)> = Vec::new();
    let mut run_start = 0;
    let mut gap = 0;
    for (i, line) in lines.iter().enumerate().skip(from) {
        match option_line(line) {
            Some((marked, n, label)) if n as usize == run.len() + 1 => {
                if run.is_empty() {
                    run_start = i;
                }
                run.push((i, marked, label));
                gap = 0;
            }
            Some((marked, 1, label)) => {
                // A new menu starts.
                if run.len() >= 2 {
                    best = Some((run_start, std::mem::take(&mut run)));
                }
                run = vec![(i, marked, label)];
                run_start = i;
                gap = 0;
            }
            _ if !run.is_empty() => {
                gap += 1;
                if gap > 3 {
                    if run.len() >= 2 {
                        best = Some((run_start, std::mem::take(&mut run)));
                    }
                    run.clear();
                    gap = 0;
                }
            }
            _ => {}
        }
    }
    if run.len() >= 2 {
        best = Some((run_start, run));
    }
    let (start, run) = best?;
    let title = lines[from.min(start)..start]
        .iter()
        .rev()
        .map(|l| strip_frame(l))
        .find(|l| !l.is_empty() && !l.chars().all(|c| matches!(c, '─' | '━' | '═' | '-' | '╭' | '╮' | '╰' | '╯' | '┌' | '┐' | '└' | '┘')))
        .unwrap_or("")
        .to_string();
    let selected = run.iter().position(|(_, marked, _)| *marked);
    Some(Choices { title, options: run.into_iter().map(|(_, _, l)| l).collect(), selected })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_style_menu() {
        let screen = "some output\n\n  Do you trust the files in this folder?\n\n› 1. Yes, continue\n  2. No, quit\n\n  Press enter to continue";
        let c = screen_choices(screen).unwrap();
        assert_eq!(c.title, "Do you trust the files in this folder?");
        assert_eq!(c.options, ["Yes, continue", "No, quit"]);
        assert_eq!(c.selected, Some(0));
    }

    #[test]
    fn boxed_menu_with_wrapped_option_and_mark_below() {
        let screen = "╭──────────╮\n│ Allow this command? │\n│  1. Yes │\n│    and more text │\n│ ❯ 2. Yes, always │\n│  3) No │\n╰──────────╯";
        let c = screen_choices(screen).unwrap();
        assert_eq!(c.title, "Allow this command?");
        assert_eq!(c.options.len(), 3);
        assert_eq!(c.selected, Some(1));
    }

    #[test]
    fn the_last_menu_wins_and_lists_are_not_menus() {
        // A numbered list in old output, then the live menu.
        let screen = "1. first step\n2. second step\nsomething\nnothing\nmore\nlines\nPick one\n> 1. A\n  2. B";
        let c = screen_choices(screen).unwrap();
        assert_eq!(c.options, ["A", "B"]);
        assert_eq!(c.title, "Pick one");
        assert!(screen_choices("just text\n1. only one").is_none());
        assert!(screen_choices("version 1.2 is out\n2024. a year").is_none());
    }
}

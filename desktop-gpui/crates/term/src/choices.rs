//! The numbered menu a terminal program draws (an agent's question, a
//! trust or sign-in screen), read off the screen's text so a click can pick
//! an option: what the server's dialog reader does for the dialogs it
//! knows, for any other numbered menu.

/// A menu on screen: its question (a title line and the lines under it),
/// its options in order and the one the program has highlighted.
#[derive(Clone, Debug, PartialEq)]
pub struct Choices {
    pub title: String,
    pub body: String,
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

/// A line that only draws a box's edge or a rule.
fn is_rule(line: &str) -> bool {
    let l = strip_frame(line);
    !l.is_empty() && l.chars().all(|c| matches!(c, '─' | '━' | '═' | '-' | '╭' | '╮' | '╰' | '╯' | '┌' | '┐' | '└' | '┘'))
}

/// How far a line is indented (in characters, after a box's edge).
fn indent(line: &str) -> usize {
    let l = line.trim_start();
    let inside = l.strip_prefix(['│', '┃', '║']).unwrap_or(l);
    let lead = if inside.len() == l.len() { line.chars().count() - l.chars().count() } else { 0 };
    lead + inside.chars().take_while(|c| c.is_whitespace()).count()
}

/// One option as read: its line, whether it is marked, its label and the
/// indent its text starts at (where wrapped lines continue).
struct Opt {
    line: usize,
    marked: bool,
    label: String,
    text_indent: usize,
}

fn opt(i: usize, line: &str, marked: bool, label: String) -> Opt {
    // The label's own column: a wrapped line of it starts there (or
    // further in), a line further out is something else.
    let lead = indent(line);
    let before_label = strip_frame(line).find(label.as_str()).map(|b| strip_frame(line)[..b].chars().count()).unwrap_or(0);
    Opt { line: i, marked, label, text_indent: lead + before_label }
}

/// The last numbered menu on screen: options 1, 2, 3… in order, at least
/// two of them, within the screen's last 40 lines. An option's wrapped
/// lines (further in, up to the next option or a blank line) join its
/// label; a hint under the menu after a blank line ("enter continue · esc
/// skip") is no option. The text block above the options is the question:
/// its first line the title, the rest the body.
pub fn screen_choices(screen: &str) -> Option<Choices> {
    let lines: Vec<&str> = screen.lines().collect();
    let from = lines.len().saturating_sub(40);
    let mut best: Option<Vec<Opt>> = None;
    let mut run: Vec<Opt> = Vec::new();
    let mut gap = 0;
    // The last option still takes wrapped lines (none blank between).
    let mut open = false;
    for (i, line) in lines.iter().enumerate().skip(from) {
        match option_line(line) {
            Some((marked, n, label)) if n as usize == run.len() + 1 => {
                run.push(opt(i, line, marked, label));
                gap = 0;
                open = true;
            }
            Some((marked, 1, label)) => {
                // A new menu starts.
                if run.len() >= 2 {
                    best = Some(std::mem::take(&mut run));
                }
                run = vec![opt(i, line, marked, label)];
                gap = 0;
                open = true;
            }
            _ if !run.is_empty() => {
                let text = strip_frame(line);
                let last = run.last_mut().expect("run is not empty");
                if open && !text.is_empty() && !is_rule(line) && indent(line) >= last.text_indent.max(1) {
                    last.label.push(' ');
                    last.label.push_str(text);
                    continue;
                }
                if text.is_empty() {
                    open = false;
                }
                gap += 1;
                if gap > 3 {
                    if run.len() >= 2 {
                        best = Some(std::mem::take(&mut run));
                    }
                    run.clear();
                    gap = 0;
                    open = false;
                }
            }
            _ => {}
        }
    }
    if run.len() >= 2 {
        best = Some(run);
    }
    let run = best?;
    let start = run[0].line;
    // The question: the text block right above the options, skipping the
    // blank lines between, up to a blank line, a box's edge or 4 lines.
    let mut block: Vec<&str> = Vec::new();
    let mut bounded = false;
    for l in lines[from.min(start)..start].iter().rev() {
        let text = strip_frame(l);
        if text.is_empty() || is_rule(l) {
            if block.is_empty() && !is_rule(l) {
                continue;
            }
            bounded = true;
            break;
        }
        if block.len() == 4 {
            break;
        }
        block.push(text);
    }
    // Fewer than 4 lines before the screen's top: the whole block.
    bounded = bounded || block.len() < 4;
    block.reverse();
    // A block cut at 4 lines may be output, not the question: only its
    // last line is taken then.
    let (title, body) = if bounded || block.len() <= 1 {
        let mut it = block.into_iter();
        (it.next().unwrap_or("").to_string(), it.collect::<Vec<_>>().join("\n"))
    } else {
        (block.last().copied().unwrap_or("").to_string(), String::new())
    };
    let selected = run.iter().position(|o| o.marked);
    // Columns a menu lines up (a name, then its note) read as one line.
    let options = run.into_iter().map(|o| o.label.split_whitespace().collect::<Vec<_>>().join(" ")).collect();
    Some(Choices { title, body, options, selected })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_update_menu() {
        // Codex 0.175's update screen, as the terminal shows it.
        let screen = "\n  Update available · 0.175.0 → 0.177.4\n  Release notes: https://github.com/openai/codex/releases/latest\n\n› 1. Update now (runs `sh -c 's=$(curl -fsSL https://chatgpt.com/codex/install.sh) && CODEX_NON_INTERACTIVE=1 eval\n     \"$s\"'`)\n  2. Skip\n  3. Skip until next version\n\n  enter continue · esc skip\n";
        let c = screen_choices(screen).unwrap();
        assert_eq!(c.title, "Update available · 0.175.0 → 0.177.4");
        assert_eq!(c.body, "Release notes: https://github.com/openai/codex/releases/latest");
        assert_eq!(c.options.len(), 3);
        assert!(c.options[0].starts_with("Update now (runs"));
        assert!(c.options[0].ends_with("eval \"$s\"'`)"), "{}", c.options[0]);
        assert_eq!(&c.options[1..], ["Skip", "Skip until next version"]);
        assert_eq!(c.selected, Some(0));
    }

    #[test]
    fn claude_code_model_picker() {
        // Claude Code's /model picker: a title, a wrapped description, the
        // options with the current one ticked and a column of notes, and a
        // hint under it.
        let screen = "> /model\n\n Select model\n Switch between Claude models. Applies to this session and future Claude Code sessions. For\n other/previous model names, specify with --model.\n\n   1. Default (recommended)  Opus 5.5 for up to 50% of usage limits, then Sonnet 5.5\n ❯ 2. Opus                   Opus 5.5 · Most capable for complex work ✔\n   3. Sonnet                 Sonnet 5.5 · Best for everyday tasks\n   4. Haiku                  Haiku 5.5 · Fastest for quick answers\n   5. Fable                  Fable 5.2 · Our most capable model\n\n Enter to confirm · Esc to exit\n";
        let c = screen_choices(screen).unwrap();
        assert_eq!(c.title, "Select model");
        assert_eq!(c.body, "Switch between Claude models. Applies to this session and future Claude Code sessions. For\nother/previous model names, specify with --model.");
        assert_eq!(c.options.len(), 5);
        assert_eq!(c.options[0], "Default (recommended) Opus 5.5 for up to 50% of usage limits, then Sonnet 5.5");
        assert_eq!(c.options[1], "Opus Opus 5.5 · Most capable for complex work ✔");
        assert_eq!(c.options[4], "Fable Fable 5.2 · Our most capable model");
        assert_eq!(c.selected, Some(1));
    }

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

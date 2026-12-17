//! The numbered menu a terminal program draws (an agent's question, a
//! trust or sign-in screen), read off the screen's text so a click can pick
//! an option: what the server's dialog reader does for the dialogs it
//! knows, for any other numbered menu.

/// A menu on screen: its question (a title line and the lines under it),
/// its options in order and the one the program has highlighted.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Choices {
    pub title: String,
    pub body: String,
    pub options: Vec<String>,
    /// The option the cursor is on (0-based), when the screen marks one.
    pub selected: Option<usize>,
    /// The options that take typed text: Enter on one does not finish it.
    pub typed: Vec<usize>,
    /// A plan's approval (Claude Code): the body is the plan.
    pub plan: bool,
    /// The screen shows only a part of that plan.
    pub partial: bool,
}

impl Choices {
    /// The same question: the cursor moving over it is no new menu.
    pub fn same_question(&self, other: &Choices) -> bool {
        (&self.title, &self.body, &self.options, &self.typed) == (&other.title, &other.body, &other.options, &other.typed)
    }
}

/// The question under a plan's frame.
const PLAN_QUESTION: &str = "Would you like to proceed?";

/// What the key hint under an option that takes text starts with.
const TYPED_HINT: &str = "shift+tab ";

/// The labels of options that take text, as they show before any is typed.
fn takes_text(label: &str) -> bool {
    let l = label.to_ascii_lowercase();
    l.starts_with("tell claude what to change") || l.trim_end_matches('.') == "type something"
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

/// A line that only draws the top of a dialog's frame, or of the plan in it.
fn is_top(line: &str) -> bool {
    let l = line.trim();
    !l.is_empty() && l.chars().all(|c| matches!(c, '▔' | '╌'))
}

/// A line that only draws a box's edge or a rule.
fn is_rule(line: &str) -> bool {
    let l = strip_frame(line);
    !l.is_empty() && l.chars().all(|c| matches!(c, '─' | '━' | '═' | '╌' | '▔' | '-' | '╭' | '╮' | '╰' | '╯' | '┌' | '┐' | '└' | '┘'))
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
    typed: bool,
}

fn opt(i: usize, line: &str, marked: bool, label: String) -> Opt {
    // The label's own column: a wrapped line of it starts there (or
    // further in), a line further out is something else.
    let lead = indent(line);
    let before_label = strip_frame(line).find(label.as_str()).map(|b| strip_frame(line)[..b].chars().count()).unwrap_or(0);
    let typed = takes_text(&label);
    Opt { line: i, marked, label, text_indent: lead + before_label, typed }
}

/// A row of a plan without the mark its frame draws at the right of the first
/// or last row when there is more above or below; whether it had one.
fn without_scroll_mark(row: &str) -> (&str, bool) {
    let row = row.trim_end();
    match row.strip_suffix(['↓', '↑']) {
        Some(rest) if rest.is_empty() || rest.ends_with(char::is_whitespace) => (rest.trim_end(), true),
        _ => (row, false),
    }
}

/// The plan over its question at line `question`, out of its frame and
/// indent, and whether the screen shows only a part of it; None when no
/// frame's edge is right above the question.
fn plan_above(lines: &[&str], question: usize) -> Option<(String, bool)> {
    let edge = (0..question).rev().find(|i| !lines[*i].trim().is_empty()).filter(|i| is_rule(lines[*i]))?;
    let top = (0..edge).rev().find(|i| is_top(lines[*i]));
    let from = top.map_or(edge.saturating_sub(40), |i| i + 1);
    let mut rows: Vec<&str> = lines[from..edge].to_vec();
    let mut partial = top.is_none();
    let blank = |r: &&str| r.trim().is_empty();
    // The frame's own title, where no rule parts it from the plan.
    while rows.first().is_some_and(|r| blank(r) || matches!(r.trim(), "Ready to code?" | "Here is Claude's plan:")) {
        rows.remove(0);
    }
    while rows.last().is_some_and(blank) {
        rows.pop();
    }
    for i in [0, rows.len().saturating_sub(1)] {
        if let Some(row) = rows.get_mut(i) {
            let (text, cut) = without_scroll_mark(row);
            *row = text;
            partial |= cut;
        }
    }
    let lead = rows.iter().filter(|r| !blank(r)).map(|r| r.chars().take_while(|c| *c == ' ').count()).min().unwrap_or(0);
    let body = rows.iter().map(|r| r.get(lead..).unwrap_or("").trim_end()).collect::<Vec<_>>().join("\n");
    Some((body.trim_matches('\n').to_string(), partial))
}

/// The last numbered menu on screen: options 1, 2, 3… in order, at least
/// two of them, within the screen's last 40 lines. An option's wrapped
/// lines (further in, up to the next option or a blank line) join its
/// label; a hint under the menu after a blank line ("enter continue · esc
/// skip") is no option. The text block above the options is the question:
/// its first line the title, the rest the body. Over a plan's approval the
/// body is the plan, as much of it as the screen shows.
pub fn screen_choices(screen: &str) -> Option<Choices> {
    let lines: Vec<&str> = screen.trim_end().lines().collect();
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
                if open && text.starts_with(TYPED_HINT) {
                    last.typed = true;
                    continue;
                }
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
    let mut question = start;
    for (i, l) in lines[..start].iter().enumerate().skip(from.min(start)).rev() {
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
        question = i;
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
    let plan = if title == PLAN_QUESTION && body.is_empty() { plan_above(&lines, question) } else { None };
    let (plan, body, partial) = plan.map_or((false, body, false), |(text, partial)| (true, text, partial));
    let typed = run.iter().enumerate().filter(|(_, o)| o.typed).map(|(i, _)| i).collect();
    let selected = run.iter().position(|o| o.marked);
    // Columns a menu lines up (a name, then its note) read as one line.
    let options = run.into_iter().map(|o| o.label.split_whitespace().collect::<Vec<_>>().join(" ")).collect();
    Some(Choices { title, body, options, selected, typed, plan, partial })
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

    /// Claude Code 2.1.351's plan approval, as the screen shows it.
    fn plan_screen(plan: &str, pointer: usize) -> String {
        let row = |n: usize, label: &str| format!("   {} {n}. {label}\n", if n == pointer { '❯' } else { ' ' });
        format!(
            "\n  ⎿  /plan to preview\n{}\n   Ready to code?\n   Here is Claude's plan:\n\n  {}\n{plan}  {}\n   Would you like to proceed?\n\n{}{}{}        shift+tab to approve with this feedback\n\n   ctrl+g to edit in VS Code · ~/.claude/plans/x.md · esc to cancel\n\n\n",
            "▔".repeat(60),
            "╌".repeat(56),
            "─".repeat(57),
            row(1, "Yes, and use auto mode"),
            row(2, "Yes, manually approve edits"),
            row(3, "Tell Claude what to change"),
        )
    }

    const PLAN: &str = "   Plan: rename the button\n\n   Steps\n\n   1. Open the form\n   2. Change the label\n   3. Run the tests\n\n   ┌───────┬─────────┐\n   │ Field │  Value  │\n   ├───────┼─────────┤\n   │ 1. Id │ button  │\n   ├───────┼─────────┤                       ↓\n";

    #[test]
    fn claude_code_plan_approval() {
        let c = screen_choices(&plan_screen(PLAN, 1)).unwrap();
        assert_eq!(c.title, "Would you like to proceed?");
        // The plan's own list and table are no options.
        assert_eq!(c.options, ["Yes, and use auto mode", "Yes, manually approve edits", "Tell Claude what to change"]);
        assert_eq!((c.selected, c.typed.as_slice()), (Some(0), [2].as_slice()));
        assert!(c.plan && c.partial);
        assert!(c.body.starts_with("Plan: rename the button\n\nSteps\n\n1. Open the form\n"), "{}", c.body);
        // The table stays lined up, without the scroll mark.
        assert!(c.body.ends_with("│ 1. Id │ button  │\n├───────┼─────────┤"), "{}", c.body);
        // Only the cursor moved.
        let moved = screen_choices(&plan_screen(PLAN, 2)).unwrap();
        assert!(c.same_question(&moved) && moved.selected == Some(1));
        // Another plan is another question, though its options are the same.
        let other = screen_choices(&plan_screen("   Plan: drop the table\n", 1)).unwrap();
        assert!(!c.same_question(&other));
        assert_eq!((other.body.as_str(), other.partial), ("Plan: drop the table", false));
    }

    #[test]
    fn a_plan_whose_top_is_off_the_screen_is_partial() {
        let whole = plan_screen("   more of it\n   ↓\n", 1);
        let c = screen_choices(&whole[whole.find("   more").unwrap()..]).unwrap();
        assert!(c.plan && c.partial);
        assert_eq!(c.body, "more of it");
        // Text typed in the third option: still one that takes text.
        let typed = screen_choices(&whole.replace("Tell Claude what to change", "use blue")).unwrap();
        assert_eq!((typed.options[2].as_str(), typed.typed.as_slice()), ("use blue", [2].as_slice()));
        // A tall, mostly empty terminal.
        assert!(screen_choices(&(whole + &"\n".repeat(60))).is_some());
    }
}

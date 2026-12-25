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
    /// The effort line under Claude Code's model picker ("◐ Medium effort
    /// (default)", "Effort not supported for Haiku 5.5"), without its key hint.
    pub effort: Option<String>,
    /// That line takes ←/→ ("←/→ to adjust").
    pub effort_adjusts: bool,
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
    l.starts_with("tell claude what to change") || l.starts_with("type something")
}

/// A row to tick: Enter or Space toggles it, and the answer is sent from
/// another row, which no pick here reaches.
fn is_checkbox(label: &str) -> bool {
    let mut c = label.chars();
    match c.next() {
        Some('[') => c.next().is_some() && c.next() == Some(']'),
        Some(c) => matches!(c, '☐' | '☑' | '☒' | '◻' | '◼'),
        None => false,
    }
}

/// The marks a menu draws before the highlighted option. Not '●': Claude
/// Code starts its answers with it.
const MARKS: [char; 6] = ['›', '>', '❯', '▶', '→', '➜'];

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

/// A line drawn with `mark` only.
fn all(line: &str, mark: char) -> bool {
    let l = line.trim();
    !l.is_empty() && l.chars().all(|c| c == mark)
}

/// A line that only draws a box's edge or a rule.
fn is_rule(line: &str) -> bool {
    let l = strip_frame(line);
    !l.is_empty() && l.chars().all(|c| matches!(c, '─' | '━' | '═' | '╌' | '▔' | '-' | '╭' | '╮' | '╰' | '╯' | '┌' | '┐' | '└' | '┘'))
}

/// A rule with the session's name in it ("──────── name ─").
fn is_named_rule(line: &str) -> bool {
    let l = line.trim();
    l.starts_with("───") && l.ends_with('─')
}

/// A key's name, as hints start with one.
fn is_key(word: &str) -> bool {
    ["ctrl+", "shift+", "alt+", "cmd+"].iter().any(|m| word.starts_with(m))
        || matches!(word, "enter" | "esc" | "escape" | "tab" | "space" | "s" | "↑/↓" | "↑↓" | "←/→" | "←→" | "↑" | "↓")
}

/// The line of keys under a menu: "enter continue · esc skip", "Press enter
/// to confirm or esc to cancel", "ctrl+g to edit in Vim · x.md · esc to
/// cancel".
fn is_hint(text: &str) -> bool {
    let text = text.to_lowercase();
    let parts: Vec<&str> = text.split('·').map(str::trim).filter(|p| !p.is_empty()).collect();
    let key = |part: &str| {
        let mut words = part.strip_prefix("press ").unwrap_or(part).split_whitespace();
        (words.next().is_some_and(is_key), words.next() == Some("to"))
    };
    match parts.as_slice() {
        [] => false,
        [one] => key(one) == (true, true),
        [first, rest @ ..] => key(first).0 && rest.iter().all(|p| key(p).0 || p.ends_with(".md")),
    }
}

/// The effort line among the lines under a menu (Claude Code's model
/// picker, 2.1.352: "◐ Medium effort (default) ←/→ to adjust"), without its
/// hint, and whether it takes ←/→.
fn effort_line(rest: &[&str]) -> Option<(String, bool)> {
    const ADJUST: &str = "←/→ to adjust";
    rest.iter().find_map(|line| {
        let text = strip_frame(line);
        let lower = text.to_lowercase();
        if !lower.contains("effort") {
            return None;
        }
        let adjusts = lower.contains(ADJUST);
        (adjusts || lower.contains("effort not supported")).then(|| (text.replace(ADJUST, "").trim().to_string(), adjusts))
    })
}

/// Whether the menu above `rest` is what the program waits on: under it are
/// only its own rows (that more of it is above, Claude Code's effort line), one line of
/// keys, wrapped or not, and rules. A message box or any output there means
/// that the list is a part of the conversation.
fn ends_screen(rest: &[&str]) -> bool {
    const HINT_ROWS: usize = 5;
    let mut hint: Vec<&str> = Vec::new();
    let mut hint_over = false;
    for line in rest {
        let text = strip_frame(line);
        let lower = text.to_lowercase();
        let more = text.strip_prefix('↑').is_some_and(|r| r.trim_start().starts_with(|c: char| c.is_ascii_digit()) && r.contains("more"));
        let own = more || text.starts_with('▸') || lower.contains("←/→ to adjust") || lower.contains("effort not supported") || lower.starts_with("use /fast");
        if text.is_empty() || own || is_rule(line) || is_named_rule(line) {
            hint_over |= !hint.is_empty();
            continue;
        }
        if hint_over || hint.len() == HINT_ROWS {
            return false;
        }
        hint.push(text);
    }
    hint.is_empty() || is_hint(&hint.join(" "))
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
    /// The last line of it.
    end: usize,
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
    Opt { line: i, end: i, marked, label, text_indent: lead + before_label, typed }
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

/// A plan's approval whose options start at line `options`: its question, the
/// plan, out of its frame and indent, and whether the screen shows only a part
/// of it; None when the question is another one.
///
/// The plan starts under "Ready to code?", right under the dialog's top edge.
/// With that off the screen, what is under the frame's edge, or the screen's
/// top, is a part of it; under anything else it is not known where the plan
/// starts, and none is given.
fn plan_above(lines: &[&str], options: usize) -> Option<(String, String, bool)> {
    const TITLE: &str = "Ready to code?";
    let blank = |r: &&str| r.trim().is_empty();
    let edge = (0..options).rev().find(|i| is_rule(lines[*i]));
    let words: Vec<&str> = lines[edge.map_or(0, |i| i + 1)..options].iter().flat_map(|l| l.split_whitespace()).collect();
    let question = words.join(" ");
    if !question.ends_with(PLAN_QUESTION) || words.len() > 40 {
        return None;
    }
    let Some(mut end) = edge else { return Some((question, String::new(), true)) };
    // The dashed rule that ends the plan, where there is one.
    while end > 0 && blank(&lines[end - 1]) {
        end -= 1;
    }
    if end > 0 && all(lines[end - 1], '╌') {
        end -= 1;
    }
    // All of the dialog but its rules is indented; what is not is above it.
    let above = (0..end).rev().find(|i| lines[*i].starts_with(|c: char| !c.is_whitespace()) && !all(lines[*i], '╌'));
    let (from, whole) = match above {
        Some(i) if i + 1 < end && (all(lines[i], '▔') || all(lines[i], '─')) && lines[i + 1].trim() == TITLE => (i + 2, true),
        Some(i) if all(lines[i], '▔') => (i + 1, false),
        Some(_) => (end, false),
        None => (0, false),
    };
    let mut rows: Vec<&str> = lines[from..end].to_vec();
    let mut partial = !whole;
    while rows.first().is_some_and(|r| blank(r) || r.trim() == "Here is Claude's plan:") {
        rows.remove(0);
    }
    if whole && rows.first().is_some_and(|r| all(r, '╌')) {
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
    let spaces = |r: &&str| r.chars().take_while(|c| *c == ' ').count();
    let lead = rows.iter().filter(|r| !blank(r) && !all(r, '╌')).map(spaces).min().unwrap_or(0);
    let body = rows.iter().map(|r| r[spaces(r).min(lead)..].trim_end()).collect::<Vec<_>>().join("\n");
    Some((question, body.trim_matches('\n').to_string(), partial))
}

/// The last numbered menu on screen: options 1, 2, 3… in order, at least
/// two of them, within the screen's last 40 lines. An option's wrapped
/// lines (further in, up to the next option or a blank line) join its
/// label; a hint under the menu after a blank line ("enter continue · esc
/// skip") is no option. The text block above the options is the question:
/// its first line the title, the rest the body. Over a plan's approval the
/// body is the plan, as much of it as the screen shows.
///
/// Only the menu the program waits on is one: exactly one option is
/// highlighted, and nothing follows it but its own rows and line of keys. A
/// list in a message or an answer is none, nor is one with rows to tick.
pub fn screen_choices(screen: &str) -> Option<Choices> {
    let lines: Vec<&str> = screen.trim_end().lines().collect();
    let from = lines.len().saturating_sub(40);
    let mut best: Option<Vec<Opt>> = None;
    let mut run: Vec<Opt> = Vec::new();
    let mut gap = 0;
    // The last option still takes wrapped lines (none blank between), or only
    // those of the key hint under it.
    let mut open = false;
    let mut hinted = false;
    for (i, line) in lines.iter().enumerate().skip(from) {
        match option_line(line) {
            Some((marked, n, label)) if n as usize == run.len() + 1 => {
                run.push(opt(i, line, marked, label));
                gap = 0;
                open = true;
                hinted = false;
            }
            Some((marked, 1, label)) => {
                // A new menu starts.
                if run.len() >= 2 {
                    best = Some(std::mem::take(&mut run));
                }
                run = vec![opt(i, line, marked, label)];
                gap = 0;
                open = true;
                hinted = false;
            }
            _ if !run.is_empty() => {
                let text = strip_frame(line);
                let last = run.last_mut().expect("run is not empty");
                if open && text.starts_with(TYPED_HINT) {
                    last.typed = true;
                    last.end = i;
                    hinted = true;
                    continue;
                }
                if open && !text.is_empty() && !is_rule(line) && indent(line) >= last.text_indent.max(1) {
                    last.end = i;
                    if !hinted {
                        last.label.push(' ');
                        last.label.push_str(text);
                    }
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
    let under = &lines[run[run.len() - 1].end + 1..];
    let live = run.iter().filter(|o| o.marked).count() == 1 && ends_screen(under);
    // The last row: scrolled away from the rest of the dialog ("… ↓").
    if !live || run.iter().any(|o| is_checkbox(&o.label) || o.label.ends_with('↓')) {
        return None;
    }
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
    let (plan, title, body, partial) = match plan_above(&lines, start) {
        Some((title, body, partial)) => (true, title, body, partial || lines[start..].iter().any(|l| l.trim_start().starts_with('↑') && l.contains("more"))),
        None => (false, title, body, false),
    };
    let typed = run.iter().enumerate().filter(|(_, o)| o.typed || takes_text(&o.label)).map(|(i, _)| i).collect();
    let selected = run.iter().position(|o| o.marked);
    // Columns a menu lines up (a name, then its note) read as one line.
    let options = run.into_iter().map(|o| o.label.split_whitespace().collect::<Vec<_>>().join(" ")).collect();
    let (effort, effort_adjusts) = effort_line(under).map_or((None, false), |(e, a)| (Some(e), a));
    Some(Choices { title, body, options, selected, typed, plan, partial, effort, effort_adjusts })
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

    #[test]
    fn a_list_in_the_conversation_is_no_menu() {
        // A thread's first message quotes its item, each line with "> ".
        let quote = "❯ > Steps\n  >\n  > 1. Open the form\n  > 2. Change the label\n\n  why?\n";
        for screen in [
            "> 1. Open the form\n> 2. Change the label\n",
            quote,
            // A message that is a list, an answer that starts with one, with
            // what follows each.
            "❯ 1. Open the form\n  2. Change the label\n\n● Done.\n",
            "❯ 1. Open the form\n  2. Change the label\n\n✻ Thinking… (3s · esc to interrupt)\n",
            "● 1. Open the form\n  2. Change the label\n",
            "❯ 1. Open the form\n  2. Change the label\n\n──────────\n❯ \n──────────\n  ? for shortcuts\n",
            // A dialog without numbers under a message that is a list.
            "❯ 1. Open the form\n  2. Change the label\n\n──────────\n Accessing workspace:\n\n ❯ No, exit\n   Yes, I trust this folder\n\n enter to confirm · esc to cancel\n",
            // None highlighted.
            "Pick one\n  1. A\n  2. B\n\n  enter to confirm · esc to cancel\n",
        ] {
            assert_eq!(screen_choices(screen), None, "{screen}");
        }
    }

    #[test]
    fn claude_code_permission() {
        // 2.1.351's, under an answer, in a session that has a name.
        let screen = "● Write(a.txt)\n\n──────────────────────\n Create file\n a.txt\n╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌\n  1 one\n  2 two\n╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌\n Do you want to create a.txt?\n ❯ 1. Yes\n   2. Yes, and switch to accept edits for this\n      session (shift+tab)\n   3. No\n\n tab to amend · ctrl+x r to report unwanted\n prompt · esc to cancel\n\n────────────── name ─\n";
        let c = screen_choices(screen).unwrap();
        assert_eq!(c.title, "Do you want to create a.txt?");
        assert_eq!(c.options, ["Yes", "Yes, and switch to accept edits for this session (shift+tab)", "No"]);
        // Its rows cut by a low window.
        assert!(screen_choices(&screen.replace("   3. No\n", "   3. No\n ↑ 4 more lines\n")).is_some());
        assert!(!c.plan && c.typed.is_empty());
    }

    #[test]
    fn codex_approval() {
        let screen = "  Would you like to run the following command?\n\n  Reason: list the files\n\n  $ ls\n\n› 1. Yes, proceed (y)\n  2. Yes, and don't ask again for this command (p)\n  3. No, and tell Codex what to do differently (esc)\n\n  Press enter to confirm or esc to cancel\n";
        assert_eq!(screen_choices(screen).unwrap().options.len(), 3);
    }

    #[test]
    fn the_model_picker_with_more_rows() {
        let screen = "▔▔▔▔▔▔▔▔\n  Select model\n  Your pick is the default for new sessions. For other models, use --model.\n\n    1.  Default (recommended)  Opus 5.5\n  ❯ 2.  Haiku 5.5 ✔            Fastest for quick answers\n    ▸   More models\n\n  ◐ Medium effort (default) ←/→ to adjust\n\n  ↑/↓ to navigate · s to use this session only · enter to save · esc to cancel\n";
        let c = screen_choices(screen).unwrap();
        assert_eq!((c.options.len(), c.selected), (2, Some(1)));
        // Its effort line, which ←/→ adjust.
        assert_eq!((c.effort.as_deref(), c.effort_adjusts), (Some("◐ Medium effort (default)"), true));
        // Another level is the same question, another effort.
        let high = screen_choices(&screen.replace("◐ Medium effort (default)", "● High effort")).unwrap();
        assert!(high.same_question(&c) && high != c);
        assert_eq!(high.effort.as_deref(), Some("● High effort"));
        // A model without effort levels: said, nothing to adjust.
        let none = screen_choices(&screen.replace("◐ Medium effort (default) ←/→ to adjust", "Effort not supported for Haiku 5.5")).unwrap();
        assert_eq!((none.effort.as_deref(), none.effort_adjusts), (Some("Effort not supported for Haiku 5.5"), false));
        // No effort line (an older picker, another menu): none.
        let older = screen_choices(&screen.replace("  ◐ Medium effort (default) ←/→ to adjust\n\n", "")).unwrap();
        assert_eq!((older.effort, older.effort_adjusts), (None, false));
    }

    #[test]
    fn rows_to_tick_are_not_offered() {
        let screen = "  Which extras?\n\n  ❯ 1. [✔] Milk\n           Add milk\n    2. [ ] Sugar\n    3. [ ] Type something else\n       Submit\n\n  ↑/↓ to navigate · space to toggle · esc to cancel\n";
        assert_eq!(screen_choices(screen), None);
        // One answer of several: the last row takes text.
        let one = "  Which size?\n\n  ❯ 1. Small\n       A small one\n    2. Type something else\n\n  ↑/↓ to navigate · enter to select · esc to cancel\n";
        assert_eq!(screen_choices(one).unwrap().typed, [1]);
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
    fn a_plan_is_whole_only_from_its_title_on() {
        // A dashed line of the plan's own, and the one Claude Code ends it with.
        let dashed = format!("   Drop the table\n   ╌╌╌╌\n   Make a new one\n  {}\n\n", "╌".repeat(56));
        let c = screen_choices(&plan_screen(&dashed, 1)).unwrap();
        assert_eq!((c.body.as_str(), c.partial), ("Drop the table\n╌╌╌╌\nMake a new one", false));
        // Scrolled in its frame: the title is off it.
        let scrolled = plan_screen("   the end of it\n", 1).replace("   Ready to code?\n   Here is Claude's plan:\n", "   the middle                       ↑\n");
        let c = screen_choices(&scrolled).unwrap();
        assert!(c.plan && c.partial && c.body.starts_with("the middle\n"), "{}", c.body);
        // Its top scrolled away under older output with a rule: none of that
        // is taken for the plan.
        let old = format!("● Old answer\n╌╌╌╌╌╌\n  old text\n● More\n{}", &plan_screen("   tail\n", 1)[..]).replace(&"▔".repeat(60), "").replace("   Ready to code?\n", "");
        let c = screen_choices(&old).unwrap();
        assert_eq!((c.plan, c.partial, c.body.as_str()), (true, true, ""));
    }

    #[test]
    fn older_plan_approvals() {
        // 2.1.278: more words before the question, no "esc to cancel", and
        // rules from the window's edge.
        let rule = "─".repeat(60);
        let dash = "╌".repeat(60);
        let screen = format!("● Updated plan\n\n{rule}\n Ready to code?\n\n Here is Claude's plan:\n{dash}\n Rename the button\n{dash}\n\n{rule}\n Claude has written up a plan and is ready to execute. Would\n you like to proceed?\n\n ❯ 1. Yes, and use auto mode\n   2. Yes, manually approve edits\n   3. Tell Claude what to\n      change\n      shift+tab to approve with this\n      feedback\n\n ctrl+g to edit in nano ·\n ~/.claude/plans/x.md\n");
        let c = screen_choices(&screen).unwrap();
        assert!(c.plan && !c.partial);
        assert_eq!(c.title, "Claude has written up a plan and is ready to execute. Would you like to proceed?");
        assert_eq!(c.body, "Rename the button");
        assert_eq!((c.options[2].as_str(), c.typed.as_slice()), ("Tell Claude what to change", [2].as_slice()));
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

    /// A screen recorded for the server's dialog reader, its colours dropped.
    fn recorded(raw: &str) -> String {
        let mut out = String::new();
        let mut it = raw.chars().peekable();
        while let Some(c) = it.next() {
            if c != '\x1b' {
                out.push(c);
                continue;
            }
            if it.peek() == Some(&'[') {
                it.next();
                for d in it.by_ref() {
                    if d.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
        }
        out
    }

    #[test]
    fn claude_2_1_353_scrolled_permission() {
        // The file's text scrolled off: "↑ 97 more lines" between the options
        // and a footer with a hint of two keys pressed twice.
        let screen = recorded(include_str!("../../../../server/testdata/claude/screens/2.1.353-permission-create-scrolled.txt"));
        let c = screen_choices(&screen).unwrap();
        assert_eq!(c.title, "Do you want to create review-notes.md?");
        assert_eq!((c.options.as_slice(), c.selected), (["Yes", "No"].map(String::from).as_slice(), Some(0)));
    }

    #[test]
    fn claude_menus_the_server_reads() {
        // A menu over the input box (2.1.352) and 2.1.355's unnumbered trust
        // dialog: the server reads both as cards, never the screen here.
        for raw in [
            include_str!("../../../../server/testdata/claude/screens/2.1.352-menu-above-box-draft.txt"),
            include_str!("../../../../server/testdata/claude/screens/2.1.355-trust-folder.txt"),
            include_str!("../../../../server/testdata/claude/screens/2.1.355-trust-repository.txt"),
        ] {
            assert_eq!(screen_choices(&recorded(raw)), None);
        }
    }
}

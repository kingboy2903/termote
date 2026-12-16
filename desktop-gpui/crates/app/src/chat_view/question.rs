//! A Claude Code question's words, laid out to read: the author's own line
//! breaks kept, and one dense line of the shape "intro: a; b; c. Question?"
//! shown as the intro, a list of its items and the question on its own
//! line. Only a clear case is split: nothing inside quotes, code or
//! brackets, and at least three items; anything else is left as written.

/// The fewest items a "intro: a; b; c" line needs to become a list.
const MIN_ITEMS: usize = 3;

/// The question as markdown: `text` laid out as above, each line made
/// visible (`visible_unsafe`), single line breaks kept as breaks.
pub(super) fn question_markdown(text: &str) -> String {
    let text = text.replace("\r\n", "\n");
    let text = text.trim();
    if !text.contains('\n')
        && let Some(md) = split_items(text)
    {
        return md;
    }
    keep_breaks(text)
}

/// Each line made visible; a line break inside a paragraph kept as a
/// markdown hard break (outside code fences, and not before a line that
/// starts a block of its own).
fn keep_breaks(text: &str) -> String {
    let lines: Vec<String> = text.split('\n').map(super::visible_unsafe).collect();
    let mut out = String::with_capacity(text.len() + 16);
    let mut fence = false;
    for (i, line) in lines.iter().enumerate() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fence = !fence;
        }
        out.push_str(line);
        let Some(next) = lines.get(i + 1) else { break };
        let hard = !fence && !line.trim().is_empty() && !next.trim().is_empty() && !starts_block(next);
        out.push_str(if hard { "  \n" } else { "\n" });
    }
    out
}

/// A line that starts its own block in markdown: a list item, quote,
/// heading, fence or numbered item.
fn starts_block(line: &str) -> bool {
    let l = line.trim_start();
    l.starts_with("- ")
        || l.starts_with("* ")
        || l.starts_with("+ ")
        || l.starts_with('>')
        || l.starts_with('#')
        || l.starts_with("```")
        || l.starts_with("~~~")
        || l.split_once(". ").is_some_and(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
}

/// Where each top-level character sits: outside every quote, code span
/// and bracket. None when one of them is left open (not a clear case).
fn top_level(text: &str) -> Option<Vec<bool>> {
    let chars: Vec<char> = text.chars().collect();
    let mut top = Vec::with_capacity(chars.len());
    let (mut depth, mut code, mut dq, mut sq) = (0i32, false, false, false);
    for (i, &c) in chars.iter().enumerate() {
        let prev = i.checked_sub(1).map(|p| chars[p]);
        let next = chars.get(i + 1).copied();
        let at_top = depth == 0 && !code && !dq && !sq;
        top.push(at_top);
        match c {
            '`' => code = !code,
            _ if code => {}
            '"' => dq = !dq,
            '“' => dq = true,
            '”' => dq = false,
            // A quote opens after a space or bracket and closes before
            // anything but a letter: "don't" is no quote.
            '\'' | '‘' | '’' => {
                if sq {
                    if !next.is_some_and(char::is_alphanumeric) {
                        sq = false;
                    }
                } else if !prev.is_some_and(char::is_alphanumeric) && next.is_some_and(|n| !n.is_whitespace()) {
                    sq = true;
                }
            }
            _ if dq || sq => {}
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            _ => {}
        }
        if depth < 0 {
            return None;
        }
    }
    (depth == 0 && !code && !dq && !sq).then_some(top)
}

/// "intro: a; b; c. Question?" as markdown: the intro, the items as a
/// list, then what follows the last item's sentence. None unless the
/// line has that shape at the top level.
fn split_items(text: &str) -> Option<String> {
    let top = top_level(text)?;
    let chars: Vec<char> = text.chars().collect();
    let at = |i: usize| top[i];
    // The first top-level ": " ends the intro.
    let colon = (0..chars.len().saturating_sub(1)).find(|&i| chars[i] == ':' && chars[i + 1] == ' ' && at(i))?;
    let intro: String = chars[..colon].iter().collect();
    let rest_start = colon + 2;
    let mut items: Vec<String> = Vec::new();
    let mut start = rest_start;
    for i in rest_start..chars.len() {
        if chars[i] == ';' && at(i) {
            items.push(chars[start..i].iter().collect());
            start = i + 1;
        }
    }
    let last: Vec<char> = chars[start..].to_vec();
    // The last item ends at its last top-level sentence end; what follows
    // is the question asked about the list.
    let offset = start;
    let end = (0..last.len().saturating_sub(1))
        .rev()
        .find(|&i| matches!(last[i], '.' | '!' | '?') && last[i + 1] == ' ' && at(offset + i));
    let (last_item, trailing) = match end {
        Some(i) => (last[..i].iter().collect::<String>(), last[i + 1..].iter().collect::<String>()),
        None => (last.iter().collect::<String>(), String::new()),
    };
    items.push(last_item);
    let items: Vec<String> = items.into_iter().map(|s| s.trim().to_string()).collect();
    let intro = intro.trim();
    if items.len() < MIN_ITEMS || intro.is_empty() || items.iter().any(String::is_empty) {
        return None;
    }
    let mut md = format!("{}:\n\n", super::visible_unsafe(intro));
    for item in &items {
        md.push_str("- ");
        md.push_str(&super::visible_unsafe(item));
        md.push('\n');
    }
    let trailing = trailing.trim();
    if !trailing.is_empty() {
        md.push('\n');
        md.push_str(&super::visible_unsafe(trailing));
    }
    Some(md)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PR: &str = "PR #2365 (3d insole power off, head d03d216) has 5 findings: M2 docs say the customer decided 8 s, but the linked answer is from JP Senior; M1 branch (b) does not cover 'responds, then disconnects'; L1 spec still says Q1-Q42; L2 no IMP-33 or handoff rows; L3 PR body still says 5 s and 'waiting for customer'. What should I post to GitHub?";

    #[test]
    fn the_findings_line_becomes_a_list() {
        assert_eq!(
            question_markdown(PR),
            "PR #2365 (3d insole power off, head d03d216) has 5 findings:\n\n\
             - M2 docs say the customer decided 8 s, but the linked answer is from JP Senior\n\
             - M1 branch (b) does not cover 'responds, then disconnects'\n\
             - L1 spec still says Q1-Q42\n\
             - L2 no IMP-33 or handoff rows\n\
             - L3 PR body still says 5 s and 'waiting for customer'\n\
             \nWhat should I post to GitHub?"
        );
    }

    #[test]
    fn a_line_without_the_shape_is_kept() {
        let q = "Which branch should I merge first?";
        assert_eq!(question_markdown(q), q);
        // Two items are not enough.
        let two = "Pick one: a; b. Which?";
        assert_eq!(question_markdown(two), two);
        // No colon.
        let none = "a; b; c; d";
        assert_eq!(question_markdown(none), none);
    }

    #[test]
    fn semicolons_inside_quotes_code_or_brackets_are_not_split() {
        // The only semicolons are inside a quote, a code span and brackets.
        let q = "Run this: `a; b; c` and 'x; y; z' (p; q; r)";
        assert_eq!(question_markdown(q), q);
        // An apostrophe is no quote: the items still split.
        let ok = "Notes: don't merge; it's red; we're waiting";
        assert_eq!(question_markdown(ok), "Notes:\n\n- don't merge\n- it's red\n- we're waiting\n");
        // A quote left open is not a clear case.
        let open = "Notes: 'a; b; c; d";
        assert_eq!(question_markdown(open), open);
    }

    #[test]
    fn the_authors_line_breaks_are_kept() {
        assert_eq!(question_markdown("First line\nSecond line"), "First line  \nSecond line");
        // A list stays a list, and a paragraph break stays one.
        assert_eq!(question_markdown("Options:\n- a\n- b\n\nWhich?"), "Options:\n- a\n- b\n\nWhich?");
        // Inside a code fence, no hard breaks are added.
        assert_eq!(question_markdown("```\nx\ny\n```"), "```\nx\ny\n```");
        // A multi-line text is never split into items.
        let multi = "Findings: a; b; c\nWhat now?";
        assert_eq!(question_markdown(multi), "Findings: a; b; c  \nWhat now?");
    }
}

//! A screen that only waits for Enter: its last line says "Press Enter to
//! continue" and nothing else is asked (Claude Code's "✓ Login successful.
//! Press Enter to continue" after /login). The server reads no input box and
//! no dialog there, so a message is refused until Enter is pressed; the Chat
//! offers that one key instead.

/// What a screen waiting for Enter shows: the lines of its dialog, from the
/// rule above it down to the line asking for Enter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Confirm {
    /// The dialog's first line under its rule ("Login"), if a rule parts it
    /// from the conversation above.
    pub title: Option<String>,
    /// The lines between the title and the last one.
    pub lines: Vec<String>,
    /// The last line, which asks for Enter.
    pub prompt: String,
}

/// How many lines above the prompt a dialog's rule is looked for.
const MAX_LINES: usize = 14;

/// The words that end the prompt line.
const PRESS_ENTER: &str = "press enter to continue";

/// A line without the box a dialog is drawn in.
fn strip_frame(line: &str) -> &str {
    line.trim().trim_matches(|c: char| matches!(c, '│' | '┃' | '|' | '║')).trim()
}

/// A line that only draws a rule (Claude Code's "────", its frame's "▔▔▔").
fn is_rule(line: &str) -> bool {
    let l = strip_frame(line);
    l.chars().count() >= 8 && l.chars().all(|c| matches!(c, '─' | '━' | '═' | '▔' | '╭' | '╮' | '╰' | '╯' | '┌' | '┐' | '└' | '┘'))
}

/// The line asks for Enter and for nothing else: it ends with "Press Enter
/// to continue", which starts it or a sentence of it ("✓ Login successful.
/// Press Enter to continue"). Never a line typed in an input box.
fn asks_enter(line: &str) -> bool {
    let l = line.trim_end_matches(|c: char| c == '.' || c == '…' || c.is_whitespace()).to_lowercase();
    let Some(before) = l.strip_suffix(PRESS_ENTER) else { return false };
    let before = before.trim_end();
    if before.starts_with(['❯', '›', '>', '!']) {
        return false;
    }
    before.is_empty() || before.ends_with(['.', '·', '!', '•', '✓', '✔'])
}

/// The screen waits for Enter only: its last line asks for it, and it is no
/// numbered menu (Codex's trust screen also ends with "Press enter to
/// continue"; its menu card picks an option).
pub fn confirm_screen(screen: &str) -> Option<Confirm> {
    let lines: Vec<&str> = screen.lines().collect();
    let last = lines.iter().rposition(|l| !l.trim().is_empty())?;
    let prompt = strip_frame(lines[last]);
    if !asks_enter(prompt) || crate::screen_choices(screen).is_some() {
        return None;
    }
    let from = last.saturating_sub(MAX_LINES);
    let rule = (from..last).rev().find(|&i| is_rule(lines[i]));
    let start = rule.map_or(from, |i| i + 1);
    let mut body: Vec<String> = lines[start..last].iter().map(|l| strip_frame(l).to_string()).collect();
    while body.first().is_some_and(|l| l.is_empty()) {
        body.remove(0);
    }
    while body.last().is_some_and(|l| l.is_empty()) {
        body.pop();
    }
    // A run of blank lines is one.
    body.dedup_by(|a, b| a.is_empty() && b.is_empty());
    let title = if rule.is_some() && !body.is_empty() { Some(body.remove(0)) } else { None };
    while body.first().is_some_and(|l| l.is_empty()) {
        body.remove(0);
    }
    Some(Confirm { title, lines: body, prompt: prompt.to_string() })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Claude Code 2.1.352 after /login, as the user saw it.
    const LOGIN_DONE: &str = "  ⎿ 2 skills available

Login reached its time limit · Please run /login
────────────────────────────────────────────────────────────────────────
 Login

 Logged in as user@example.com
 Your organization may apply global configuration to Claude Code. These settings are centrally managed by your IT
 administrator.
 ✓ Login successful. Press Enter to continue


";

    #[test]
    fn claude_code_login_successful() {
        let c = confirm_screen(LOGIN_DONE).unwrap();
        assert_eq!(c.title.as_deref(), Some("Login"));
        assert_eq!(c.prompt, "✓ Login successful. Press Enter to continue");
        assert_eq!(
            c.lines,
            [
                "Logged in as user@example.com",
                "Your organization may apply global configuration to Claude Code. These settings are centrally managed by your IT",
                "administrator."
            ]
        );
        // The conversation above the rule is not the dialog's.
        assert!(!c.lines.iter().any(|l| l.contains("time limit")));
    }

    #[test]
    fn enter_goes_only_while_the_screen_still_waits_for_it() {
        let check = crate::ScreenCheck::Confirm(confirm_screen(LOGIN_DONE).unwrap());
        assert!(check.matches(LOGIN_DONE));
        // Enter went: the input box is back.
        assert!(!check.matches("Login successful\n────────\n❯ \n────────\n"));
        // Another screen waiting for Enter is not this one.
        assert!(!check.matches("Something else.\nPress Enter to continue"));
    }

    #[test]
    fn a_bare_press_enter_screen() {
        let c = confirm_screen("Something happened.\n\nPress Enter to continue…\n").unwrap();
        assert_eq!(c.title, None);
        assert_eq!(c.prompt, "Press Enter to continue…");
        assert_eq!(c.lines, ["Something happened."]);
    }

    #[test]
    fn not_a_confirm_screen() {
        // Codex's trust screen: a menu, which its own card picks from.
        assert_eq!(confirm_screen("  Do you trust the files in this folder?\n\n› 1. Yes, continue\n  2. No, quit\n\n  Press enter to continue"), None);
        // The input box under the line: the conversation said it.
        let typed = format!("{LOGIN_DONE}────────\n❯ \n────────\n  ? for shortcuts\n");
        assert_eq!(confirm_screen(&typed), None);
        // Typed in the box, or words that only end the same way.
        assert_eq!(confirm_screen("❯ press enter to continue"), None);
        assert_eq!(confirm_screen("Do not press enter to continue"), None);
        // The earlier steps of /login: the method menu, the code to paste,
        // the time limit printed above the input box.
        assert_eq!(confirm_screen(" Select login method:\n\n ❯ 1. Claude account with subscription\n   2. Anthropic Console account\n"), None);
        assert_eq!(confirm_screen(" Paste code here if prompted >"), None);
        assert_eq!(confirm_screen("Login reached its time limit · Please run /login"), None);
        assert_eq!(confirm_screen(""), None);
    }
}

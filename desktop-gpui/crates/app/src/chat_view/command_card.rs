//! A slash command's output as the server reads it from the transcript
//! (caps.commandOutput, server/agent_claude_command.go): a note entry with
//! a command, drawn as a card with the command as typed over its output in a
//! monospace block. The user entry right before it holding the same command
//! line is not drawn: the card's title says it. Neither changes the turn,
//! the questions or the working line: the note stays a note, the user entry
//! a user message.
//!
//! With the cap, the Chat no longer reads command output off the screen
//! (slash_screen.rs), so the output shows once; the screen cards for menus
//! and views stay, as those write nothing to the transcript.

use super::*;
use termote_client::types::TranscriptCommand;

/// A shut card shows about this many lines; its block scrolls for the rest.
const SHUT_LINES: usize = 16;

/// The command a note entry is the output of.
pub(super) fn command_of(e: &Entry) -> Option<&TranscriptCommand> {
    e.command.as_ref().filter(|_| e.role == "note")
}

/// The card's title: the command as typed, or a plain name without one.
pub(super) fn command_title(c: &TranscriptCommand) -> String {
    let l = c.label();
    if l.is_empty() { "Command output".into() } else { l }
}

/// The user entry at `i` is a command line the next entry's card shows: it
/// is not drawn.
pub(super) fn hides_command_line(entries: &[Entry], i: usize) -> bool {
    let (Some(e), Some(c)) = (entries.get(i), entries.get(i + 1).and_then(command_of)) else { return false };
    if e.role != "user" || e.parts.iter().any(|p| p.kind != "text") {
        return false;
    }
    let text = e.parts.iter().map(|p| p.text.as_str()).collect::<Vec<_>>().join("\n");
    let label = c.label();
    !label.is_empty() && text.trim() == label
}

/// Which pending messages a command card stands for (a command whose line
/// the transcript keeps no user entry for, /context): each the first card
/// with its command line after the user message that was last when it was
/// sent, not already another's.
pub(super) fn noted(pending: &[Pending], entries: &[Entry]) -> Vec<bool> {
    let key = |e: &Entry| if e.id.is_empty() { format!("ts:{}", e.ts) } else { e.id.clone() };
    let mut used = HashSet::new();
    pending
        .iter()
        .map(|p| {
            let from = p.after.as_ref().and_then(|a| entries.iter().position(|e| e.role == "user" && key(e) == *a)).map_or(0, |i| i + 1);
            let want = p.text.trim();
            let hit = (from..entries.len()).find(|&i| !used.contains(&i) && command_of(&entries[i]).is_some_and(|c| c.label() == want));
            hit.map(|i| used.insert(i)).is_some()
        })
        .collect()
}

/// What a note said, for the model chip: a command's output without the
/// command line the server puts first when no user entry shows it.
pub(super) fn note_said(e: &Entry) -> String {
    match command_of(e) {
        Some(c) => c.output.clone(),
        None => e.parts.iter().filter(|p| p.kind == "text").map(|p| p.text.as_str()).collect::<Vec<_>>().join("\n"),
    }
}

/// The name a card's open state goes by (open_runs).
pub(super) fn open_key(i: usize, e: &Entry) -> String {
    if e.id.is_empty() { format!("cmd/{i}") } else { format!("cmd/{}", e.id) }
}

/// Over what the card's height depends on.
pub(super) fn card_hash(h: u64, c: &TranscriptCommand, open: bool) -> u64 {
    let h = rows::mix_str(h, &command_title(c));
    [c.output.len() as u64, c.output.lines().count() as u64, c.clipped as u64, open as u64].iter().fold(h, |h, x| rows::mix(h, *x))
}

impl ChatView {
    /// The server sends command output in the transcript: it is not read
    /// off the screen.
    pub fn set_command_output(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.command_output != on {
            self.command_output = on;
            cx.notify();
        }
    }

    /// The card for a command's output.
    pub(super) fn command_card(&self, i: usize, e: &Entry, c: &TranscriptCommand, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let id = if e.id.is_empty() { format!("cmd{i}") } else { format!("cmd-{}", e.id) };
        let group = SharedString::from(format!("msg-{id}"));
        let key = open_key(i, e);
        let open = self.open_runs.contains(&key);
        let lines = c.output.lines().count();
        let long = lines > SHUT_LINES;
        // 12 px text at the block's line height, and its padding.
        let shut_h = 12. * 1.4 * SHUT_LINES as f32 + 16.;
        let copy = self.copy_button(SharedString::from(id.clone()), group.clone(), c.output.clone(), t, cx);
        div()
            .id(SharedString::from(id.clone()))
            .group(group)
            .flex()
            .flex_col()
            .gap(u(4.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(6.))
                    .text_size(u(12.))
                    .text_color(t.muted)
                    .child(icon("square-terminal", 13., t.muted))
                    .child(div().min_w_0().font_family(self.mono.clone()).text_color(t.text).child(self.text(format!("{id}-title"), visible_unsafe(&command_title(c)))))
                    .child(div().flex_1())
                    .child(copy),
            )
            .child(
                div()
                    .id(SharedString::from(format!("{id}-out")))
                    .when(long && !open, |d| d.max_h(u(shut_h)).overflow_y_scroll())
                    .overflow_x_scroll()
                    .px(u(10.))
                    .py(u(8.))
                    .rounded(u(RADIUS_CONTROL))
                    .border_1()
                    .border_color(t.border)
                    .bg(t.code_bg)
                    .font_family(self.mono.clone())
                    .text_size(u(12.))
                    .line_height(relative(1.4))
                    .text_color(t.text)
                    .child(self.text(format!("{id}-text"), super::prompt::visible_lines(&c.output))),
            )
            .when(c.clipped || long, |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(u(8.))
                        .text_size(u(12.))
                        .text_color(t.subtle)
                        .when(c.clipped, |d| d.child(icon("info", 12., t.subtle)).child("Cut: the output was longer; the terminal has it whole."))
                        .when(long, |d| {
                            let label = if open { "Show less".to_string() } else { format!("Show all {lines} lines") };
                            d.child(div().flex_1()).child(button(SharedString::from(format!("{id}-open")), label, Kind::Ghost, cx).on_click(cx.listener(move |this, _, _, cx| {
                                if !this.open_runs.remove(&key) {
                                    this.open_runs.insert(key.clone());
                                }
                                cx.notify();
                            })))
                        }),
                )
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, role: &str, text: &str, cmd: Option<(&str, &str, &str)>) -> Entry {
        Entry {
            id: id.into(),
            role: role.into(),
            parts: vec![Part { kind: "text".into(), text: text.into(), ..Default::default() }],
            command: cmd.map(|(name, args, output)| TranscriptCommand { name: name.into(), args: args.into(), output: output.into(), clipped: false }),
            ..Default::default()
        }
    }

    #[test]
    fn a_command_line_before_its_card_is_hidden() {
        let e = [
            entry("u1", "user", "/effort low", None),
            entry("n1", "note", "Set effort level to low", Some(("/effort", "low", "Set effort level to low"))),
            entry("u2", "user", "/effort", None),
            entry("n2", "note", "Set effort level to low", Some(("/effort", "low", "Set effort level to low"))),
            entry("u3", "user", "Explain this", None),
            entry("n3", "note", "Plain note", None),
        ];
        assert!(hides_command_line(&e, 0));
        // Another line, a message, a plain note, or a card itself: shown.
        assert!(!hides_command_line(&e, 2) && !hides_command_line(&e, 4) && !hides_command_line(&e, 1) && !hides_command_line(&e, 5));
        // A note named by no command keeps the line before it.
        let e = [entry("u1", "user", "/x", None), entry("n1", "note", "ok", Some(("", "", "ok")))];
        assert!(!hides_command_line(&e, 0));
        assert_eq!(command_title(e[1].command.as_ref().unwrap()), "Command output");
    }

    #[test]
    fn a_card_stands_for_its_pending_command_once() {
        let e = [
            entry("u1", "user", "Hello", None),
            entry("n1", "note", "/context\nContext usage", Some(("/context", "", "Context usage"))),
        ];
        let p = |text: &str, after: Option<&str>| Pending { text: text.into(), after: after.map(Into::into), pics: Vec::new() };
        assert_eq!(noted(&[p("/context", Some("u1")), p("/context", Some("u1"))], &e), [true, false]);
        // Sent after a later message: an earlier card is not its own.
        let e2 = [e[1].clone(), entry("u1", "user", "Hello", None)];
        assert_eq!(noted(&[p("/context", Some("u1"))], &e2), [false]);
        assert_eq!(noted(&[p("/cost", None)], &e), [false]);
    }

    #[test]
    fn the_model_chip_reads_a_cards_output_alone() {
        let e = entry("n1", "note", "/model\nSet model to Sample", Some(("/model", "", "Set model to Sample")));
        assert_eq!(note_said(&e), "Set model to Sample");
        assert_eq!(note_said(&entry("n2", "note", "Set model to Sample", None)), "Set model to Sample");
    }

    #[test]
    fn the_hash_follows_what_the_card_shows() {
        let c = TranscriptCommand { name: "/context".into(), output: "a\nb".into(), ..Default::default() };
        let h = card_hash(1, &c, false);
        assert_ne!(h, card_hash(1, &c, true));
        assert_ne!(h, card_hash(1, &TranscriptCommand { clipped: true, ..c.clone() }, false));
        assert_ne!(h, card_hash(1, &TranscriptCommand { output: "a\nb\nc".into(), ..c.clone() }, false));
        assert_ne!(h, card_hash(1, &TranscriptCommand { args: "x".into(), ..c.clone() }, false));
    }
}

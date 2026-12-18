//! Shell commands run from the Chat of a pane with no agent, as the PWA's
//! (components/shell-chat.tsx, utils/shell-chat.ts): each command is typed
//! into the pane's own terminal, as a person types it, and its output is
//! read back from the pane's text (GET panes/{id}/text: its history and
//! screen, wrapped lines joined). Nothing here talks to an agent.

use super::ChatView;
use crate::terminal_view::TerminalView;
use crate::theme::{RADIUS_CONTROL, Theme};
use crate::ui::{Kind, button, u};
use gpui::{AnyElement, ClipboardItem, Context, Entity, SharedString, Task, div, prelude::*, relative};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

/// How often a running command's output is read again.
const POLL: Duration = Duration::from_millis(1000);
/// The shell echoes the command a moment after it was typed.
const FIRST_READ: Duration = Duration::from_millis(300);
/// Reads after which a command whose echo is not in the text (the screen
/// was cleared) is given up once the shell waits again.
const LOST_AFTER: u32 = 3;
/// History rows one read asks for (the PWA's PANE_TEXT_LINES).
const TEXT_LINES: u32 = 1000;
/// Runs kept per pane, and the output kept per run (its last part).
const MAX_RUNS: usize = 50;
const MAX_OUTPUT_CHARS: usize = 64 * 1024;
/// Output lines drawn per run; the terminal has the rest.
const SHOWN_LINES: usize = 500;

/// Names a pane's shell has while it waits for input (utils/shells.ts).
const KNOWN_SHELLS: [&str; 17] =
    ["ash", "bash", "cmd", "csh", "dash", "elvish", "fish", "ksh", "mksh", "nu", "powershell", "pwsh", "sh", "tcsh", "xonsh", "yash", "zsh"];

/// A process name is a shell's: compared lower-case, without ".exe".
pub fn is_shell(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    KNOWN_SHELLS.contains(&n.strip_suffix(".exe").unwrap_or(&n))
}

#[derive(Clone, Debug, PartialEq)]
pub struct ShellRun {
    pub id: u64,
    pub command: String,
    /// What it printed so far, without its echo line or the prompt it came
    /// back to.
    pub output: String,
    /// Back at the shell's prompt.
    pub done: bool,
    /// Its echo line was not found (the screen was cleared).
    pub lost: bool,
}

#[derive(Default)]
struct PaneRuns {
    runs: Vec<ShellRun>,
    history: Vec<String>,
}

/// The runs of each pane, for as long as the app runs: switching tabs or
/// views keeps them (the PWA keeps them for its browser tab).
static STORE: LazyLock<Mutex<HashMap<String, PaneRuns>>> = LazyLock::new(Default::default);

fn with_store<R>(f: impl FnOnce(&mut HashMap<String, PaneRuns>) -> R) -> R {
    let mut s = STORE.lock().unwrap_or_else(|e| e.into_inner());
    f(&mut s)
}

pub fn runs(pane: &str) -> Vec<ShellRun> {
    with_store(|s| s.get(pane).map(|p| p.runs.clone()).unwrap_or_default())
}

/// Whether a pane has commands sent from its Chat, without copying them.
pub fn has_runs(pane: &str) -> bool {
    with_store(|s| s.get(pane).is_some_and(|p| !p.runs.is_empty()))
}

fn history(pane: &str) -> Vec<String> {
    with_store(|s| s.get(pane).map(|p| p.history.clone()).unwrap_or_default())
}

/// Adds a run (an earlier one still open is left as it was read) and the
/// command to the pane's history.
fn add_run(pane: &str, command: &str) -> u64 {
    with_store(|s| {
        let p = s.entry(pane.to_string()).or_default();
        let id = p.runs.last().map_or(1, |r| r.id + 1);
        for r in &mut p.runs {
            r.done = true;
        }
        p.runs.push(ShellRun { id, command: command.to_string(), output: String::new(), done: false, lost: false });
        if p.runs.len() > MAX_RUNS {
            p.runs.remove(0);
        }
        if p.history.last().map(String::as_str) != Some(command) {
            p.history.push(command.to_string());
        }
        id
    })
}

/// Changes run `id`; false when nothing changed.
fn update_run(pane: &str, id: u64, output: Option<String>, done: bool, lost: bool) -> bool {
    with_store(|s| {
        let Some(r) = s.get_mut(pane).and_then(|p| p.runs.iter_mut().find(|r| r.id == id)) else { return false };
        let output = output.map(|o| keep_tail(o, MAX_OUTPUT_CHARS)).unwrap_or_else(|| r.output.clone());
        let next = ShellRun { output, done, lost, ..r.clone() };
        let changed = *r != next;
        *r = next;
        changed
    })
}

fn clear_runs(pane: &str) {
    with_store(|s| {
        if let Some(p) = s.get_mut(pane) {
            p.runs.clear();
        }
    })
}

/// The last `max` bytes of s, cut at a character.
fn keep_tail(s: String, max: usize) -> String {
    if s.len() <= max {
        return s;
    }
    let mut i = s.len() - max;
    while !s.is_char_boundary(i) {
        i += 1;
    }
    s[i..].to_string()
}

/// What a command printed, found in the pane's text.
#[derive(Debug, PartialEq)]
pub struct CommandOutput {
    pub found: bool,
    pub output: String,
    pub done: bool,
}

/// A prompt ends in one of these, then spaces (bash, zsh, sh, fish,
/// PowerShell).
fn ends_as_prompt(s: &str) -> bool {
    s.trim_end().chars().last().is_some_and(|c| matches!(c, '$' | '#' | '%' | '>' | '❯' | '›' | '»'))
}

/// Everything after the last line that echoed the command (a prompt, then
/// the command), up to the prompt the shell came back to. The same prompt
/// again ends it; another one (a cd changed its folder) only while the pane
/// shows its shell again (shell_idle), since a program's own last line may
/// end as a prompt does (commandOutput in utils/shell-chat.ts).
pub fn command_output(text: &str, command: &str, shell_idle: bool) -> CommandOutput {
    let none = CommandOutput { found: false, output: String::new(), done: false };
    let lines: Vec<&str> = text.split('\n').collect();
    let last = command.trim().split('\n').next_back().unwrap_or("").trim();
    if last.is_empty() {
        return none;
    }
    for i in (0..lines.len()).rev() {
        let line = lines[i].trim_end();
        let Some(prompt) = line.strip_suffix(last) else { continue };
        if !ends_as_prompt(prompt) {
            continue;
        }
        let rest = &lines[i + 1..];
        let end = rest.last().map(|l| l.trim_end()).unwrap_or("");
        let done = !rest.is_empty() && is_prompt_line(end, prompt, shell_idle);
        let body = if done { &rest[..rest.len() - 1] } else { rest };
        return CommandOutput { found: true, output: trim_blank_edges(body).join("\n"), done };
    }
    none
}

/// A line the shell shows when it waits: the echo line's prompt with
/// nothing typed after it, or another prompt while the pane shows its shell.
fn is_prompt_line(line: &str, prompt: &str, shell_idle: bool) -> bool {
    line == prompt.trim_end() || (shell_idle && ends_as_prompt(line) && line.chars().count() <= 200)
}

fn trim_blank_edges<'a>(lines: &[&'a str]) -> Vec<&'a str> {
    let a = lines.iter().position(|l| !l.trim().is_empty()).unwrap_or(lines.len());
    let b = lines.iter().rposition(|l| !l.trim().is_empty()).map_or(a, |i| i + 1);
    lines[a..b.max(a)].to_vec()
}

/// The last SHOWN_LINES lines of an output, and whether lines were left out.
fn shown(output: &str) -> (&str, bool) {
    let n = output.matches('\n').count() + 1;
    if n <= SHOWN_LINES {
        return (output, false);
    }
    let mut skip = n - SHOWN_LINES;
    for (i, b) in output.bytes().enumerate() {
        if b == b'\n' {
            skip -= 1;
            if skip == 0 {
                return (&output[i + 1..], true);
            }
        }
    }
    (output, false)
}

/// Walking the commands sent before with Up and Down: Up goes back from
/// the newest, Down forward, past the newest back to what was being typed.
#[derive(Default)]
pub struct History {
    pos: Option<usize>,
    draft: String,
}

impl History {
    pub fn up(&mut self, items: &[String], current: &str) -> Option<String> {
        if items.is_empty() {
            return None;
        }
        let next = match self.pos {
            None => {
                self.draft = current.to_string();
                items.len() - 1
            }
            Some(0) => return None,
            Some(p) => p.min(items.len()) - 1,
        };
        self.pos = Some(next);
        Some(items[next].clone())
    }

    pub fn down(&mut self, items: &[String]) -> Option<String> {
        let p = self.pos?;
        if p + 1 < items.len() {
            self.pos = Some(p + 1);
            return Some(items[p + 1].clone());
        }
        self.pos = None;
        Some(std::mem::take(&mut self.draft))
    }

    pub fn reset(&mut self) {
        self.pos = None;
        self.draft.clear();
    }
}

/// Whom the box's text was typed for.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Typed {
    Agent,
    /// Nothing is known of a pane at first: text typed then is not an
    /// agent's.
    #[default]
    Shell,
}

/// Two texts, one after the other.
pub(super) fn joined(a: &str, b: &str) -> String {
    let (a, b) = (a.trim_end(), b.trim_end());
    if a.is_empty() || b.is_empty() { format!("{a}{b}") } else { format!("{a}\n\n{b}") }
}

/// The box goes from one to the other: a message typed for an agent is taken
/// out of it before a shell can run it, and comes back with the next agent,
/// before what is typed by then. Returns the box's new text, when it changes.
fn set_aside(was: Typed, now: Typed, kept: &mut String, text: &str) -> Option<String> {
    match (was, now) {
        (Typed::Agent, Typed::Shell) if !text.trim().is_empty() => {
            *kept = joined(kept, text);
            Some(String::new())
        }
        (Typed::Shell, Typed::Agent) if !kept.is_empty() => Some(joined(&std::mem::take(kept), text)),
        _ => None,
    }
}

/// The shell side of a Chat: what the workspace tells it about the pane,
/// and the reading of the running command.
#[derive(Default)]
pub struct Shell {
    /// The pane's terminal (its stream), where commands are typed.
    term: Option<Entity<TerminalView>>,
    /// The pane's process, as the snapshot has it (bash, vim...).
    process: String,
    /// The server reads a pane's text (caps.paneText).
    pane_text: bool,
    /// This device may type (not view-only).
    can_write: bool,
    pub(super) history: History,
    /// Whom the composer's text is for, and an agent's message kept out of it
    /// while it runs commands; each pane's own (chat_view/drafts.rs).
    pub(super) typed: Typed,
    pub(super) kept: String,
    /// The run being read, and its reading.
    reading: Option<(String, u64)>,
    _poll: Option<Task<()>>,
}

impl ChatView {
    /// What the workspace knows of the pane: its terminal (if it streams
    /// this pane), its process, and whether commands can run from here.
    pub fn set_shell(&mut self, term: Option<Entity<TerminalView>>, process: String, pane_text: bool, can_write: bool, cx: &mut Context<Self>) {
        let same_term = self.shell.term.as_ref().map(|t| t.entity_id()) == term.as_ref().map(|t| t.entity_id());
        let changed = !same_term || self.shell.process != process || self.shell.pane_text != pane_text || self.shell.can_write != can_write;
        self.shell.term = term;
        self.shell.process = process;
        self.shell.pane_text = pane_text;
        self.shell.can_write = can_write;
        if changed {
            let on = self.shell_on();
            self.composer.update(cx, |c, _| {
                c.set_history_keys(on);
                c.set_accepts_images(!on);
            });
            self.shell_resume(cx);
            cx.notify();
        }
    }

    /// Commands can run from the Chat: a pane with no agent, its text
    /// readable, a device that may type.
    fn shell_avail(&self) -> bool {
        self.no_session && self.pane_agent.0.is_empty() && self.starting.is_none() && self.shell.pane_text && self.shell.can_write
    }

    fn shell_idle(&self) -> bool {
        is_shell(&self.shell.process)
    }

    /// The Chat is the pane's shell now: it waits for a command, or runs
    /// one sent from here.
    pub(super) fn shell_on(&self) -> bool {
        self.shell_avail() && (self.shell_idle() || has_runs(&self.pane))
    }

    /// Keeps an agent's message out of a shell's box, and the other way
    /// round; true when the box's text changed. While nothing is known of the
    /// pane (its conversation is being read) the text stays as it is.
    pub(super) fn sync_typed(&mut self, cx: &mut Context<Self>) -> bool {
        let now = if self.shell_on() {
            Typed::Shell
        } else if self.starting.is_some() || !self.pane_agent.0.is_empty() || !self.cursor.is_empty() {
            Typed::Agent
        } else {
            return false;
        };
        let was = std::mem::replace(&mut self.shell.typed, now);
        if was == now {
            return false;
        }
        let text = self.composer.read(cx).text();
        let Some(text) = set_aside(was, now, &mut self.shell.kept, &text) else { return false };
        self.composer.update(cx, |c, cx| c.set_text(text, cx));
        true
    }

    /// A message that did not go is back in the box, after what was typed
    /// there since (neither is lost); a shell's box never gets it.
    pub(super) fn put_back(&mut self, text: String, cx: &mut Context<Self>) {
        self.sync_typed(cx);
        if self.shell.typed == Typed::Shell {
            self.shell.kept = joined(&self.shell.kept, &text);
            return;
        }
        let now = self.composer.read(cx).text();
        if now.trim() == text.trim() {
            return;
        }
        let back = if now.trim().is_empty() { text } else { joined(&now, &text) };
        self.composer.update(cx, |c, cx| c.set_text(back, cx));
    }

    /// Over a shell's box: the agent's message kept out of it.
    pub(super) fn kept_note(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        (self.shell.typed == Typed::Shell && !self.shell.kept.is_empty()).then(|| {
            div()
                .mx(u(16.))
                .flex()
                .items_center()
                .gap(u(8.))
                .text_size(u(12.))
                .text_color(t.muted)
                .child(div().flex_1().min_w_0().child("No agent runs here now. Your message to it is kept, and comes back in this box with the next agent."))
                .child(button("chat-kept-copy", "Copy it", Kind::Ghost, cx).h(u(28.)).on_click(cx.listener(|this, _, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(this.shell.kept.clone()));
                })))
                .into_any_element()
        })
    }

    pub(super) fn shell_running(&self) -> bool {
        self.shell_on() && runs(&self.pane).last().is_some_and(|r| !r.done)
    }

    /// The composer's grey text in a shell.
    pub(super) fn shell_placeholder(&self) -> Option<&'static str> {
        if !self.shell_on() {
            None
        } else if self.shell_running() {
            Some("Input to the running command")
        } else {
            Some("Command to run")
        }
    }

    /// Types text into the pane's terminal; false when it took nothing.
    fn shell_type(&self, text: &str, cx: &mut Context<Self>) -> bool {
        let Some(term) = self.shell.term.clone() else { return false };
        term.update(cx, |t, cx| t.type_text(text, cx))
    }

    /// Enter in a shell: the command runs, or while one runs, the line goes
    /// to it (an answer; a password prompt reads it as typed).
    pub(super) fn shell_send(&mut self, cx: &mut Context<Self>) {
        let text = self.composer.read(cx).text();
        let running = self.shell_running();
        let command = text.trim().to_string();
        if !running && command.is_empty() {
            return;
        }
        let typed = if running { format!("{text}\r") } else { format!("{command}\r") };
        if !self.shell_type(&typed, cx) {
            self.error = Some("The terminal is not connected; try again in a moment.".into());
            cx.notify();
            return;
        }
        self.error = None;
        self.shell.history.reset();
        self.composer.update(cx, |c, cx| c.set_text("", cx));
        if !running {
            add_run(&self.pane, &command);
            self.stick = true;
            self.scroll.scroll_to_bottom();
            self.shell_resume(cx);
        }
        cx.notify();
    }

    /// Ctrl+C to the running command.
    fn shell_interrupt(&mut self, cx: &mut Context<Self>) {
        if !self.shell_type("\u{3}", cx) {
            self.error = Some("The terminal is not connected; try again in a moment.".into());
        }
        cx.notify();
    }

    /// Up or Down on the composer's first or last line: the commands sent
    /// before.
    pub(super) fn shell_history(&mut self, up: bool, cx: &mut Context<Self>) {
        let items = history(&self.pane);
        let current = self.composer.read(cx).text();
        let next = if up { self.shell.history.up(&items, &current) } else { self.shell.history.down(&items) };
        if let Some(text) = next {
            self.composer.update(cx, |c, cx| c.set_text(text, cx));
        }
    }

    /// Reads the pane's last run while it is not done (once at a time).
    pub(super) fn shell_resume(&mut self, cx: &mut Context<Self>) {
        let pane = self.pane.clone();
        let Some(run) = runs(&pane).last().cloned().filter(|r| !r.done) else {
            self.shell.reading = None;
            self.shell._poll = None;
            return;
        };
        if self.shell.reading.as_ref() == Some(&(pane.clone(), run.id)) {
            return;
        }
        self.shell.reading = Some((pane.clone(), run.id));
        let client = self.client.clone();
        self.shell._poll = Some(cx.spawn(async move |this, cx| {
            let mut misses = 0;
            cx.background_executor().timer(FIRST_READ).await;
            loop {
                let r = client.pane_text(&pane, TEXT_LINES).await;
                let go_on = this
                    .update(cx, |this, cx| {
                        if this.shell.reading.as_ref() != Some(&(pane.clone(), run.id)) {
                            return false;
                        }
                        let idle = this.shell_idle();
                        let mut done = false;
                        if let Ok(t) = r {
                            let out = command_output(&t.text, &run.command, idle);
                            if out.found {
                                misses = 0;
                                done = out.done;
                                update_run(&pane, run.id, Some(out.output), out.done, false);
                            } else {
                                misses += 1;
                                if misses >= LOST_AFTER && idle {
                                    update_run(&pane, run.id, None, true, true);
                                    done = true;
                                }
                            }
                        }
                        if done {
                            this.shell.reading = None;
                        }
                        if this.stick {
                            this.scroll.scroll_to_bottom();
                        }
                        cx.notify();
                        !done
                    })
                    .unwrap_or(false);
                if !go_on {
                    break;
                }
                cx.background_executor().timer(POLL).await;
            }
        }));
    }

    /// The runs, for the Chat's list: each command, what it printed and
    /// how it is, with a header to clear them or open the terminal.
    pub(super) fn shell_list(&self, t: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if !self.shell_on() {
            return Vec::new();
        }
        let runs = runs(&self.pane);
        if runs.is_empty() {
            return Vec::new();
        }
        let running = runs.last().is_some_and(|r| !r.done);
        let full_screen = running && self.shell.term.as_ref().is_some_and(|term| term.read(cx).alt_screen());
        let mut list = vec![
            div()
                .flex()
                .items_center()
                .gap(u(6.))
                .text_size(u(12.))
                .text_color(t.muted)
                .child(div().flex_1().child("Commands in this pane"))
                .child(button("shell-open-term", "Open terminal", Kind::Ghost, cx).on_click(cx.listener(|_, _, _, cx| cx.emit(super::ChatEvent::ShowTerminal))))
                .when(!running, |d| {
                    d.child(button("shell-clear", "Clear", Kind::Ghost, cx).on_click(cx.listener(|this, _, _, cx| {
                        clear_runs(&this.pane);
                        cx.notify();
                    })))
                })
                .into_any_element(),
        ];
        for r in &runs {
            list.push(self.run_entry(r, full_screen && !r.done, t, cx));
        }
        list
    }

    fn run_entry(&self, r: &ShellRun, full_screen: bool, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let (out, cut) = shown(&r.output);
        let program = if is_shell(&self.shell.process) || self.shell.process.is_empty() { "This program".to_string() } else { self.shell.process.clone() };
        let note: Option<String> = if full_screen {
            Some(format!("{program} needs the terminal: open it to use it."))
        } else if r.lost {
            Some("Its output is no longer on the screen (it was cleared); open the terminal to see it".into())
        } else if !r.done {
            Some("Running…".into())
        } else if r.output.is_empty() {
            Some("No output".into())
        } else {
            None
        };
        let id = r.id;
        div()
            .id(SharedString::from(format!("shell-run-{id}")))
            .flex()
            .flex_col()
            .gap(u(4.))
            .child(
                div().w_full().flex().justify_end().child(
                    div()
                        .max_w(relative(0.9))
                        .px(u(12.))
                        .py(u(6.))
                        .rounded(u(10.))
                        .bg(t.user_msg_bg)
                        .font_family(self.mono.clone())
                        .text_size(u(13.))
                        .text_color(t.text)
                        .flex()
                        .gap(u(6.))
                        .child(div().text_color(t.subtle).child("$"))
                        .child(self.text(format!("shell-cmd-{id}"), r.command.clone())),
                ),
            )
            .when(cut, |d| {
                d.child(div().text_size(u(12.)).text_color(t.subtle).child(format!("The last {SHOWN_LINES} lines; the terminal has the rest.")))
            })
            .when(!out.is_empty() && !full_screen, |d| {
                d.child(
                    div()
                        .id(SharedString::from(format!("shell-out-{id}")))
                        .max_h(u(480.))
                        .overflow_y_scroll()
                        .px(u(12.))
                        .py(u(8.))
                        .rounded(u(RADIUS_CONTROL))
                        .border_1()
                        .border_color(t.border)
                        .bg(t.output_bg)
                        .font_family(self.mono.clone())
                        .text_size(u(12.5))
                        .line_height(relative(1.35))
                        .text_color(t.text)
                        .child(self.text(format!("shell-out-{id}-t"), out.to_string())),
                )
            })
            .children(note.map(|n| {
                div()
                    .flex()
                    .items_center()
                    .gap(u(6.))
                    .text_size(u(12.))
                    .text_color(if full_screen { t.warn } else { t.subtle })
                    .when(!r.done && !full_screen, |d| d.child(div().size(u(6.)).rounded_full().bg(t.warn)))
                    .child(n)
                    .when(full_screen, |d| {
                        d.child(button(SharedString::from(format!("shell-full-{id}")), "Open terminal", Kind::Ghost, cx).on_click(cx.listener(|_, _, _, cx| cx.emit(super::ChatEvent::ShowTerminal))))
                    })
            }))
            .into_any_element()
    }

    /// The Ctrl+C button beside Send while a command runs.
    pub(super) fn shell_stop_button(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.shell_running() {
            return None;
        }
        Some(
            div()
                .id("shell-ctrl-c")
                .h(u(32.))
                .px(u(8.))
                .flex()
                .items_center()
                .gap(u(4.))
                .rounded(u(RADIUS_CONTROL))
                .text_size(u(12.))
                .text_color(t.muted)
                .cursor_pointer()
                .hover(|s| s.bg(t.surface).text_color(t.text))
                .child(div().size(u(10.)).rounded(gpui::px(2.)).bg(t.muted))
                .child("Ctrl+C")
                .on_click(cx.listener(|this, _, _, cx| this.shell_interrupt(cx)))
                .into_any_element(),
        )
    }

    /// The note in an empty Chat when it is a shell.
    pub(super) fn shell_empty_note(&self) -> Option<String> {
        (self.shell_on() && runs(&self.pane).is_empty()).then(|| "Your message runs as a command in this pane's shell.".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_agents_message_never_stays_in_a_shells_box() {
        use Typed::{Agent, Shell};
        let mut kept = String::new();
        // The agent exits: the quote leaves the box, and comes back.
        assert_eq!(set_aside(Agent, Shell, &mut kept, "look:\n\n> Yes.\n"), Some(String::new()));
        assert_eq!(kept, "look:\n\n> Yes.");
        assert_eq!(set_aside(Shell, Agent, &mut kept, ""), Some("look:\n\n> Yes.".into()));
        assert!(kept.is_empty());
        // Twice: none is lost.
        set_aside(Agent, Shell, &mut kept, "one");
        set_aside(Agent, Shell, &mut kept, "two");
        assert_eq!(set_aside(Shell, Agent, &mut kept, "three"), Some("one\n\ntwo\n\nthree".into()));
        // Nothing typed, nothing kept or no change: the box is left alone.
        assert_eq!(set_aside(Agent, Shell, &mut kept, " \n"), None);
        assert_eq!(set_aside(Shell, Agent, &mut kept, "claude"), None);
        assert_eq!(set_aside(Shell, Shell, &mut kept, "ls"), None);
        assert_eq!(set_aside(Agent, Agent, &mut kept, "hi"), None);
        assert!(kept.is_empty());
    }

    #[test]
    fn output_between_the_echo_and_the_prompt() {
        let text = "old\nuser@box:~$ ls -1\na.txt\nb.txt\nuser@box:~$";
        assert_eq!(command_output(text, "ls -1", false), CommandOutput { found: true, output: "a.txt\nb.txt".into(), done: true });
        // Still printing: no prompt after it yet.
        let text = "user@box:~$ ping x\nreply 1\nreply 2";
        assert_eq!(command_output(text, "ping x", false), CommandOutput { found: true, output: "reply 1\nreply 2".into(), done: false });
        // The last echo wins (the same command run twice).
        let text = "$ echo hi\nhi\n$ echo hi\nhi again\n$";
        assert_eq!(command_output(text, "echo hi", false).output, "hi again");
    }

    #[test]
    fn another_prompt_ends_it_only_while_the_shell_waits() {
        // cd changed the folder: the new prompt differs from the echo's.
        let text = "user@box:~$ cd src\nuser@box:~/src$";
        assert!(!command_output(text, "cd src", false).done);
        let out = command_output(text, "cd src", true);
        assert!(out.done && out.output.is_empty());
        // PowerShell.
        let text = "PS C:\\w> dir\n  Directory: C:\\w\nPS C:\\w>";
        assert_eq!(command_output(text, "dir", false).output, "  Directory: C:\\w");
    }

    #[test]
    fn a_cleared_screen_or_no_prompt_is_not_found() {
        assert!(!command_output("just output\nmore", "ls", false).found);
        // The command inside output, not after a prompt.
        assert!(!command_output("see ls", "ls", false).found);
        assert!(!command_output("$ ", "  ", false).found);
    }

    #[test]
    fn shells_by_name() {
        assert!(is_shell("bash") && is_shell("PWSH.EXE") && is_shell("zsh"));
        assert!(!is_shell("vim") && !is_shell("") && !is_shell("python3"));
    }

    #[test]
    fn history_walks_back_and_returns_to_the_draft() {
        let items: Vec<String> = ["ls", "pwd", "git status"].iter().map(|s| s.to_string()).collect();
        let mut h = History::default();
        assert_eq!(h.up(&items, "gi").as_deref(), Some("git status"));
        assert_eq!(h.up(&items, "").as_deref(), Some("pwd"));
        assert_eq!(h.up(&items, "").as_deref(), Some("ls"));
        assert_eq!(h.up(&items, ""), None);
        assert_eq!(h.down(&items).as_deref(), Some("pwd"));
        assert_eq!(h.down(&items).as_deref(), Some("git status"));
        assert_eq!(h.down(&items).as_deref(), Some("gi"));
        assert_eq!(h.down(&items), None);
        assert_eq!(History::default().up(&[], "x"), None);
    }

    #[test]
    fn long_output_shows_its_end() {
        let long: String = (1..=SHOWN_LINES + 20).map(|i| i.to_string()).collect::<Vec<_>>().join("\n");
        let (s, cut) = shown(&long);
        assert!(cut);
        assert!(s.starts_with("21\n") && s.ends_with(&(SHOWN_LINES + 20).to_string()));
        assert_eq!(shown("a\nb"), ("a\nb", false));
        assert_eq!(keep_tail("héllo".into(), 4), "llo");
    }

    #[test]
    fn runs_are_kept_per_pane() {
        let pane = "test-pane-runs";
        clear_runs(pane);
        let a = add_run(pane, "ls");
        let b = add_run(pane, "pwd");
        let r = runs(pane);
        assert_eq!((r.len(), r[0].done, r[1].done), (2, true, false));
        assert!(update_run(pane, b, Some("/home".into()), true, false));
        assert!(!update_run(pane, b, Some("/home".into()), true, false));
        assert_eq!(runs(pane)[1].output, "/home");
        assert_eq!(history(pane), ["ls", "pwd"]);
        assert!(a < b);
        clear_runs(pane);
        assert!(runs(pane).is_empty());
    }
}

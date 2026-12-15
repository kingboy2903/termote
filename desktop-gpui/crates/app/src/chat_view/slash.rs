//! The commands offered while a command is typed in the composer, as the
//! PWA's (utils/slash-commands.ts, components/slash-command-list.tsx): the
//! agent's built-ins after "/" at the message's start, then the custom
//! commands and skills the server lists for the pane (…/agent/commands),
//! after the agent's own trigger: "/" for Claude Code (anywhere in a message
//! too), "$" for a Codex skill, "/" for an OpenCode command and "@" for its
//! skills. The list is read once it is first wanted and kept 30 s per pane.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use gpui::{AnyElement, Context, Focusable, SharedString, div, prelude::*, px, relative, uniform_list};
use termote_client::commands::AgentCommand;

use super::{ChatView, visible_unsafe};
use crate::theme::Theme;
use crate::ui::u;

/// How long a pane's custom commands are reused (use-agent-commands.ts).
const COMMANDS_TTL: Duration = Duration::from_secs(30);
/// Rows shown before the list scrolls.
const ROWS: usize = 7;
const ROW_H: f32 = 34.;

#[derive(Clone, Debug, PartialEq)]
pub struct Command {
    /// Without its trigger.
    pub name: String,
    pub description: String,
    /// builtin, project, user, plugin, system, custom.
    pub source: String,
    pub skill: bool,
    pub trigger: char,
    /// Opens a screen the Chat cannot drive: sent at once when picked.
    pub terminal: bool,
    /// Ends the agent: typed in, never sent by the pick.
    pub confirm: bool,
}

/// (name, description, terminal, confirm)
type Builtin = (&'static str, &'static str, bool, bool);

// Claude Code 2.1.x and Codex 0.162 built-ins and OpenCode's own commands,
// as the PWA lists them, with its English descriptions.
const CLAUDE: &[Builtin] = &[
    ("exit", "Exit Claude Code", false, true),
    ("add-dir", "Add a working directory for this session", false, false),
    ("agents", "Create or manage subagents", false, false),
    ("branch", "Branch the conversation at this point", false, false),
    ("btw", "Ask a side question about this session", false, false),
    ("clear", "Start a new conversation with empty context", false, false),
    ("compact", "Summarize the conversation to free up context", false, false),
    ("config", "Open the settings", true, false),
    ("context", "Show current context usage", false, false),
    ("copy", "Copy the last response to the clipboard", true, false),
    ("cost", "Show session cost and usage", true, false),
    ("diff", "Review the changes in the working tree", true, false),
    ("doctor", "Check the Claude Code setup", false, false),
    ("effort", "Set the effort level", false, false),
    ("export", "Export the conversation", true, false),
    ("fast", "Toggle fast mode", false, false),
    ("feedback", "Send feedback about Claude Code", true, false),
    ("help", "Show help and available commands", true, false),
    ("hooks", "View hook configurations", true, false),
    ("ide", "Manage IDE integrations", true, false),
    ("init", "Initialize the project with a CLAUDE.md guide", false, false),
    ("login", "Sign in to your Anthropic account", true, false),
    ("logout", "Sign out from your Anthropic account", true, false),
    ("mcp", "Manage MCP servers", true, false),
    ("memory", "Edit CLAUDE.md files and auto memory", true, false),
    ("model", "Switch the model", true, false),
    ("permissions", "Manage tool permission rules", true, false),
    ("plan", "Enter plan mode", false, false),
    ("plugin", "Manage plugins", true, false),
    ("recap", "Summarize this session in one line", false, false),
    ("release-notes", "View the changelog", true, false),
    ("reload-plugins", "Reload active plugins", false, false),
    ("reload-skills", "Re-scan skills and commands", false, false),
    ("rename", "Rename this session", false, false),
    ("resume", "Resume another conversation", true, false),
    ("review", "Review the current diff, a PR or a branch", false, false),
    ("rewind", "Rewind the conversation or code", true, false),
    ("security-review", "Review the branch for security issues", false, false),
    ("skills", "List available skills", true, false),
    ("status", "Show version, model and account", true, false),
    ("statusline", "Configure Claude Code's status line", false, false),
    ("tasks", "View and manage background work", true, false),
    ("theme", "Change the color theme", true, false),
    ("usage", "Show plan usage limits", true, false),
];

const CODEX: &[Builtin] = &[
    ("exit", "Exit Codex", false, true),
    ("agents", "Open the agent command center", true, false),
    ("approve", "Approve one retry of a recent auto-review denial", true, false),
    ("apps", "Manage apps", true, false),
    ("archive", "Archive this session", true, false),
    ("btw", "Start a side conversation in an ephemeral fork", true, false),
    ("cd", "Change the current working directory", false, false),
    ("clear", "Clear the terminal and start a new chat", false, false),
    ("compact", "Summarize the conversation to free up context", false, false),
    ("copy", "Copy the last response or part of it", true, false),
    ("daemon", "Manage the local background server", true, false),
    ("debug-config", "Show config layers and requirement sources", true, false),
    ("delete", "Permanently delete this session", true, false),
    ("diff", "Show the git diff, untracked files included", true, false),
    ("experimental", "Toggle experimental features", true, false),
    ("export", "Export the conversation as Markdown", true, false),
    ("feedback", "Send logs to the maintainers", true, false),
    ("fork", "Fork the current chat", true, false),
    ("goal", "Set or view the goal of a long-running task", false, false),
    ("hooks", "View and manage lifecycle hooks", true, false),
    ("import", "Import setup, this project and chats from Claude Code", true, false),
    ("init", "Create an AGENTS.md file with instructions for Codex", false, false),
    ("keymap", "Remap TUI shortcuts", true, false),
    ("logout", "Log out of Codex", false, true),
    ("mcp", "List MCP tools", true, false),
    ("memories", "Configure memory use and generation", true, false),
    ("model", "Choose the model and reasoning effort", true, false),
    ("new", "Start a new chat", true, false),
    ("permissions", "Choose what Codex is allowed to do", true, false),
    ("pets", "Choose or hide the terminal pet", true, false),
    ("plan", "Switch to Plan mode", false, false),
    ("plugins", "Browse plugins", true, false),
    ("ps", "List background terminals", true, false),
    ("pwd", "Show the current working directory", true, false),
    ("raw", "Toggle raw scrollback mode", false, false),
    ("recap", "Summarize the conversation now", false, false),
    ("rename", "Rename the current thread", false, false),
    ("resume", "Resume a saved chat", true, false),
    ("review", "Review the current changes and find issues", false, false),
    ("side", "Start a side conversation in an ephemeral fork", true, false),
    ("skills", "Use skills to improve how Codex performs tasks", true, false),
    ("status", "Show the session configuration and token usage", true, false),
    ("statusline", "Configure the items of the status line", true, false),
    ("stop", "Stop all background terminals", false, false),
    ("subagents", "Switch between this session's subagents", true, false),
    ("theme", "Choose a syntax highlighting theme", true, false),
    ("title", "Configure the items of the terminal title", true, false),
    ("tui", "Choose the TUI mode for the next launch", true, false),
    ("usage", "View account usage or use a usage limit reset", true, false),
    ("vim", "Toggle Vim mode for the composer", false, false),
    ("warnings", "View retained warnings and diagnostic details", true, false),
    ("worktree", "Start or continue a conversation in a new worktree", true, false),
];

const OPENCODE: &[Builtin] = &[
    ("goal", "Keep working until an objective is met (pause, resume or clear it)", false, false),
    ("init", "Set up AGENTS.md for this project", false, false),
    ("review", "Review changes (a commit, branch or PR; uncommitted ones by default)", false, false),
];

/// The agent's built-ins, always after "/".
pub fn builtins(agent: &str) -> Vec<Command> {
    let list = match agent {
        "claude" => CLAUDE,
        "codex" => CODEX,
        "opencode" => OPENCODE,
        _ => &[],
    };
    list.iter()
        .map(|&(name, description, terminal, confirm)| Command {
            name: name.into(),
            description: description.into(),
            source: "builtin".into(),
            skill: false,
            trigger: '/',
            terminal,
            confirm,
        })
        .collect()
}

/// The character the agent's skills are named after anywhere in a
/// message, when it is not its commands' "/".
fn skill_trigger(agent: &str) -> Option<char> {
    match agent {
        "codex" => Some('$'),
        "opencode" => Some('@'),
        _ => None,
    }
}

/// The trigger of a custom command or skill the server listed.
fn custom_trigger(agent: &str, skill: bool) -> char {
    if skill && let Some(t) = skill_trigger(agent) {
        return t;
    }
    if agent == "codex" { '$' } else { '/' }
}

/// The server's commands and skills of agent, each with its trigger.
pub fn customs(agent: &str, list: &[AgentCommand]) -> Vec<Command> {
    list.iter()
        .map(|c| {
            let skill = c.kind == "skill";
            Command {
                name: c.name.clone(),
                description: c.description.clone(),
                source: c.source.clone(),
                skill,
                trigger: custom_trigger(agent, skill),
                terminal: false,
                confirm: false,
            }
        })
        .collect()
}

/// The word being typed after a trigger and the range a pick replaces.
#[derive(Clone, Debug, PartialEq)]
pub struct Query {
    pub trigger: char,
    pub query: String,
    pub start: usize,
    pub end: usize,
}

impl Query {
    /// Where the agent reads a command: the message's start. Built-ins are
    /// offered there only.
    pub fn at_start(&self) -> bool {
        self.trigger == '/' && self.start == 0
    }

    /// The word as typed: another one, or more of it, opens the list again
    /// after Escape.
    fn key(&self) -> String {
        format!("{}{}\n{}", self.trigger, self.start, self.query)
    }
}

/// What is being typed (commandQuery): "/name" while the whole message is
/// only a command name; for Claude Code also the "/name" word the caret
/// ends anywhere; with a skill trigger ("$", "@") also the "$name" or
/// "@name" word the caret ends. caret is None while text is selected.
pub fn command_query(text: &str, caret: Option<usize>, agent: &str) -> Option<Query> {
    if let Some(rest) = text.strip_prefix('/')
        && !rest.chars().any(char::is_whitespace)
    {
        return Some(Query { trigger: '/', query: rest.into(), start: 0, end: text.len() });
    }
    let caret = caret?.min(text.len());
    if !text.is_char_boundary(caret) {
        return None;
    }
    let before = &text[..caret];
    let start = before.char_indices().rev().find(|(_, c)| c.is_whitespace()).map(|(i, c)| i + c.len_utf8()).unwrap_or(0);
    let head = &before[start..];
    let trigger = head.chars().next()?;
    let name = &head[trigger.len_utf8()..];
    let allowed = (trigger == '/' && agent == "claude") || (trigger != '/' && skill_trigger(agent) == Some(trigger));
    if !allowed || name.contains(trigger) {
        return None;
    }
    let after = &text[caret..];
    let end = caret + after.find(char::is_whitespace).unwrap_or(after.len());
    Some(Query { trigger, query: name.into(), start, end })
}

/// The commands q offers, in order: built-ins first (only at the message's
/// start), then the custom ones; a name met again after the same trigger
/// is left out, as the first one is what the agent runs.
pub fn offered(agent: &str, custom: &[Command], q: &Query) -> Vec<Command> {
    let mut seen = std::collections::HashSet::new();
    let built = if q.at_start() { builtins(agent) } else { Vec::new() };
    built
        .into_iter()
        .chain(custom.iter().cloned())
        .filter(|c| c.trigger == q.trigger)
        .filter(|c| seen.insert(c.name.clone()))
        .collect()
}

/// Names starting with the query first, then those holding it in the name
/// or the description; each group keeps the list's order.
pub fn filter(commands: Vec<Command>, query: &str) -> Vec<Command> {
    let q = query.to_lowercase();
    if q.is_empty() {
        return commands;
    }
    let (mut prefix, mut rest) = (Vec::new(), Vec::new());
    for c in commands {
        let name = c.name.to_lowercase();
        if name.starts_with(&q) {
            prefix.push(c);
        } else if name.contains(&q) || c.description.to_lowercase().contains(&q) {
            rest.push(c);
        }
    }
    prefix.extend(rest);
    prefix
}

/// The text after picking c for q (applyPick): the typed word replaced by
/// the trigger and the name, then a space unless one follows, the caret
/// after it.
pub fn apply_pick(text: &str, q: &Query, c: &Command) -> (String, usize) {
    let rest = &text[q.end.min(text.len())..];
    let word = format!("{}{}", q.trigger, c.name);
    let space = if rest.starts_with(char::is_whitespace) { "" } else { " " };
    let step = if !space.is_empty() || rest.starts_with(' ') { 1 } else { 0 };
    (format!("{}{}{}{}", &text[..q.start], word, space, rest), q.start + word.len() + step)
}

/// The list's state in one Chat.
#[derive(Default)]
pub struct Slash {
    /// Each pane's custom commands and when they were read.
    cache: HashMap<String, (Instant, Vec<AgentCommand>)>,
    loading: Option<String>,
    /// The typed word the list was closed on (Escape).
    dismissed: Option<String>,
    /// The typed word the highlighted row belongs to.
    active_for: String,
    active: usize,
}

/// The list as this frame shows it.
pub struct Open {
    pub query: Query,
    pub rows: Vec<Command>,
}

impl ChatView {
    fn slash_agent(&self) -> String {
        let a = if self.agent.is_empty() { &self.pane_agent.0 } else { &self.agent };
        a.to_ascii_lowercase()
    }

    /// The list to show now, if any, reading the pane's commands when they
    /// are first wanted (or 30 s old). O(commands), only while it is open.
    pub(super) fn slash_open(&mut self, cx: &mut Context<Self>) -> Option<Open> {
        if self.shell_on() || self.cursor.is_empty() {
            return None;
        }
        let agent = self.slash_agent();
        let (text, caret) = {
            let c = self.composer.read(cx);
            (c.text(), c.caret())
        };
        let q = command_query(&text, caret, &agent)?;
        if self.slash.dismissed.as_deref() == Some(q.key().as_str()) {
            return None;
        }
        self.slash.dismissed = None;
        if self.slash.active_for != q.key() {
            self.slash.active_for = q.key();
            self.slash.active = 0;
        }
        self.load_commands(cx);
        let custom = self.slash.cache.get(&self.pane).map(|(_, l)| customs(&agent, l)).unwrap_or_default();
        let rows = filter(offered(&agent, &custom, &q), &q.query);
        self.slash.active = self.slash.active.min(rows.len().saturating_sub(1));
        Some(Open { query: q, rows })
    }

    fn load_commands(&mut self, cx: &mut Context<Self>) {
        let pane = self.pane.clone();
        let fresh = self.slash.cache.get(&pane).is_some_and(|(at, _)| at.elapsed() < COMMANDS_TTL);
        if fresh || self.slash.loading.as_deref() == Some(pane.as_str()) {
            return;
        }
        self.slash.loading = Some(pane.clone());
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            // A failed read (no agent, another backend) is an empty list, so
            // the built-ins still show, and is read again after the TTL.
            let list = client.agent_commands(&pane).await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                if this.slash.loading.as_deref() == Some(pane.as_str()) {
                    this.slash.loading = None;
                }
                this.slash.cache.insert(pane, (Instant::now(), list));
                cx.notify();
            });
        })
        .detach();
    }

    /// ↑/↓ in the composer while the list is open.
    pub(super) fn slash_move(&mut self, down: bool, cx: &mut Context<Self>) {
        let Some(open) = self.slash_open(cx) else { return };
        let n = open.rows.len();
        if n == 0 {
            return;
        }
        self.slash.active = if down { (self.slash.active + 1) % n } else { (self.slash.active + n - 1) % n };
        self.slash_scroll.scroll_to_item(self.slash.active, gpui::ScrollStrategy::Top);
        cx.notify();
    }

    /// Enter or Tab while the list is open: the highlighted row.
    pub(super) fn slash_pick_active(&mut self, cx: &mut Context<Self>) {
        let i = self.slash.active;
        self.slash_pick(i, cx);
    }

    /// Escape: closes the list for the word typed; true when it was open.
    pub(super) fn slash_dismiss(&mut self, cx: &mut Context<Self>) -> bool {
        match self.slash_open(cx) {
            Some(open) => {
                self.slash.dismissed = Some(open.query.key());
                cx.notify();
                true
            }
            None => false,
        }
    }

    /// A picked command is typed in for its arguments; one that opens an
    /// interactive screen is sent right away, as the PWA does.
    fn slash_pick(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(open) = self.slash_open(cx) else { return };
        let Some(c) = open.rows.get(i).cloned() else { return };
        let text = self.composer.read(cx).text();
        if c.terminal && !c.confirm && open.query.at_start() && open.query.end == text.len() {
            self.composer.update(cx, |a, cx| a.set_text(format!("/{}", c.name), cx));
            self.send(cx);
            return;
        }
        let (next, caret) = apply_pick(&text, &open.query, &c);
        self.composer.update(cx, |a, cx| a.set_text_caret(next, caret, cx));
        cx.notify();
    }

    /// The list over the composer: name, description and where it comes
    /// from; only the rows in view are laid out.
    pub(super) fn slash_list(&self, open: &Open, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let card = div().mx(u(16.)).mt(u(8.)).rounded(u(10.)).border_1().border_color(t.border_strong).bg(t.raised).shadow_md();
        if open.rows.is_empty() {
            let what = if open.query.trigger == '/' { "No matching command" } else { "No matching skill" };
            return card.px(u(12.)).py(u(8.)).text_size(u(13.)).text_color(t.muted).child(what).into_any_element();
        }
        let rows: Vec<Command> = open.rows.clone();
        let n = rows.len();
        let active = self.slash.active;
        let (theme, mono) = (t.clone(), self.mono.clone());
        let list = uniform_list(
            "slash-rows",
            n,
            cx.processor(move |_this, range: std::ops::Range<usize>, _window, cx| {
                range
                    .map(|i| {
                        let c = &rows[i];
                        let t = &theme;
                        let tag = |s: &str| {
                            div().flex_none().px(u(6.)).rounded(px(4.)).border_1().border_color(t.border).text_size(u(11.)).text_color(t.muted).child(s.to_string())
                        };
                        div()
                            .id(("slash", i))
                            .h(u(ROW_H))
                            .px(u(12.))
                            .flex()
                            .items_center()
                            .gap(u(8.))
                            .cursor_pointer()
                            .when(i == active, |d| d.bg(t.accent_soft))
                            .hover(|s| s.bg(t.surface))
                            .child(
                                div()
                                    .flex_none()
                                    .max_w(relative(0.5))
                                    .truncate()
                                    .font_family(mono.clone())
                                    .text_size(u(14.))
                                    .text_color(t.text)
                                    .child(format!("{}{}", c.trigger, visible_unsafe(&c.name))),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(u(12.))
                                    .text_color(t.muted)
                                    .child(SharedString::from(visible_unsafe(&c.description))),
                            )
                            .when(c.terminal, |d| d.child(tag("opens in Terminal")))
                            .when(c.skill, |d| d.child(tag("skill")))
                            .child(tag(if c.source == "builtin" { "built-in" } else { c.source.as_str() }))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.slash_pick(i, cx);
                                window.focus(&this.composer.focus_handle(cx), cx);
                            }))
                    })
                    .collect()
            }),
        )
        .track_scroll(&self.slash_scroll)
        .h(u(ROW_H * n.min(ROWS) as f32));
        card.py(u(4.)).child(list).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(v: &[Command]) -> Vec<String> {
        v.iter().map(|c| format!("{}{}", c.trigger, c.name)).collect()
    }

    #[test]
    fn query_at_start_and_in_words() {
        let q = command_query("/mo", Some(3), "claude").unwrap();
        assert_eq!((q.trigger, q.query.as_str(), q.start, q.end), ('/', "mo", 0, 3));
        assert!(q.at_start());
        // A message with more than the name: only Claude Code's "/" words.
        let q = command_query("please /rev now", Some(11), "claude").unwrap();
        assert_eq!((q.query.as_str(), q.start, q.end), ("rev", 7, 11));
        assert!(!q.at_start());
        assert!(command_query("please /rev now", Some(11), "codex").is_none());
        // Codex skills after "$", OpenCode's after "@".
        let q = command_query("use $pd", Some(7), "codex").unwrap();
        assert_eq!((q.trigger, q.query.as_str()), ('$', "pd"));
        assert!(command_query("mail @bo", Some(8), "claude").is_none());
        assert_eq!(command_query("mail @bo", Some(8), "opencode").unwrap().trigger, '@');
        // A path is no word; a selection opens nothing.
        assert!(command_query("see /a/b", Some(8), "claude").is_none());
        assert!(command_query("x /re", None, "claude").is_none());
        assert!(command_query("hello", Some(5), "claude").is_none());
    }

    #[test]
    fn builtins_only_at_start_and_customs_deduped() {
        let custom = customs(
            "claude",
            &[
                AgentCommand { name: "review".into(), source: "project".into(), kind: "command".into(), ..Default::default() },
                AgentCommand { name: "deploy".into(), source: "user".into(), kind: "command".into(), ..Default::default() },
            ],
        );
        let q = command_query("/", Some(1), "claude").unwrap();
        let all = offered("claude", &custom, &q);
        assert_eq!(all.iter().filter(|c| c.name == "review").count(), 1);
        assert_eq!(all.iter().find(|c| c.name == "review").unwrap().source, "builtin");
        assert!(all.iter().any(|c| c.name == "deploy"));
        let mid = command_query("x /", Some(3), "claude").unwrap();
        assert_eq!(names(&offered("claude", &custom, &mid)), ["/review", "/deploy"]);
        // Codex customs are skills after "$".
        let skills = customs("codex", &[AgentCommand { name: "pdf".into(), kind: "skill".into(), ..Default::default() }]);
        assert_eq!(skills[0].trigger, '$');
    }

    #[test]
    fn filter_prefix_first_then_contains() {
        let q = command_query("/mo", Some(3), "claude").unwrap();
        let rows = filter(offered("claude", &[], &q), &q.query);
        assert_eq!(rows[0].name, "model");
        // "memory" holds "mo" in its description ("…auto memory").
        assert!(rows.iter().any(|c| c.name == "memory"));
        assert!(rows.iter().all(|c| c.name.contains("mo") || c.description.to_lowercase().contains("mo")));
        let all = filter(builtins("claude"), "");
        assert_eq!(all.len(), CLAUDE.len());
    }

    #[test]
    fn pick_replaces_the_word() {
        let c = Command { name: "review".into(), description: String::new(), source: "builtin".into(), skill: false, trigger: '/', terminal: false, confirm: false };
        let q = command_query("/re", Some(3), "claude").unwrap();
        assert_eq!(apply_pick("/re", &q, &c), ("/review ".to_string(), 8));
        let q = command_query("do /re now", Some(6), "claude").unwrap();
        assert_eq!(apply_pick("do /re now", &q, &c), ("do /review now".to_string(), 11));
    }
}

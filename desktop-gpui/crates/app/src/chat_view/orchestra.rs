//! What the pane's agent has working for it, on the Chat's header line
//! (docs/chat-header.md): one icon with a count while anything runs, opening
//! a list under it of the jobs this pane made or started (the ledger's
//! owners, as the PWA's orchestratorsByPane counts them) and the running
//! subagents of its Claude Code session (chat-subagents.tsx). At the line's
//! right end, the new subagent job button asks the agent for a new job.
//!
//! A new job is asked of the orchestrator as a Chat message: the server
//! records which pane owns a job only when the pane's own CLI makes it (the
//! local socket); one made over HTTP is the PWA's, and this list would not
//! show it.

use super::thread_list::SAME_PRESS;
use super::*;
use crate::ui::{agent_logo, ago, status_badge, tip_text};
use gpui::{MouseButton, Subscription};
use task_title::{TaskTitle, task_title};
use termote_client::jobs::{BgCommand, Job, SubagentNode, background_tasks, jobs_of, running_subagents};

mod task_title;

const POLL: Duration = Duration::from_secs(4);

#[derive(Default)]
pub(super) struct Orchestra {
    /// This pane's unfinished jobs.
    jobs: Vec<Job>,
    kept_through: String,
    /// The running subagents, flattened.
    subagents: Vec<SubagentNode>,
    /// The session's background commands: the running ones, then the last
    /// to end.
    commands: Vec<BgCommand>,
    /// Each command's row title (task_title), made when the list changes.
    task_titles: Vec<TaskTitle>,
    pub(super) open: bool,
    closed_at: Option<Instant>,
    pub(super) modal: Option<NewAgent>,
    /// The panes of this server's snapshot: a job's row opens its pane only
    /// when it is one of them.
    pub(super) known_panes: HashSet<String>,
    /// The images pasted into the new subagent job dialog: kept while a task
    /// that did not go reopens it, dropped when the dialog is closed.
    pub(super) images: super::attach::Attachments,
}

pub(super) struct NewAgent {
    pub(super) input: Entity<TextArea>,
    pub(super) error: Option<String>,
    _sub: Subscription,
}

/// A job's agent at work: working, blocked or waiting on background work.
fn job_running(j: &Job) -> bool {
    matches!(j.live.status.as_str(), "working" | "blocked" | "background")
}

/// "3" when all run, else "2/3".
pub(super) fn count_text(running: usize, total: usize) -> String {
    if running == total { total.to_string() } else { format!("{running}/{total}") }
}

/// The badge a job's agent gets (ui::status_badge's statuses).
fn job_badge(status: &str) -> &'static str {
    match status {
        "working" | "background" => "working",
        "blocked" => "blocked",
        "gone" => "error",
        _ => "idle",
    }
}

fn subagent_badge(status: &str) -> &'static str {
    match status {
        "running" => "working",
        "error" => "error",
        "done" => "done",
        _ => "idle",
    }
}

/// A background command is running until the server names how it ended.
fn task_running(c: &BgCommand) -> bool {
    c.status.is_empty() || c.status == "running"
}

/// "12 s", "3 min", "2 h".
fn duration_text(secs: i64) -> String {
    let s = secs.max(0);
    match s {
        s if s < 60 => format!("{s} s"),
        s if s < 3600 => format!("{} min", s / 60),
        s => format!("{} h", s / 3600),
    }
}

/// "shell · running · 3 min": its kind, state and how long it ran or has
/// been running (now: the time it is read at).
fn task_facts(c: &BgCommand, now: i64) -> String {
    let state = if task_running(c) {
        "running"
    } else {
        match c.status.as_str() {
            "done" => "done",
            "stopped" => "stopped",
            _ => "failed",
        }
    };
    let end = if task_running(c) { Some(now) } else { parse_time(&c.end_ts) };
    let took = parse_time(&c.start_ts).zip(end).map(|(a, b)| duration_text(b - a));
    let kind = if c.kind.is_empty() { "shell" } else { c.kind.as_str() };
    [Some(kind.to_string()), Some(state.to_string()), took].into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

/// The new subagent job dialog's line under its title.
pub(super) fn new_job_line(label: &str) -> String {
    format!("{label} starts a new job (a new agent) for this task and tracks it with the others.")
}

/// The tooltip of the subagents and jobs icon.
pub(super) fn orchestra_tip(running: usize) -> String {
    if running == 0 { "Subagents and jobs · none running".into() } else { format!("Subagents and jobs · {running} running") }
}

/// What the agent is sent for a new job.
pub(super) fn new_agent_message(task: &str) -> String {
    format!("Start a new job (a new agent) for this task, and track it as you track the others:\n\n{}", task.trim())
}

fn now_secs() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

impl ChatView {
    /// The panes this server shows: which job rows can open their pane.
    pub fn set_known_panes(&mut self, panes: HashSet<String>, cx: &mut Context<Self>) {
        if self.orch.known_panes != panes {
            self.orch.known_panes = panes;
            if self.orch.open {
                cx.notify();
            }
        }
    }

    /// Polls the jobs ledger and the subagents while this Chat exists.
    pub(super) fn start_orchestra(&mut self, generation: u64, cx: &mut Context<Self>) {
        let client = self.client.clone();
        self._tasks.push(cx.spawn(async move |this, cx| {
            loop {
                let kept = match this.update(cx, |this, _| (this.generation == generation).then(|| this.orch.kept_through.clone())) {
                    Ok(Some(k)) => k,
                    _ => break,
                };
                let r = client.jobs(&kept).await;
                let alive = this.update(cx, |this, cx| {
                    if this.generation != generation {
                        return false;
                    }
                    if let Ok(l) = r {
                        let mine: Vec<Job> = jobs_of(&l.jobs, &this.pane).into_iter().cloned().collect();
                        this.orch.kept_through = l.kept_through;
                        if mine != this.orch.jobs {
                            this.orch.jobs = mine;
                            this.orch.open &= this.orch_counts().1 > 0;
                            cx.notify();
                        }
                    }
                    true
                });
                if !matches!(alive, Ok(true)) {
                    break;
                }
                cx.background_executor().timer(POLL).await;
            }
        }));
        let (client, pane) = (self.client.clone(), self.pane.clone());
        self._tasks.push(cx.spawn(async move |this, cx| {
            loop {
                // Only Claude Code reports subagents.
                let claude = match this.update(cx, |this, _| (this.generation == generation).then(|| this.agent == "claude")) {
                    Ok(Some(c)) => c,
                    _ => break,
                };
                if claude {
                    let r = client.subagents(&pane).await;
                    let _ = this.update(cx, |this, cx| {
                        if this.generation != generation {
                            return;
                        }
                        let (running, commands): (Vec<SubagentNode>, Vec<BgCommand>) = match r {
                            Ok(s) => (running_subagents(&s.nodes).into_iter().cloned().collect(), background_tasks(&s)),
                            Err(_) => (Vec::new(), Vec::new()),
                        };
                        // A running command's time moves on: redraw the
                        // open list at each read.
                        let ticking = this.orch.open && commands.iter().any(task_running);
                        if running != this.orch.subagents || commands != this.orch.commands || ticking {
                            this.orch.subagents = running;
                            if commands != this.orch.commands {
                                this.orch.task_titles = commands.iter().map(|c| task_title(&c.title)).collect();
                            }
                            this.orch.commands = commands;
                            this.orch.open &= this.orch_counts().1 > 0;
                            cx.notify();
                        }
                    });
                }
                cx.background_executor().timer(POLL).await;
            }
        }));
    }

    pub(super) fn close_orchestra(&mut self, cx: &mut Context<Self>) -> bool {
        let was = std::mem::take(&mut self.orch.open);
        if was {
            cx.notify();
        }
        was
    }

    fn open_new_agent(&mut self, text: &str, error: Option<String>, window: Option<&mut Window>, cx: &mut Context<Self>) {
        let input = cx.new(|cx| {
            let mut a = TextArea::new(cx, "What should the new agent do?");
            a.set_accepts_images(true);
            if !text.is_empty() {
                a.set_text(text.to_string(), cx);
            }
            a
        });
        let sub = cx.subscribe(&input, |this: &mut Self, _, ev: &TextAreaEvent, cx| match ev {
            TextAreaEvent::Submit => this.submit_new_agent(cx),
            TextAreaEvent::Cancel => this.close_new_agent(cx),
            TextAreaEvent::Changed => cx.notify(),
            TextAreaEvent::PasteImage(image) => this.paste_image(super::attach::Target::NewAgent, image.clone(), cx),
            _ => {}
        });
        if let Some(window) = window {
            window.focus(&input.focus_handle(cx), cx);
        }
        self.orch.open = false;
        self.threads.list.open = false;
        self.orch.modal = Some(NewAgent { input, error, _sub: sub });
        cx.notify();
    }

    /// Closes the new subagent job dialog, with the images pasted into it.
    fn close_new_agent(&mut self, cx: &mut Context<Self>) {
        self.orch.modal = None;
        self.orch.images.clear();
        cx.notify();
    }

    fn submit_new_agent(&mut self, cx: &mut Context<Self>) {
        let Some(m) = self.orch.modal.as_mut() else { return };
        let task = m.input.read(cx).text();
        if task.trim().is_empty() || self.sending {
            return;
        }
        if let Some(why) = self.orch.images.not_ready() {
            m.error = Some(why.into());
            cx.notify();
            return;
        }
        if self.cursor.is_empty() {
            m.error = Some("The conversation is not read yet; try again in a moment.".into());
            cx.notify();
            return;
        }
        let text = new_agent_message(&task);
        if text.len() > TEXT_LIMIT {
            m.error = Some("The task is too long (16 KB at most).".into());
            cx.notify();
            return;
        }
        self.orch.modal = None;
        let images = self.orch.images.ready();
        self.deliver(text, images, Restore::NewAgent(task), cx);
    }

    /// The message did not go: the dialog opens again with the task and why.
    pub(super) fn new_agent_failed(&mut self, task: String, error: String, cx: &mut Context<Self>) {
        self.open_new_agent(&task, Some(error), None, cx);
    }

    /// What runs and how much is listed: the icon's count.
    fn orch_counts(&self) -> (usize, usize) {
        // Ended commands are listed but not counted: they come and go with
        // the server's last-ended list.
        let commands = self.orch.commands.iter().filter(|c| task_running(c)).count();
        let total = self.orch.jobs.len() + self.orch.subagents.len() + commands;
        let running = self.orch.jobs.iter().filter(|j| job_running(j)).count() + self.orch.subagents.len() + commands;
        (running, total)
    }

    /// The icon and count, while anything runs, with its list under it.
    pub(super) fn subagents_button(&self, t: &Theme, list_max: gpui::Pixels, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (running, total) = self.orch_counts();
        if total == 0 {
            return None;
        }
        let open = self.orch.open;
        let button = div()
            .id("orch-btn")
            .h(u(24.))
            .px(u(6.))
            .flex()
            .flex_none()
            .items_center()
            .gap(u(4.))
            .rounded(u(RADIUS_CONTROL))
            .cursor_pointer()
            .text_color(if running > 0 { t.accent_text_sel } else { t.muted })
            .when(open, |d| d.bg(t.raised))
            .hover(|s| s.bg(t.raised))
            .tooltip(tip_text(orchestra_tip(running)))
            .child(icon("workflow", 14., if running > 0 { t.accent } else { t.muted }))
            .child(div().font_weight(FontWeight::MEDIUM).child(count_text(running, total)))
            .on_click(cx.listener(|this, _, _, cx| {
                // A press that closed the list is also this click.
                this.orch.open = !this.orch.open && this.orch.closed_at.take().is_none_or(|at| at.elapsed() > SAME_PRESS);
                if this.orch.open {
                    this.threads.list.open = false;
                }
                cx.notify();
            }));
        Some(super::under_icon(button.into_any_element(), self.orchestra_popover(t, list_max, cx)))
    }

    /// The new subagent job button (while the pane runs an agent): the
    /// workflow icon with a "+" badge cut out of its corner.
    pub(super) fn new_job_button(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.agent.is_empty() || self.no_session {
            return None;
        }
        // Cut out of the glyph: the Chat's background (the header has none
        // of its own), the button's hover colour under the pointer.
        let (ring, ring_hover, fill, mark) = (t.chat_bg, t.raised, t.muted, t.chat_bg);
        let bar = |w: f32, h: f32| div().absolute().w(u(w)).h(u(h)).bg(mark);
        let badge = div()
            .absolute()
            .right(u(-5.5))
            .bottom(u(-5.5))
            .size(u(11.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(ring)
            .group_hover("orch-add", move |s| s.bg(ring_hover))
            .child(
                div()
                    .size(u(8.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(fill)
                    .child(div().relative().size(u(4.)).child(bar(4., 1.).top(u(1.5))).child(bar(1., 4.).left(u(1.5)))),
            );
        Some(
            div()
                .id("orch-add")
                .group("orch-add")
                .size(u(24.))
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .rounded(u(RADIUS_CONTROL))
                .cursor_pointer()
                .hover(|s| s.bg(t.raised))
                .tooltip(tip_text("New subagent job"))
                .child(div().relative().size(u(14.)).child(icon("workflow", 14., t.muted)).child(badge))
                .on_click(cx.listener(|this, _, window, cx| this.open_new_agent("", None, Some(window), cx)))
                .into_any_element(),
        )
    }

    fn orchestra_row(&self, id: SharedString, logo: Option<&str>, bot: bool, title: String, sub: String, badge: &str, when: Option<i64>, t: &Theme) -> gpui::Stateful<gpui::Div> {
        div()
            .id(id.clone())
            .h(u(32.))
            .px(u(10.))
            .flex()
            .items_center()
            .gap(u(8.))
            .text_size(u(13.))
            .child(status_badge(badge, 14., t))
            .map(|d| match logo.and_then(|l| agent_logo(l, 14.)) {
                Some(img) => d.child(img),
                None if bot => d.child(icon("bot", 14., t.muted)),
                None => d,
            })
            .child(div().flex_1().min_w_0().truncate().child(title))
            .when(!sub.is_empty(), |d| d.child(div().flex_none().max_w(u(170.)).truncate().text_size(u(12.)).text_color(t.subtle).child(sub)))
            .children(when.map(|w| div().flex_none().text_size(u(12.)).text_color(t.subtle).child(ago(now_secs() - w))))
    }

    /// The list under the icon.
    fn orchestra_popover(&self, t: &Theme, list_max: gpui::Pixels, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.orch.open {
            return None;
        }
        let section = |label: &str| div().px(u(10.)).pt(u(8.)).pb(u(2.)).text_size(u(11.)).font_weight(FontWeight::SEMIBOLD).text_color(t.subtle).child(label.to_uppercase());
        let mut rows: Vec<AnyElement> = Vec::new();
        if !self.orch.jobs.is_empty() {
            rows.push(section("Jobs").into_any_element());
            for j in &self.orch.jobs {
                let kind = j.agent.as_ref().map(|a| a.kind.as_str()).unwrap_or("");
                let title = if j.title.is_empty() { j.id.clone() } else { visible_unsafe(&j.title) };
                // Its pane, when this server's snapshot has it: the row opens it.
                let pane = j.pane().filter(|p| self.orch.known_panes.contains(*p)).map(str::to_string);
                let sub = match j.live.status.as_str() {
                    _ if pane.is_none() && j.pane().is_some() => "Pane not found".to_string(),
                    "" => visible_unsafe(&j.state),
                    "background" => format!("waits: {}", visible_unsafe(&j.live.background)),
                    s => s.to_string(),
                };
                let when = parse_time(&j.live.last_ts).or_else(|| parse_time(&j.updated));
                let row = self.orchestra_row(SharedString::from(format!("job-{}", j.id)), Some(kind), false, title, sub, job_badge(&j.live.status), when, t);
                rows.push(match pane {
                    Some(pane) => row
                        .cursor_pointer()
                        .hover(|s| s.bg(t.surface))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.close_orchestra(cx);
                            cx.emit(ChatEvent::OpenPane { pane: pane.clone() });
                        }))
                        .into_any_element(),
                    None => row.into_any_element(),
                });
            }
        }
        if !self.orch.subagents.is_empty() {
            rows.push(section("Subagents").into_any_element());
            for (i, n) in self.orch.subagents.iter().enumerate() {
                let title = visible_unsafe(if n.description.is_empty() { &n.kind } else { &n.description });
                let sub = if n.last_tool.is_empty() { visible_unsafe(&n.kind) } else { visible_unsafe(&n.last_tool) };
                rows.push(self.orchestra_row(SharedString::from(format!("sub-{i}")), None, true, title, sub, subagent_badge(&n.status), parse_time(&n.start_ts), t).into_any_element());
            }
        }
        if !self.orch.commands.is_empty() {
            rows.push(section("Background tasks").into_any_element());
            let now = now_secs();
            for (i, c) in self.orch.commands.iter().enumerate() {
                let named = self.orch.task_titles.get(i);
                let title = match named {
                    Some(n) if !n.title.is_empty() => visible_unsafe(&n.title),
                    _ if c.title.is_empty() => "Untitled command".to_string(),
                    _ => visible_unsafe(&c.title),
                };
                let badge = if task_running(c) { "working" } else { subagent_badge(&c.status) };
                let row = self.orchestra_row(SharedString::from(format!("task-{i}")), None, false, title, task_facts(c, now), badge, None, t);
                // A summed-up command: the command itself on hover.
                let command = named.and_then(|n| n.command.as_deref()).map(|c| SharedString::from(visible_unsafe(c)));
                rows.push(row.when_some(command, |d, c| d.tooltip(tip_text(c))).into_any_element());
            }
        }
        Some(
            div()
                .id("orch-pop")
                .w(u(380.))
                .max_w(list_max)
                .max_h(u(360.))
                .overflow_y_scroll()
                .pb(u(6.))
                .rounded(u(10.))
                .border_1()
                .border_color(t.border_strong)
                .bg(t.raised)
                .shadow_lg()
                .occlude()
                .children(rows)
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    if this.close_orchestra(cx) {
                        this.orch.closed_at = Some(Instant::now());
                    }
                }))
                .into_any_element(),
        )
    }

    /// The new subagent job dialog over the Chat.
    pub(super) fn new_agent_modal(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let m = self.orch.modal.as_ref()?;
        let empty = m.input.read(cx).text().trim().is_empty();
        let ok = !empty && !self.sending;
        Some(
            div()
                .id("new-agent-backdrop")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                // A little lighter than a dialog's, as it always was.
                .bg(t.overlay.opacity(0.89))
                .occlude()
                .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| this.close_new_agent(cx)))
                .child(
                    div()
                        .id("new-agent")
                        .w(u(520.))
                        .max_w(relative(0.9))
                        .p(u(16.))
                        .flex()
                        .flex_col()
                        .gap(u(12.))
                        .rounded(u(10.))
                        .border_1()
                        .border_color(t.border_strong)
                        .bg(t.raised)
                        .shadow_lg()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(div().text_size(u(15.)).font_weight(FontWeight::SEMIBOLD).child("New subagent job"))
                        .child(div().text_size(u(13.)).text_color(t.muted).child(new_job_line(&self.label())))
                        .child(
                            div()
                                .id("new-agent-text")
                                .px(u(10.))
                                .py(u(8.))
                                .min_h(u(14. * 1.5 * 3. + 16.))
                                .max_h(u(14. * 1.5 * 8. + 16.))
                                .overflow_y_scroll()
                                .rounded(u(RADIUS_CONTROL))
                                .border_1()
                                .border_color(t.accent)
                                .bg(t.field_bg)
                                .text_size(u(14.))
                                .line_height(relative(1.5))
                                .child(m.input.clone()),
                        )
                        .children(self.attachment_chips(super::attach::Target::NewAgent, t, cx))
                        .children(m.error.clone().map(|e| div().text_size(u(13.)).text_color(t.danger).child(e)))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(u(8.))
                                .child(div().flex_1().text_size(u(12.)).text_color(t.subtle).child("Ctrl+Enter to start"))
                                .child(button("new-agent-cancel", "Cancel", Kind::Ghost, cx)
                                    .on_click(cx.listener(|this, _, _, cx| this.close_new_agent(cx))))
                                .child(
                                    button("new-agent-start", "Start job", Kind::Primary, cx)
                                        .when(!ok, |d| d.opacity(0.5))
                                        .on_click(cx.listener(|this, _, _, cx| this.submit_new_agent(cx))),
                                ),
                        ),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use termote_client::jobs::JobLive;

    #[test]
    fn counts() {
        assert_eq!(count_text(3, 3), "3");
        assert_eq!(count_text(2, 3), "2/3");
        let j = |s: &str| Job { live: JobLive { status: s.into(), ..Default::default() }, ..Default::default() };
        assert!(job_running(&j("working")) && job_running(&j("blocked")) && job_running(&j("background")));
        assert!(!job_running(&j("idle")) && !job_running(&j("gone")) && !job_running(&j("")));
        assert_eq!(job_badge("background"), "working");
        assert_eq!(subagent_badge("running"), "working");
    }

    #[test]
    fn task_facts_text() {
        let c = |status: &str, end: &str| BgCommand {
            id: "b".into(),
            title: "Build".into(),
            kind: "shell".into(),
            start_ts: "2026-12-15T01:00:00Z".into(),
            status: status.into(),
            end_ts: end.into(),
        };
        let start = parse_time("2026-12-15T01:00:00Z").unwrap();
        assert_eq!(task_facts(&c("", ""), start + 200), "shell · running · 3 min");
        assert_eq!(task_facts(&c("done", "2026-12-15T01:00:42Z"), start + 9999), "shell · done · 42 s");
        assert_eq!(task_facts(&c("error", "2026-12-15T03:30:00Z"), 0), "shell · failed · 2 h");
        assert_eq!(task_facts(&c("stopped", ""), 0), "shell · stopped");
        assert!(task_running(&c("", "")) && !task_running(&c("done", "")));
    }

    #[test]
    fn header_texts() {
        assert_eq!(orchestra_tip(1), "Subagents and jobs · 1 running");
        assert_eq!(orchestra_tip(0), "Subagents and jobs · none running");
        assert_eq!(new_job_line("Claude Code"), "Claude Code starts a new job (a new agent) for this task and tracks it with the others.");
    }

    #[test]
    fn new_agent_text() {
        let m = new_agent_message("  fix the login bug \n");
        assert!(m.starts_with("Start a new job"));
        assert!(m.ends_with("\n\nfix the login bug"));
    }
}

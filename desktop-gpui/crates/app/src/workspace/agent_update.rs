//! An agent updated from its own menu, then started again. Codex's
//! "Update available" menu, answered "Update now" in the Chat (its screen
//! menu card), leaves Codex's screen and runs the installer in the pane
//! ("Updating Codex via `…`…"); Codex then prints "Update ran successfully!
//! Please restart Codex." (or "`…` failed with status …") and exits to the
//! shell. The workspace follows that pane: once the update is over it asks
//! the server to start Codex again there, resuming the session the Chat read
//! when there was one (agent/resume, where "here"), else a new one
//! (agent/start), both typed by the server into the pane's idle shell; a
//! busy pane (409 pane_busy) is asked again. A failed update starts nothing
//! and shows the terminal. Meanwhile the pane keeps its Chat, which says so.

use super::*;
use crate::chat_view::UpdateNote;
use std::time::Instant;

/// How often a pane being updated is looked at.
const TICK: Duration = Duration::from_secs(1);
/// The installer's longest run before the terminal is shown instead.
const UPDATE_GIVE_UP: Duration = Duration::from_secs(10 * 60);
/// The agent gone from the pane this long, with no failure on its screen:
/// the update is over (a screen not read, or scrolled away).
const GONE_ENOUGH: Duration = Duration::from_secs(5);
/// A start asked for: the agent shows in the pane within this, or the
/// terminal is shown.
const START_GIVE_UP: Duration = Duration::from_secs(60);

/// A pane whose agent updates itself.
pub(super) struct Updating {
    agent: String,
    session: Option<String>,
    since: Instant,
    gone_since: Option<Instant>,
    phase: Phase,
    /// The installer's last line on screen, as the Chat shows it.
    line: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    /// The installer runs.
    Updating,
    /// A start (or resume) request is out.
    Asking,
    /// Asked: waiting for the agent to show in the pane.
    Started(Instant),
}

/// How the update looks now.
#[derive(Debug, PartialEq)]
enum Progress {
    Running,
    Done,
    Failed,
}

/// The option picked updates the agent: Codex's "Update available" menu
/// answered "Update now" (its installer runs codex/install.sh).
fn is_update_choice(agent: &str, title: &str, option: &str) -> bool {
    let codex = agent == "codex" || option.contains("codex");
    codex && title.trim_start().starts_with("Update available") && option.trim_start().starts_with("Update now")
}

/// What the pane's screen and the snapshot say of the update. Only the
/// text after the last "Updating Codex" line counts, so an earlier update's
/// lines left on screen say nothing.
fn progress(screen: Option<&str>, gone_for: Option<Duration>) -> Progress {
    if let Some(screen) = screen {
        let tail = screen.rfind("Updating Codex").map(|i| &screen[i..]);
        if let Some(tail) = tail {
            if tail.contains("failed with status") || tail.lines().any(|l| l.trim_start().starts_with("Error:")) {
                return Progress::Failed;
            }
            if tail.contains("Update ran successfully") {
                return Progress::Done;
            }
        }
    }
    if gone_for.is_some_and(|d| d >= GONE_ENOUGH) { Progress::Done } else { Progress::Running }
}

/// The installer's last line worth showing: the last non-empty line after
/// the last "Updating Codex" line (that line itself when nothing follows),
/// control characters dropped, cut to a short line.
fn update_line(screen: &str) -> Option<String> {
    const MAX: usize = 100;
    let tail = &screen[screen.rfind("Updating Codex")?..];
    let last = tail.lines().rev().map(str::trim).find(|l| !l.is_empty())?;
    let clean: String = last.chars().filter(|c| !c.is_control()).collect();
    let clean = clean.trim();
    if clean.is_empty() {
        return None;
    }
    Some(if clean.chars().count() > MAX { format!("{}…", clean.chars().take(MAX).collect::<String>()) } else { clean.to_string() })
}

/// A start the server refused for now: the shell still runs the installer
/// or Codex is still exiting.
fn busy(e: &ApiError) -> bool {
    e.code.as_deref() == Some("pane_busy") || e.status == 0
}

/// A resume that cannot happen (the session is not in the history, runs
/// elsewhere, another directory): a new session is started instead.
fn resume_refused(e: &ApiError) -> bool {
    !busy(e) && !e.unauthorized()
}

impl Workspace {
    /// Called before option `i` of the Chat's screen menu is picked: an
    /// update choice starts following the pane.
    pub(super) fn note_screen_choice(&mut self, chat: &Entity<ChatView>, term: &Entity<TerminalView>, i: usize, cx: &mut Context<Self>) {
        let Some(menu) = term.read(cx).choices() else { return };
        let Some(option) = menu.options.get(i) else { return };
        let (pane, agent, session) = {
            let c = chat.read(cx);
            (c.pane().to_string(), c.agent_kind(), c.live_session())
        };
        if !is_update_choice(&agent, &menu.title, option) || self.updating.contains_key(&pane) {
            return;
        }
        self.updating.insert(
            pane.clone(),
            Updating { agent: "codex".into(), session, since: Instant::now(), gone_since: None, phase: Phase::Updating, line: None },
        );
        self.push_update(&pane, cx);
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                match this.update(cx, |this, cx| this.update_tick(&pane, cx)) {
                    Ok(true) => {}
                    _ => break,
                }
            }
        })
        .detach();
    }

    /// The note a Chat on `pane` shows.
    pub(super) fn update_note(&self, pane: &str) -> Option<UpdateNote> {
        self.updating.get(pane).map(|u| match u.phase {
            Phase::Updating => UpdateNote::Updating { secs: u.since.elapsed().as_secs(), line: u.line.clone() },
            Phase::Asking | Phase::Started(_) => UpdateNote::Starting,
        })
    }

    /// A pane being updated keeps its Chat while its agent is away.
    pub(super) fn is_updating(&self, pane: &str) -> bool {
        self.updating.contains_key(pane)
    }

    fn push_update(&mut self, pane: &str, cx: &mut Context<Self>) {
        self.push_note(pane, cx);
        cx.notify();
    }

    /// The pane's Chats get its note; only they repaint (once a second
    /// while the installer runs, for its time and last line).
    fn push_note(&mut self, pane: &str, cx: &mut Context<Self>) {
        let note = self.update_note(pane);
        for c in self.chats.values() {
            if c.read(cx).pane() == pane {
                let note = note.clone();
                c.update(cx, |c, cx| c.set_update_note(note, cx));
            }
        }
    }

    /// The agent named runs in the pane, as the snapshot has it.
    fn pane_runs(&self, pane: &str, agent: &str) -> bool {
        self.snapshot
            .iter()
            .flat_map(|s| &s.groups)
            .flat_map(|g| &g.tabs)
            .flat_map(|t| &t.panes)
            .find(|p| p.id == pane)
            .and_then(|p| p.agent.as_ref())
            .is_some_and(|a| a.name.eq_ignore_ascii_case(agent))
    }

    /// The pane's screen, when a terminal streams it.
    fn pane_screen(&self, pane: &str, cx: &gpui::App) -> Option<String> {
        self.terminals.values().find(|t| t.read(cx).pane_id() == pane).map(|t| t.read(cx).screen_text())
    }

    /// One look at the pane; false: it is no longer followed.
    fn update_tick(&mut self, pane: &str, cx: &mut Context<Self>) -> bool {
        let Some(u) = self.updating.get(pane) else { return false };
        let (agent, since, phase) = (u.agent.clone(), u.since, u.phase);
        let runs = self.pane_runs(pane, &agent);
        match phase {
            Phase::Asking => true,
            Phase::Started(at) => {
                if runs {
                    for c in self.chats.values() {
                        if c.read(cx).pane() == pane {
                            c.update(cx, |c, cx| c.note_updated(cx));
                        }
                    }
                    self.end_update(pane, None, cx);
                    false
                } else if at.elapsed() > START_GIVE_UP {
                    self.end_update(pane, Some(format!("{} did not start again after its update. Open the terminal to see why.", label(&agent))), cx);
                    false
                } else {
                    true
                }
            }
            Phase::Updating => {
                let gone_since = if runs { None } else { Some(u.gone_since.unwrap_or_else(Instant::now)) };
                if let Some(u) = self.updating.get_mut(pane) {
                    u.gone_since = gone_since;
                }
                let screen = self.pane_screen(pane, cx);
                let line = screen.as_deref().and_then(update_line);
                if let Some(u) = self.updating.get_mut(pane) {
                    u.line = line;
                }
                match progress(screen.as_deref(), gone_since.map(|g| g.elapsed())) {
                    Progress::Failed => {
                        self.end_update(pane, Some(format!("{}'s update failed: see the terminal.", label(&agent))), cx);
                        false
                    }
                    _ if since.elapsed() > UPDATE_GIVE_UP => {
                        self.end_update(pane, Some(format!("{}'s update is taking long: see the terminal.", label(&agent))), cx);
                        false
                    }
                    Progress::Done => {
                        self.restart_agent(pane.to_string(), cx);
                        true
                    }
                    Progress::Running => {
                        self.push_note(pane, cx);
                        true
                    }
                }
            }
        }
    }

    /// Asks the server to start the agent again in the pane: the session
    /// resumed when there was one, else a new one.
    fn restart_agent(&mut self, pane: String, cx: &mut Context<Self>) {
        let Some(u) = self.updating.get_mut(&pane) else { return };
        u.phase = Phase::Asking;
        let (agent, session) = (u.agent.clone(), u.session.clone());
        self.push_update(&pane, cx);
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let r = match &session {
                Some(id) => match client.agent_resume(&pane, &agent, id, "here").await {
                    Err(e) if resume_refused(&e) => client.agent_start(&pane, &agent, None, false).await,
                    r => r,
                },
                None => client.agent_start(&pane, &agent, None, false).await,
            };
            let _ = this.update(cx, |this, cx| {
                let Some(u) = this.updating.get_mut(&pane) else { return };
                match r {
                    // Started, or an agent already starting there.
                    Ok(()) => u.phase = Phase::Started(Instant::now()),
                    Err(e) if e.code.as_deref() == Some("starting") => u.phase = Phase::Started(Instant::now()),
                    // Still busy: asked again at a later look.
                    Err(e) if busy(&e) => u.phase = Phase::Updating,
                    Err(e) if e.unauthorized() => {
                        this.end_update(&pane, None, cx);
                        cx.emit(WorkspaceEvent::Unauthorized);
                        return;
                    }
                    Err(_) => {
                        this.end_update(&pane, Some(format!("Could not start {} again after its update. Open the terminal to see why.", label(&agent))), cx);
                        return;
                    }
                }
                this.push_update(&pane, cx);
                this.refresh(cx);
            });
        })
        .detach();
    }

    /// The pane is no longer followed; with a problem, its terminal shows.
    fn end_update(&mut self, pane: &str, problem: Option<String>, cx: &mut Context<Self>) {
        self.updating.remove(pane);
        if let Some(text) = problem {
            self.error = Some(text);
            self.views.insert(pane.to_string(), View::Terminal);
        }
        self.push_update(pane, cx);
        self.sync_chat(cx);
        self.refresh(cx);
    }
}

fn label(agent: &str) -> String {
    agent_label(agent).map(str::to_string).unwrap_or_else(|| agent.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPTION: &str = "Update now (runs `sh -c 's=$(curl -fsSL https://chatgpt.com/codex/install.sh) && CODEX_NON_INTERACTIVE=1 eval \"$s\"'`)";

    #[test]
    fn update_choice() {
        assert!(is_update_choice("codex", "Update available · 0.175.0 → 0.177.4", OPTION));
        // The pane's agent not known (no session): the installer names Codex.
        assert!(is_update_choice("", "Update available · 0.175.0 → 0.177.4", OPTION));
        assert!(!is_update_choice("codex", "Update available · 0.175.0 → 0.177.4", "Skip"));
        assert!(!is_update_choice("codex", "Do you trust this folder?", "Update now"));
        assert!(!is_update_choice("claude", "Update available", "Update now"));
    }

    #[test]
    fn installer_line() {
        let run = "› 1. Update now\n\nUpdating Codex via `npm install -g @openai/codex`...\n";
        assert_eq!(update_line(run).as_deref(), Some("Updating Codex via `npm install -g @openai/codex`..."));
        let more = format!("{run}npm warn deprecated x\n\u{1b}added 1 package in 40s\n\n  \n");
        assert_eq!(update_line(&more).as_deref(), Some("added 1 package in 40s"));
        assert_eq!(update_line("no installer here\n"), None);
        let long = format!("Updating Codex\n{}", "x".repeat(150));
        assert_eq!(update_line(&long).map(|l| l.chars().count()), Some(101));
    }

    #[test]
    fn progress_from_screen() {
        let run = "› 1. Update now\n\nUpdating Codex via `sh -c '…'`...\ndownloading…";
        assert_eq!(progress(Some(run), None), Progress::Running);
        let ok = format!("{run}\ninstalled\n\n🎉 Update ran successfully! Please restart Codex.\n$ ");
        assert_eq!(progress(Some(&ok), None), Progress::Done);
        let bad = format!("{run}\nError: `sh -c '…'` failed with status exit status: 1\n$ ");
        assert_eq!(progress(Some(&bad), None), Progress::Failed);
        // An earlier update's lines above the latest one say nothing.
        let again = format!("{ok}\ncodex\nUpdating Codex via `sh -c '…'`...\n");
        assert_eq!(progress(Some(&again), None), Progress::Running);
    }

    #[test]
    fn progress_from_the_agent_leaving() {
        assert_eq!(progress(None, Some(Duration::from_secs(1))), Progress::Running);
        assert_eq!(progress(None, Some(GONE_ENOUGH)), Progress::Done);
        assert_eq!(progress(Some("$ "), Some(GONE_ENOUGH)), Progress::Done);
        // A failure on screen wins over the agent being gone.
        assert_eq!(progress(Some("Updating Codex via x\n`x` failed with status 1"), Some(GONE_ENOUGH)), Progress::Failed);
    }

    #[test]
    fn refusals() {
        let e = |code: &str, status| ApiError { status, code: Some(code.into()), message: String::new() };
        assert!(busy(&e("pane_busy", 409)));
        assert!(busy(&ApiError { status: 0, code: None, message: String::new() }));
        assert!(!busy(&e("session_not_found", 404)));
        assert!(!busy(&e("starting", 409)));
        assert!(resume_refused(&e("session_not_found", 404)));
        assert!(resume_refused(&e("session_live", 409)));
        assert!(!resume_refused(&e("pane_busy", 409)));
    }
}

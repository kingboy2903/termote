//! Chat threads in the workspace (docs/chat-threads.md): starts, ends and
//! continues their agents, shows one in the panel beside the Chat, keeps
//! their tabs out of the tab bar and tells the Chat what its answers' chips
//! say.
//!
//! Which tab is a thread's is decided in `hide_threads`, on each snapshot
//! before anything else reads it. It needs the session each pane runs: the
//! Chats on screen say theirs, and for the rest the transcript is read once,
//! then again only when that pane's agent stops working.

use super::*;
use crate::chat_view::{FirstFailed, Mark, Marks, ThreadState};
use crate::panel_resize::{Slot, thread_fits};
use crate::thread_view::{Stage, ThreadView, ThreadViewEvent};
use crate::threads::{self, Anchor, FRESH, Known, Mode, Thread, closes_all, first_message, hidden_tabs, only_tab, store, tab_name, tab_to_close};
use crate::ui::{icon, u};
use std::rc::Rc;
use std::time::Instant;
use termote_client::types::{Caps, Pane};

/// An agent not seen in its pane this long has ended.
const GONE: Duration = Duration::from_secs(10);
/// And one whose pane is not listed.
const CLOSED: Duration = Duration::from_secs(3);
/// A tab asked for is shown within this, or hides again.
const REVEAL: Duration = Duration::from_secs(10);
/// How often a closed thread's Codex is asked whether it waits for the user,
/// while it works.
const ASKS_EVERY: Duration = Duration::from_secs(15);
/// A tab selected on the server shows in its snapshots within this.
const SETTLING: Duration = Duration::from_secs(3);
/// After an agent stops, its last answer is in the transcript by then.
const SETTLED: Duration = Duration::from_millis(1500);

/// A tab taken out of the tab bar.
struct Hidden {
    gid: String,
    tab: Tab,
    thread: String,
}

/// A workspace that a tab's closing takes with it: that tab and the threads
/// ticked are every tab it has.
pub(super) struct Whole {
    gid: String,
    name: String,
    linked: bool,
    /// Its tabs as the question counted them: (id, key).
    tabs: HashSet<(String, String)>,
    /// The ticked threads in it.
    threads: Vec<Thread>,
}

/// The panes whose transcript is being read, and those where an agent stopped
/// since the last read that worked.
#[derive(Default)]
struct Reads {
    running: HashSet<String>,
    due: HashSet<String>,
}

impl Reads {
    /// Whether to read the pane now: one read at a time, and a stop during it
    /// is read after it.
    fn begin(&mut self, pane: &str, stopped: bool) -> bool {
        if stopped {
            self.due.insert(pane.to_string());
        }
        let go = self.running.insert(pane.to_string());
        if go {
            self.due.remove(pane);
        }
        go
    }

    fn done(&mut self, pane: &str, stopped: bool, ok: bool) {
        self.running.remove(pane);
        if stopped && !ok {
            self.due.insert(pane.to_string());
        }
    }
}

struct Open {
    view: Entity<ThreadView>,
    _subs: [Subscription; 2],
}

#[derive(Clone, Copy, PartialEq)]
enum Focus {
    Thread,
    Main,
    /// The thread's terminal went: the panel, if that had the keys.
    AfterTerminal,
}

#[derive(Default)]
pub(super) struct ThreadsPanel {
    /// The saved ones were read: new ones can be added.
    loaded: bool,
    list: Vec<Thread>,
    /// The whole answer of a thread not started yet, for "Only this answer".
    answers: HashMap<String, String>,
    /// The panels alive: the one open, and those still starting or holding
    /// a question or a reply not sent.
    views: HashMap<String, Open>,
    open: Option<String>,
    /// The session read in each pane ("": none).
    sessions: HashMap<String, String>,
    reads: Reads,
    /// The agent and status of threads' and their parents' panes.
    agents: HashMap<String, (String, String)>,
    /// Whether a thread's agent has a question open while its status says that
    /// it works (Codex's approvals), by pane, and when that was asked last.
    asks: HashMap<String, (Instant, bool)>,
    /// The threads that the tab (or pane, or session) about to be closed
    /// leaves running, and whether to end each.
    closing: Vec<(String, bool)>,
    /// Threads whose pane was just opened for them.
    fresh: HashMap<String, Instant>,
    /// Threads whose agent is missing from its pane.
    missing: HashMap<String, Instant>,
    /// Threads whose tab takes the thread's name once listed.
    to_name: HashSet<String>,
    /// The tab of each thread whose pane surely runs it, hidden or not.
    tabs: HashMap<String, (String, Tab)>,
    hidden: Vec<Hidden>,
    /// A thread's pane asked to show as a tab.
    revealed: Option<(String, Instant)>,
    /// A session, and the pane it stays on while a tab is made for a thread
    /// (some servers select a new tab).
    stay: Option<(String, String)>,
    /// A session and the pane just selected there on the server, until a
    /// snapshot says so: one read before would show the tab left behind.
    settling: Option<(String, String, Instant)>,
    focus: Option<Focus>,
    marks: Rc<Marks>,
    made: u32,
}

/// The thread panel as this frame shows it.
pub(super) enum ThreadPlace {
    Beside(gpui::AnyElement),
    /// In the Chat's place: the window is too narrow for both.
    Alone(gpui::AnyElement),
}

/// Whether a thread about a conversation with `agent` can start here: its
/// session forked, or a new agent of its kind asked.
fn can_start(caps: &Caps, agent: &str) -> bool {
    caps.can_write() && (caps.tasks || new_tab::new_tab_kinds(caps).contains(&agent))
}

/// A refused fork that a new agent may still answer: the user picks that,
/// it is never done for them. Said in the panel, and whether trying the fork
/// again may help (the server's list of sessions can be a little old).
/// A new tab's shell that never finished starting: 409 shell_busy from a
/// fork's tab, pane_busy from a start in a tab just made.
const SLOW_SHELL: &str = "Not started: the new tab's shell didn't finish starting in time. Its startup files (~/.bashrc, ~/.zshrc) are slow, \
     for example mise, nvm or, under WSL, the Windows PATH. Try again, or make them start faster.";

/// What a failed fork tells the user.
fn fork_error_text(e: &ApiError) -> String {
    match e.code.as_deref() {
        Some("shell_busy") => SLOW_SHELL.into(),
        _ => format!("Not started: {}", e.message),
    }
}

fn no_fork(e: &ApiError) -> Option<(&'static str, bool)> {
    match e.code.as_deref() {
        Some("session_not_found") => Some(("The whole conversation can't be used right now. Try again, or ask with only this answer.", true)),
        Some("unsupported") => Some(("This server can't use the whole conversation. Pick Only this answer to go on.", false)),
        _ => None,
    }
}

/// Makes `pane` the one on screen in its session; false, and nothing done,
/// where it already is or is gone.
fn keep_selected(s: &mut Snapshot, gid: &str, pane: &str) -> bool {
    let Some(g) = s.groups.iter_mut().find(|g| g.id == gid) else { return false };
    let Some(i) = g.tabs.iter().position(|t| t.panes.iter().any(|p| p.id == pane)) else { return false };
    if g.tabs[i].active && g.tabs[i].active_pane().is_some_and(|p| p.id == pane) {
        return false;
    }
    for (j, t) in g.tabs.iter_mut().enumerate() {
        t.active = j == i;
    }
    for p in g.tabs[i].panes.iter_mut() {
        p.active = p.id == pane;
    }
    true
}

/// Whether it is time to ask a working Codex again; `last`: when it was asked,
/// or first seen working.
fn asks_due(last: Option<Instant>, now: Instant) -> bool {
    last.is_some_and(|at| now.saturating_duration_since(at) >= ASKS_EVERY)
}

/// Not asked of the server, or not done with its answer.
fn refused(why: impl Into<String>) -> ApiError {
    ApiError { status: 200, code: None, message: why.into() }
}

/// A thread's tab in a snapshot just read, its pane still running the thread's
/// agent and session; None when the pane is gone.
async fn sure_tab<'a>(client: &Client, s: &'a Snapshot, t: &Thread) -> Result<Option<&'a Tab>, ApiError> {
    let Some(tab) = tab_to_close(&s.groups, t).map_err(refused)? else { return Ok(None) };
    if t.started() {
        match client.transcript(&t.pane, None, None).await {
            Ok(r) if r.session_id == t.session => {}
            Err(e) if e.status != 404 => return Err(e),
            _ => return Err(refused("its tab shows another conversation now.")),
        }
    }
    Ok(Some(tab))
}

/// Closes a thread's pane, and its tab when it is the only one there. Never
/// the last tab of a workspace, which would close that too.
async fn close_thread_pane(client: &Client, t: &Thread) -> Result<(), ApiError> {
    let s = client.snapshot().await?;
    match sure_tab(client, &s, t).await? {
        Some(tab) if tab.panes.len() > 1 => client.close_pane(&t.pane).await,
        Some(tab) if only_tab(&s.groups, &tab.id).is_some() => {
            Err(refused("its tab is the last one of its workspace. Close the workspace to end it."))
        }
        Some(tab) => client.close_tab(tab).await,
        None => Ok(()),
    }
}

/// Closes a workspace as its question counted it: none of it when it has
/// other tabs by now, or a thread's tab is no longer surely that thread's.
async fn close_whole(client: &Client, w: &Whole) -> Result<(), ApiError> {
    let s = client.snapshot().await?;
    let tabs = s.groups.iter().find(|g| g.id == w.gid).map(|g| tab_keys(&g.tabs));
    if tabs.as_ref() != Some(&w.tabs) {
        return Err(refused("Nothing was closed: the workspace's tabs changed meanwhile. Close it again."));
    }
    for t in &w.threads {
        match sure_tab(client, &s, t).await {
            Ok(Some(_)) => {}
            Ok(None) => return Err(refused("Nothing was closed: a thread's tab is gone. Close it again.")),
            Err(e) if e.status == 200 => return Err(refused(format!("Nothing was closed. A thread can't be ended: {}", e.message))),
            Err(e) => return Err(e),
        }
    }
    client.close_group(&w.gid).await
}

/// Closes what its question did not say closes the workspace: refused when
/// the tab (`of`: the one with this id, or with this pane) is the last by now.
pub(super) async fn close_but_group(client: &Client, of: &str, close: impl Future<Output = Result<(), ApiError>>) -> Result<(), ApiError> {
    let s = client.snapshot().await?;
    let tab = s.groups.iter().flat_map(|g| &g.tabs).find(|t| t.id == of || matches!(t.panes.as_slice(), [p] if p.id == of));
    if tab.is_some_and(|t| only_tab(&s.groups, &t.id).is_some()) {
        return Err(refused("Not closed: it is the last tab of its workspace by now. Close it again to close both."));
    }
    close.await
}

fn tab_keys<'a>(tabs: impl IntoIterator<Item = &'a Tab>) -> HashSet<(String, String)> {
    tabs.into_iter().map(|t| (t.id.clone(), t.key.clone())).collect()
}

/// A thread on this block, or on this text selected there, whose question was
/// never sent.
fn is_draft(t: &Thread, session: &str, anchor: &Anchor) -> bool {
    !t.started()
        && t.pane.is_empty()
        && t.parent_session == session
        && (&t.anchor.entry, t.anchor.block, &t.anchor.quote) == (&anchor.entry, anchor.block, &anchor.quote)
}

fn pane_in<'a>(s: &'a Snapshot, pane: &str) -> Option<&'a Pane> {
    s.groups.iter().flat_map(|g| &g.tabs).flat_map(|t| &t.panes).find(|p| p.id == pane)
}

fn agent_of(p: &Pane) -> (String, String) {
    p.agent.as_ref().map(|a| (a.name.to_ascii_lowercase(), a.status.clone())).unwrap_or_default()
}

impl Workspace {
    /// Reads this server's saved threads, off the UI thread.
    pub(super) fn load_threads(&mut self, cx: &mut Context<Self>) {
        let server = self.client.target.id();
        let read = cx.background_executor().spawn(async move { store::app().map(|s| s.load(&server)).unwrap_or_default() });
        cx.spawn(async move |this, cx| {
            let list = read.await;
            let _ = this.update(cx, |this, cx| {
                this.threads.list = list;
                this.threads.loaded = true;
                this.threads_changed(cx);
            });
        })
        .detach();
    }

    fn save_threads(&self) {
        // Before they are read the list is empty, not the user's.
        if !self.threads.loaded {
            return;
        }
        let mut list: Vec<Thread> = self.threads.list.iter().filter(|t| t.started()).cloned().collect();
        threads::bound(&mut list);
        if let Some(s) = store::app() {
            s.save(&self.client.target.id(), list);
        }
    }

    fn thread(&self, id: &str) -> Option<&Thread> {
        self.threads.list.iter().find(|t| t.id == id)
    }

    fn thread_mut(&mut self, id: &str) -> Option<&mut Thread> {
        self.threads.list.iter_mut().find(|t| t.id == id)
    }

    /// The focus is in one of the thread panels.
    pub(super) fn thread_has_focus(&self, window: &gpui::Window, cx: &gpui::App) -> bool {
        self.threads.views.values().any(|o| o.view.focus_handle(cx).contains_focused(window, cx))
    }

    fn thread_view(&self, id: &str) -> Option<Entity<ThreadView>> {
        self.threads.views.get(id).map(|o| o.view.clone())
    }

    /// A thread changed: its tab, its panel and its chip follow.
    fn threads_changed(&mut self, cx: &mut Context<Self>) {
        self.save_threads();
        if let Some(mut s) = self.snapshot.take() {
            // The tabs hidden before are decided on again.
            for h in std::mem::take(&mut self.threads.hidden) {
                if let Some(g) = s.groups.iter_mut().find(|g| g.id == h.gid && !g.tabs.iter().any(|t| t.id == h.tab.id)) {
                    g.tabs.push(h.tab);
                }
            }
            self.hide_threads(&mut s, cx);
            self.snapshot = Some(s);
            self.keep_tab_order();
        }
        self.sync_threads(cx);
        cx.notify();
    }

    // --- the snapshot ------------------------------------------------------------

    /// Takes the threads' tabs out of a snapshot, its selection settled.
    pub(super) fn hide_threads(&mut self, s: &mut Snapshot, cx: &mut Context<Self>) {
        self.threads.tabs.clear();
        self.threads.hidden.clear();
        if let Some((gid, pane)) = self.threads.stay.clone() {
            let tab = s.groups.iter().find(|g| g.id == gid).and_then(|g| g.tabs.iter().find(|t| t.panes.iter().any(|p| p.id == pane)));
            if let Some(tab) = tab.map(|t| t.id.clone()) {
                Self::overlay_selection(s, &HashMap::from([(gid, (tab, Some(pane)))]));
            }
        }
        // A view-only device has no threads: every tab shows.
        if !s.caps.can_write() || self.threads.list.iter().all(|t| t.pane.is_empty()) {
            return;
        }
        let now = Instant::now();
        self.note_agents(s, now, cx);

        let current = self.current_pane();
        self.threads.revealed.take_if(|(p, at)| current.as_ref() != Some(p) && at.elapsed() > REVEAL);
        let mut shown: HashSet<String> = s.groups.iter().filter_map(|g| g.tabs.iter().find(|t| t.active)).flat_map(|t| &t.panes).map(|p| p.id.clone()).collect();
        shown.extend(self.threads.revealed.iter().map(|(p, _)| p.clone()));
        let known = Known { sessions: &self.threads.sessions, fresh: &self.threads.fresh, shown: &shown, now };
        for g in &s.groups {
            for tab in &g.tabs {
                for t in tab.panes.iter().filter_map(|p| known.thread_of(p, &self.threads.list)) {
                    self.threads.tabs.insert(t.id.clone(), (g.id.clone(), tab.clone()));
                }
            }
        }
        for (gi, ti, thread) in hidden_tabs(&s.groups, &self.threads.list, &known).into_iter().rev() {
            let gid = s.groups[gi].id.clone();
            let tab = s.groups[gi].tabs.remove(ti);
            self.threads.hidden.push(Hidden { gid, tab, thread });
        }
        if s.caps.rename_tab {
            self.name_thread_tabs(cx);
        }
    }

    /// What the panes of threads and their parents run now: threads whose
    /// agent is gone end, and a session not known, or that may have changed,
    /// is read.
    fn note_agents(&mut self, s: &Snapshot, now: Instant, cx: &mut Context<Self>) {
        let mut ended = Vec::new();
        for t in self.threads.list.iter_mut().filter(|t| !t.pane.is_empty()) {
            let pane = pane_in(s, &t.pane);
            let fresh = self.threads.fresh.get(&t.id).is_some_and(|at| now.saturating_duration_since(*at) < FRESH);
            if fresh || pane.and_then(|p| p.agent.as_ref()).is_some() {
                self.threads.missing.remove(&t.id);
            } else {
                // The next agent there may be one the user started.
                t.read_only &= pane.is_none();
                // Not at once: a snapshot asked for before the pane was made
                // does not list it, and an agent's detection may blink.
                let since = now.saturating_duration_since(*self.threads.missing.entry(t.id.clone()).or_insert(now));
                if since >= if pane.is_none() { CLOSED } else { GONE } {
                    ended.push(t.id.clone());
                }
            }
        }
        for id in ended {
            self.thread_ended(&id, cx);
        }
        let panes: HashSet<String> =
            self.threads.list.iter().filter(|t| !t.pane.is_empty()).flat_map(|t| [t.pane.clone(), t.parent_pane.clone()]).collect();
        self.threads.agents.retain(|p, _| panes.contains(p));
        self.threads.reads.due.retain(|p| panes.contains(p));
        for pane in panes {
            let agent = pane_in(s, &pane).map(agent_of).unwrap_or_default();
            let was = self.threads.agents.insert(pane.clone(), agent.clone());
            if agent.0.is_empty() {
                self.threads.sessions.remove(&pane);
                self.threads.reads.due.remove(&pane);
                continue;
            }
            // A Chat that reads the pane says its session itself.
            let read = self.chats.values().any(|c| c.read(cx).pane() == pane)
                || self.threads.views.values().any(|o| {
                    let c = o.view.read(cx).chat().read(cx);
                    c.pane() == pane && c.polling()
                });
            let stopped = was.as_ref().is_some_and(|w| *w != agent) && agent.1 != "working";
            if agent.1 != "working" {
                self.threads.asks.remove(&pane);
            } else if agent.0 == "codex" && !read && self.threads.list.iter().any(|t| t.pane == pane) {
                // Its approvals do not change its status.
                let last = self.threads.asks.get(&pane).map(|a| a.0);
                if asks_due(last, now) {
                    self.read_asks(pane.clone(), now, cx);
                } else if last.is_none() {
                    self.threads.asks.insert(pane.clone(), (now, false));
                }
            }
            // Also what an earlier read missed.
            let stopped = stopped || self.threads.reads.due.contains(&pane);
            if !read && (stopped || !self.threads.sessions.contains_key(&pane)) {
                self.read_session(pane, stopped, cx);
            }
        }
    }

    /// Asks once whether a closed thread's agent waits for the user.
    fn read_asks(&mut self, pane: String, now: Instant, cx: &mut Context<Self>) {
        let was = self.threads.asks.get(&pane).is_some_and(|a| a.1);
        self.threads.asks.insert(pane.clone(), (now, was));
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let Ok(p) = client.agent_prompt(&pane).await else { return };
            let _ = this.update(cx, |this, cx| {
                // Not once it stopped, or its panel reads it.
                if let Some(a) = this.threads.asks.get_mut(&pane).filter(|a| a.0 == now && a.1 != p.prompt.is_some()) {
                    a.1 = p.prompt.is_some();
                    this.sync_threads(cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Reads a pane's transcript once: its session and, for a thread not on
    /// screen, its replies.
    fn read_session(&mut self, pane: String, stopped: bool, cx: &mut Context<Self>) {
        if !self.threads.reads.begin(&pane, stopped) {
            return;
        }
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            if stopped {
                cx.background_executor().timer(SETTLED).await;
            }
            let r = client.transcript(&pane, None, None).await;
            let _ = this.update(cx, |this, cx| {
                this.threads.reads.done(&pane, stopped, r.as_ref().map_or_else(|e| e.status == 404, |_| true));
                match r {
                    Ok(t) => {
                        this.note_session(&pane, &t.session_id, cx);
                        if let Some(th) = this.threads.list.iter_mut().find(|th| th.pane == pane && th.started() && th.session == t.session_id) {
                            let cut = threads::Cut { first_id: th.first_id.clone(), ..Default::default() };
                            let (from, whole) = match cut.find(&t.entries) {
                                threads::Start::At(i) => (i, true),
                                _ => (0, t.before.is_empty()),
                            };
                            th.count(&t.entries[from..], whole);
                        }
                    }
                    // No conversation there (yet); read again once its agent
                    // did something.
                    Err(e) if e.status == 404 => {
                        this.threads.sessions.insert(pane, String::new());
                    }
                    // Asked again with the next snapshot.
                    Err(_) => return,
                }
                this.threads_changed(cx);
            });
        })
        .detach();
    }

    /// A pane runs this session: threads find their panes, or lose them.
    fn note_session(&mut self, pane: &str, session: &str, cx: &mut Context<Self>) {
        if self.threads.sessions.get(pane).is_some_and(|s| s == session) {
            return;
        }
        self.threads.sessions.insert(pane.to_string(), session.to_string());
        let own = self.threads.list.iter().any(|t| t.pane == pane);
        let mut lost = Vec::new();
        for t in self.threads.list.iter_mut() {
            if t.pane == pane && t.started() {
                if t.session == session {
                    self.threads.fresh.remove(&t.id);
                } else if !self.threads.fresh.contains_key(&t.id) {
                    lost.push(t.id.clone());
                }
            }
            // The parent conversation, opened in another pane.
            if !own && t.parent_session == session {
                t.parent_pane = pane.to_string();
            }
        }
        for id in lost {
            self.thread_ended(&id, cx);
        }
    }

    /// Gives a thread's tab its name, once it is listed.
    fn name_thread_tabs(&mut self, cx: &mut Context<Self>) {
        for id in std::mem::take(&mut self.threads.to_name) {
            let Some((_, tab)) = self.threads.tabs.get(&id).cloned() else {
                if self.threads.fresh.contains_key(&id) {
                    self.threads.to_name.insert(id);
                }
                continue;
            };
            let Some(name) = self.thread(&id).map(|t| tab_name(&t.anchor.quote)) else { continue };
            if tab.name != name && tab.panes.len() == 1 {
                let client = self.client.clone();
                // Only a name: the next snapshot shows whether it took.
                cx.background_executor().spawn(async move { client.rename_tab(&tab, &name).await }).detach();
            }
        }
    }

    // --- the panel -----------------------------------------------------------------

    /// Brings the open panels and the Chats' chips up to date; a panel not
    /// on screen reads nothing, unless its first question is on its way or
    /// may have gone.
    pub(super) fn sync_threads(&mut self, cx: &mut Context<Self>) {
        let current = self.current_pane();
        let mono = SharedString::from(self.settings.font_family.clone());
        let mut left = Vec::new();
        for (id, open) in &self.threads.views {
            let Some(t) = self.threads.list.iter().find(|t| &t.id == id) else { continue };
            let on_screen = self.threads.open.as_ref() == Some(id) && current.as_ref() == Some(&t.parent_pane);
            let (name, status) = self.threads.agents.get(&t.pane).cloned().unwrap_or_default();
            let chat = open.view.update(cx, |v, cx| {
                v.set_thread(t, cx);
                v.chat().clone()
            });
            let on = !t.pane.is_empty() && (on_screen || open.view.read(cx).stage() == Stage::Starting || chat.read(cx).seeks_first());
            if !on && t.started() && !t.pane.is_empty() && chat.read(cx).polling() {
                left.push(t.pane.clone());
            }
            self.push_chat_style(&chat, cx);
            chat.update(cx, |c, cx| {
                c.set_mono(mono.clone(), cx);
                c.set_shown(on_screen);
                c.set_pane_agent(name, status, cx);
                c.set_polling(on, cx);
            });
            // Its terminal has a stream only while the panel shows it.
            let want = on_screen && !t.pane.is_empty() && open.view.read(cx).in_terminal();
            let has = open.view.read(cx).terminal().map(|term| term.read(cx).pane_id().to_string());
            if t.pane.is_empty() {
                if on_screen && has.is_some() {
                    self.threads.focus.get_or_insert(Focus::AfterTerminal);
                }
                open.view.update(cx, |v, cx| v.set_in_terminal(false, cx));
            } else if want && has.as_ref() != Some(&t.pane) {
                let (client, pane, family, size) = (self.client.clone(), t.pane.clone(), mono.clone(), self.term_font_size());
                let term = cx.new(|cx| TerminalView::new(client, pane, family, size, cx));
                let sub = cx.subscribe(&term, |_, _, ev: &TerminalEvent, cx| {
                    if matches!(ev, TerminalEvent::Ended(msg) if msg.starts_with("Signed out")) {
                        cx.emit(WorkspaceEvent::Unauthorized);
                    }
                });
                open.view.update(cx, |v, cx| v.set_terminal(Some((term, sub)), cx));
            } else if !want && has.is_some() {
                open.view.update(cx, |v, cx| v.set_terminal(None, cx));
            }
        }
        // Its last answer may have come after the last read.
        for pane in left {
            self.read_session(pane, true, cx);
        }
        // The panel on screen shows its last reply.
        let shown = self.threads.open.clone();
        let shown = self.threads.list.iter_mut().find(|t| Some(&t.id) == shown.as_ref() && t.started() && current.as_ref() == Some(&t.parent_pane));
        if shown.is_some_and(Thread::see) {
            self.save_threads();
        }
        let marks = self.thread_marks(cx);
        if *self.threads.marks != marks {
            self.threads.marks = Rc::new(marks);
        }
        for c in self.chats.values() {
            let threads_pane = self.threads.list.iter().any(|t| t.pane == c.read(cx).pane());
            let starts = self.snapshot.as_ref().is_some_and(|s| can_start(&s.caps, c.read(cx).agent()));
            let offered = self.threads.loaded && starts && !threads_pane;
            c.update(cx, |c, cx| c.set_threads(offered, &self.threads.marks, cx));
        }
    }

    fn thread_marks(&self, cx: &Context<Self>) -> Marks {
        let mut marks = Marks::new();
        if !self.can_write() {
            return marks;
        }
        for t in &self.threads.list {
            let view = self.threads.views.get(&t.id).map(|o| o.view.read(cx));
            let stage = view.map(ThreadView::stage);
            let failure = view.and_then(ThreadView::failure);
            let status = self.threads.agents.get(&t.pane).map_or("", |a| a.1.as_str());
            let asks = status == "blocked" || (status == "working" && self.threads.asks.get(&t.pane).is_some_and(|a| a.1));
            let state = match stage {
                // Not tried yet: only its panel shows it.
                Some(Stage::Asking) if t.pane.is_empty() && failure.is_none() => continue,
                Some(Stage::Asking) if failure == Some(true) => ThreadState::Unsure,
                Some(Stage::Asking) => ThreadState::Failed,
                Some(Stage::Starting) if asks => ThreadState::Asking,
                Some(Stage::Starting | Stage::Continuing) => ThreadState::Starting,
                _ if t.pane.is_empty() => ThreadState::Ended,
                _ if asks => ThreadState::Asking,
                _ if status == "working" => ThreadState::Working,
                _ => ThreadState::Idle,
            };
            marks.entry(t.parent_session.clone()).or_default().push(Mark {
                thread: t.id.clone(),
                anchor: t.anchor.clone(),
                state,
                replies: t.replies,
                last_reply_at: t.last_reply_at,
                created_at: t.created_at,
                unseen: t.unseen(),
                parent_pane: t.parent_pane.clone(),
                running: !t.pane.is_empty(),
            });
        }
        marks
    }

    /// "Reply in thread" on a block: the panel with an empty box, or with the
    /// question typed there before. Nothing is asked of the server yet.
    pub(super) fn new_thread(&mut self, pane: String, agent: String, session: String, anchor: Anchor, answer: String, cx: &mut Context<Self>) {
        if !self.can_write() || !self.threads.loaded {
            return;
        }
        let draft = self.threads.list.iter_mut().find(|t| is_draft(t, &session, &anchor)).map(|t| {
            t.parent_pane = pane.clone();
            t.id.clone()
        });
        if let Some(id) = draft {
            self.open_thread(&id, cx);
            return;
        }
        self.threads.made += 1;
        let id = format!("{}-{}-{}", threads::now(), std::process::id(), self.threads.made);
        let thread = Thread { id: id.clone(), agent, parent_session: session, parent_pane: pane, anchor, created_at: threads::now(), ..Default::default() };
        self.threads.list.push(thread);
        self.threads.answers.insert(id.clone(), answer);
        self.open_thread(&id, cx);
    }

    /// Shows a thread beside the Chat, in the place of Files or Git.
    pub(super) fn open_thread(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(t) = self.thread(id).cloned() else { return };
        self.git_panel = None;
        self.close_files();
        if self.threads.open.as_deref() != Some(id) {
            self.close_thread(cx);
        }
        self.threads.open = Some(id.to_string());
        self.threads.focus = Some(Focus::Thread);
        if !self.threads.views.contains_key(id) {
            let stage = match (t.started(), t.pane.is_empty()) {
                (false, _) => Stage::Asking,
                (true, false) => Stage::Running,
                (true, true) => Stage::Ended,
            };
            let mono = SharedString::from(self.settings.font_family.clone());
            let chat = cx.new(|cx| ChatView::for_thread(self.client.clone(), mono, &t, cx));
            let view = cx.new(|cx| ThreadView::new(t.clone(), chat.clone(), stage, cx));
            let (a, b) = (id.to_string(), id.to_string());
            let subs = [
                cx.subscribe(&view, move |this, _, ev: &ThreadViewEvent, cx| this.on_thread_view(&a, ev, cx)),
                cx.subscribe(&chat, move |this, chat, ev: &ChatEvent, cx| this.on_thread_chat(&b, &chat, ev, cx)),
            ];
            self.threads.views.insert(id.to_string(), Open { view, _subs: subs });
            if !t.pane.is_empty() {
                chat.update(cx, |c, cx| c.attach(t.pane.clone(), cx));
            } else if stage == Stage::Ended {
                chat.update(cx, |c, cx| c.set_ended(cx));
                self.load_ended(id, cx);
            }
        }
        self.sync_threads(cx);
        cx.notify();
    }

    /// Takes the panel away; its agent keeps running. A thread never started
    /// is forgotten, unless its question is typed: that stays in memory, for
    /// its block's button.
    pub(super) fn close_thread(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.threads.open.take() else { return };
        let unasked = self.thread(&id).is_some_and(|t| t.pane.is_empty() && !t.started());
        let Some(view) = self.thread_view(&id) else { return };
        // Opened again, it shows its conversation.
        view.update(cx, |v, cx| v.set_in_terminal(false, cx));
        let keep = match view.read(cx).stage() {
            Stage::Asking => !unasked || view.read(cx).has_question(cx),
            Stage::Starting | Stage::Continuing => true,
            Stage::Running | Stage::Ended => view.read(cx).chat().read(cx).has_draft(cx),
        };
        if !keep {
            self.threads.views.remove(&id);
            // Its last answer may have come after the last read.
            if let Some(pane) = self.thread(&id).map(|t| t.pane.clone()).filter(|p| !p.is_empty()) {
                self.read_session(pane, true, cx);
            }
        }
        if !keep && unasked {
            self.forget_thread(&id);
        }
        self.sync_threads(cx);
        cx.notify();
    }

    fn forget_thread(&mut self, id: &str) {
        self.threads.list.retain(|t| t.id != id);
        self.threads.answers.remove(id);
        self.threads.fresh.remove(id);
    }

    /// Closed from the panel: the Chat's box takes the keys again.
    fn leave_thread(&mut self, cx: &mut Context<Self>) {
        self.close_thread(cx);
        self.threads.focus = Some(Focus::Main);
    }

    /// The focus asked for by an event that came without a window.
    pub(super) fn apply_thread_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.threads.focus.take() {
            Some(Focus::Thread) => {
                if let Some(v) = self.threads.open.as_ref().and_then(|id| self.thread_view(id)) {
                    window.focus(&v.focus_handle(cx), cx);
                }
            }
            // Its focus went with it: no element has the keys.
            Some(Focus::AfterTerminal) => {
                let lost = window.focused(cx).is_none();
                if let Some(v) = self.threads.open.as_ref().filter(|_| lost).and_then(|id| self.thread_view(id)) {
                    window.focus(&v.focus_handle(cx), cx);
                }
            }
            Some(Focus::Main) => match self.current_group.as_ref().and_then(|g| self.chats.get(g)) {
                Some(c) => window.focus(&c.focus_handle(cx), cx),
                None => self.focus_terminal(window, cx),
            },
            None => {}
        }
    }

    /// The panel, while the pane on screen is its thread's parent.
    pub(super) fn thread_panel(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<ThreadPlace> {
        let id = self.threads.open.clone()?;
        if self.current_pane()? != self.thread(&id)?.parent_pane {
            return None;
        }
        let view = self.thread_view(&id)?;
        let alone = !thread_fits(self.panel_room(Slot::Thread, window));
        let enter = self.settings.chat_send_key == "enter";
        view.update(cx, |v, cx| v.set_options(alone, enter, cx));
        Some(if alone {
            ThreadPlace::Alone(view.into_any_element())
        } else {
            ThreadPlace::Beside(self.side_panel_frame("thread-resize", Slot::Thread, view, window, cx))
        })
    }

    /// The threads' agents, for the Agents list: the thread, its session and
    /// its tab.
    pub(super) fn hidden_threads(&self) -> impl Iterator<Item = (&str, &str, &Tab)> {
        self.threads.hidden.iter().map(|h| (h.thread.as_str(), h.gid.as_str(), &h.tab))
    }

    pub(super) fn thread_open(&self) -> Option<&str> {
        self.threads.open.as_deref()
    }

    /// The keys go to the thread's panel.
    pub(super) fn thread_focused(&self, window: &Window, cx: &gpui::App) -> bool {
        self.threads.open.as_ref().and_then(|id| self.threads.views.get(id)).is_some_and(|o| o.view.read(cx).focused(window, cx))
    }

    /// A thread picked in the Agents list: its parent's tab, with the panel.
    pub(super) fn show_thread(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(parent) = self.thread(id).map(|t| t.parent_pane.clone()) else { return };
        if self.current_pane().as_ref() != Some(&parent) {
            let Some((gid, _)) = self.snapshot.as_ref().and_then(|s| pane_location(s, &parent)) else { return };
            self.select(gid, parent, window, cx);
        }
        self.open_thread(id, cx);
    }

    /// The terminals shown in panels.
    pub(super) fn thread_terminals(&self, cx: &gpui::App) -> Vec<Entity<TerminalView>> {
        self.threads.views.values().filter_map(|o| o.view.read(cx).terminal().cloned()).collect()
    }

    /// The thread whose agent surely runs in this pane, alone in its tab,
    /// while its parent is open beside it: its panel can show it.
    pub(super) fn panel_thread(&self, pane: &str) -> Option<String> {
        let s = self.snapshot.as_ref().filter(|s| s.caps.can_write())?;
        let (sessions, fresh) = (&self.threads.sessions, &self.threads.fresh);
        threads::panel_thread(&s.groups, &self.threads.list, sessions, fresh, pane)
    }

    /// A tab about to be selected, or its pane, as a thread and its pane.
    pub(super) fn thread_tab(&self, gid: &str, id: &str) -> Option<(String, String)> {
        let tab = self.group(gid)?.tabs.iter().find(|t| t.id == id || t.panes.iter().any(|p| p.id == id))?;
        let [p] = tab.panes.as_slice() else { return None };
        Some((self.panel_thread(&p.id)?, p.id.clone()))
    }

    /// From a thread's own tab to its panel, beside its parent's Chat. The
    /// tab leaves the tab bar in the same step.
    pub(super) fn back_to_panel(&mut self, id: &str, pane: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(parent) = self.thread(id).map(|t| t.parent_pane.clone()) else { return };
        self.threads.revealed = None;
        self.views.remove(pane);
        self.views.insert(parent.clone(), View::Chat);
        if let Some(v) = self.thread_view(id) {
            v.update(cx, |v, cx| v.set_in_terminal(false, cx));
        }
        self.show_thread(id, window, cx);
        self.threads.settling = self
            .snapshot
            .as_ref()
            .filter(|s| !s.caps.client_side_select)
            .and_then(|s| pane_location(s, &parent))
            .map(|(gid, _)| (gid, parent, Instant::now()));
        self.threads_changed(cx);
    }

    /// Keeps the pane `back_to_panel` selected in a snapshot read before the
    /// server had selected it.
    pub(super) fn settle_selection(&mut self, s: &mut Snapshot) {
        let Some((gid, pane, at)) = self.threads.settling.clone() else { return };
        if at.elapsed() > SETTLING || !keep_selected(s, &gid, &pane) {
            self.threads.settling = None;
        }
    }

    /// Something else was picked while a thread's tab was being made.
    pub(super) fn threads_selected(&mut self) {
        self.threads.stay = None;
        self.threads.settling = None;
    }

    // --- events ---------------------------------------------------------------------

    /// A main Chat read its pane.
    pub(super) fn chat_read(&mut self, chat: &Entity<ChatView>, cx: &mut Context<Self>) {
        let pane = chat.read(cx).pane().to_string();
        let Some(session) = chat.read(cx).read_session().map(str::to_string) else { return };
        if self.threads.sessions.get(&pane) != Some(&session) {
            self.note_session(&pane, &session, cx);
            self.threads_changed(cx);
        }
    }

    fn on_thread_view(&mut self, id: &str, ev: &ThreadViewEvent, cx: &mut Context<Self>) {
        match ev {
            ThreadViewEvent::Close => self.leave_thread(cx),
            ThreadViewEvent::Send { question, mode } => self.ask_thread(id, question, *mode, cx),
            ThreadViewEvent::StartAgain { question, mode } => self.start_again(id, question.clone(), *mode, cx),
            ThreadViewEvent::ShowInChat => self.show_in_chat(id, cx),
            ThreadViewEvent::CopyToChat => self.copy_to_chat(id, cx),
            ThreadViewEvent::Terminal => self.show_thread_terminal(id, cx),
            ThreadViewEvent::Chat => {
                if let Some(v) = self.thread_view(id) {
                    v.update(cx, |v, cx| v.set_in_terminal(false, cx));
                    self.threads.focus = Some(Focus::Thread);
                    cx.notify();
                }
            }
            ThreadViewEvent::End => self.end_thread(id, cx),
            ThreadViewEvent::Continue => self.continue_thread(id, cx),
        }
    }

    fn on_thread_chat(&mut self, id: &str, chat: &Entity<ChatView>, ev: &ChatEvent, cx: &mut Context<Self>) {
        match ev {
            ChatEvent::Unauthorized => cx.emit(WorkspaceEvent::Unauthorized),
            ChatEvent::ShowTerminal => self.show_thread_terminal(id, cx),
            ChatEvent::CloseThread => self.leave_thread(cx),
            ChatEvent::FirstFailed(FirstFailed { why, terminal, unsure, stuck }) => {
                self.thread_failed(id, why, *terminal, cx);
                if let Some(v) = self.thread_view(id).filter(|_| *unsure || *stuck) {
                    v.update(cx, |v, _| if *unsure { v.set_unsure() } else { v.set_stuck() });
                    self.sync_threads(cx);
                }
            }
            ChatEvent::ThreadMayEdit => {
                if let Some(t) = self.thread_mut(id).filter(|t| t.read_only) {
                    t.read_only = false;
                    self.sync_threads(cx);
                }
            }
            ChatEvent::ThreadStarted { session, first_id } => {
                let Some(t) = self.thread_mut(id) else { return };
                (t.session, t.first_id) = (session.clone(), first_id.clone());
                // Its first reply is new, unless the panel shows it.
                t.see();
                let pane = t.pane.clone();
                self.threads.sessions.insert(pane, session.clone());
                self.threads.fresh.remove(id);
                self.threads.answers.remove(id);
                if let Some(v) = self.thread_view(id) {
                    v.update(cx, |v, cx| v.set_stage(Stage::Running, cx));
                }
                self.threads_changed(cx);
            }
            ChatEvent::ThreadRead => {
                let (pane, session) = (chat.read(cx).pane().to_string(), chat.read(cx).read_session().map(str::to_string));
                if let Some(asks) = chat.read(cx).asks() {
                    self.threads.asks.insert(pane.clone(), (Instant::now(), asks));
                }
                if let Some(session) = session.filter(|_| self.thread(id).is_some_and(|t| t.pane == pane)) {
                    self.note_session(&pane, &session, cx);
                }
                let Some(t) = self.threads.list.iter_mut().find(|t| t.id == id) else { return };
                if let Some((entries, whole)) = chat.read(cx).thread_entries() {
                    t.count(entries, whole);
                }
                self.threads_changed(cx);
            }
            _ => {}
        }
    }

    fn panel_shown(&self, id: &str) -> bool {
        self.threads.open.as_deref() == Some(id) && self.thread(id).is_some_and(|t| self.current_pane().as_ref() == Some(&t.parent_pane))
    }

    /// Something asked of a thread did not work: said in its panel, or at the
    /// foot of the window when that is not on screen.
    fn thread_says(&mut self, id: &str, why: String, cx: &mut Context<Self>) {
        match self.thread_view(id).filter(|_| self.panel_shown(id)) {
            Some(v) => v.update(cx, |v, cx| v.say(why, cx)),
            None => self.error = Some(why),
        }
        cx.notify();
    }

    fn thread_failed(&mut self, id: &str, why: &str, terminal: bool, cx: &mut Context<Self>) {
        if let Some(v) = self.thread_view(id) {
            v.update(cx, |v, cx| v.failed(why.to_string(), terminal, cx));
        }
        self.sync_threads(cx);
        cx.notify();
    }

    // --- starting ---------------------------------------------------------------------

    /// The first question: its agent is started, unless a failed try left
    /// one that can take it.
    fn ask_thread(&mut self, id: &str, question: &str, mode: Mode, cx: &mut Context<Self>) {
        let Some(t) = self.thread_mut(id) else { return };
        if t.pane.is_empty() {
            t.mode = mode;
            if mode == Mode::Fork { self.fork_thread(id, question, cx) } else { self.start_answer_thread(id, question, cx) }
            return;
        }
        let (pane, mode, quote) = (t.pane.clone(), t.mode, t.anchor.quote.clone());
        let Some(view) = self.thread_view(id) else { return };
        let chat = view.read(cx).chat().clone();
        let answer = self.threads.answers.get(id).filter(|_| mode == Mode::Answer).cloned();
        let Some(message) = first_message(answer.as_deref(), &quote, question) else { return };
        // The time runs anew.
        self.threads.fresh.insert(id.to_string(), Instant::now());
        if mode == Mode::Answer && !chat.read(cx).takes_messages() {
            self.start_answer_agent(id.to_string(), pane, message, false, cx);
        } else {
            chat.update(cx, |c, cx| c.deliver_first(Some(message), None, mode == Mode::Answer, cx));
        }
        self.sync_threads(cx);
    }

    /// Start again: the agent that took nothing is ended, then a new one is
    /// asked. Where its tab can't be told from others, or does not close, it
    /// is left, and shows as a tab of its own: said at the foot of the window.
    fn start_again(&mut self, id: &str, question: String, mode: Mode, cx: &mut Context<Self>) {
        let sure = self.threads.tabs.contains_key(id);
        let Some(t) = self.thread_mut(id) else { return };
        let old = t.clone();
        t.pane.clear();
        t.read_only = false;
        self.threads.fresh.remove(id);
        self.threads.missing.remove(id);
        self.threads_changed(cx);
        let (client, id) = (self.client.clone(), id.to_string());
        cx.spawn(async move |this, cx| {
            let closed = if sure { close_thread_pane(&client, &old).await } else { Err(refused("its tab can't be told apart from others now.")) };
            let _ = this.update(cx, |this, cx| {
                if let Err(e) = closed {
                    this.error = Some(format!("The agent that didn't take the question still runs, in a tab of its own: {}", e.message));
                }
                this.ask_thread(&id, &question, mode, cx);
                this.refresh(cx);
            });
        })
        .detach();
    }

    /// Whole conversation: the session is forked into a new tab.
    fn fork_thread(&mut self, id: &str, question: &str, cx: &mut Context<Self>) {
        let Some(t) = self.thread(id).cloned() else { return };
        let Some(message) = first_message(None, &t.anchor.quote, question) else { return };
        let read_only = self.snapshot.as_ref().is_some_and(|s| s.caps.resume_read_only) && matches!(t.agent.as_str(), "claude" | "codex");
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            // What the parent has just before the fork: the fork copies it,
            // and the thread starts after it.
            let old = match client.transcript(&t.parent_pane, None, None).await {
                Ok(r) if r.session_id == t.parent_session => r.entries.into_iter().map(|e| e.id).filter(|id| !id.is_empty()).collect(),
                // Another conversation there now: told apart by its text.
                Ok(_) => HashSet::new(),
                Err(e) if e.status == 404 => HashSet::new(),
                Err(e) => {
                    let _ = this.update(cx, |this, cx| this.thread_failed(&t.id, &format!("Could not read this conversation: {}", e.message), false, cx));
                    return;
                }
            };
            let r = client.agent_fork(&t.parent_pane, &t.agent, &t.parent_session, read_only).await;
            let _ = this.update(cx, |this, cx| match r {
                Ok(pane) => {
                    this.thread_opened(&t.id, pane.clone(), read_only, cx);
                    if let Some(v) = this.thread_view(&t.id) {
                        let chat = v.read(cx).chat().clone();
                        chat.update(cx, |c, cx| {
                            c.attach(pane, cx);
                            c.deliver_first(Some(message), Some(old), false, cx);
                        });
                    }
                    this.threads_changed(cx);
                    this.refresh(cx);
                }
                Err(e) if e.unauthorized() => cx.emit(WorkspaceEvent::Unauthorized),
                Err(e) if no_fork(&e).is_some() => {
                    let Some((why, again)) = no_fork(&e) else { return };
                    this.thread_failed(&t.id, why, false, cx);
                    if let Some(v) = this.thread_view(&t.id).filter(|_| !again) {
                        v.update(cx, |v, cx| v.set_no_fork(cx));
                    }
                }
                Err(e) if e.status == 0 => {
                    this.thread_failed(&t.id, "No answer from the server. A new tab may have opened all the same.", false, cx);
                    this.refresh(cx);
                }
                Err(e) => this.thread_failed(&t.id, &fork_error_text(&e), false, cx),
            });
        })
        .detach();
    }

    /// The server opened a pane for a thread.
    fn thread_opened(&mut self, id: &str, pane: String, read_only: bool, cx: &mut Context<Self>) {
        let Some(t) = self.thread_mut(id) else { return };
        (t.pane, t.read_only) = (pane, read_only);
        self.threads.fresh.insert(id.to_string(), Instant::now());
        self.threads.to_name.insert(id.to_string());
        self.threads_changed(cx);
    }

    /// Only this answer: a new agent in a new tab, started with the answer
    /// and the question.
    fn start_answer_thread(&mut self, id: &str, question: &str, cx: &mut Context<Self>) {
        let Some(t) = self.thread(id).cloned() else { return };
        let Some(s) = self.snapshot.as_ref() else { return };
        let answer = self.threads.answers.get(id).cloned();
        let Some(message) = first_message(answer.as_deref(), &t.anchor.quote, question) else { return };
        if !new_tab::new_tab_kinds(&s.caps).contains(&t.agent.as_str()) {
            self.thread_failed(id, "This server can't start a new agent for this conversation.", false, cx);
            return;
        }
        let Some((gid, _)) = pane_location(s, &t.parent_pane) else {
            self.thread_failed(id, "This conversation's tab is gone.", false, cx);
            return;
        };
        let cwd = pane_in(s, &t.parent_pane).and_then(|p| p.process.as_ref()).map(|p| p.cwd.clone()).filter(|c| s.caps.tab_cwd && !c.is_empty());
        // A server that keeps the selection itself may select the new tab:
        // this window stays where it is.
        let back = (!s.caps.client_side_select)
            .then(|| s.groups.iter().find(|g| g.id == gid)?.tabs.iter().find(|t| t.active)?.active_pane().map(|p| p.id.clone()))
            .flatten();
        self.threads.stay = back.clone().map(|p| (gid.clone(), p));
        let client = self.client.clone();
        let id = id.to_string();
        cx.spawn(async move |this, cx| {
            let made = async {
                let name = tab_name(&t.anchor.quote);
                let tab = match client.new_tab(&gid, &name, cwd.as_deref()).await {
                    // Its folder is not taken (gone, or not allowed): the
                    // session's.
                    Err(e) if cwd.is_some() && folder_pick::cwd_error_text(e.code.as_deref()).is_some() => client.new_tab(&gid, &name, None).await?,
                    r => r?,
                };
                let still = this.read_with(cx, |this, _| this.threads.stay.is_some()).unwrap_or(false);
                if let Some(back) = back.as_ref().filter(|_| still) {
                    let _ = client.select(back).await;
                }
                for _ in 0..10 {
                    if let Some(p) = new_tab::pane_of_tab(&client.snapshot().await?, &gid, &tab) {
                        return Ok(p);
                    }
                    cx.background_executor().timer(Duration::from_millis(300)).await;
                }
                Err(ApiError { status: 200, code: None, message: "the new tab did not show".into() })
            }
            .await;
            let _ = this.update(cx, |this, cx| {
                this.threads.stay = None;
                match made {
                    Ok(pane) => {
                        this.thread_opened(&id, pane.clone(), false, cx);
                        if let Some(v) = this.thread_view(&id) {
                            let chat = v.read(cx).chat().clone();
                            chat.update(cx, |c, cx| c.attach(pane.clone(), cx));
                        }
                        this.start_answer_agent(id, pane, message, true, cx);
                    }
                    Err(e) if e.unauthorized() => cx.emit(WorkspaceEvent::Unauthorized),
                    Err(e) => this.thread_failed(&id, &format!("Not started: {}", e.message), false, cx),
                }
                this.refresh(cx);
            });
        })
        .detach();
    }

    /// Starts the agent in the thread's tab with its first message.
    fn start_answer_agent(&mut self, id: String, pane: String, message: String, new_tab: bool, cx: &mut Context<Self>) {
        let Some(kind) = self.thread(&id).map(|t| t.agent.clone()) else { return };
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let r = client.agent_start(&pane, &kind, Some(&message), new_tab).await;
            let _ = this.update(cx, |this, cx| {
                match r {
                    Err(e) if !new_tab::follow_after(&e) => {
                        let why = match e.code.as_deref() {
                            // Nothing else runs in the tab just made: its shell was still starting.
                            Some("pane_busy") if new_tab => SLOW_SHELL.into(),
                            code => new_tab::start_error_text(code, &kind),
                        };
                        this.thread_failed(&id, &why, true, cx);
                    }
                    _ => {
                        if let Some(v) = this.thread_view(&id) {
                            let chat = v.read(cx).chat().clone();
                            chat.update(cx, |c, cx| c.deliver_first(None, Some(HashSet::new()), true, cx));
                        }
                    }
                }
                this.refresh(cx);
            });
        })
        .detach();
    }

    // --- ending and continuing -----------------------------------------------------------

    /// The thread's agent is gone from its pane, or runs another session.
    fn thread_ended(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(t) = self.thread_mut(id) else { return };
        t.pane.clear();
        t.read_only = false;
        let started = t.started();
        self.threads.fresh.remove(id);
        self.threads.missing.remove(id);
        self.save_threads();
        let Some(view) = self.thread_view(id) else {
            if !started {
                self.forget_thread(id);
            }
            return;
        };
        let chat = view.read(cx).chat().clone();
        if started {
            chat.update(cx, |c, cx| c.set_ended(cx));
            view.update(cx, |v, cx| v.set_stage(Stage::Ended, cx));
            if chat.read(cx).thread_entries().is_none() {
                self.load_ended(id, cx);
            }
        } else {
            chat.update(cx, |c, cx| c.set_polling(false, cx));
            view.update(cx, |v, cx| v.failed("The agent has ended.", false, cx));
        }
    }

    /// An ended thread's conversation, from the agent's history.
    fn load_ended(&mut self, id: &str, cx: &mut Context<Self>) {
        let (Some(t), Some(view)) = (self.thread(id).cloned(), self.thread_view(id)) else { return };
        let client = self.client.clone();
        let view = view.downgrade();
        cx.spawn(async move |_, cx| {
            let r = client.history_transcript(&t.parent_pane, &t.agent, &t.session).await;
            let _ = view.update(cx, |v, cx| {
                // Continued meanwhile: its pane is read instead.
                if v.stage() != Stage::Ended {
                    return;
                }
                match r {
                    Ok(mut h) => {
                        h.session_id = t.session.clone();
                        v.chat().clone().update(cx, |c, cx| c.show_history(h, cx));
                    }
                    Err(e) => v.failed(format!("Could not read this thread: {}", e.message), false, cx),
                }
            });
        })
        .detach();
    }

    /// A thread did not end.
    fn end_failed(&mut self, id: &str, why: String, cx: &mut Context<Self>) {
        let what = if self.panel_shown(id) { "Not ended" } else { "A thread was not ended" };
        self.thread_says(id, format!("{what}: {why}"), cx);
    }

    /// End thread: closes its tab, only where the thread surely runs.
    pub(super) fn end_thread(&mut self, id: &str, cx: &mut Context<Self>) {
        self.end_threads(vec![id.to_string()], cx);
    }

    /// Ends threads one after the other: closing one may move the next one's
    /// tab.
    pub(super) fn end_threads(&mut self, ids: Vec<String>, cx: &mut Context<Self>) {
        let mut ending = Vec::new();
        for id in ids {
            let Some(t) = self.thread(&id).filter(|t| !t.pane.is_empty()).cloned() else { continue };
            if self.threads.tabs.contains_key(&id) {
                ending.push(t);
            } else {
                self.end_failed(&id, "its tab can't be told apart from others now. Try again in a moment.".into(), cx);
            }
        }
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            for t in ending {
                let r = close_thread_pane(&client, &t).await;
                let _ = this.update(cx, |this, cx| this.thread_closed(&t, r, cx));
            }
            let _ = this.update(cx, |this, cx| this.refresh(cx));
        })
        .detach();
    }

    /// A thread's pane was closed, or was not.
    fn thread_closed(&mut self, t: &Thread, r: Result<(), ApiError>, cx: &mut Context<Self>) {
        let id = &t.id;
        match r {
            Ok(()) if self.thread(id).is_some_and(|now| now.pane == t.pane) => {
                self.thread_ended(id, cx);
                // Never started: nothing is left of it. Another thread's
                // panel may be open by now.
                if self.thread(id).is_some_and(|t| !t.started()) {
                    if self.threads.open.as_ref() == Some(id) {
                        self.threads.open = None;
                        self.threads.focus = Some(Focus::Main);
                    }
                    self.threads.views.remove(id);
                    self.forget_thread(id);
                }
                self.threads_changed(cx);
            }
            Ok(()) => {}
            Err(e) if e.unauthorized() => cx.emit(WorkspaceEvent::Unauthorized),
            Err(e) => self.end_failed(id, e.message, cx),
        }
    }

    // --- closing what a thread is about ------------------------------------------------------

    /// What the dialog about to be shown closes, and the threads that would
    /// go on without it: each is asked about, to end unless unticked.
    pub(super) fn ask_about_threads(&mut self, d: &Dialog) {
        let Some(s) = self.snapshot.as_ref() else { return };
        let closing: HashSet<String> = match d {
            Dialog::CloseTab(tab) => tab.panes.iter().map(|p| p.id.clone()).collect(),
            Dialog::ClosePane(p) => HashSet::from([p.clone()]),
            // Its threads' own tabs close with it.
            Dialog::CloseGroup(g, _) => {
                let shown = s.groups.iter().filter(|x| x.id == *g).flat_map(|x| &x.tabs);
                let hidden = self.threads.hidden.iter().filter(|h| h.gid == *g).map(|h| &h.tab);
                shown.chain(hidden).flat_map(|t| &t.panes).map(|p| p.id.clone()).collect()
            }
            _ => HashSet::new(),
        };
        let (tabs, sessions) = (&self.threads.tabs, &self.threads.sessions);
        let left = self.threads.list.iter().filter(|t| tabs.contains_key(&t.id) && t.outlives(&closing, sessions));
        self.threads.closing = left.map(|t| (t.id.clone(), true)).collect();
    }

    /// The workspace that this dialog, confirmed as it is ticked now, closes
    /// though it asks about a tab or a pane.
    pub(super) fn closes_workspace(&self, d: &Dialog) -> Option<Whole> {
        let s = self.snapshot.as_ref()?;
        let mut closing: HashSet<String> = match d {
            Dialog::CloseTab(tab) => tab.panes.iter().map(|p| p.id.clone()).collect(),
            Dialog::ClosePane(p) => HashSet::from([p.clone()]),
            _ => return None,
        };
        let g = s.groups.iter().find(|g| !g.other && g.tabs.iter().flat_map(|t| &t.panes).any(|p| closing.contains(&p.id)))?;
        let ticked: Vec<&Thread> = self.threads.closing.iter().filter(|c| c.1).filter_map(|c| self.thread(&c.0)).collect();
        closing.extend(ticked.iter().map(|t| t.pane.clone()));
        let hidden = self.threads.hidden.iter().filter(|h| h.gid == g.id).map(|h| &h.tab);
        let tabs: Vec<&Tab> = g.tabs.iter().chain(hidden).collect();
        let here = |t: &&&Thread| tabs.iter().flat_map(|tab| &tab.panes).any(|p| p.id == t.pane);
        closes_all(&tabs, &closing).then(|| Whole {
            gid: g.id.clone(),
            name: g.name.clone(),
            linked: g.worktree.as_ref().is_some_and(|w| w.linked),
            tabs: tab_keys(tabs.iter().copied()),
            threads: ticked.iter().filter(here).map(|t| (*t).clone()).collect(),
        })
    }

    /// What that dialog says: `alone` when only the tab or the pane closes.
    pub(super) fn closing_text(&self, d: &Dialog, alone: &str) -> String {
        let Some(w) = self.closes_workspace(d) else { return alone.into() };
        let only = match w.threads.len() {
            0 => "only this".to_string(),
            1 => "only this and its thread".into(),
            n => format!("only this and its {n} threads"),
        };
        let checkout = if w.linked { " Its checkout stays on disk." } else { "" };
        format!("Workspace \"{}\" has {only}, so it closes too. The programs in it end.{checkout}", w.name)
    }

    /// That dialog confirmed: the workspace closes in one step.
    pub(super) fn close_workspace_whole(&mut self, w: Whole, cx: &mut Context<Self>) {
        let elsewhere: Vec<String> = self.take_ticked_threads().into_iter().filter(|id| !w.threads.iter().any(|t| t.id == *id)).collect();
        let parent = self.worktree_parent(&w.gid);
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let r = close_whole(&client, &w).await;
            let _ = this.update(cx, |this, cx| match r {
                Ok(()) => {
                    this.error = None;
                    for t in &w.threads {
                        this.thread_closed(t, Ok(()), cx);
                    }
                    this.end_threads(elsewhere, cx);
                    this.show_parent(parent, cx);
                }
                Err(e) => {
                    this.close_failed(e, cx);
                    this.refresh(cx);
                }
            });
        })
        .detach();
    }

    /// A close that did not happen, by the server's answer or the app's own.
    pub(super) fn close_failed(&mut self, e: ApiError, cx: &mut Context<Self>) {
        if e.status == 200 {
            self.error = Some(e.message);
            cx.notify();
        } else {
            self.api_failed(e, cx);
        }
    }

    /// The threads left ticked, when the dialog is confirmed.
    pub(super) fn take_ticked_threads(&mut self) -> Vec<String> {
        std::mem::take(&mut self.threads.closing).into_iter().filter(|(_, on)| *on).map(|(id, _)| id).collect()
    }

    /// " (its 2 threads too)" for a session that closes with its threads' tabs.
    pub(super) fn threads_in(&self, gid: &str) -> String {
        match self.threads.hidden.iter().filter(|h| h.gid == gid).count() {
            0 => String::new(),
            1 => " (its thread too)".into(),
            n => format!(" (its {n} threads too)"),
        }
    }

    /// The question in that dialog.
    pub(super) fn closing_threads_view(&self, t: &Theme, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let closing = &self.threads.closing;
        if closing.is_empty() {
            return None;
        }
        let rows = closing.iter().enumerate().filter_map(|(i, (id, on))| {
            let quote = crate::chat_view::visible_unsafe(&self.thread(id)?.anchor.quote).replace('↵', " ");
            let on = *on;
            let row = div()
                .id(("end-thread", i))
                .flex()
                .items_center()
                .gap_2()
                .cursor_pointer()
                .child(
                    div()
                        .size(u(16.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(3.))
                        .border_1()
                        .border_color(if on { t.accent } else { t.border_strong })
                        .when(on, |d| d.bg(t.accent).child(icon("check", 12., t.accent_fg))),
                )
                .child(div().flex_1().min_w_0().truncate().child(quote))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(c) = this.threads.closing.get_mut(i) {
                        c.1 = !c.1;
                        cx.notify();
                    }
                }));
            Some(row.into_any_element())
        });
        let rows: Vec<_> = rows.collect();
        Some(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .text_sm()
                .child(if closing.len() == 1 { "End its thread too:" } else { "End its threads too:" })
                .children(rows)
                .when(closing.iter().any(|c| !c.1), |d| d.child(div().text_color(t.muted).child("A thread left running shows as a tab of its own.")))
                .into_any_element(),
        )
    }

    /// Continue: the thread's own session again, in a new tab or where it
    /// already runs.
    fn continue_thread(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(t) = self.thread(id).cloned() else { return };
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let r = client.agent_continue(&t.parent_pane, &t.agent, &t.session).await;
            let _ = this.update(cx, |this, cx| {
                match r {
                    Ok((pane, live)) => {
                        // A session opened again is not started read-only,
                        // nor known to be where it runs already.
                        this.thread_opened(&t.id, pane.clone(), false, cx);
                        if live {
                            this.threads.sessions.insert(pane.clone(), t.session.clone());
                        }
                        if let Some(v) = this.thread_view(&t.id) {
                            v.update(cx, |v, cx| v.set_stage(Stage::Running, cx));
                            let chat = v.read(cx).chat().clone();
                            chat.update(cx, |c, cx| c.attach(pane, cx));
                            // Not from the tab the user went to meanwhile.
                            if this.threads.open.as_ref() == Some(&t.id) && this.current_pane().as_ref() == Some(&t.parent_pane) {
                                this.threads.focus = Some(Focus::Thread);
                            }
                        }
                        this.threads_changed(cx);
                    }
                    Err(e) if e.unauthorized() => cx.emit(WorkspaceEvent::Unauthorized),
                    Err(e) => this.thread_failed(&t.id, &format!("Not continued: {}", e.message), false, cx),
                }
                this.refresh(cx);
            });
        })
        .detach();
    }

    // --- around the panel -------------------------------------------------------------------

    /// The panel makes room for the main Chat where it took its place.
    fn make_room(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.thread_view(id).is_some_and(|v| v.read(cx).alone()) {
            self.leave_thread(cx);
        }
    }

    /// The main Chat of a thread's panel, as its tab's view.
    fn main_chat(&mut self, id: &str, cx: &mut Context<Self>) -> Option<Entity<ChatView>> {
        let parent = self.thread(id)?.parent_pane.clone();
        self.views.insert(parent.clone(), View::Chat);
        self.sync_chat(cx);
        self.chats.values().find(|c| c.read(cx).pane() == parent).cloned()
    }

    /// Copy to main chat: the last reply, quoted in the main message box,
    /// which takes the keys. The user sends it. Never into a box that runs
    /// commands: a quote's first character redirects there.
    fn copy_to_chat(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(reply) = self.thread_view(id).and_then(|v| v.read(cx).chat().read(cx).last_reply()) else {
            self.thread_says(id, "This thread's last reply is not read yet.".into(), cx);
            return;
        };
        let Some(chat) = self.main_chat(id, cx) else {
            self.thread_says(id, "Not copied: this tab shows no Chat now.".into(), cx);
            return;
        };
        if let Some(why) = chat.read(cx).no_quote() {
            self.thread_says(id, why.into(), cx);
            return;
        }
        self.make_room(id, cx);
        chat.update(cx, |c, cx| c.add_quote(&reply, cx));
        self.threads.focus = Some(Focus::Main);
        cx.notify();
    }

    /// Scrolls the main Chat to what the thread is about.
    fn show_in_chat(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(t) = self.thread(id).cloned() else { return };
        let Some(chat) = self.main_chat(id, cx) else { return };
        if chat.read(cx).read_session().is_some_and(|s| s != t.parent_session) {
            self.thread_says(id, "The Chat shows another conversation now.".into(), cx);
            return;
        }
        self.make_room(id, cx);
        chat.update(cx, |c, cx| c.reveal(t.anchor, cx));
        cx.notify();
    }

    /// Open terminal: in the panel, until the user goes back. A server whose
    /// streams follow the selected tab, or resize the pane to the window they
    /// are in, shows the thread's tab instead, until another is picked.
    fn show_thread_terminal(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(pane) = self.thread(id).map(|t| t.pane.clone()).filter(|p| !p.is_empty()) else { return };
        if self.snapshot.as_ref().is_some_and(|s| s.caps.drive_size) {
            if let Some(v) = self.thread_view(id).filter(|_| self.panel_shown(id)) {
                v.update(cx, |v, cx| v.set_in_terminal(true, cx));
                self.sync_threads(cx);
                self.threads.focus = Some(Focus::Thread);
                cx.notify();
            }
            return;
        }
        self.threads.revealed = Some((pane.clone(), Instant::now()));
        self.views.insert(pane.clone(), View::Terminal);
        self.threads_changed(cx);
        if let Some((gid, _)) = self.snapshot.as_ref().and_then(|s| pane_location(s, &pane)) {
            self.show_when_listed(gid, pane);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_working_codex_is_asked_at_a_slow_pace() {
        let now = Instant::now();
        assert!(!asks_due(None, now) && !asks_due(Some(now), now + ASKS_EVERY / 2));
        assert!(asks_due(Some(now), now + ASKS_EVERY));
    }

    #[test]
    fn a_snapshot_read_before_the_selection_keeps_it() {
        let tab = |id: &str, active: bool| serde_json::json!({"id": id, "name": id, "active": active, "panes": [{"id": format!("%{id}"), "active": true}]});
        let mut s: Snapshot = serde_json::from_value(serde_json::json!({"groups": [{"id": "g", "name": "g", "tabs": [tab("1", false), tab("2", true)]}]})).unwrap();
        assert!(keep_selected(&mut s, "g", "%1"));
        assert!(s.groups[0].tabs[0].active && !s.groups[0].tabs[1].active);
        // The server says so itself, or the pane is gone.
        assert!(!keep_selected(&mut s, "g", "%1") && !keep_selected(&mut s, "g", "%9") && !keep_selected(&mut s, "x", "%1"));
    }

    #[test]
    fn a_stop_is_read_until_it_worked() {
        let mut r = Reads::default();
        assert!(r.begin("p", true));
        // One that comes meanwhile waits for its turn.
        assert!(!r.begin("p", true));
        r.done("p", true, true);
        assert!(r.due.contains("p") && r.begin("p", true));
        r.done("p", true, false);
        assert!(r.due.contains("p") && r.begin("p", true));
        r.done("p", true, true);
        assert!(r.due.is_empty() && r.running.is_empty());
        // Only its session was asked for: the snapshots ask again.
        assert!(r.begin("p", false));
        r.done("p", false, false);
        assert!(r.due.is_empty());
    }

    #[test]
    fn threads_start_where_the_server_can_fork_or_start_an_agent() {
        let caps = |v: serde_json::Value| serde_json::from_value::<Caps>(v).unwrap();
        // psmux: neither.
        assert!(!can_start(&caps(serde_json::json!({"files": true})), "claude"));
        assert!(can_start(&caps(serde_json::json!({"tasks": true})), "codex"));
        // Only a new agent, of a kind the server starts.
        let starts = caps(serde_json::json!({"agentStart": true}));
        assert!(can_start(&starts, "claude") && !can_start(&starts, "codex") && !can_start(&starts, ""));
        assert!(!can_start(&caps(serde_json::json!({"tasks": true, "agentStart": true, "role": "view"})), "claude"));
    }

    #[test]
    fn a_refused_fork_asks_and_only_a_stale_list_is_worth_another_try() {
        let e = |code: &str| ApiError { status: 404, code: Some(code.into()), message: String::new() };
        assert_eq!(no_fork(&e("session_not_found")).map(|n| n.1), Some(true));
        assert_eq!(no_fork(&e("unsupported")).map(|n| n.1), Some(false));
        assert!(no_fork(&e("too_many_tabs")).is_none() && no_fork(&ApiError { code: None, ..e("") }).is_none());
    }

    #[test]
    fn a_fork_whose_shell_never_started_says_what_to_do() {
        let e = |code: &str, msg: &str| ApiError { status: 409, code: Some(code.into()), message: msg.into() };
        let slow = fork_error_text(&e("shell_busy", "the tab's shell is busy"));
        assert!(slow.contains("startup files") && slow.contains("Try again"), "{slow}");
        assert_eq!(fork_error_text(&e("too_many_tabs", "too many tabs")), "Not started: too many tabs");
    }

    #[test]
    fn a_blocks_button_finds_only_its_unsent_question() {
        let anchor = Anchor::new("e", 2, "two");
        let t = Thread { parent_session: "s".into(), anchor: anchor.clone(), ..Default::default() };
        assert!(is_draft(&t, "s", &anchor));
        assert!(!is_draft(&t, "other", &anchor) && !is_draft(&t, "s", &Anchor::new("e", 1, "two")) && !is_draft(&t, "s", &Anchor::new("f", 2, "two")));
        // Text selected there is asked about apart.
        assert!(!is_draft(&t, "s", &anchor.clone().selecting("tw")));
        // A pane of its own, or started and ended: its chip opens it.
        assert!(!is_draft(&Thread { pane: "p".into(), ..t.clone() }, "s", &anchor));
        assert!(!is_draft(&Thread { session: "x".into(), first_id: "m".into(), ..t }, "s", &anchor));
    }
}

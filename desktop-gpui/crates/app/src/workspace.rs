//! The signed-in window: sessions (groups) with their tabs and panes in the
//! sidebar, the current session's tabs on top, its terminal, dialogs for
//! renaming and closing, settings, and the paired devices.

mod agent_update;
mod files;
mod folder_pick;
mod git;
mod menu;
mod new_tab;
mod pane_link;
mod settings_view;
mod shell;
mod side_panel;
mod strip_scroll;
mod tab_groups;
mod threads;
mod worktree;

use tab_groups::{GroupAction, GroupAsk};
use worktree::WorktreeAsk;

use crate::actions::*;
use crate::chat_view::{ChatEvent, ChatView, agent_label, chat_offer, ran_commands};
use crate::settings::Settings;
use crate::terminal_view::{PICK_KEY, SCREEN_CHANGED, SESSION_ONLY_KEY, TerminalEvent, TerminalView};
use crate::text_area::{TextArea, TextAreaEvent};
use crate::text_input::{TextInput, TextInputEvent};
use crate::theme::Theme;
use crate::ui::{Kind, button, field};
use gpui::{
    Context, Entity, EventEmitter, FocusHandle, Focusable, SharedString, Subscription, Task, Window, div, prelude::*,
    px,
};
use std::collections::{HashMap, HashSet};
use std::time::Duration;

/// How long a pane or tab to show (show_when_listed) waits to appear in
/// the snapshot: a new tab's first refresh, even from a slow backend.
const PENDING_SHOW_WAIT: Duration = Duration::from_secs(10);

/// What a pending pane or tab to show does at a frame: shown once the
/// snapshot lists it, kept until then, dropped once its wait is over.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum PendingShow {
    Show,
    Wait,
    Drop,
}

/// The user picked a tab, pane or session by hand: a switch still waiting
/// for its tab to be listed is dropped, so it never takes them away later.
/// Only the user's own picks call it, not the app's selects.
pub(crate) fn user_picked<T>(pending: &mut Option<T>) {
    *pending = None;
}

pub(crate) fn pending_show(listed: bool, now: std::time::Instant, deadline: std::time::Instant) -> PendingShow {
    if listed {
        PendingShow::Show
    } else if now < deadline {
        PendingShow::Wait
    } else {
        PendingShow::Drop
    }
}
use termote_client::types::{Device, Group, HostStats, Overview, Snapshot, Tab};
use termote_client::{ApiError, Client, Target};

/// Where a pane is: its session (group) and tab.
/// The panes of s whose agent works, in every group.
fn working_agents(s: &Snapshot) -> usize {
    s.groups.iter().flat_map(|g| &g.tabs).flat_map(|t| &t.panes).filter(|p| p.agent.as_ref().is_some_and(|a| a.status == "working")).count()
}

fn pane_location(s: &Snapshot, pane: &str) -> Option<(String, String)> {
    s.groups.iter().find_map(|g| g.tabs.iter().find(|t| t.panes.iter().any(|p| p.id == pane)).map(|t| (g.id.clone(), t.id.clone())))
}

#[cfg(test)]
mod pending_show_tests {
    use super::{PendingShow, pending_show, user_picked};
    use std::time::{Duration, Instant};

    #[test]
    fn a_pick_by_hand_drops_the_waiting_switch() {
        let now = Instant::now();
        let mut pending = Some(("g".to_string(), "new-tab".to_string(), now + Duration::from_secs(10)));
        // The app's own frames keep it while it is not listed.
        assert_eq!(pending_show(false, now, pending.as_ref().unwrap().2), PendingShow::Wait);
        // The user clicks another tab: gone, so the new tab, listed later,
        // is not switched to.
        user_picked(&mut pending);
        assert!(pending.is_none());
        user_picked(&mut pending);
        assert!(pending.is_none());
    }

    #[test]
    fn a_new_tab_waits_for_the_snapshot_then_shows() {
        let now = Instant::now();
        let deadline = now + Duration::from_secs(10);
        // The frame right after the tab was made: not listed yet, kept.
        assert_eq!(pending_show(false, now, deadline), PendingShow::Wait);
        // The refresh listed it: shown.
        assert_eq!(pending_show(true, now + Duration::from_millis(400), deadline), PendingShow::Show);
        // Listed at the last moment still counts.
        assert_eq!(pending_show(true, deadline + Duration::from_secs(1), deadline), PendingShow::Show);
        // Never listed: dropped once the wait is over.
        assert_eq!(pending_show(false, deadline, deadline), PendingShow::Drop);
    }
}

#[cfg(test)]
mod pane_location_tests {
    use super::pane_location;
    use termote_client::types::Snapshot;

    #[test]
    fn finds_session_and_tab() {
        let s: Snapshot = serde_json::from_str(
            r#"{"groups":[{"id":"g1","name":"a","tabs":[{"id":"t1","panes":[{"id":"%1"}]}]},
                {"id":"g2","name":"b","tabs":[{"id":"t2","panes":[{"id":"%2"}]},{"id":"t3","panes":[{"id":"%3"},{"id":"%4"}]}]}]}"#,
        )
        .unwrap();
        assert_eq!(pane_location(&s, "%4"), Some(("g2".into(), "t3".into())));
        assert_eq!(pane_location(&s, "%1"), Some(("g1".into(), "t1".into())));
        assert_eq!(pane_location(&s, "%9"), None);
    }
}

pub enum WorkspaceEvent {
    SignedOut,
    Unauthorized,
    LinkLost,
    SwitchTarget(Target),
    SettingsChanged(Settings),
}

#[derive(Clone)]
enum Dialog {
    RenameTab(Tab),
    RenamePane(String),
    RenameGroup(String),
    NewGroup,
    NewTab(String),
    CloseTab(Tab),
    ClosePane(String),
    CloseGroup(String, String),
    SendKeys(String),
    Settings,
    /// A tab group's name: a new group for a tab, or a group renamed.
    TabGroupName(GroupAsk),
    /// A worktree's workspace closed; its checkout stays (group, name).
    CloseWorktree(String, String),
    /// A worktree's checkout deleted and its workspace closed.
    RemoveWorktree(WorktreeAsk),
    /// This app signed out of the server (the rail's log-out icon).
    SignOut,
}

/// What the main area shows for a pane (the PWA's views; Files, Changes and
/// Tasks are not drawn here).
#[derive(Clone, Copy, PartialEq)]
enum View {
    Terminal,
    Chat,
}

/// What a context menu item does.
#[derive(Clone)]
enum MenuItem {
    NewTab(String),
    RenameGroup(String),
    CloseGroup(String, String),
    RenameTab(Tab),
    CloseTab(Tab),
    RenamePane(String),
    SplitRight,
    SplitDown,
    Zoom,
    ClosePane(String),
    SendKeys(String),
    TabGroup(GroupAction),
    CloseWorktree(String, String),
    RemoveWorktree(String),
    /// Copy link: a session, a tab, its pane (where the backend picks panes
    /// per device) and the view (pane_link.rs).
    CopyLink(pane_link::LinkTarget),
    /// A row that opens a menu beside it (menu.rs).
    Submenu(Vec<(SharedString, MenuItem)>),
    /// A line between rows.
    Divider,
    /// The tab's own group in Add to tab group: checked, does nothing.
    Current,
}

/// A read of a terminal's screen, kept while it shows the same (see
/// Workspace::screen_cache).
pub(crate) struct ScreenCache {
    pub terminal: gpui::EntityId,
    pub changes: u64,
    pub palette: termote_term::Palette,
    pub read: crate::terminal_view::ScreenRead,
    pub menu: Option<termote_term::Choices>,
}

/// An open context menu: where, its items, the row the keys or the
/// pointer are on, and the submenu open beside one row (menu.rs).
#[derive(Clone)]
struct Menu {
    pos: gpui::Point<gpui::Pixels>,
    items: Vec<(SharedString, MenuItem)>,
    active: Option<usize>,
    sub: Option<usize>,
    sub_active: Option<usize>,
    /// The pointer is over the submenu: it stays open.
    in_sub: bool,
}

pub struct Workspace {
    client: Client,
    settings: Settings,
    targets: Vec<Target>,
    snapshot: Option<Snapshot>,
    current_group: Option<String>,
    terminals: HashMap<String, Entity<TerminalView>>,
    dialog: Option<Dialog>,
    input: Entity<TextInput>,
    input2: Entity<TextInput>,
    /// The new-tab dialog's first message: a box that wraps and grows.
    first_message: Entity<TextArea>,
    devices: Vec<Device>,
    error: Option<String>,
    /// A short note that goes by itself (Copy link's "Link copied"), and
    /// the timer that takes it away.
    notice: Option<SharedString>,
    notice_task: Option<Task<()>>,
    focus: FocusHandle,
    refresh_task: Option<Task<()>>,
    refreshing: bool,
    refresh_again: bool,
    /// Every agent pane's summary and the kept plan limits (overview).
    overview: Option<Overview>,
    host: Option<HostStats>,
    /// Checkouts whose worktrees are folded away.
    collapsed: HashSet<String>,
    agents_open: bool,
    menu: Option<Menu>,
    /// The open menu takes the keys (menu.rs); the focus it took is given
    /// back when it closes. The timer closes a submenu the pointer left.
    menu_focus: FocusHandle,
    menu_prev_focus: Option<FocusHandle>,
    menu_sub_task: Option<Task<()>>,
    /// Each session's selected tab and pane, kept here when the server
    /// leaves selection to the client (caps.clientSideSelect: Herdr).
    local_sel: HashMap<String, (String, Option<String>)>,
    /// The view each pane was left on; a pane not in it opens on Chat when
    /// Chat is offered (the PWA's newTabView default).
    views: HashMap<String, View>,
    /// The current session's Chat, while it is shown (it polls).
    chats: HashMap<String, Entity<ChatView>>,
    /// What was typed in each pane's Chat and not sent, while another pane
    /// or no Chat shows (chat_view/drafts.rs).
    drafts: crate::chat_view::Drafts,
    /// Dragging the sidebar's edge.
    resizing: bool,
    /// Dragging the Files or Git panel's edge (panel_resize).
    panel_drag: Option<crate::panel_resize::PanelDrag>,
    /// The terminals' grids are frozen while a divider is dragged.
    terms_frozen: bool,
    /// The Settings dialog's page, its open dropdown, the device asked to
    /// be revoked, and the fonts installed here (read when it opens).
    settings_page: settings_view::Page,
    settings_menu: Option<&'static str>,
    revoking: Option<String>,
    font_names: Vec<String>,
    /// "Other…" picked for the terminal font [0] or the interface font [1]:
    /// its name field shows.
    font_other: [bool; 2],
    /// Settings → Appearance's custom theme editor: the part opened, its hex
    /// field, and why the colour typed there was refused.
    theme_part: Option<&'static str>,
    theme_hex: Entity<TextInput>,
    theme_error: Option<String>,
    /// What else a colour changed (another part's colour, so text reads).
    theme_note: Option<String>,
    /// Settings → Shortcuts: the shortcut whose new key is being pressed
    /// (the keys go to it, not to the app, until one is taken or Esc), and
    /// the note under a shortcut: why a key was refused (true), or what a
    /// key taken costs.
    shortcut_recording: Option<&'static str>,
    shortcut_note: Option<(&'static str, String, bool)>,
    /// The tab last shown in each tab group of a session (session id,
    /// group), which picking the group in the row layout opens again.
    row_last_shown: HashMap<(String, Option<String>), String>,
    /// Each session's tab order as the header shows it (tab_groups::
    /// keep_order): sorted when the session is first read, then kept, a
    /// new tab or group added at its end; with whether tabs were grouped
    /// when it was sorted. Not saved: the next start sorts again.
    tab_order: HashMap<String, (bool, Vec<(String, Option<String>)>)>,
    /// A tab to show at the next frame (which has the window selecting needs).
    pending_select: Option<(String, String)>,
    /// A pane (or tab) to show once the snapshot holds it: a job's, from
    /// the Chat's orchestrator list, or a tab just made. Its session, the
    /// pane or tab id, and when to give up (PENDING_SHOW_WAIT).
    pending_pane: Option<(String, String, std::time::Instant)>,
    /// A Chat pane shown as its terminal while its agent asks something
    /// the Chat has no card for and its screen holds no menu to read;
    /// `stay_chat` holds the panes the user kept on Chat anyway (until the
    /// question is over).
    asking_in_terminal: Option<String>,
    /// Redraws the workspace as the terminal changes while its agent asks
    /// (the menu on its screen goes to the Chat), and the terminal watched.
    asking_sub: Option<Subscription>,
    asking_watch: Option<gpui::EntityId>,
    /// The tab line's sideways scroll, and the row of tab groups' above it.
    tab_strip: strip_scroll::StripScroll,
    group_strip: strip_scroll::StripScroll,
    /// The last read of the screen the Chat reads, and its menu: read again
    /// only when the terminal (by its changes), the palette or the pane is
    /// another.
    screen_cache: Option<ScreenCache>,
    stay_chat: HashSet<String>,
    /// The pane whose agent asks only in the terminal, and since when; and
    /// the one-shot timer that renders again when the wait is over
    /// (terminal_takeover), dropped (cancelled) once the wait ends.
    asking_since: Option<(String, std::time::Instant)>,
    asking_wake: Option<(std::time::Instant, gpui::Task<()>)>,
    /// The new-tab dialog's pick: claude, codex, opencode or terminal.
    new_tab_kind: String,
    /// The new-tab dialog's name row: its group (optional) and the tab's
    /// name, joined as "group/name" (new_tab.rs compose_tab_name).
    new_tab_group: Entity<TextInput>,
    new_tab_name: Entity<TextInput>,
    /// The group suggestion highlighted, and whether the list was closed
    /// (a pick, Esc) until the group is typed again.
    group_pick: usize,
    group_pick_off: bool,
    /// The field of the name row to focus at the next render (the events
    /// that ask for it come without a window).
    name_focus: Option<new_tab::NameField>,
    /// Why OK did nothing (an empty name, a "/" in it).
    new_tab_hint: Option<&'static str>,
    /// The new tab's start folder and its picker (folder_pick.rs).
    start_folder: folder_pick::StartFolder,
    /// Panes whose agent this app is starting, with its kind.
    starting: HashMap<String, String>,
    /// Panes whose agent updates itself, to start it again after
    /// (workspace/agent_update.rs).
    updating: HashMap<String, agent_update::Updating>,
    /// The Git panel, while it shows (it polls git status): docked beside
    /// the rail, following the current pane.
    git_panel: Option<Entity<crate::git_panel::GitPanel>>,
    /// The Files panel (workspace/files.rs): docked beside the rail, one
    /// Files per pane.
    files: files::FilesPanel,
    /// The Chat's threads and their panel (workspace/threads.rs).
    threads: threads::ThreadsPanel,
    /// Keeps the computer awake while the server's agents work (awake.rs).
    awake: crate::awake::Awake,
    _subs: Vec<Subscription>,
    _tasks: Vec<Task<()>>,
}

impl EventEmitter<WorkspaceEvent> for Workspace {}

impl Focusable for Workspace {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Workspace {
    pub fn new(client: Client, settings: Settings, targets: Vec<Target>, cx: &mut Context<Self>) -> Workspace {
        let input = cx.new(|cx| TextInput::new(cx, "", false));
        let input2 = cx.new(|cx| TextInput::new(cx, "", false));
        let theme_hex = cx.new(|cx| TextInput::new(cx, "#rrggbb", false));
        let new_tab_group = cx.new(|cx| TextInput::new(cx, "Group (optional)", false).with_tab_events());
        let new_tab_name = cx.new(|cx| TextInput::new(cx, "Tab name", false).with_tab_events());
        let first_message = cx.new(|cx| {
            let mut a = TextArea::new(cx, "");
            // Enter starts the tab, Shift+Enter adds a line; text only (the
            // start takes no images).
            a.set_enter_sends(true);
            a
        });
        let subs = vec![
            cx.subscribe(&first_message, |this, _, ev: &TextAreaEvent, cx| match ev {
                TextAreaEvent::Submit => this.confirm_dialog(cx),
                TextAreaEvent::Cancel => this.close_dialog(cx),
                TextAreaEvent::Changed => cx.notify(),
                _ => {}
            }),
            cx.subscribe(&input, |this, _, ev: &TextInputEvent, cx| match ev {
                TextInputEvent::Submit => this.confirm_dialog(cx),
                TextInputEvent::Cancel => this.close_dialog(cx),
                TextInputEvent::Changed | TextInputEvent::Tab(_) | TextInputEvent::BackspaceEmpty => {}
            }),
            cx.subscribe(&input2, |this, _, ev: &TextInputEvent, cx| match ev {
                TextInputEvent::Submit => this.confirm_dialog(cx),
                TextInputEvent::Cancel => this.close_dialog(cx),
                TextInputEvent::Changed | TextInputEvent::Tab(_) | TextInputEvent::BackspaceEmpty => {}
            }),
            cx.subscribe(&theme_hex, |this, _, ev: &TextInputEvent, cx| this.on_theme_hex(ev, cx)),
            cx.subscribe(&new_tab_group, |this, _, ev: &TextInputEvent, cx| this.on_group_field(ev, cx)),
            cx.subscribe(&new_tab_name, |this, _, ev: &TextInputEvent, cx| this.on_name_field(ev, cx)),
        ];
        let mut ws = Workspace {
            client,
            settings,
            targets,
            snapshot: None,
            current_group: None,
            terminals: HashMap::new(),
            dialog: None,
            input,
            input2,
            first_message,
            devices: Vec::new(),
            error: None,
            notice: None,
            notice_task: None,
            focus: cx.focus_handle(),
            refresh_task: None,
            refreshing: false,
            refresh_again: false,
            overview: None,
            host: None,
            collapsed: HashSet::new(),
            agents_open: true,
            menu: None,
            menu_focus: cx.focus_handle(),
            menu_prev_focus: None,
            menu_sub_task: None,
            resizing: false,
            panel_drag: None,
            terms_frozen: false,
            local_sel: HashMap::new(),
            pending_select: None,
            pending_pane: None,
            asking_in_terminal: None,
            asking_sub: None,
            asking_watch: None,
            tab_strip: Default::default(),
            group_strip: Default::default(),
            screen_cache: None,
            stay_chat: HashSet::new(),
            asking_since: None,
            asking_wake: None,
            new_tab_kind: "terminal".into(),
            new_tab_group,
            new_tab_name,
            group_pick: 0,
            group_pick_off: false,
            name_focus: None,
            new_tab_hint: None,
            start_folder: Default::default(),
            starting: HashMap::new(),
            updating: HashMap::new(),
            git_panel: None,
            files: Default::default(),
            threads: Default::default(),
            views: HashMap::new(),
            chats: HashMap::new(),
            drafts: Default::default(),
            settings_page: settings_view::Page::Appearance,
            settings_menu: None,
            revoking: None,
            font_names: Vec::new(),
            font_other: [false; 2],
            theme_part: None,
            theme_hex,
            theme_error: None,
            theme_note: None,
            shortcut_recording: None,
            shortcut_note: None,
            row_last_shown: HashMap::new(),
            tab_order: HashMap::new(),
            awake: crate::awake::Awake::new(),
            _subs: subs,
            _tasks: Vec::new(),
        };
        // Before any binding: a shortcut being recorded in Settings takes
        // the key (shortcuts.rs), so Ctrl+Shift+T is recorded, not run.
        let me = cx.weak_entity();
        let intercept = cx.intercept_keystrokes(move |ev, window, cx| {
            let taken = me.update(cx, |this, cx| this.record_shortcut(&ev.keystroke, window, cx)).unwrap_or(false);
            if taken {
                cx.stop_propagation();
            }
        });
        ws._subs.push(intercept);
        ws.load_threads(cx);
        ws.refresh(cx);
        ws.follow_events(cx);
        ws.poll(cx);
        ws.poll_extras(cx);
        ws
    }

    // --- data ------------------------------------------------------------------

    /// Reads the snapshot now (one at a time; a request meanwhile runs once
    /// more after it).
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.refreshing {
            self.refresh_again = true;
            return;
        }
        self.refreshing = true;
        let client = self.client.clone();
        self.refresh_task = Some(cx.spawn(async move |this, cx| {
            let r = client.snapshot().await;
            let _ = this.update(cx, |this, cx| {
                this.refreshing = false;
                match r {
                    Ok(s) => this.apply(s, cx),
                    Err(e) => {
                        // The last count no longer tells.
                        this.awake_check(None, cx);
                        this.api_failed(e, cx)
                    }
                }
                if std::mem::take(&mut this.refresh_again) {
                    this.refresh(cx);
                }
            });
        }));
    }

    fn api_failed(&mut self, e: ApiError, cx: &mut Context<Self>) {
        if e.unauthorized() {
            cx.emit(WorkspaceEvent::Unauthorized);
        } else if e.unreachable() && self.client.link().is_closed() {
            cx.emit(WorkspaceEvent::LinkLost);
        } else {
            self.error = Some(e.to_string());
            cx.notify();
        }
    }

    /// Runs an action against the server, then reads the snapshot again.
    fn act<F>(&mut self, cx: &mut Context<Self>, f: impl FnOnce(Client) -> F + 'static)
    where
        F: std::future::Future<Output = Result<(), ApiError>> + 'static,
    {
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let r = f(client).await;
            let _ = this.update(cx, |this, cx| {
                match r {
                    Ok(()) => this.error = None,
                    Err(e) => this.api_failed(e, cx),
                }
                this.refresh(cx);
            });
        })
        .detach();
    }

    /// act for what closes a thread's parent: the threads left ticked end
    /// once it is closed.
    fn close_with_threads<F>(&mut self, cx: &mut Context<Self>, f: impl FnOnce(Client) -> F + 'static)
    where
        F: std::future::Future<Output = Result<(), ApiError>> + 'static,
    {
        let threads = self.take_ticked_threads();
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let r = f(client).await;
            let _ = this.update(cx, |this, cx| {
                match r {
                    Ok(()) => {
                        this.error = None;
                        this.end_threads(threads, cx);
                    }
                    Err(e) => this.close_failed(e, cx),
                }
                this.refresh(cx);
            });
        })
        .detach();
    }

    fn apply(&mut self, mut s: Snapshot, cx: &mut Context<Self>) {
        if s.caps.client_side_select {
            Self::overlay_selection(&mut s, &self.local_sel);
        } else {
            self.settle_selection(&mut s);
        }
        // Every agent counts for keeping the computer awake, the threads'
        // hidden below included.
        self.awake_check(Some(working_agents(&s)), cx);
        // Before anything else reads the tabs: the threads' are not shown.
        self.hide_threads(&mut s, cx);
        // The tab on screen is gone (closed elsewhere, or its program
        // ended): the one beside it, from the order it was shown in.
        if self.pending_select.is_none() {
            if let (Some(gid), Some(shown)) = (self.current_group.clone(), self.current_tab().map(|t| t.id.clone())) {
                let gone = s.groups.iter().find(|g| g.id == gid).is_some_and(|g| !g.tabs.iter().any(|t| t.id == shown));
                if gone {
                    self.pending_select = self.shown_tab_successor(&shown);
                }
            }
        }
        let groups: Vec<&Group> = s.groups.iter().collect();
        // Keep the current session, else the first.
        if !self.current_group.as_ref().is_some_and(|id| groups.iter().any(|g| &g.id == id)) {
            self.current_group = groups.first().map(|g| g.id.clone());
        }
        // Drop the terminals of sessions that are gone.
        self.terminals.retain(|id, _| groups.iter().any(|g| &g.id == id));
        let changed = self.snapshot.as_ref() != Some(&s);
        self.snapshot = Some(s);
        self.keep_tab_order();
        self.ensure_terminal(cx);
        self.sync_terminals(cx);
        self.sync_chat(cx);
        if changed {
            // The drafts of panes that are gone go with them; a thread's tab
            // hidden from the tabs is not gone.
            self.drafts.retain(&self.live_panes());
            cx.notify();
        }
    }

    /// Decides whether to keep the computer awake with the working agents
    /// of the last snapshot (None: it could not be read), and asks the server
    /// for pending work when the watcher wants it (awake.rs).
    pub(super) fn awake_check(&mut self, working: Option<usize>, cx: &mut Context<Self>) {
        let s = &self.settings;
        let on_battery = s.keep_awake && crate::awake::on_battery();
        let i = crate::awake::Inputs { enabled: s.keep_awake, on_battery_too: s.keep_awake_on_battery, on_battery, working };
        if self.awake.check(i, std::time::SystemTime::now(), std::time::Instant::now()) {
            self.ask_pending_work(cx);
        }
    }

    /// The keep-awake settings changed: decide again with the last count.
    pub(super) fn awake_settings_changed(&mut self, cx: &mut Context<Self>) {
        let s = &self.settings;
        let on_battery = s.keep_awake && crate::awake::on_battery();
        if self.awake.recheck(s.keep_awake, s.keep_awake_on_battery, on_battery, std::time::SystemTime::now(), std::time::Instant::now()) {
            self.ask_pending_work(cx);
        }
    }

    /// Asks the server whether work is about to go on by itself, within
    /// awake::ASK_TIMEOUT. A 4xx (an older server's 404) is no pending work;
    /// unreachable, a 5xx or too slow is no answer.
    fn ask_pending_work(&mut self, cx: &mut Context<Self>) {
        let client = self.client.clone();
        let timeout = cx.background_executor().timer(crate::awake::ASK_TIMEOUT);
        cx.spawn(async move |this, cx| {
            let ask = std::pin::pin!(client.pending_work());
            let answer = match futures::future::select(ask, timeout).await {
                futures::future::Either::Left((Ok(p), _)) => Some(p),
                futures::future::Either::Left((Err(e), _)) if (400..500).contains(&e.status) => Some(Default::default()),
                _ => None,
            };
            let _ = this.update(cx, |this, cx| {
                if this.awake.answered(answer, std::time::SystemTime::now(), std::time::Instant::now()) {
                    this.ask_pending_work(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Every pane listed, hidden threads' included.
    fn live_panes(&self) -> HashSet<String> {
        let shown = self.snapshot.iter().flat_map(|s| &s.groups).flat_map(|g| &g.tabs);
        let hidden = self.hidden_threads().map(|(_, _, t)| t);
        shown.chain(hidden).flat_map(|t| &t.panes).map(|p| p.id.clone()).collect()
    }

    /// Marks the selection kept here as the active tab and pane.
    fn overlay_selection(s: &mut Snapshot, sel: &HashMap<String, (String, Option<String>)>) {
        for g in s.groups.iter_mut() {
            let Some((tab, pane)) = sel.get(&g.id) else { continue };
            if !g.tabs.iter().any(|t| &t.id == tab) {
                continue;
            }
            for t in g.tabs.iter_mut() {
                t.active = &t.id == tab;
                if t.active {
                    if let Some(p) = pane.as_ref().filter(|p| t.panes.iter().any(|x| &x.id == *p)) {
                        for x in t.panes.iter_mut() {
                            x.active = &x.id == p;
                        }
                    }
                }
            }
        }
    }

    /// Points each session's terminal at the pane it should show.
    fn sync_terminals(&mut self, cx: &mut Context<Self>) {
        let Some(s) = self.snapshot.as_ref() else { return };
        let wanted: Vec<(String, String)> = s
            .groups
            .iter()
            .filter_map(|g| {
                let tab = g.tabs.iter().find(|t| t.active).or(g.tabs.first())?;
                Some((g.id.clone(), tab.active_pane()?.id.clone()))
            })
            .collect();
        for (gid, pane) in wanted {
            if let Some(t) = self.terminals.get(&gid) {
                if t.read(cx).pane_id() != pane {
                    t.update(cx, |t, cx| t.set_pane(pane, cx));
                }
            }
        }
    }

    fn follow_events(&mut self, cx: &mut Context<Self>) {
        let client = self.client.clone();
        let (tx, rx) = async_channel::bounded::<()>(1);
        let reader = cx.background_executor().spawn(async move {
            // The server's events (desktop socket only); the poll covers an
            // older server that has none.
            let _ = client
                .follow_events(|_| {
                    let _ = tx.try_send(());
                    true
                })
                .await;
        });
        self._tasks.push(reader);
        self._tasks.push(cx.spawn(async move |this, cx| {
            while rx.recv().await.is_ok() {
                // Several events in a row make one read.
                cx.background_executor().timer(Duration::from_millis(150)).await;
                while rx.try_recv().is_ok() {}
                if this.update(cx, |this, cx| this.refresh(cx)).is_err() {
                    break;
                }
            }
        }));
    }

    fn poll(&mut self, cx: &mut Context<Self>) {
        self._tasks.push(cx.spawn(async move |this, cx| {
            loop {
                let secs = match this.update(cx, |this, _| this.settings.poll_seconds) {
                    Ok(s) => s,
                    Err(_) => break,
                };
                cx.background_executor().timer(Duration::from_secs(secs)).await;
                if this.update(cx, |this, cx| this.refresh(cx)).is_err() {
                    break;
                }
            }
        }));
    }

    /// Reads the overview (agents' usage, plan limits) and the host's load
    /// every 5 s, as the PWA's header and sidebar do.
    fn poll_extras(&mut self, cx: &mut Context<Self>) {
        let client = self.client.clone();
        self._tasks.push(cx.spawn(async move |this, cx| {
            loop {
                let (o, h) = futures::join!(client.overview(None), client.host_stats());
                let alive = this.update(cx, |this, cx| {
                    // A failed read keeps the last one, as the chips do.
                    if let Ok(o) = o {
                        this.overview = Some(o);
                        // Each Chat's model chip follows its agent's model.
                        for c in this.chats.values() {
                            let model = this.pane_model(c.read(cx).pane());
                            c.update(cx, |c, cx| c.set_model(model, cx));
                        }
                    }
                    if let Ok(h) = h {
                        this.host = Some(h);
                    }
                    cx.notify();
                });
                if alive.is_err() {
                    break;
                }
                cx.background_executor().timer(Duration::from_secs(5)).await;
            }
        }));
    }

    /// Turns the working badges, 8 steps a second, while an agent works.
    /// Whether the Chat view is offered for a pane: an agent the Chat reads
    /// (or one starting or updating there), or a shell the Chat runs
    /// commands in (chat_view::chat_offer).
    fn chat_offered(&self, pane: &str) -> bool {
        self.chat_offer(pane).is_ok()
    }

    /// chat_offered, with why not (the rail's tooltip).
    pub(super) fn chat_offer(&self, pane: &str) -> Result<(), &'static str> {
        let Some(s) = self.snapshot.as_ref() else { return Err("Not connected") };
        if s.caps.agent_chat && (self.starting.contains_key(pane) || self.is_updating(pane)) {
            return Ok(());
        }
        let p = s.groups.iter().flat_map(|g| &g.tabs).flat_map(|t| &t.panes).find(|p| p.id == pane);
        let agent = p.and_then(|p| p.agent.as_ref()).map(|a| a.name.as_str());
        let process = p.and_then(|p| p.process.as_ref()).map_or("", |p| p.name.as_str());
        chat_offer(s.caps.agent_chat, s.caps.pane_text, s.caps.can_write(), agent, process, ran_commands(pane))
    }

    fn current_view(&self) -> View {
        let Some(pane) = self.current_pane() else { return View::Terminal };
        self.view_of(&pane)
    }

    /// The view a pane shows in.
    fn view_of(&self, pane: &str) -> View {
        let offered = self.chat_offered(pane);
        match self.views.get(pane) {
            Some(View::Chat) if offered => View::Chat,
            Some(_) => View::Terminal,
            None if offered && self.settings.new_tab_view == "chat" => View::Chat,
            None => View::Terminal,
        }
    }

    fn set_view(&mut self, view: View, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pane) = self.current_pane() else { return };
        if view == View::Chat {
            if let Some(id) = self.panel_thread(&pane) {
                self.back_to_panel(&id, &pane, window, cx);
                return;
            }
        }
        self.views.insert(pane, view);
        self.sync_chat(cx);
        match view {
            View::Chat => {
                if let Some(c) = self.current_group.as_ref().and_then(|g| self.chats.get(g)) {
                    window.focus(&c.focus_handle(cx), cx);
                }
            }
            View::Terminal => self.focus_terminal(window, cx),
        }
        cx.notify();
    }

    /// Keeps a Chat for the current session while its pane shows Chat, on
    /// that pane; any other Chat goes (and stops polling).
    fn sync_chat(&mut self, cx: &mut Context<Self>) {
        let gid = self.current_group.clone();
        let want = match (&gid, self.current_pane()) {
            (Some(g), Some(p)) if self.current_view() == View::Chat => Some((g.clone(), p)),
            _ => None,
        };
        // A Chat that goes keeps what was typed in its pane's box.
        for (_, c) in self.chats.iter().filter(|(g, _)| !want.as_ref().is_some_and(|(w, _)| w == *g)) {
            c.update(cx, |c, cx| c.stash_draft(cx));
        }
        self.chats.retain(|g, _| want.as_ref().is_some_and(|(w, _)| w == g));
        if let Some((gid, pane)) = want {
            self.show_chat(gid, pane, cx);
        }
        self.sync_threads(cx);
    }

    /// The session's Chat, on this pane.
    fn show_chat(&mut self, gid: String, pane: String, cx: &mut Context<Self>) {
        let mono = SharedString::from(self.settings.font_family.clone());
        if let Some(c) = self.chats.get(&gid).cloned() {
            if c.read(cx).pane() != pane {
                c.update(cx, |c, cx| c.set_pane(pane, cx));
            }
            self.push_chat_options(&c, cx);
            return;
        }
        let client = self.client.clone();
        let drafts = self.drafts.clone();
        let chat = cx.new(|cx| ChatView::new(client, pane, mono, drafts, cx));
        self.push_chat_options(&chat, cx);
        self._subs.push(cx.subscribe(&chat, |this, chat, ev: &ChatEvent, cx| match ev {
            ChatEvent::Unauthorized => cx.emit(WorkspaceEvent::Unauthorized),
            ChatEvent::ShowTerminal => {
                let pane = chat.read(cx).pane().to_string();
                this.views.insert(pane, View::Terminal);
                this.sync_chat(cx);
                cx.notify();
            }
            // The menu on the pane's terminal screen, answered from the
            // Chat: the keys that pick it go to that pane's terminal.
            ChatEvent::ScreenChoose(i) => {
                let i = *i;
                this.press_screen(&chat, Some(i), cx, |t, menu, cx| t.choose(i, menu, PICK_KEY, cx));
            }
            // Claude Code's model picker: the row with "s", this session only.
            ChatEvent::ScreenChooseSessionOnly(i) => {
                let i = *i;
                this.press_screen(&chat, None, cx, |t, menu, cx| t.choose(i, menu, SESSION_ONLY_KEY, cx));
            }
            // The slash card's key buttons and rows: to this pane's terminal only.
            ChatEvent::ScreenKey { key, check } => {
                let key = *key;
                // Still the card's, as the Chat shows it now (no card of the
                // server's came, no answer went meanwhile), and the screen
                // still shows what it showed.
                let shown = chat.read(cx).slash_shown();
                let sent = shown && this.screen_terminal(&chat, cx).is_some_and(|term| term.update(cx, |term, cx| term.press_screen_key(key, check, cx)));
                chat.update(cx, |c, cx| c.slash_pressed(if sent { Ok(()) } else { Err(SCREEN_CHANGED.into()) }, cx));
            }
            // The model picker card's effort keys: to this pane's terminal,
            // while the Chat and the screen still show that picker.
            ChatEvent::PickerKey { key, check } => {
                let key = *key;
                let shown = chat.read(cx).effort_shown();
                let sent = shown && this.screen_terminal(&chat, cx).is_some_and(|term| term.update(cx, |term, cx| term.press_screen_key(key, check, cx)));
                chat.update(cx, |c, cx| c.effort_pressed(if sent { Ok(()) } else { Err(SCREEN_CHANGED.into()) }, cx));
            }
            ChatEvent::ScreenRow(target) => {
                let Some(term) = this.screen_terminal(&chat, cx) else {
                    chat.update(cx, |c, cx| c.slash_pressed(Err(SCREEN_CHANGED.into()), cx));
                    return;
                };
                let task = term.update(cx, |term, cx| term.step_to_row(target.clone(), cx));
                let chat = chat.clone();
                cx.spawn(async move |_, cx| {
                    let r = task.await;
                    let _ = chat.update(cx, |c, cx| c.slash_pressed(r.map_err(Into::into), cx));
                })
                .detach();
            }
            ChatEvent::ScreenCancel => {
                this.press_screen(&chat, None, cx, |t, menu, cx| gpui::Task::ready(if t.cancel_menu(menu, cx) { Ok(()) } else { Err(SCREEN_CHANGED) }));
            }
            ChatEvent::NewThread { agent, session, anchor, answer } => {
                let pane = chat.read(cx).pane().to_string();
                this.new_thread(pane, agent.clone(), session.clone(), anchor.clone(), answer.clone(), cx);
            }
            ChatEvent::OpenThread(id) => this.open_thread(id, cx),
            ChatEvent::EndThread(id) => this.end_thread(id, cx),
            ChatEvent::ThreadRead => this.chat_read(&chat, cx),
            // Only a thread's Chat says these.
            ChatEvent::ThreadStarted { .. } | ChatEvent::FirstFailed(_) | ChatEvent::ThreadMayEdit | ChatEvent::CloseThread => {}
            // Selecting needs the window: done at the next frame.
            ChatEvent::OpenPane { pane } => {
                if let Some((gid, _)) = this.snapshot.as_ref().and_then(|s| pane_location(s, pane)) {
                    this.show_when_listed(gid, pane.clone());
                    cx.notify();
                }
            }
        }));
        self.chats.insert(gid, chat.clone());
        // Now that it is a Chat of this group: its terminal too.
        self.push_chat_options(&chat, cx);
    }

    /// The terminal of a Chat's pane (its session's, on the same pane): the
    /// screen its menu was read from.
    fn screen_terminal(&self, chat: &Entity<ChatView>, cx: &gpui::App) -> Option<Entity<TerminalView>> {
        let pane = chat.read(cx).pane();
        self.chats
            .iter()
            .find(|(_, c)| c.entity_id() == chat.entity_id())
            .and_then(|(g, _)| self.terminals.get(g))
            .filter(|t| t.read(cx).pane_id() == pane)
            .cloned()
    }

    /// Keys for the menu a Chat's card shows, to that pane's terminal, which
    /// sends none once its screen shows another. The card hears how it went;
    /// `option` is the one picked with Enter.
    fn press_screen(
        &self,
        chat: &Entity<ChatView>,
        option: Option<usize>,
        cx: &mut Context<Self>,
        press: impl FnOnce(&mut TerminalView, &termote_term::Choices, &mut Context<TerminalView>) -> gpui::Task<Result<(), &'static str>>,
    ) {
        let (term, menu) = (self.screen_terminal(chat, cx), chat.read(cx).screen_menu().cloned());
        let Some((term, menu)) = term.zip(menu) else {
            chat.update(cx, |c, cx| c.screen_pressed(Err(SCREEN_CHANGED.into()), cx));
            return;
        };
        let task = term.update(cx, |t, cx| press(t, &menu, cx));
        let (chat, pane) = (chat.clone(), chat.read(cx).pane().to_string());
        cx.spawn(async move |this, cx| {
            let r = task.await;
            let _ = this.update(cx, |this, cx| {
                // The Chat may show another pane by now, with its own menu.
                if chat.read(cx).pane() != pane {
                    return;
                }
                if let Some(i) = option.filter(|_| r.is_ok()) {
                    // Codex's "Update now": followed, to start it again after.
                    this.note_screen_choice(&chat, &menu, i, cx);
                }
                chat.update(cx, |c, cx| c.screen_pressed(r.map_err(Into::into), cx));
            });
        })
        .detach();
    }

    /// The terminal's font size: the setting at the window's zoom.
    fn term_font_size(&self) -> f32 {
        self.settings.font_size * self.settings.ui_scale as f32 / 100.0
    }

    fn run_menu(&mut self, item: MenuItem, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(item, MenuItem::Submenu(_) | MenuItem::Divider | MenuItem::Current) {
            return;
        }
        self.menu = None;
        self.menu_sub_task = None;
        match item {
            MenuItem::NewTab(g) => self.open_dialog(Dialog::NewTab(g), window, cx),
            MenuItem::RenameGroup(g) => self.open_dialog(Dialog::RenameGroup(g), window, cx),
            MenuItem::CloseGroup(g, n) => self.open_dialog(Dialog::CloseGroup(g, n), window, cx),
            MenuItem::RenameTab(t) => self.open_dialog(Dialog::RenameTab(t), window, cx),
            MenuItem::CloseTab(t) => self.open_dialog(Dialog::CloseTab(t), window, cx),
            MenuItem::RenamePane(p) => self.open_dialog(Dialog::RenamePane(p), window, cx),
            MenuItem::SplitRight => self.on_split_right(&SplitRight, window, cx),
            MenuItem::SplitDown => self.on_split_down(&SplitDown, window, cx),
            MenuItem::Zoom => self.on_zoom(&ToggleZoom, window, cx),
            MenuItem::ClosePane(p) => self.open_dialog(Dialog::ClosePane(p), window, cx),
            MenuItem::SendKeys(p) => self.open_dialog(Dialog::SendKeys(p), window, cx),
            MenuItem::TabGroup(a) => self.run_group_action(a, window, cx),
            MenuItem::CloseWorktree(g, n) => self.open_dialog(Dialog::CloseWorktree(g, n), window, cx),
            MenuItem::RemoveWorktree(g) => self.ask_remove_worktree(g, window, cx),
            MenuItem::CopyLink(l) => self.copy_link(l, cx),
            MenuItem::Submenu(_) | MenuItem::Divider | MenuItem::Current => {}
        }
        cx.notify();
    }

    // --- selection ---------------------------------------------------------------

    fn group(&self, id: &str) -> Option<&Group> {
        self.snapshot.as_ref()?.groups.iter().find(|g| g.id == id)
    }

    fn current(&self) -> Option<&Group> {
        self.group(self.current_group.as_deref()?)
    }

    fn current_tab(&self) -> Option<&Tab> {
        let g = self.current()?;
        g.tabs.iter().find(|t| t.active).or(g.tabs.first())
    }

    fn current_pane(&self) -> Option<String> {
        self.current_tab()?.active_pane().map(|p| p.id.clone())
    }

    fn can_write(&self) -> bool {
        self.snapshot.as_ref().is_some_and(|s| s.caps.can_write())
    }

    /// Makes the current session's terminal, once it has a pane.
    fn ensure_terminal(&mut self, cx: &mut Context<Self>) {
        let Some(gid) = self.current_group.clone() else { return };
        if self.terminals.contains_key(&gid) {
            return;
        }
        let Some(pane) = self.current_pane() else { return };
        let client = self.client.clone();
        let (family, size) = (SharedString::from(self.settings.font_family.clone()), self.term_font_size());
        let term = cx.new(|cx| TerminalView::new(client, pane, family, size, cx));
        let sub = cx.subscribe(&term, |_, _, ev: &TerminalEvent, cx| {
            if let TerminalEvent::Ended(msg) = ev
                && msg.starts_with("Signed out")
            {
                cx.emit(WorkspaceEvent::Unauthorized);
            }
        });
        self._subs.push(sub);
        self.terminals.insert(gid, term);
        cx.notify();
    }

    /// Shows `id` (a pane or a tab of session `gid`, or `gid` itself: the
    /// session, in the tab it has selected) at the first frame
    /// whose snapshot lists it: a tab just made is in the server's list
    /// before it is in this one (the refresh after it is on its way).
    pub(super) fn show_when_listed(&mut self, gid: String, id: String) {
        self.pending_pane = Some((gid, id, std::time::Instant::now() + PENDING_SHOW_WAIT));
    }

    fn focus_terminal(&self, window: &mut Window, cx: &mut Context<Self>) {
        // Not under an open dialog: its keys stay with it (the dialog's
        // own close sets `dialog` to None first, then calls this).
        if self.dialog.is_some() {
            return;
        }
        if let Some(t) = self.current_group.as_ref().and_then(|g| self.terminals.get(g)) {
            window.focus(&t.focus_handle(cx), cx);
        }
    }

    fn select_group(&mut self, gid: String, window: &mut Window, cx: &mut Context<Self>) {
        self.current_group = Some(gid);
        self.ensure_terminal(cx);
        self.sync_chat(cx);
        self.focus_terminal(window, cx);
        cx.notify();
    }

    /// Selects a tab, or a pane (its tab, then the pane): here when the
    /// server leaves it to the client, else on the server. The session's
    /// terminal follows.
    fn select(&mut self, gid: String, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.threads_selected();
        // A thread's tab, to show as a Chat: its panel, beside its parent.
        if let Some((thread, pane)) = self.thread_tab(&gid, &id).filter(|(_, pane)| self.view_of(pane) == View::Chat) {
            self.back_to_panel(&thread, &pane, window, cx);
            return;
        }
        self.select_group(gid.clone(), window, cx);
        let client_side = self.snapshot.as_ref().is_some_and(|s| s.caps.client_side_select);
        // Show it at once; the snapshot confirms.
        if let Some(g) = self.snapshot.as_mut().and_then(|s| s.groups.iter_mut().find(|g| g.id == gid)) {
            let tab_of = g.tabs.iter().position(|t| t.id == id || t.panes.iter().any(|p| p.id == id));
            if let Some(i) = tab_of {
                for (j, t) in g.tabs.iter_mut().enumerate() {
                    t.active = j == i;
                }
                let tab = &mut g.tabs[i];
                if tab.id != id {
                    for p in tab.panes.iter_mut() {
                        p.active = p.id == id;
                    }
                }
            }
        }
        if client_side {
            if let Some(g) = self.group(&gid) {
                if let Some(tab) = g.tabs.iter().find(|t| t.id == id || t.panes.iter().any(|p| p.id == id)) {
                    let pane = tab.active_pane().map(|p| p.id.clone());
                    self.local_sel.insert(gid.clone(), (tab.id.clone(), pane));
                }
            }
        }
        self.sync_terminals(cx);
        self.sync_chat(cx);
        if self.current_view() == View::Chat {
            if let Some(c) = self.chats.get(&gid) {
                window.focus(&c.focus_handle(cx), cx);
            }
        }
        cx.notify();
        if !client_side {
            self.act(cx, move |c| async move { c.select(&id).await });
        }
    }

    fn step_tab(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(g) = self.current() else { return };
        // In the order the header shows the tabs (sorted by name unless
        // Settings says otherwise), so Ctrl+Tab goes to the tab on its right.
        let gid = g.id.clone();
        let active = g.tabs.iter().find(|t| t.active).map(|t| t.id.clone());
        let mut ids = self.displayed_tab_order(&gid);
        if ids.is_empty() {
            ids = g.tabs.iter().map(|t| t.id.clone()).collect();
        }
        if ids.is_empty() {
            return;
        }
        let i = active.and_then(|a| ids.iter().position(|id| *id == a)).unwrap_or(0) as isize;
        let n = ids.len() as isize;
        let next = ids[((i + delta) % n + n) as usize % n as usize].clone();
        // Ctrl+Tab: the user's own pick.
        user_picked(&mut self.pending_pane);
        self.select(gid, next, window, cx);
    }

    // --- dialogs -----------------------------------------------------------------

    fn open_dialog(&mut self, d: Dialog, window: &mut Window, cx: &mut Context<Self>) {
        let (text, text2) = match &d {
            // Grouped, a tab's label is renamed; it stays in its group.
            Dialog::RenameTab(t) if self.settings.tab_groups => (tab_groups::split(&t.name).1.to_string(), String::new()),
            Dialog::RenameTab(t) => (t.name.clone(), String::new()),
            Dialog::RenamePane(p) => (self.pane_name(p), String::new()),
            Dialog::RenameGroup(g) => (self.group(g).map(|g| g.name.clone()).unwrap_or_default(), String::new()),
            Dialog::NewGroup => (String::new(), "~".to_string()),
            Dialog::NewTab(_) => {
                self.reset_new_tab(cx);
                (String::new(), String::new())
            }
            Dialog::Settings => (self.settings.font_family.clone(), self.settings.ui_font.clone()),
            _ => (String::new(), String::new()),
        };
        self.input.update(cx, |i, cx| i.set_text(text, cx));
        self.input2.update(cx, |i, cx| i.set_text(text2, cx));
        let focus_input = matches!(
            d,
            Dialog::RenameTab(_)
                | Dialog::RenamePane(_)
                | Dialog::RenameGroup(_)
                | Dialog::NewGroup
                | Dialog::SendKeys(_)
                | Dialog::TabGroupName(_)
        );
        if matches!(d, Dialog::Settings) {
            self.shortcut_recording = None;
            self.shortcut_note = None;
            self.settings_menu = None;
            self.revoking = None;
            self.load_devices(cx);
            self.font_names = cx.text_system().all_font_names();
        }
        let new_tab = matches!(d, Dialog::NewTab(_));
        self.ask_about_threads(&d);
        self.dialog = Some(d);
        if new_tab {
            window.focus(&self.new_tab_name.focus_handle(cx), cx);
        } else if focus_input {
            window.focus(&self.input.focus_handle(cx), cx);
        } else {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    fn close_dialog(&mut self, cx: &mut Context<Self>) {
        self.dialog = None;
        cx.notify();
    }

    fn pane_name(&self, pane: &str) -> String {
        self.snapshot
            .as_ref()
            .and_then(|s| s.groups.iter().flat_map(|g| &g.tabs).flat_map(|t| &t.panes).find(|p| p.id == pane))
            .map(|p| p.name.clone())
            .unwrap_or_default()
    }

    fn confirm_dialog(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.dialog.take() else { return };
        if let Some(w) = self.closes_workspace(&d) {
            self.close_workspace_whole(w, cx);
            cx.notify();
            return;
        }
        let text = self.input.read(cx).text().trim().to_string();
        let text2 = self.input2.read(cx).text().trim().to_string();
        match d {
            Dialog::RenameTab(t) => {
                let text = if self.settings.tab_groups && !text.is_empty() { tab_groups::renamed(&t.name, &text) } else { text };
                self.act(cx, move |c| async move { c.rename_tab(&t, &text).await })
            }
            Dialog::TabGroupName(ask) => self.confirm_group_name(ask, text, cx),
            Dialog::RenamePane(p) => self.act(cx, move |c| async move { c.rename_pane(&p, &text).await }),
            Dialog::RenameGroup(g) if !text.is_empty() => self.act(cx, move |c| async move { c.rename_group(&g, &text).await }),
            Dialog::NewGroup if !text.is_empty() => {
                let cwd = if text2.is_empty() { "~".to_string() } else { text2 };
                let client = self.client.clone();
                cx.spawn(async move |this, cx| {
                    let made = client.new_group(&text, &cwd).await;
                    let _ = this.update(cx, |this, cx| {
                        match made {
                            // Shown once the snapshot lists it.
                            Ok(gid) if !gid.is_empty() => {
                                this.error = None;
                                this.show_when_listed(gid.clone(), gid);
                            }
                            Ok(_) => this.error = None,
                            Err(e) => this.api_failed(e, cx),
                        }
                        this.refresh(cx);
                    });
                })
                .detach();
            }
            // A start already sent: wait for its answer.
            Dialog::NewTab(g) if self.start_folder.creating => self.dialog = Some(Dialog::NewTab(g)),
            Dialog::NewTab(g) => match self.new_tab_full_name(cx) {
                Ok(name) => {
                    let message = self.first_message.read(cx).text().trim().to_string();
                    // In a folder of the user's, the dialog stays until the
                    // server took it: a refusal is shown under Starts in.
                    let cwd = self.chosen_cwd();
                    if cwd.is_some() {
                        self.start_folder.creating = true;
                        self.start_folder.picker = None;
                        self.dialog = Some(Dialog::NewTab(g.clone()));
                    }
                    self.create_tab(g, name, message, cwd, cx)
                }
                // Kept open, saying why.
                Err(hint) => {
                    self.new_tab_hint = Some(hint);
                    self.dialog = Some(Dialog::NewTab(g));
                    cx.notify();
                }
            },
            Dialog::CloseTab(t) => {
                // The tab on screen: show the one beside it at once
                // (tab_after_close), not whichever the server picks.
                let next = self.shown_tab_successor(&t.id);
                // Selected on the server before the close, so no snapshot
                // in between shows the tab the server would pick.
                let server_select = next
                    .as_ref()
                    .filter(|_| !self.snapshot.as_ref().is_some_and(|s| s.caps.client_side_select))
                    .map(|(_, id)| id.clone());
                self.pending_select = next;
                let threads = self.take_ticked_threads();
                let client = self.client.clone();
                cx.spawn(async move |this, cx| {
                    if let Some(id) = server_select {
                        let _ = client.select(&id).await;
                    }
                    let r = threads::close_but_group(&client, &t.id, client.close_tab(&t)).await;
                    let _ = this.update(cx, |this, cx| {
                        match r {
                            Ok(()) => {
                                this.error = None;
                                this.end_threads(threads, cx);
                            }
                            Err(e) => this.close_failed(e, cx),
                        }
                        this.refresh(cx);
                        cx.notify();
                    });
                })
                .detach();
            }
            Dialog::ClosePane(p) => self.close_with_threads(cx, move |c| async move { threads::close_but_group(&c, &p, c.close_pane(&p)).await }),
            Dialog::CloseGroup(g, _) => self.close_with_threads(cx, move |c| async move { c.close_group(&g).await }),
            Dialog::CloseWorktree(g, _) => self.close_worktree(g, cx),
            Dialog::SignOut => self.sign_out(cx),
            // Nothing to remove until the checkout is read.
            Dialog::RemoveWorktree(ask) if ask.found.is_none() => self.dialog = Some(Dialog::RemoveWorktree(ask)),
            Dialog::RemoveWorktree(ask) => self.remove_worktree(ask, cx),
            Dialog::SendKeys(p) if !text.is_empty() => {
                self.act(cx, move |c| async move { c.send_keys(&p, &text).await })
            }
            Dialog::Settings => {
                // Enter in a font's name saves it; Settings stays open.
                self.dialog = Some(Dialog::Settings);
                if !text2.is_empty() && text2 != self.settings.ui_font {
                    self.settings.ui_font = text2;
                    cx.emit(WorkspaceEvent::SettingsChanged(self.settings.clone()));
                }
                if !text.is_empty() && text != self.settings.font_family {
                    self.settings.font_family = text;
                    self.apply_font(cx);
                }
            }
            _ => {}
        }
        cx.notify();
    }

    fn load_devices(&mut self, cx: &mut Context<Self>) {
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let r = client.devices().await;
            let _ = this.update(cx, |this, cx| {
                match r {
                    Ok(d) => this.devices = d,
                    Err(e) => this.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// How every Chat looks and sends, from the settings, and whether the
    /// server sends slash commands' output in the transcript.
    fn push_chat_style(&self, chat: &Entity<ChatView>, cx: &mut Context<Self>) {
        let (size, width, enter) = (self.settings.chat_text_size, self.settings.chat_width.clone(), self.settings.chat_send_key == "enter");
        let (copy, corrected) = (self.settings.chat_copy_on_select, self.settings.chat_show_corrected);
        let command_output = self.snapshot.as_ref().is_some_and(|s| s.caps.command_output);
        chat.update(cx, |c, cx| {
            c.set_options(size, &width, enter, cx);
            c.set_copy_on_select(copy);
            c.set_show_corrected(corrected, cx);
            c.set_command_output(command_output, cx);
        });
    }

    /// Hands the Chat settings to a Chat view (it skips an unchanged set).
    fn push_chat_options(&self, chat: &Entity<ChatView>, cx: &mut Context<Self>) {
        self.push_chat_style(chat, cx);
        let panes: HashSet<String> =
            self.snapshot.iter().flat_map(|s| &s.groups).flat_map(|g| &g.tabs).flat_map(|t| &t.panes).map(|p| p.id.clone()).collect();
        chat.update(cx, |c, cx| c.set_known_panes(panes, cx));
        let starting = self.starting.get(chat.read(cx).pane()).cloned();
        chat.update(cx, |c, cx| c.set_starting(starting, cx));
        let pane = chat.read(cx).pane().to_string();
        let (name, status) = self
            .snapshot
            .iter()
            .flat_map(|s| &s.groups)
            .flat_map(|g| &g.tabs)
            .flat_map(|t| &t.panes)
            .find(|p| p.id == pane)
            .and_then(|p| p.agent.as_ref())
            .map(|a| (a.name.to_ascii_lowercase(), a.status.clone()))
            .unwrap_or_default();
        chat.update(cx, |c, cx| c.set_pane_agent(name, status, cx));
        // A pane with no agent takes commands from the Chat: typed into
        // its terminal (when that streams this pane), read back from its text.
        let process = self
            .snapshot
            .iter()
            .flat_map(|s| &s.groups)
            .flat_map(|g| &g.tabs)
            .flat_map(|t| &t.panes)
            .find(|p| p.id == pane)
            .and_then(|p| p.process.as_ref())
            .map(|p| p.name.clone())
            .unwrap_or_default();
        let term = self.screen_terminal(chat, cx);
        let pane_text = self.snapshot.as_ref().is_some_and(|s| s.caps.pane_text);
        let write = self.can_write();
        chat.update(cx, |c, cx| c.set_shell(term, process, pane_text, write, cx));
        let note = self.update_note(&pane);
        chat.update(cx, |c, cx| c.set_update_note(note, cx));
        let model = self.pane_model(&pane);
        chat.update(cx, |c, cx| c.set_model(model, cx));
    }

    /// The model of a pane's agent's last answer, from the overview.
    fn pane_model(&self, pane: &str) -> String {
        self.overview
            .as_ref()
            .and_then(|o| o.panes.iter().find(|p| p.pane_id == pane))
            .and_then(|p| p.usage.as_ref())
            .map(|u| u.model.clone())
            .unwrap_or_default()
    }

    /// After a change in Settings: every Chat takes the new set.
    pub(super) fn push_all_chat_options(&self, cx: &mut Context<Self>) {
        for c in self.chats.values() {
            self.push_chat_options(c, cx);
        }
    }

    fn apply_font(&mut self, cx: &mut Context<Self>) {
        let (family, size) = (SharedString::from(self.settings.font_family.clone()), self.term_font_size());
        for t in self.terminals.values() {
            let family = family.clone();
            t.update(cx, |t, cx| t.set_font(family, size, cx));
        }
        for t in self.thread_terminals(cx) {
            let family = family.clone();
            t.update(cx, |t, cx| t.set_font(family, size, cx));
        }
        for c in self.chats.values() {
            let family = family.clone();
            c.update(cx, |c, cx| c.set_mono(family, cx));
        }
        cx.emit(WorkspaceEvent::SettingsChanged(self.settings.clone()));
        cx.notify();
    }

    fn sign_out(&mut self, cx: &mut Context<Self>) {
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let _ = client.logout().await;
            let _ = this.update(cx, |_, cx| cx.emit(WorkspaceEvent::SignedOut));
        })
        .detach();
    }

    // --- actions -------------------------------------------------------------------

    fn on_new_tab(&mut self, _: &NewTab, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(g) = self.current_group.clone() {
            // Into the tab group of the tab on screen, as the PWA does.
            let group = self.active_tab_group();
            self.open_new_tab(g, group, window, cx);
        }
    }
    fn on_close_tab(&mut self, _: &CloseTab, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(t) = self.current_tab().cloned() {
            self.open_dialog(Dialog::CloseTab(t), window, cx);
        }
    }
    fn on_next_tab(&mut self, _: &NextTab, window: &mut Window, cx: &mut Context<Self>) {
        self.step_tab(1, window, cx);
    }
    fn on_prev_tab(&mut self, _: &PrevTab, window: &mut Window, cx: &mut Context<Self>) {
        self.step_tab(-1, window, cx);
    }
    fn on_split_right(&mut self, _: &SplitRight, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(p) = self.current_pane() {
            self.act(cx, move |c| async move { c.split(&p, "right").await });
        }
    }
    fn on_split_down(&mut self, _: &SplitDown, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(p) = self.current_pane() {
            self.act(cx, move |c| async move { c.split(&p, "down").await });
        }
    }
    fn on_zoom(&mut self, _: &ToggleZoom, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(p) = self.current_pane() {
            self.act(cx, move |c| async move { c.zoom(&p).await });
        }
    }
    fn on_close_pane(&mut self, _: &ClosePane, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(p) = self.current_pane() {
            self.open_dialog(Dialog::ClosePane(p), window, cx);
        }
    }
    fn on_toggle_sidebar(&mut self, _: &ToggleSidebar, _: &mut Window, cx: &mut Context<Self>) {
        self.settings.sidebar = !self.settings.sidebar;
        cx.emit(WorkspaceEvent::SettingsChanged(self.settings.clone()));
        cx.notify();
    }
    fn on_settings(&mut self, _: &OpenSettings, window: &mut Window, cx: &mut Context<Self>) {
        self.open_dialog(Dialog::Settings, window, cx);
    }
    fn on_font_bigger(&mut self, _: &FontBigger, _: &mut Window, cx: &mut Context<Self>) {
        self.settings.font_size = (self.settings.font_size + 1.0).min(32.0);
        self.apply_font(cx);
    }
    fn on_font_smaller(&mut self, _: &FontSmaller, _: &mut Window, cx: &mut Context<Self>) {
        self.settings.font_size = (self.settings.font_size - 1.0).max(8.0);
        self.apply_font(cx);
    }
    fn on_font_reset(&mut self, _: &FontReset, _: &mut Window, cx: &mut Context<Self>) {
        self.settings.font_size = Settings::default().font_size;
        self.apply_font(cx);
    }
    fn on_refresh(&mut self, _: &Refresh, _: &mut Window, cx: &mut Context<Self>) {
        self.refresh(cx);
    }
    fn on_reconnect(&mut self, _: &Reconnect, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(t) = self.thread_terminals(cx).into_iter().find(|t| t.focus_handle(cx).is_focused(window)) {
            t.update(cx, |t, cx| t.reconnect(cx));
        } else if let Some(t) = self.current_group.as_ref().and_then(|g| self.terminals.get(g)) {
            t.update(cx, |t, cx| t.reconnect(cx));
        }
    }
    fn on_escape(&mut self, _: &Dismiss, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu.take().is_some() || self.settings_menu.take().is_some() {
            cx.notify();
        } else if self.dialog.is_some() {
            self.close_dialog(cx);
            self.focus_terminal(window, cx);
        }
    }

    // --- views: the shell is in shell.rs ------------------------------------------

    fn dialog_view(&self, d: &Dialog, cx: &mut Context<Self>) -> gpui::AnyElement {
        if matches!(d, Dialog::Settings) {
            return self.settings_dialog(cx);
        }
        let t = cx.global::<Theme>().clone();
        let (title, body, confirm, danger): (String, gpui::AnyElement, Option<&'static str>, bool) = match d {
            Dialog::RenameTab(_) => ("Rename tab".into(), field("Name (empty: automatic)", self.input.clone(), cx).into_any_element(), Some("Rename"), false),
            Dialog::RenamePane(_) => ("Rename pane".into(), field("Name (empty: clears it)", self.input.clone(), cx).into_any_element(), Some("Rename"), false),
            Dialog::RenameGroup(_) => ("Rename session".into(), field("Name", self.input.clone(), cx).into_any_element(), Some("Rename"), false),
            Dialog::NewTab(_) => ("New tab".into(), self.new_tab_body(cx), Some("OK"), false),
            Dialog::NewGroup => (
                "New session".into(),
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(field("Name", self.input.clone(), cx))
                    .child(field("Folder", self.input2.clone(), cx))
                    .into_any_element(),
                Some("Create"),
                false,
            ),
            Dialog::SendKeys(_) => (
                "Send keys".into(),
                field("tmux keys, e.g. C-c or Enter (no leading -)", self.input.clone(), cx).into_any_element(),
                Some("Send"),
                false,
            ),
            Dialog::CloseTab(tab) => (
                format!("Close tab \"{}\"?", tab.name),
                div().text_sm().text_color(t.muted).child(self.closing_text(d, "Its panes and the programs in them end.")).into_any_element(),
                Some("Close"),
                true,
            ),
            Dialog::ClosePane(_) => (
                "Close this pane?".into(),
                div().text_sm().text_color(t.muted).child(self.closing_text(d, "The program in it ends.")).into_any_element(),
                Some("Close"),
                true,
            ),
            Dialog::CloseGroup(g, name) => (
                format!("Close session \"{name}\"?"),
                div().text_sm().text_color(t.muted).child(format!("Every tab in it{} and the programs in them end.", self.threads_in(g))).into_any_element(),
                Some("Close"),
                true,
            ),
            Dialog::TabGroupName(ask) => self.group_name_dialog(ask, cx),
            Dialog::CloseWorktree(g, name) => self.close_worktree_dialog(g, name, cx),
            Dialog::RemoveWorktree(ask) => self.remove_worktree_dialog(ask, cx),
            Dialog::SignOut => (
                "Sign out?".into(),
                div()
                    .text_sm()
                    .text_color(t.muted)
                    .child("Signs this app out of the server. Its sign-in page then offers Pair automatically, or another user with a pairing code or the password.")
                    .into_any_element(),
                Some("Sign out"),
                true,
            ),
            Dialog::Settings => unreachable!("drawn by settings_dialog"),
        };
        // OK looks off while the new tab has no valid name.
        let confirm_off = matches!(d, Dialog::NewTab(_)) && (self.new_tab_full_name(cx).is_err() || self.start_folder.creating);
        div()
            .absolute()
            .inset_0()
            // Takes the mouse, the wheel included: nothing under the dialog
            // (the Chat, the terminal) reacts while it is open.
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(t.overlay)
            .child(
                div()
                    .id("dialog")
                    .w(px(if matches!(d, Dialog::NewTab(_)) { 640. } else { 460. }))
                    // Up and Down pick in the new-tab dialog's list.
                    .when(matches!(d, Dialog::NewTab(_)), |d| {
                        d.on_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, _, cx| {
                            if this.new_tab_key(ev, cx) {
                                cx.stop_propagation();
                            }
                        }))
                    })
                    .max_h(px(560.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .p_5()
                    .rounded_lg()
                    .bg(t.sidebar_bg)
                    .border_1()
                    .border_color(t.border)
                    .text_color(t.text)
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(div().text_lg().font_weight(gpui::FontWeight::SEMIBOLD).child(title))
                    .child(body)
                    .children(self.closing_threads_view(&t, cx))
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap_2()
                            .child(button("cancel", if confirm.is_some() { "Cancel" } else { "Close" }, Kind::Plain, cx).on_click(
                                cx.listener(|this, _, w, cx| {
                                    this.close_dialog(cx);
                                    this.focus_terminal(w, cx);
                                }),
                            ))
                            .children(confirm.map(|label| {
                                button("confirm", label, if danger { Kind::Danger } else { Kind::Primary }, cx)
                                    .when(confirm_off, |b| b.opacity(0.5))
                                    .on_click(cx.listener(|this, _, w, cx| {
                                        this.confirm_dialog(cx);
                                        // Still open (a name missing): its field keeps the focus.
                                        if this.dialog.is_none() {
                                            this.focus_terminal(w, cx);
                                        }
                                    }))
                            })),
                    ),
            )
            .into_any_element()
    }
}


//! The server's JSON, as far as the app reads it (server/mux.go). Unknown
//! fields are ignored, missing ones default.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Health {
    pub status: String,
    pub api_version: u32,
    pub backend: String,
    pub version: String,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Caps {
    pub client_side_select: bool,
    pub scroll: bool,
    pub pane_text: bool,
    /// A stream shows its own pane at that pane's size, and never resizes it
    /// unless it asks to.
    pub drive_size: bool,
    pub auth: bool,
    pub groups: bool,
    pub rename_group: bool,
    pub rename_tab: bool,
    pub reorder_tabs: bool,
    pub pane_layout: bool,
    pub pane_arrange: bool,
    pub rename_pane: bool,
    pub role: Option<String>,
    pub devices: bool,
    pub signins: bool,
    pub machines: bool,
    pub agent_start: bool,
    /// Codex can be started too (agentStart, and Codex has a Chat view on
    /// the server's OS).
    pub agent_start_codex: bool,
    pub files: bool,
    /// The backend can tell which agent session a pane runs (the Chat view).
    pub agent_chat: bool,
    /// Git worktree workspaces can be listed and removed (/api/mux/worktrees).
    pub worktrees: bool,
    /// Discarding a change keeps the file in Termote's trash (Changes'
    /// Discard is offered only then).
    pub trash: bool,
    /// A new tab can start in a folder the client names (POST
    /// /api/mux/tabs cwd); never for a view-only device, absent before it.
    pub tab_cwd: bool,
    /// Any folder's sub-folders can be listed (GET /api/mux/folders), for
    /// the start-folder picker; never for a view-only device.
    pub folders: bool,
    /// The backend opens a tab of its own for a command, which resuming or
    /// forking a session needs (agent/resume): never on psmux.
    pub tasks: bool,
    /// A fork of a session can start read-only (agent/resume readOnly, for
    /// Claude Code and Codex); never for a view-only device.
    pub resume_read_only: bool,
    /// A Claude Code slash command's output comes in the transcript, as a
    /// note entry with a command (Entry::command): the Chat need not read
    /// it off the screen. Absent before the server knew it, and never for a
    /// view-only device.
    pub command_output: bool,
}

impl Caps {
    /// Whether this device may change things (not a view-only device).
    pub fn can_write(&self) -> bool {
        self.role.as_deref() != Some("view")
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Snapshot {
    pub api_version: u32,
    pub backend: String,
    pub caps: Caps,
    pub groups: Vec<Group>,
    pub server_now: String,
    pub machines: Vec<Machine>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Group {
    pub id: String,
    pub name: String,
    pub tabs: Vec<Tab>,
    pub worktree: Option<Worktree>,
    pub other: bool,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Worktree {
    pub linked: bool,
    pub branch: String,
    pub parent: String,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Tab {
    pub id: String,
    pub key: String,
    pub name: String,
    pub auto_named: bool,
    pub unlabeled: bool,
    pub active: bool,
    pub panes: Vec<Pane>,
    pub layout: Option<TabLayout>,
}

impl Tab {
    pub fn active_pane(&self) -> Option<&Pane> {
        self.panes.iter().find(|p| p.active).or(self.panes.first())
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct TabLayout {
    pub cols: u16,
    pub rows: u16,
    pub zoomed: bool,
    pub zoomed_pane_id: String,
    pub panes: Vec<PaneLayout>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct PaneLayout {
    pub id: String,
    pub x: u16,
    pub y: u16,
    pub cols: u16,
    pub rows: u16,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Pane {
    pub id: String,
    pub active: bool,
    pub title: String,
    pub name: String,
    pub agent: Option<Agent>,
    pub process: Option<Process>,
}

impl Pane {
    /// What the pane is called in lists: its name, else its agent or
    /// process, else its title, else its id.
    pub fn label(&self) -> String {
        if !self.name.is_empty() {
            return self.name.clone();
        }
        if let Some(a) = &self.agent {
            return a.name.clone();
        }
        if let Some(p) = &self.process {
            return p.name.clone();
        }
        if !self.title.is_empty() {
            return self.title.clone();
        }
        self.id.clone()
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Agent {
    pub name: String,
    /// working, idle, done, blocked or error.
    pub status: String,
    pub since: String,
    pub kind: String,
    pub message: String,
    pub progress: Option<i32>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Process {
    pub name: String,
    pub cwd: String,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Machine {
    pub id: String,
    pub label: String,
    pub status: String,
}

/// Work about to go on by itself while no agent works
/// (/api/mux/pending-work, server/pending_work.go). `reason` is one of
/// job, check, wakeup or background; `until`, when there, the RFC 3339 time
/// the work is over at the latest.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct PendingWork {
    pub pending: bool,
    pub reason: String,
    pub until: Option<String>,
}

/// An event of /api/mux/desktop/events (server/desktop_events.go).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DesktopEvent {
    pub seq: u64,
    pub kind: String,
    pub group_id: String,
    pub tab_id: String,
    pub pane_id: String,
}

/// What `termote pair --json` prints.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PairMade {
    pub code: String,
    pub role: String,
}

/// A paired device (GET /api/mux/devices).
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub role: String,
    pub created_at: String,
    pub last_used_at: String,
    pub valid_until: Option<String>,
    pub expired: bool,
    pub current: bool,
}

/// An agent's conversation (GET /api/mux/panes/{id}/agent/transcript,
/// server/agent.go). The cursor is signed by the server: echo it as is.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Transcript {
    pub agent: String,
    pub session_id: String,
    /// working, idle, blocked, done or unknown.
    pub status: String,
    pub entries: Vec<Entry>,
    pub cursor: String,
    pub before: String,
    /// The entries replace what the client holds.
    pub reset: bool,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Entry {
    pub id: String,
    pub ts: String,
    /// user, assistant, summary or note.
    pub role: String,
    pub parts: Vec<Part>,
    /// On a note: the slash command it is the output of
    /// (server/agent_claude_command.go). Its parts say the same, for a
    /// client that does not read this.
    pub command: Option<TranscriptCommand>,
}

/// A slash command's output as the transcript recorded it.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct TranscriptCommand {
    /// With its slash ("/context"); empty when the transcript did not name it.
    pub name: String,
    pub args: String,
    /// Plain text (no ANSI codes), cut at 16 KiB.
    pub output: String,
    /// The output was cut.
    pub clipped: bool,
}

impl TranscriptCommand {
    /// The command as typed, "/name args"; empty without a name.
    pub fn label(&self) -> String {
        if self.name.is_empty() { String::new() } else { format!("{} {}", self.name, self.args).trim().to_string() }
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Part {
    /// text, thinking, tool or image.
    pub kind: String,
    pub text: String,
    pub tool: String,
    pub tool_id: String,
    pub input: String,
    pub result: String,
    pub is_error: bool,
    pub declined: bool,
    /// A result whose call came in an earlier read.
    pub orphan: bool,
    pub detail: Option<ToolDetail>,
    /// An image part's signed reference for agent_image; "" when the server
    /// cannot serve the image (an agent's own image, an older server).
    pub image: String,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ToolDetail {
    pub description: String,
    pub command: String,
}

/// What the agent is doing now (GET …/agent/prompt, server/agent_input.go).
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct AgentPrompt {
    /// A dialog the agent has open (a question, a permission), answered
    /// with agent_answer.
    pub prompt: Option<Prompt>,
    pub activity: Option<Activity>,
    pub queued: Vec<String>,
    /// The message the agent proposes in its empty input box, "" when none.
    pub suggestion: String,
    /// Only the suggestion's start: the agent cut it to fit a narrow pane.
    pub suggestion_cut: bool,
}

/// The latest start of an agent in a pane (GET .../agent/start): starting,
/// then ready, blocked (it asks something first), exited or timeout.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct StartState {
    pub kind: String,
    pub state: String,
}

impl StartState {
    /// The start is over: nothing more will change.
    pub fn is_final(&self) -> bool {
        matches!(self.state.as_str(), "ready" | "blocked" | "exited" | "timeout")
    }
}

/// A dialog the agent has open (use-mux-api.ts AgentPrompt). permission,
/// select and multiselect carry options and a single-use promptId; form
/// (OpenCode, or a Claude Code question held for its hook) carries fields
/// answered at once; unsupported is only shown.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Prompt {
    pub prompt_id: String,
    pub kind: String,
    pub title: String,
    pub body: String,
    pub options: Vec<PromptOption>,
    pub steps: Vec<PromptStep>,
    pub free_text: Option<FreeText>,
    pub auto_block: bool,
    pub fields: Option<Vec<PromptField>>,
    pub action: String,
    pub hook: bool,
    pub question: bool,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct PromptOption {
    pub index: u32,
    pub label: String,
    pub detail: String,
    pub preview: String,
    pub checked: bool,
    /// Trusts a folder or its hooks: asked again before it is sent.
    pub grants: bool,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct PromptStep {
    pub label: String,
    pub answered: bool,
    pub current: bool,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct FreeText {
    pub index: u32,
    pub label: String,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct PromptField {
    pub key: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub title: String,
    pub description: String,
    pub required: bool,
    pub placeholder: String,
    pub options: Vec<FieldOption>,
    pub custom: bool,
    pub default: Option<serde_json::Value>,
    pub when: Vec<FieldWhen>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct FieldOption {
    pub value: String,
    pub label: String,
    pub detail: String,
}

/// The field shows only while the field `key` equals (eq) or differs from
/// (neq) value.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct FieldWhen {
    pub key: String,
    pub op: String,
    pub value: serde_json::Value,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Activity {
    pub label: String,
    pub elapsed: u64,
    pub phase: String,
    pub detail: String,
    pub tokens: String,
    pub background: String,
}

/// What /api/mux/overview reads: each agent pane's summary, and the plan
/// limits of the accounts the server keeps.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Overview {
    pub server_now: String,
    pub panes: Vec<OverviewPane>,
    pub accounts: Vec<Account>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct OverviewPane {
    pub pane_id: String,
    pub last_ts: String,
    pub usage: Option<PaneUsage>,
    pub account_key: String,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct PaneUsage {
    pub context_percent: Option<f64>,
    pub exact: bool,
    /// The model of the agent's last answer, when known.
    pub model: String,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Account {
    pub key: String,
    /// claude or codex.
    pub agent: String,
    pub windows: Vec<UsageWindow>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct UsageWindow {
    pub used_percent: f64,
    pub window_minutes: u64,
    /// RFC 3339; a window whose reset passed is not running any more.
    pub resets_at: String,
    /// session, weekly or monthly.
    pub kind: String,
    pub model: String,
}

/// The host's load (/api/mux/system), for the header's chip.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct HostStats {
    pub cpu: Option<HostCpu>,
    pub memory: Option<HostMemory>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct HostCpu {
    pub percent: f64,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct HostMemory {
    pub percent: f64,
    pub approx: bool,
}

/// Plain text of a pane (GET /api/mux/panes/{id}/text).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct PaneText {
    pub text: String,
    pub lines: u32,
    pub truncated: bool,
    pub more: bool,
}

/// An image uploaded to the host (POST /api/mux/uploads): its id goes with
/// a message; path is where the agent reads it.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Upload {
    pub id: String,
    pub path: String,
    pub insert: String,
}

/// The checkouts of a workspace's repository (GET /api/mux/worktrees).
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct WorktreeList {
    pub repo_name: String,
    pub worktrees: Vec<WorktreeEntry>,
}

/// One checkout. path: none for a view-only device. group_id: the
/// workspace showing it, when one does.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct WorktreeEntry {
    pub path: String,
    pub branch: String,
    pub linked: bool,
    pub group_id: String,
}

impl WorktreeList {
    /// The linked checkout group shows, with its folder: what a remove
    /// names. None once it is gone (or on a view-only device).
    pub fn linked_of(&self, group: &str) -> Option<&WorktreeEntry> {
        self.worktrees.iter().find(|w| w.group_id == group && w.linked && !w.path.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upload_parses() {
        let u: Upload = serde_json::from_str(r#"{"id":"u1","path":"/tmp/a b.png","insert":"'/tmp/a b.png'"}"#).unwrap();
        assert_eq!((u.id.as_str(), u.path.as_str()), ("u1", "/tmp/a b.png"));
    }

    #[test]
    fn reads_a_snapshot() {
        let s: Snapshot = serde_json::from_str(
            r#"{"apiVersion":3,"backend":"tmux","caps":{"auth":true,"role":"full","renameTab":true,"x":1},
            "groups":[{"id":"$1","name":"main","tabs":[{"id":"0","key":"@1","name":"bash","active":true,
            "panes":[{"id":"%1","active":true,"agent":{"name":"claude","status":"working"}}]}]}]}"#,
        )
        .unwrap();
        assert_eq!(s.groups[0].tabs[0].panes[0].label(), "claude");
        assert!(s.caps.rename_tab && s.caps.can_write());
        // A server before tabCwd says nothing: no folder choice.
        assert!(!s.caps.tab_cwd);
        let c: Caps = serde_json::from_str(r#"{"tabCwd":true}"#).unwrap();
        assert!(c.tab_cwd);
        assert!(!s.caps.folders);
        let c: Caps = serde_json::from_str(r#"{"tabCwd":true,"folders":true}"#).unwrap();
        assert!(c.folders);
        // A server that cannot start a fork read-only says nothing.
        assert!(!s.caps.resume_read_only);
        assert!(serde_json::from_str::<Caps>(r#"{"resumeReadOnly":true}"#).unwrap().resume_read_only);
    }

    #[test]
    fn worktrees_parse() {
        let s: Snapshot = serde_json::from_str(
            r#"{"caps":{"worktrees":true},"groups":[{"id":"w2","name":"fix","tabs":[],
            "worktree":{"linked":true,"branch":"fix/a","parent":"w1"}}]}"#,
        )
        .unwrap();
        assert!(s.caps.worktrees);
        assert_eq!(s.groups[0].worktree.as_ref().map(|w| (w.linked, w.parent.as_str())), Some((true, "w1")));
        let l: WorktreeList = serde_json::from_str(
            r#"{"repoName":"tyd","worktrees":[{"path":"/r","branch":"develop","linked":false,"openable":false,"groupId":"w1"},
            {"path":"/r-fix","branch":"fix/a","linked":true,"openable":true,"groupId":"w2","setup":{"runId":"1","state":"ok"}},
            {"branch":"view-only","linked":true,"openable":true,"groupId":"w3"}],"branches":["develop"]}"#,
        )
        .unwrap();
        assert_eq!(l.linked_of("w2").map(|w| (w.path.as_str(), w.branch.as_str())), Some(("/r-fix", "fix/a")));
        assert!(l.linked_of("w1").is_none() && l.linked_of("w3").is_none() && l.linked_of("gone").is_none());
    }

    #[test]
    fn start_state_parses() {
        let s: StartState = serde_json::from_str(r#"{"kind":"codex","state":"blocked"}"#).unwrap();
        assert_eq!((s.kind.as_str(), s.state.as_str()), ("codex", "blocked"));
        assert!(s.is_final() && !StartState { state: "starting".into(), ..Default::default() }.is_final());
        let c: Caps = serde_json::from_str(r#"{"agentStart":true,"agentStartCodex":true}"#).unwrap();
        assert!(c.agent_start && c.agent_start_codex);
    }

    #[test]
    fn read_only_start_card_parses() {
        // agent/prompt while an agent Termote starts shows a menu before its
        // conversation (server startingReadOnly): kind unsupported, its
        // title and body, no id and no options.
        let p: AgentPrompt = serde_json::from_str(
            r#"{"prompt":{"kind":"unsupported","title":"Update available · 0.175.0 → 0.177.4","body":"Release notes: https://github.com/openai/codex/releases/latest"}}"#,
        )
        .unwrap();
        let q = p.prompt.unwrap();
        assert_eq!(q.kind, "unsupported");
        assert!(q.title.starts_with("Update available"));
        assert!(q.body.starts_with("Release notes"));
        assert!(q.prompt_id.is_empty() && q.options.is_empty() && q.fields.is_none());
    }

    #[test]
    fn prompt_parses() {
        let j = r#"{"prompt":{"promptId":"p1","kind":"multiselect","title":"Pick","options":[{"index":1,"label":"A","checked":true}],
            "steps":[{"label":"One","current":true}],"freeText":{"index":3,"label":"Type something"},
            "fields":[{"key":"k","type":"string","options":[{"value":"v","label":"V"}],"when":[{"key":"x","op":"eq","value":true}]}]},
            "activity":null,"queued":["q"],"suggestion":"Run the tests","suggestionCut":true}"#;
        let p: AgentPrompt = serde_json::from_str(j).unwrap();
        assert_eq!((p.suggestion.as_str(), p.suggestion_cut), ("Run the tests", true));
        let q = p.prompt.unwrap();
        assert_eq!((q.prompt_id.as_str(), q.kind.as_str(), q.options[0].checked), ("p1", "multiselect", true));
        assert_eq!(q.free_text.unwrap().index, 3);
        assert_eq!(q.fields.unwrap()[0].when[0].value, serde_json::json!(true));
        let none: AgentPrompt = serde_json::from_str(r#"{"prompt":null}"#).unwrap();
        assert!(none.prompt.is_none());
        assert_eq!((none.suggestion.as_str(), none.suggestion_cut), ("", false));
    }

    #[test]
    fn command_output_parses() {
        let c: Caps = serde_json::from_str(r#"{"agentChat":true,"commandOutput":true}"#).unwrap();
        assert!(c.command_output);
        assert!(!serde_json::from_str::<Caps>(r#"{"agentChat":true}"#).unwrap().command_output);
        let t: Transcript = serde_json::from_str(
            r#"{"entries":[{"id":"n1","role":"note","parts":[{"kind":"text","text":"Set effort level to low"}],
            "command":{"name":"/effort","args":"low","output":"Set effort level to low"}},
            {"id":"n2","role":"note","parts":[{"kind":"text","text":"ok\n…"}],"command":{"output":"ok","clipped":true}},
            {"id":"n3","role":"note","parts":[{"kind":"text","text":"Plain note"}]}]}"#,
        )
        .unwrap();
        let c = t.entries[0].command.as_ref().unwrap();
        assert_eq!((c.label().as_str(), c.output.as_str(), c.clipped), ("/effort low", "Set effort level to low", false));
        let c = t.entries[1].command.as_ref().unwrap();
        assert_eq!((c.label().as_str(), c.clipped), ("", true));
        assert!(t.entries[2].command.is_none());
    }
}

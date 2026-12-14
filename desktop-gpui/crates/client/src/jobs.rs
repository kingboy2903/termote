//! What an orchestrating agent has working for it: the jobs of the ledger
//! its pane made or started (GET /api/mux/jobs, server/job_routes.go) and the
//! subagents of its Claude Code session (GET …/agent/subagents,
//! server/agent_subagents.go).

use crate::api::{ApiResult, Client};
use crate::http::segment;
use serde::Deserialize;

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct JobList {
    pub jobs: Vec<Job>,
    /// Sent back as keptThrough: the jobs unchanged since come without their
    /// prompt and note.
    pub kept_through: String,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Job {
    pub id: String,
    pub title: String,
    /// todo, active, review, done, failed, abandoned.
    pub state: String,
    pub updated: String,
    pub live: JobLive,
    /// The panes here that started and made it (full clients only).
    pub owners: Vec<JobOwner>,
    pub agent: Option<JobAgent>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct JobLive {
    /// working, blocked, background, idle, gone, unknown, or "" (no agent).
    pub status: String,
    pub pane_id: String,
    pub unread: bool,
    pub background: String,
    pub last_ts: String,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct JobOwner {
    /// started or created.
    pub role: String,
    /// running (the pane runs an agent now) or gone.
    pub status: String,
    pub pane_id: String,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct JobAgent {
    pub pane_id: String,
    /// claude, codex, opencode.
    pub kind: String,
}

impl Job {
    /// A job is finished once done, failed or abandoned (utils/jobs.ts).
    pub fn finished(&self) -> bool {
        matches!(self.state.as_str(), "done" | "failed" | "abandoned")
    }

    /// Whether pane, running now, made or started it (jobOwnedByPane).
    pub fn owned_by(&self, pane: &str) -> bool {
        self.owners.iter().any(|o| o.status == "running" && o.pane_id == pane)
    }

    /// The pane the job's agent runs in on this server: the live read's,
    /// else the one the ledger recorded; None for a job without an agent.
    pub fn pane(&self) -> Option<&str> {
        [self.live.pane_id.as_str(), self.agent.as_ref().map(|a| a.pane_id.as_str()).unwrap_or("")]
            .into_iter()
            .find(|p| !p.is_empty())
    }
}

/// The unfinished jobs pane orchestrates (orchestratorsByPane).
pub fn jobs_of<'a>(jobs: &'a [Job], pane: &str) -> Vec<&'a Job> {
    jobs.iter().filter(|j| !j.finished() && j.owned_by(pane)).collect()
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Subagents {
    pub nodes: Vec<SubagentNode>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct SubagentNode {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub description: String,
    /// running, done, stopped, error.
    pub status: String,
    pub start_ts: String,
    pub end_ts: String,
    pub last_tool: String,
    pub depth: u32,
    pub children: Vec<SubagentNode>,
}

/// The running subagents of a tree, flattened, deepest under their parent
/// (runningSubagents, then flattenSubagents, keeping only running ones).
pub fn running_subagents(nodes: &[SubagentNode]) -> Vec<&SubagentNode> {
    let mut out = Vec::new();
    for n in nodes {
        if n.status == "running" {
            out.push(n);
        }
        out.extend(running_subagents(&n.children));
    }
    out
}

impl Client {
    /// The unfinished jobs of the ledger. kept_through: the last list's
    /// keptThrough, so unchanged jobs come without their longest fields.
    pub async fn jobs(&self, kept_through: &str) -> ApiResult<JobList> {
        if kept_through.is_empty() {
            self.get("/api/mux/jobs").await
        } else {
            self.get(&format!("/api/mux/jobs?keptThrough={}", segment(kept_through))).await
        }
    }

    /// The subagents of the pane's Claude Code session (none for another
    /// agent).
    pub async fn subagents(&self, pane: &str) -> ApiResult<Subagents> {
        self.get(&format!("/api/mux/panes/{}/agent/subagents", segment(pane))).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn job_pane() {
        let mut j = Job { agent: Some(JobAgent { pane_id: "%5".into(), kind: "codex".into() }), ..Default::default() };
        assert_eq!(j.pane(), Some("%5"));
        j.live.pane_id = "%7".into();
        assert_eq!(j.pane(), Some("%7"));
        assert_eq!(Job::default().pane(), None);
    }

    #[test]
    fn jobs_parse_and_filter() {
        let j = r#"{"jobs":[
            {"id":"J1","title":"Fix","state":"active","updated":"2026-12-14T07:00:00Z","live":{"status":"working","paneId":"%2"},
             "owners":[{"role":"started","status":"running","paneId":"%1"}],"agent":{"paneId":"%2","kind":"codex","key":"k"}},
            {"id":"J2","title":"Old","state":"done","live":{},"owners":[{"role":"started","status":"running","paneId":"%1"}]},
            {"id":"J3","title":"Gone owner","state":"todo","live":{},"owners":[{"role":"created","status":"gone","paneId":"%1"}]},
            {"id":"J4","title":"Other","state":"review","live":{"status":"idle"},"owners":[{"role":"created","status":"running","paneId":"%9"}]}
        ],"keptThrough":"2026-12-14T07:00:00.5Z","readOnly":false}"#;
        let l: JobList = serde_json::from_str(j).unwrap();
        assert_eq!(l.kept_through, "2026-12-14T07:00:00.5Z");
        let mine: Vec<&str> = jobs_of(&l.jobs, "%1").iter().map(|j| j.id.as_str()).collect();
        assert_eq!(mine, ["J1"]);
        assert_eq!(l.jobs[0].agent.as_ref().unwrap().kind, "codex");
        assert_eq!(l.jobs[0].live.pane_id, "%2");
    }

    #[test]
    fn running_subagents_flatten() {
        let j = r#"{"nodes":[
            {"id":"a","type":"Explore","status":"done","depth":1,"children":[{"id":"b","type":"x","status":"running","depth":2,"children":[]}]},
            {"id":"c","type":"general","description":"Look","status":"running","depth":1,"children":[]}
        ]}"#;
        let s: Subagents = serde_json::from_str(j).unwrap();
        let ids: Vec<&str> = running_subagents(&s.nodes).iter().map(|n| n.id.as_str()).collect();
        assert_eq!(ids, ["b", "c"]);
    }
}

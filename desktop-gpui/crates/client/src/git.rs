//! A pane's git changes, as the PWA's Changes view reads and acts on them
//! (use-mux-api.ts; server/files_git*.go): git status under the pane's root,
//! one side's diff, stage / unstage / discard of a file or a hunk, the
//! discard's undo from Termote's trash, and the last commit. Every request
//! sends the root the client last saw; once the pane's directory moves the
//! server answers 409 with the new one (`root_moved` here).

use crate::api::{ApiError, ApiResult, Client};
use crate::http::{query, segment};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// The code an error gets when the pane's root moved; its message is the
/// new root.
pub const ROOT_MOVED: &str = "root_moved";

/// One entry of git status: staged is the index against HEAD (M A D R C T),
/// unstaged the worktree against the index (M D T, or ? untracked); ""
/// is unchanged on that side.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ChangeEntry {
    pub path: String,
    /// The source of a rename or copy.
    pub orig: Option<String>,
    pub staged: String,
    pub unstaged: String,
    pub conflict: bool,
    pub sensitive: bool,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct GitChanges {
    pub root: String,
    pub is_repo: bool,
    pub branch: Option<String>,
    pub entries: Vec<ChangeEntry>,
    /// Only the first 5000 are listed.
    pub truncated: bool,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct DiffLine {
    /// ctx, add or del.
    pub kind: String,
    pub old: Option<u32>,
    pub new: Option<u32>,
    pub text: String,
    pub no_newline: bool,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct DiffHunk {
    pub header: String,
    pub lines: Vec<DiffLine>,
    /// Names the hunk for apply; absent when it can only be applied with the
    /// whole file (rename, mode change, binary, cut diff).
    pub id: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct FileDiff {
    pub root: String,
    pub path: String,
    pub binary: bool,
    pub conflict: bool,
    /// Cut at 1 MiB.
    pub truncated: bool,
    /// A file that may hold secrets, asked for without reveal: no hunks.
    pub sensitive: bool,
    /// A file read whole (untracked, conflict) that cannot be shown:
    /// too-large or not-regular.
    pub reason: Option<String>,
    pub hunks: Option<Vec<DiffHunk>>,
    /// The sha256 of the worktree file an unstaged diff was taken against:
    /// the baseHash a discard of the whole file sends.
    pub worktree_hash: Option<String>,
}

/// What an apply did: a discard kept the previous file in the trash under
/// trash_id (for restore); absent for a deleted file made again or a
/// permanent delete.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct AppliedChange {
    pub root: String,
    pub path: String,
    pub trash_id: Option<String>,
    pub permanent: bool,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct FileHash {
    pub root: String,
    pub path: String,
    pub size: u64,
    /// Absent for a file too large to hash or not a regular file.
    pub hash: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct CommitFile {
    pub path: String,
    pub orig: Option<String>,
    /// M A D R C T, against the commit's first parent.
    pub status: String,
    pub sensitive: bool,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct CommitInfo {
    pub hash: String,
    pub parents: Vec<String>,
    pub author: String,
    /// Author date, Unix seconds.
    pub time: i64,
    pub message: String,
    pub files: Vec<CommitFile>,
    pub truncated: bool,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct LastCommit {
    pub root: String,
    pub is_repo: bool,
    /// Absent before the first commit.
    pub commit: Option<CommitInfo>,
}

/// stage, unstage or discard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeAction {
    Stage,
    Unstage,
    Discard,
}

impl ChangeAction {
    pub fn as_str(self) -> &'static str {
        match self {
            ChangeAction::Stage => "stage",
            ChangeAction::Unstage => "unstage",
            ChangeAction::Discard => "discard",
        }
    }
}

/// One apply: what the PWA's applyChange sends.
#[derive(Clone, Debug, Default)]
pub struct ApplyRequest {
    pub path: String,
    pub orig: Option<String>,
    pub hunk: Option<String>,
    pub base_hash: Option<String>,
    pub reveal: bool,
    pub permanent: bool,
}

/// A files response: the error the server named, with a moved root as
/// ROOT_MOVED and the new root as its message.
fn decode<T: DeserializeOwned>(status: u16, body: &[u8]) -> ApiResult<T> {
    if !(200..300).contains(&status) {
        let v: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
        let text = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
        if status == 409 && text("code").is_none() {
            if let Some(root) = text("root") {
                return Err(ApiError { status, code: Some(ROOT_MOVED.into()), message: root });
            }
        }
        return Err(ApiError { status, code: text("code"), message: text("error").unwrap_or_else(|| format!("HTTP {status}")) });
    }
    serde_json::from_slice(body).map_err(|e| ApiError { status, code: None, message: e.to_string() })
}

fn git_path(pane: &str, op: &str, q: &[(&str, &str)]) -> String {
    let q: Vec<(&str, &str)> = q.iter().copied().filter(|(_, v)| !v.is_empty()).collect();
    let mut p = format!("/api/mux/panes/{}/files/{op}", segment(pane));
    if !q.is_empty() {
        p.push('?');
        p.push_str(&query(&q));
    }
    p
}

impl Client {
    async fn git_get<T: DeserializeOwned>(&self, pane: &str, op: &str, q: &[(&str, &str)]) -> ApiResult<T> {
        let res = self.request("GET", &git_path(pane, op, q), None).await?;
        decode(res.head.status, &res.body)
    }

    async fn git_post<T: DeserializeOwned>(&self, pane: &str, op: &str, root: &str, body: Value) -> ApiResult<T> {
        let bytes = serde_json::to_vec(&body).unwrap_or_default();
        let res = self.request("POST", &git_path(pane, op, &[("root", root)]), Some(("application/json", bytes))).await?;
        decode(res.head.status, &res.body)
    }

    /// git status under the pane's root (root: the one last seen, or "").
    pub async fn git_changes(&self, pane: &str, root: &str) -> ApiResult<GitChanges> {
        self.git_get(pane, "changes", &[("root", root)]).await
    }

    /// The diff of one side of a status entry.
    pub async fn file_diff(&self, pane: &str, root: &str, path: &str, orig: Option<&str>, staged: bool, reveal: bool) -> ApiResult<FileDiff> {
        let q = [
            ("path", path),
            ("orig", orig.unwrap_or("")),
            ("staged", if staged { "1" } else { "" }),
            ("reveal", if reveal { "1" } else { "" }),
            ("root", root),
        ];
        self.git_get(pane, "diff", &q).await
    }

    /// Stages, unstages or discards a status entry, or one hunk of its diff.
    pub async fn apply_change(&self, pane: &str, root: &str, action: ChangeAction, a: &ApplyRequest) -> ApiResult<AppliedChange> {
        let mut body = json!({"action": action.as_str(), "path": a.path, "reveal": a.reveal});
        let o = body.as_object_mut().expect("an object");
        if let Some(v) = &a.orig {
            o.insert("orig".into(), json!(v));
        }
        if let Some(v) = &a.hunk {
            o.insert("hunk".into(), json!(v));
        }
        if let Some(v) = &a.base_hash {
            o.insert("baseHash".into(), json!(v));
        }
        if a.permanent {
            o.insert("permanent".into(), json!(true));
        }
        self.git_post(pane, "changes/apply", root, body).await
    }

    /// The hash a whole-file discard must match, read without the file's
    /// contents (a secret never comes to the app).
    pub async fn file_hash(&self, pane: &str, root: &str, path: &str) -> ApiResult<FileHash> {
        self.git_get(pane, "content", &[("path", path), ("root", root), ("hash", "1")]).await
    }

    /// Puts a discarded file back from the trash (a discard's Undo).
    pub async fn restore_file(&self, pane: &str, root: &str, trash_id: &str, reveal: bool) -> ApiResult<()> {
        self.git_post::<Value>(pane, "restore", root, json!({"trashId": trash_id, "reveal": reveal})).await.map(|_| ())
    }

    /// HEAD of the pane's repository and the files it changed.
    pub async fn last_commit(&self, pane: &str, root: &str) -> ApiResult<LastCommit> {
        self.git_get(pane, "commit", &[("root", root)]).await
    }

    /// The diff of one file of last_commit; 409 head_moved once HEAD is
    /// another commit.
    pub async fn commit_diff(&self, pane: &str, root: &str, hash: &str, path: &str, orig: Option<&str>, reveal: bool) -> ApiResult<FileDiff> {
        let q = [("commit", hash), ("path", path), ("orig", orig.unwrap_or("")), ("reveal", if reveal { "1" } else { "" }), ("root", root)];
        self.git_get(pane, "commit/diff", &q).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_changes_and_diff() {
        let c: GitChanges = serde_json::from_str(
            r#"{"root":"/r","isRepo":true,"branch":"main","truncated":false,"entries":[
            {"path":"a.rs","staged":"M","unstaged":"","sensitive":false},
            {"path":"b.rs","orig":"old.rs","staged":"R","unstaged":"M","sensitive":false},
            {"path":".env","staged":"","unstaged":"?","sensitive":true},
            {"path":"c.rs","staged":"U","unstaged":"U","conflict":true,"sensitive":false}]}"#,
        )
        .unwrap();
        assert_eq!(c.branch.as_deref(), Some("main"));
        assert_eq!(c.entries[1].orig.as_deref(), Some("old.rs"));
        assert!(c.entries[2].sensitive && c.entries[3].conflict);
        let d: FileDiff = serde_json::from_str(
            r#"{"root":"/r","path":"a.rs","truncated":false,"worktreeHash":"ab","hunks":[{"header":"@@ -1,2 +1,2 @@","id":"h1",
            "lines":[{"kind":"ctx","old":1,"new":1,"text":"x"},{"kind":"del","old":2,"text":"y"},{"kind":"add","new":2,"text":"z","noNewline":true}]}]}"#,
        )
        .unwrap();
        let h = &d.hunks.as_ref().unwrap()[0];
        assert_eq!((h.id.as_deref(), h.lines.len()), (Some("h1"), 3));
        assert_eq!((h.lines[1].old, h.lines[1].new), (Some(2), None));
        assert!(h.lines[2].no_newline);
        assert_eq!(d.worktree_hash.as_deref(), Some("ab"));
        let s: FileDiff = serde_json::from_str(r#"{"root":"/r","path":".env","sensitive":true,"truncated":false,"hunks":null}"#).unwrap();
        assert!(s.sensitive && s.hunks.is_none());
    }

    #[test]
    fn errors_and_paths() {
        let e = decode::<GitChanges>(409, br#"{"error":"root changed","root":"/new"}"#).unwrap_err();
        assert_eq!((e.code.as_deref(), e.message.as_str()), (Some(ROOT_MOVED), "/new"));
        let e = decode::<GitChanges>(409, br#"{"error":"x","code":"index_locked"}"#).unwrap_err();
        assert_eq!(e.code.as_deref(), Some("index_locked"));
        let e = decode::<GitChanges>(503, br#"{"error":"git timed out"}"#).unwrap_err();
        assert_eq!((e.status, e.code), (503, None));
        assert_eq!(git_path("%1", "diff", &[("path", "a b.rs"), ("orig", ""), ("root", "/r")]), "/api/mux/panes/%251/files/diff?path=a+b.rs&root=%2Fr");
        let a: AppliedChange = serde_json::from_str(r#"{"root":"/r","path":"a","trashId":"t1"}"#).unwrap();
        assert_eq!(a.trash_id.as_deref(), Some("t1"));
        let l: LastCommit = serde_json::from_str(
            r#"{"root":"/r","isRepo":true,"commit":{"hash":"abc","parents":["p"],"author":"A","time":5,"message":"m","files":[{"path":"a","status":"M","sensitive":false}],"truncated":false}}"#,
        )
        .unwrap();
        assert_eq!(l.commit.unwrap().files[0].status, "M");
    }
}

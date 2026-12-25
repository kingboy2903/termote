//! Files (/api/mux/panes/{id}/files/*), read only: a folder's entries,
//! a text file, an image's bytes, the files whose path matches a name, and
//! the Places. Shapes match server/files.go and the PWA's use-mux-api.ts.
//! The client names a pane (and a Place by its id) and paths relative to
//! the root the server resolves for it, never a path of its own.

use crate::api::{ApiError, ApiResult, Client};
use crate::http::{query, segment};
use serde::Deserialize;

/// What a files request reads: the pane's root, or a Place (a folder the
/// operator allowed with --allow-path) by its id.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct FilesTarget {
    pub pane: String,
    pub place: Option<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct FileEntry {
    pub name: String,
    /// dir, file, symlink or other.
    #[serde(rename = "type")]
    pub kind: String,
    /// What a symlink leads to (dir, file, other), when it may be followed.
    #[serde(default)]
    pub target: Option<String>,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub sensitive: bool,
}

impl FileEntry {
    /// A folder, or a symlink to one the server follows.
    pub fn is_dir(&self) -> bool {
        self.kind == "dir" || (self.kind == "symlink" && self.target.as_deref() == Some("dir"))
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FilesTree {
    pub root: String,
    #[serde(default)]
    pub is_repo: bool,
    /// The pane's directory under root, absent at the root.
    #[serde(default)]
    pub dir: Option<String>,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub entries: Vec<FileEntry>,
    /// The folder held more than the server lists (5000).
    #[serde(default)]
    pub truncated: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TextFile {
    pub root: String,
    pub path: String,
    pub size: u64,
    pub text: String,
    #[serde(default)]
    pub encoding: String,
}

/// files/content: a text file (up to 4 MiB, decoded to UTF-8), one the
/// server does not show (binary, too-large, not-regular), or a file that
/// usually holds secrets, asked for without reveal.
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum FileContent {
    Text(TextFile),
    NotShown { path: String, size: u64, reason: String },
    Sensitive { path: String, sensitive: bool },
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct FindResult {
    pub path: String,
    #[serde(default)]
    pub ignored: bool,
    #[serde(default)]
    pub sensitive: bool,
}

/// files/find: the paths that match, best first (at most 200).
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FindResponse {
    pub root: String,
    #[serde(default)]
    pub results: Vec<FindResult>,
    #[serde(default)]
    pub truncated: bool,
    #[serde(default)]
    pub incomplete: bool,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Place {
    pub id: String,
    pub name: String,
    pub path: String,
}

/// files/mentioned: a file the pane's agent named outside its root, opened
/// read only. `place` is the opaque id the read routes (content, raw) take
/// as a Place; `root` its folder, `path` its name there.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct MentionedFile {
    pub place: String,
    pub root: String,
    pub path: String,
}

#[derive(Deserialize)]
struct Places {
    #[serde(default)]
    places: Option<Vec<Place>>,
}

/// Directory names find never searches for ignored files, nor outside a
/// repository: the PWA's default (FIND_EXCLUDES_DEFAULT).
pub const FIND_EXCLUDES: &[&str] =
    &["node_modules", ".venv", "venv", "__pycache__", "dist", "build", "target", ".next", ".nuxt", ".turbo", ".cache", "coverage", "vendor"];

/// The URL of one files route, as the PWA's filesUrl builds it: a list is
/// sent once per value, empty values are left out, place last.
pub fn files_url(target: &FilesTarget, op: &str, params: &[(&str, &str)]) -> String {
    let mut pairs: Vec<(&str, &str)> = params.iter().copied().filter(|(_, v)| !v.is_empty()).collect();
    if let Some(p) = target.place.as_deref().filter(|p| !p.is_empty()) {
        pairs.push(("place", p));
    }
    let qs = query(&pairs);
    let base = format!("/api/mux/panes/{}/files/{op}", segment(&target.pane));
    if qs.is_empty() { base } else { format!("{base}?{qs}") }
}

/// A path under the root joined from its folder and a name ("" is the root).
pub fn join_path(dir: &str, name: &str) -> String {
    if dir.is_empty() { name.to_string() } else { format!("{dir}/{name}") }
}

/// The folder a path is in ("" at the root).
pub fn parent_path(path: &str) -> &str {
    path.rsplit_once('/').map(|(d, _)| d).unwrap_or("")
}

impl Client {
    /// The Places this client may open (none for a view-only one).
    pub async fn places(&self) -> ApiResult<Vec<Place>> {
        let p: Places = self.get("/api/mux/files/places").await?;
        Ok(p.places.unwrap_or_default())
    }

    /// One folder's entries ("" is the root). now: take the pane's root from
    /// where it is now (the user refreshed).
    pub async fn files_tree(&self, target: &FilesTarget, path: &str, now: bool) -> ApiResult<FilesTree> {
        self.get(&files_url(target, "tree", &[("path", path), ("now", if now { "1" } else { "" })])).await
    }

    /// A file's text; reveal: a sensitive one too, the user asked.
    pub async fn file_content(&self, target: &FilesTarget, path: &str, reveal: bool) -> ApiResult<FileContent> {
        self.get(&files_url(target, "content", &[("path", path), ("reveal", if reveal { "1" } else { "" })])).await
    }

    /// Opens a file the pane's agent named (path: absolute, as the agent
    /// wrote it). The server answers only when its own transcript of that
    /// agent holds the path (404 not_mentioned otherwise), as the PWA's
    /// openMentionedFile asks it.
    pub async fn file_mentioned(&self, pane: &str, path: &str) -> ApiResult<MentionedFile> {
        let target = FilesTarget { pane: pane.to_string(), place: None };
        self.send("POST", &files_url(&target, "mentioned", &[]), Some(serde_json::json!({ "path": path }))).await
    }

    /// The files whose path matches q, best first.
    pub async fn find_files(&self, target: &FilesTarget, q: &str) -> ApiResult<FindResponse> {
        let mut params = vec![("q", q)];
        params.extend(FIND_EXCLUDES.iter().map(|e| ("exclude", *e)));
        self.get(&files_url(target, "find", &params)).await
    }

    /// An image's bytes (PNG, JPEG, GIF, WebP; at most 10 MiB) and its type.
    pub async fn file_image(&self, target: &FilesTarget, path: &str, reveal: bool) -> ApiResult<(Vec<u8>, String)> {
        let res = self.request("GET", &files_url(target, "raw", &[("path", path), ("reveal", if reveal { "1" } else { "" })]), None).await?;
        if !(200..300).contains(&res.head.status) {
            let v: serde_json::Value = serde_json::from_slice(&res.body).unwrap_or_default();
            return Err(ApiError {
                status: res.head.status,
                code: v.get("code").and_then(|c| c.as_str()).map(str::to_string),
                message: v.get("error").and_then(|c| c.as_str()).map(str::to_string).unwrap_or_else(|| format!("HTTP {}", res.head.status)),
            });
        }
        let ct = res.head.header("Content-Type").unwrap_or("").split(';').next().unwrap_or("").trim().to_string();
        Ok((res.body, ct))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_urls_as_the_pwa() {
        let t = FilesTarget { pane: "w1:p2".into(), place: None };
        assert_eq!(files_url(&t, "tree", &[("path", ""), ("now", "")]), "/api/mux/panes/w1%3Ap2/files/tree");
        assert_eq!(files_url(&t, "content", &[("path", "src/a b.rs")]), "/api/mux/panes/w1%3Ap2/files/content?path=src%2Fa+b.rs");
        let p = FilesTarget { pane: "%3".into(), place: Some("notes".into()) };
        assert_eq!(files_url(&p, "find", &[("q", "x"), ("exclude", "a"), ("exclude", "b")]), "/api/mux/panes/%253/files/find?q=x&exclude=a&exclude=b&place=notes");
    }

    #[test]
    fn joins_paths() {
        assert_eq!(join_path("", "a"), "a");
        assert_eq!(join_path("a/b", "c"), "a/b/c");
        assert_eq!(parent_path("a/b/c"), "a/b");
        assert_eq!(parent_path("a"), "");
    }

    #[test]
    fn parses_a_tree() {
        let t: FilesTree = serde_json::from_str(
            r#"{"root":"/r","isRepo":true,"path":"","entries":[{"name":"src","type":"dir","size":0,"sensitive":false},{"name":"l","type":"symlink","target":"dir","size":0,"sensitive":false},{"name":".env","type":"file","size":3,"sensitive":true}],"truncated":false}"#,
        )
        .unwrap();
        assert!(t.is_repo && t.entries.len() == 3);
        assert!(t.entries[0].is_dir() && t.entries[1].is_dir() && !t.entries[2].is_dir());
        assert!(t.entries[2].sensitive);
    }

    #[test]
    fn parses_each_content() {
        let c: FileContent = serde_json::from_str(r#"{"root":"/r","path":"a.rs","size":2,"text":"hi","hash":"h","encoding":"utf-8","editable":true}"#).unwrap();
        assert!(matches!(c, FileContent::Text(t) if t.text == "hi"));
        let c: FileContent = serde_json::from_str(r#"{"root":"/r","path":"a.bin","size":9,"previewable":false,"reason":"binary"}"#).unwrap();
        assert!(matches!(c, FileContent::NotShown { reason, size: 9, .. } if reason == "binary"));
        let c: FileContent = serde_json::from_str(r#"{"root":"/r","path":".env","sensitive":true}"#).unwrap();
        assert!(matches!(c, FileContent::Sensitive { .. }));
    }

    #[test]
    fn parses_a_mentioned_file() {
        let m: MentionedFile = serde_json::from_str(r#"{"place":"m-0123","root":"/home/u/notes","path":"r.md"}"#).unwrap();
        assert_eq!(m, MentionedFile { place: "m-0123".into(), root: "/home/u/notes".into(), path: "r.md".into() });
        let t = FilesTarget { pane: "%1".into(), place: None };
        assert_eq!(files_url(&t, "mentioned", &[]), "/api/mux/panes/%251/files/mentioned");
    }

    #[test]
    fn parses_find_and_places() {
        let f: FindResponse = serde_json::from_str(r#"{"root":"/r","isRepo":true,"results":[{"path":"src/main.rs","ignored":false,"sensitive":false}],"truncated":false,"incomplete":true}"#).unwrap();
        assert_eq!(f.results[0].path, "src/main.rs");
        assert!(f.incomplete);
        let p: Places = serde_json::from_str(r#"{"places":[{"id":"p1","name":"notes","path":"/home/u/notes"}]}"#).unwrap();
        assert_eq!(p.places.unwrap()[0].name, "notes");
        let p: Places = serde_json::from_str(r#"{"places":null}"#).unwrap();
        assert!(p.places.is_none());
    }
}

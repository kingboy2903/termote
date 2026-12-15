//! Any folder's sub-folders (GET /api/mux/folders, server/mux_folders.go):
//! what the New tab dialog's start-folder picker browses. Write role only;
//! the server refuses system, secret and git folders and hides them.

use crate::api::{ApiResult, Client};
use crate::http::query;
use serde::Deserialize;

/// One sub-folder; hidden: its name starts with a dot.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct FolderEntry {
    pub name: String,
    pub hidden: bool,
}

/// A folder's listing: the folder as the server resolved it, its parent
/// ("" at a root), the home folder, the roots (["/"], or the drives on
/// Windows) and its sub-folders, visible ones first, each part by name.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct FolderList {
    pub path: String,
    pub parent: String,
    pub home: String,
    pub roots: Vec<String>,
    pub folders: Vec<FolderEntry>,
    pub truncated: bool,
}

/// The route of a folder ("" or "~": home).
pub fn folders_url(path: &str) -> String {
    let path = path.trim();
    if path.is_empty() { "/api/mux/folders".into() } else { format!("/api/mux/folders?{}", query(&[("path", path)])) }
}

impl Client {
    /// The sub-folders of `path` (absolute or ~/…; "" is home).
    pub async fn list_folders(&self, path: &str) -> ApiResult<FolderList> {
        self.get(&folders_url(path)).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_listing_parses() {
        let l: FolderList = serde_json::from_str(
            r#"{"path":"/home/me","parent":"/home","home":"/home/me","roots":["/"],
            "folders":[{"name":"src"},{"name":".config","hidden":true}],"truncated":true,"x":1}"#,
        )
        .unwrap();
        assert_eq!(l.path, "/home/me");
        assert_eq!(l.parent, "/home");
        assert_eq!(l.roots, ["/"]);
        assert_eq!(l.folders[1], FolderEntry { name: ".config".into(), hidden: true });
        assert!(l.truncated && !l.folders[0].hidden);
        let root: FolderList = serde_json::from_str(r#"{"path":"/","parent":"","home":"/root","roots":["/"],"folders":[]}"#).unwrap();
        assert!(root.parent.is_empty() && !root.truncated);
    }

    #[test]
    fn its_url() {
        assert_eq!(folders_url(""), "/api/mux/folders");
        assert_eq!(folders_url(" "), "/api/mux/folders");
        assert!(folders_url("/home/me/a b").starts_with("/api/mux/folders?path=%2Fhome%2Fme%2Fa"));
        assert!(folders_url("C:\\Users").contains("path=C%3A%5CUsers"));
    }
}

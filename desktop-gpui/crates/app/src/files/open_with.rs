//! Files' Open with: a folder or file of the tree opened in Zed or VS Code
//! on this computer, pointed at where it lives. The files are the server's:
//! with the server inside a WSL distro, Zed opens them with `--wsl <distro>`
//! (what its own WSL launcher passes) and VS Code through its WSL remote
//! (`--remote wsl+<distro>`); with the server on this computer, the path as
//! it is. The editor runs from its absolute path with an argv, never a
//! shell; the file itself is never run.

use std::path::{Path, PathBuf};
use termote_client::Target;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Editor {
    Zed,
    VsCode,
}

impl Editor {
    pub const ALL: [Editor; 2] = [Editor::Zed, Editor::VsCode];

    /// The settings' name (settings::DEFAULT_EDITORS); Zed for any other.
    pub fn from_setting(s: &str) -> Editor {
        if s == "vscode" { Editor::VsCode } else { Editor::Zed }
    }

    pub fn label(self) -> &'static str {
        match self {
            Editor::Zed => "Zed",
            Editor::VsCode => "VS Code",
        }
    }

    /// The command's names on PATH, in the order looked for.
    fn names(self) -> &'static [&'static str] {
        match (self, cfg!(windows)) {
            (Editor::Zed, true) => &["zed.exe"],
            (Editor::VsCode, true) => &["code.cmd"],
            // Some Linux packages name Zed's CLI zeditor or zedit.
            (Editor::Zed, false) => &["zed", "zeditor", "zedit"],
            (Editor::VsCode, false) => &["code"],
        }
    }

    /// Where the installers put it when it is not on PATH.
    fn fallbacks(self) -> Vec<PathBuf> {
        let env = |k: &str| std::env::var_os(k).map(PathBuf::from).filter(|p| p.is_absolute());
        let mut out = Vec::new();
        if cfg!(windows) {
            let local = env("LOCALAPPDATA");
            match self {
                Editor::Zed => out.extend(local.map(|l| l.join(r"Programs\Zed\bin\zed.exe"))),
                Editor::VsCode => {
                    out.extend(local.map(|l| l.join(r"Programs\Microsoft VS Code\bin\code.cmd")));
                    out.extend(env("ProgramFiles").map(|p| p.join(r"Microsoft VS Code\bin\code.cmd")));
                }
            }
        } else if cfg!(target_os = "macos") {
            match self {
                Editor::Zed => out.push("/Applications/Zed.app/Contents/MacOS/cli".into()),
                Editor::VsCode => out.push("/Applications/Visual Studio Code.app/Contents/Resources/app/bin/code".into()),
            }
        } else if let Some(home) = env("HOME") {
            match self {
                Editor::Zed => out.push(home.join(".local/bin/zed")),
                Editor::VsCode => out.push("/usr/share/code/bin/code".into()),
            }
        }
        out
    }

    /// The editor's command as an absolute path: on PATH, else where its
    /// installer puts it.
    pub fn find(self) -> Option<PathBuf> {
        let path = std::env::var_os("PATH").unwrap_or_default();
        find_in(self.names(), std::env::split_paths(&path), self.fallbacks())
    }
}

fn find_in(names: &[&str], dirs: impl Iterator<Item = PathBuf>, fallbacks: Vec<PathBuf>) -> Option<PathBuf> {
    dirs.filter(|d| d.is_absolute())
        .flat_map(|d| names.iter().map(move |n| d.join(n)).collect::<Vec<_>>())
        .chain(fallbacks)
        .find(|p| p.is_file())
}

/// Why a folder or file cannot be opened.
#[derive(Debug, PartialEq)]
pub enum Refused {
    /// The path is not one this opens safely (not absolute, a control
    /// character, a name that could read as an option).
    BadPath,
    NotFound(Editor),
    /// Found, but it would not start.
    Failed(Editor),
}

impl Refused {
    pub fn message(&self) -> String {
        match self {
            Refused::BadPath => "This path cannot be opened in an editor.".into(),
            Refused::NotFound(e) => format!("{} not found on PATH.", e.label()),
            Refused::Failed(e) => format!("{} did not start.", e.label()),
        }
    }
}

/// The server's absolute path of a tree row: the listing's root and the
/// row's path under it ("/"-separated), joined with the root's separator.
/// None for a path that leaves the root or holds a control character.
pub fn full_path(root: &str, rel: &str) -> Option<String> {
    if root.is_empty() || rel.chars().any(char::is_control) || rel.split('/').any(|p| p == ".." || p == ".") {
        return None;
    }
    let windows = !root.starts_with('/');
    let sep = if windows { '\\' } else { '/' };
    let base = root.trim_end_matches(['/', '\\']);
    let mut out = if base.is_empty() { String::new() } else { base.to_string() };
    for part in rel.split('/').filter(|p| !p.is_empty()) {
        if windows && part.contains('\\') {
            return None;
        }
        out.push(sep);
        out.push_str(part);
    }
    if out.is_empty() {
        out.push('/');
    } else if windows && out.len() == 2 {
        // "C:" alone is the drive's current folder, not its root.
        out.push('\\');
    }
    checked_path(&out).then_some(out)
}

/// An absolute path an editor reads as a path: a POSIX one ("/…") or a
/// Windows one ("C:\…"), no control character, so never an option.
fn checked_path(p: &str) -> bool {
    if p.chars().any(char::is_control) {
        return false;
    }
    let b = p.as_bytes();
    let windows = b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\';
    p.starts_with('/') || windows
}

/// The arguments after the editor's command that open `path` (on the
/// server's host) from this computer.
pub fn args(editor: Editor, target: &Target, path: &str) -> Result<Vec<String>, Refused> {
    if !checked_path(path) {
        return Err(Refused::BadPath);
    }
    Ok(match (editor, target) {
        // The distro name is checked by Target (letters, digits, . _ -).
        (Editor::Zed, Target::Wsl(d)) => {
            if !path.starts_with('/') {
                return Err(Refused::BadPath);
            }
            vec!["--wsl".into(), d.clone(), path.into()]
        }
        (Editor::VsCode, Target::Wsl(d)) => {
            if !path.starts_with('/') {
                return Err(Refused::BadPath);
            }
            vec!["--remote".into(), format!("wsl+{d}"), path.into()]
        }
        (_, Target::Local) => vec![path.into()],
    })
}

/// Opens `path` in the editor: found on this computer, run with its argv
/// and nothing to read or write; the caller shows a refusal.
pub fn open(editor: Editor, target: &Target, path: &str) -> Result<(), Refused> {
    let argv = args(editor, target, path)?;
    let exe = editor.find().ok_or(Refused::NotFound(editor))?;
    spawn(&exe, &argv).map_err(|e| {
        log::warn!("open with {}: {e}", editor.label());
        Refused::Failed(editor)
    })
}

fn spawn(exe: &Path, argv: &[String]) -> std::io::Result<()> {
    use std::process::{Command, Stdio};
    let mut cmd = Command::new(exe);
    cmd.args(argv).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // code.cmd is a batch file: no console window for it. Rust quotes
        // a batch file's arguments itself, refusing one it cannot.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = cmd.spawn()?;
    // The CLI hands the path to the editor and exits: reap it.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wsl() -> Target {
        Target::Wsl("Ubuntu-26.04".into())
    }

    #[test]
    fn full_paths_join_with_the_roots_separator() {
        assert_eq!(full_path("/home/me/repo", "src/main.rs").as_deref(), Some("/home/me/repo/src/main.rs"));
        assert_eq!(full_path("/home/me/repo/", "").as_deref(), Some("/home/me/repo"));
        assert_eq!(full_path("/", "etc").as_deref(), Some("/etc"));
        assert_eq!(full_path("/", "").as_deref(), Some("/"));
        assert_eq!(full_path(r"C:\Users\me\repo", "src/a b.rs").as_deref(), Some(r"C:\Users\me\repo\src\a b.rs"));
        assert_eq!(full_path(r"C:\", "").as_deref(), Some(r"C:\"));
        assert_eq!(full_path(r"C:\", "x").as_deref(), Some(r"C:\x"));
    }

    #[test]
    fn full_path_refuses_what_could_escape_or_confuse() {
        assert_eq!(full_path("", "a"), None);
        assert_eq!(full_path("/r", "../etc"), None);
        assert_eq!(full_path("/r", "a/./b"), None);
        assert_eq!(full_path("/r", "a\nb"), None);
        assert_eq!(full_path("/r", "a\u{1b}[0m"), None);
        assert_eq!(full_path(r"C:\r", r"a\..\b"), None);
        // A root that is neither POSIX nor Windows absolute.
        assert_eq!(full_path("relative", "a"), None);
        assert_eq!(full_path("-rf", "a"), None);
    }

    #[test]
    fn wsl_target_opens_through_the_editors_wsl_remote() {
        let p = "/home/me/repo/src";
        assert_eq!(args(Editor::Zed, &wsl(), p).unwrap(), ["--wsl", "Ubuntu-26.04", p]);
        assert_eq!(args(Editor::VsCode, &wsl(), p).unwrap(), ["--remote", "wsl+Ubuntu-26.04", p]);
        // A file the same way: the editor opens it in that remote.
        let f = "/home/me/repo/a file.rs";
        assert_eq!(args(Editor::VsCode, &wsl(), f).unwrap(), ["--remote", "wsl+Ubuntu-26.04", f]);
        // A Windows path cannot be in a WSL distro's listing.
        assert_eq!(args(Editor::Zed, &wsl(), r"C:\x"), Err(Refused::BadPath));
    }

    #[test]
    fn local_target_opens_the_path_as_it_is() {
        assert_eq!(args(Editor::Zed, &Target::Local, "/home/me/x").unwrap(), ["/home/me/x"]);
        assert_eq!(args(Editor::VsCode, &Target::Local, r"D:\work\x").unwrap(), [r"D:\work\x"]);
    }

    #[test]
    fn a_path_never_reads_as_an_option() {
        for bad in ["-n", "--wsl", "relative/x", "", "/a\nb", "/a\rb", "/a\0b", "C:x", r"\\server\share"] {
            assert_eq!(args(Editor::Zed, &Target::Local, bad), Err(Refused::BadPath), "{bad:?}");
            assert_eq!(args(Editor::VsCode, &wsl(), bad), Err(Refused::BadPath), "{bad:?}");
        }
    }

    #[test]
    fn editor_setting_defaults_to_zed() {
        assert_eq!(Editor::from_setting("vscode"), Editor::VsCode);
        assert_eq!(Editor::from_setting("zed"), Editor::Zed);
        assert_eq!(Editor::from_setting(""), Editor::Zed);
        assert_eq!(Refused::NotFound(Editor::Zed).message(), "Zed not found on PATH.");
    }

    #[test]
    fn finds_the_first_command_on_path_then_the_fallbacks() {
        let dir = std::env::temp_dir().join(format!("termote-open-with-{}", std::process::id()));
        let (a, b) = (dir.join("a"), dir.join("b"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(b.join("zeditor"), "").unwrap();
        let names = ["zed", "zeditor"];
        assert_eq!(find_in(&names, [a.clone(), b.clone()].into_iter(), vec![]), Some(b.join("zeditor")));
        // A relative PATH entry is never searched.
        assert_eq!(find_in(&names, [PathBuf::from("b")].into_iter(), vec![]), None);
        std::fs::write(a.join("fallback"), "").unwrap();
        assert_eq!(find_in(&names, std::iter::empty(), vec![dir.join("none"), a.join("fallback")]), Some(a.join("fallback")));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

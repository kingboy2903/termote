//! Which Termote the app talks to: the one on this computer, or on Windows
//! the one inside a WSL distro, reached through wsl.exe. Mirrors
//! desktop/internal/core/targets.go.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// One Termote the app can reach.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Target {
    /// This computer's Termote.
    Local,
    /// The Termote inside this WSL distro.
    Wsl(String),
}

/// The shell code that runs a command inside WSL: the command is its $0 and
/// the arguments its "$@", so neither is ever parsed as code. A termote not
/// on the login shell's PATH is run from the install's current version.
const TOOL_SCRIPT: &str = r#"c=$0
if [ "$c" = termote ] && ! command -v termote >/dev/null 2>&1; then
  f=${XDG_DATA_HOME:-$HOME/.local/share}/termote/current/bin/termote
  [ -x "$f" ] && c=$f
fi
exec "$c" "$@""#;

impl Target {
    /// A stable id, used to keep each target's cookies apart.
    pub fn id(&self) -> String {
        match self {
            Target::Local => "local".into(),
            Target::Wsl(d) => format!("wsl:{d}"),
        }
    }

    pub fn from_id(id: &str) -> Option<Target> {
        if id == "local" {
            return Some(Target::Local);
        }
        let d = id.strip_prefix("wsl:")?;
        valid_distro(d).then(|| Target::Wsl(d.to_string()))
    }

    pub fn label(&self) -> String {
        match self {
            Target::Local => "This computer".into(),
            Target::Wsl(d) => format!("WSL: {d}"),
        }
    }

    /// Whether the command runs termote through a shell (inside WSL), so
    /// exit 127 tells that no Termote is installed there.
    pub fn shell(&self) -> bool {
        matches!(self, Target::Wsl(_))
    }

    /// The argv that runs `termote <args>` on the target.
    pub fn command(&self, args: &[&str]) -> Vec<String> {
        let mut argv: Vec<String> = match self {
            Target::Wsl(d) => vec![
                "wsl.exe".into(),
                "-d".into(),
                d.clone(),
                "--exec".into(),
                "/bin/sh".into(),
                "-lc".into(),
                TOOL_SCRIPT.into(),
                "termote".into(),
            ],
            Target::Local => vec![find_termote()],
        };
        argv.extend(args.iter().map(|s| s.to_string()));
        argv
    }
}

fn valid_distro(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// This computer's termote: on PATH, else where the installer puts it.
pub fn find_termote() -> String {
    let exe = if cfg!(windows) { "termote.exe" } else { "termote" };
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            let p = dir.join(exe);
            if p.is_file() {
                return p.to_string_lossy().into_owned();
            }
        }
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    if cfg!(windows) {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            let root = PathBuf::from(local).join("termote");
            if let Ok(v) = std::fs::read_to_string(root.join("current.txt")) {
                let v = v.trim();
                if !v.is_empty() && !v.contains(['/', '\\']) && v != ".." {
                    candidates.push(root.join("versions").join(v).join("bin").join("termote.exe"));
                }
            }
        }
    } else if let Some(home) = std::env::var_os("HOME") {
        let home = PathBuf::from(home);
        let data = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| home.join(".local/share"));
        candidates.push(home.join(".local/bin/termote"));
        candidates.push(data.join("termote/current/bin/termote"));
        candidates.push("/opt/homebrew/bin/termote".into());
        candidates.push("/usr/local/bin/termote".into());
    }
    candidates
        .into_iter()
        .find(|c| c.is_file())
        .map(|c| c.to_string_lossy().into_owned())
        .unwrap_or_else(|| exe.to_string())
}

/// Reads `wsl.exe -l -q`: UTF-16LE unless WSL_UTF8=1 made it UTF-8, one
/// distro per line. Docker Desktop's own distros are left out.
pub fn parse_wsl_list(out: &[u8]) -> Vec<String> {
    let text = if out.len() >= 2 && out.len() % 2 == 0 && out.iter().skip(1).step_by(2).all(|b| *b == 0) {
        let units: Vec<u16> = out.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(out).into_owned()
    };
    text.lines()
        .map(|l| l.trim_matches(|c: char| c.is_whitespace() || c == '\0' || c == '\u{feff}'))
        .filter(|l| valid_distro(l) && !l.starts_with("docker-desktop"))
        .map(str::to_string)
        .collect()
}

/// The targets on this computer: this one, and on Windows each WSL distro.
pub async fn list_targets() -> Vec<Target> {
    let mut targets = vec![Target::Local];
    if cfg!(windows) {
        let mut cmd = async_process::Command::new("wsl.exe");
        cmd.args(["-l", "-q"]);
        crate::link::hide_window(&mut cmd);
        if let Ok(out) = cmd.output().await {
            if out.status.success() {
                targets.extend(parse_wsl_list(&out.stdout).into_iter().map(Target::Wsl));
            }
        }
    }
    targets
}

/// The name this computer's app pairs as: "Desktop GPUI (<host>)".
pub fn device_name() -> String {
    let host = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok())
        // A Mac has neither: its name in Sharing (LocalHostName, no spaces).
        .or_else(|| {
            cfg!(target_os = "macos")
                .then(|| std::process::Command::new("/usr/sbin/scutil").args(["--get", "LocalHostName"]).output().ok())
                .flatten()
                .filter(|o| o.status.success())
                .and_then(|o| String::from_utf8(o.stdout).ok())
        })
        .unwrap_or_default();
    let host: String = host
        .split('.')
        .next()
        .unwrap_or("")
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    let host = host.trim();
    let prefix = "Desktop GPUI";
    let room = 64 - prefix.len() - 3;
    let mut host = host.to_string();
    while host.len() > room {
        host.pop();
    }
    if host.is_empty() { prefix.to_string() } else { format!("{prefix} ({host})") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_round_trip() {
        for t in [Target::Local, Target::Wsl("Ubuntu-24.04".into())] {
            assert_eq!(Target::from_id(&t.id()), Some(t));
        }
        assert_eq!(Target::from_id("wsl:bad name"), None);
    }

    #[test]
    fn wsl_command_keeps_arguments_out_of_the_script() {
        let argv = Target::Wsl("Ubuntu".into()).command(&["desktop-link"]);
        assert_eq!(argv[..4], ["wsl.exe", "-d", "Ubuntu", "--exec"]);
        assert_eq!(argv[7], "termote");
        assert_eq!(argv[8], "desktop-link");
    }

    #[test]
    fn parses_utf16_list() {
        let s = "Ubuntu\r\ndocker-desktop\r\nDebian\r\n";
        let bytes: Vec<u8> = s.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        assert_eq!(parse_wsl_list(&bytes), ["Ubuntu", "Debian"]);
        assert_eq!(parse_wsl_list(b"Arch\n"), ["Arch"]);
    }

    #[test]
    fn device_name_fits() {
        let n = device_name();
        assert!(n.starts_with("Desktop GPUI") && n.len() <= 64);
    }
}

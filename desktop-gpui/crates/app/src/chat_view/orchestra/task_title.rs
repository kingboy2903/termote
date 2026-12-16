//! A background command's title, made readable. The server names a row by
//! the call's description when the agent gave one, else by the command's
//! first line (server/agent_bg_commands.go). A raw command ("cd ~/w/tyd &&
//! cargo test 2>&1 | tail -5") reads badly in a list, so it is summed up
//! ("Run tests (cargo) · in tyd"), and the command itself, its secrets
//! masked, is kept for the row's tooltip. A description is shown as is.

/// The longest summary, in characters.
const SUMMARY_MAX: usize = 60;
/// The longest command a tooltip shows, in characters.
const COMMAND_MAX: usize = 300;

/// What a background task's row shows: its title and, for a command, the
/// command (masked) for the tooltip.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct TaskTitle {
    pub title: String,
    pub command: Option<String>,
}

/// The row's title from the server's: a summary when it is a command.
pub(super) fn task_title(raw: &str) -> TaskTitle {
    let raw = raw.trim();
    if !looks_like_command(raw) {
        return TaskTitle { title: raw.to_string(), command: None };
    }
    TaskTitle { title: command_summary(raw), command: Some(cut(&mask_command(raw), COMMAND_MAX)) }
}

/// Programs a command line starts with (a description starts with a word
/// of prose, usually capitalized: "Run the tests").
const PROGRAMS: &[&str] = &[
    "cd", "for", "while", "until", "if", "cargo", "go", "git", "gh", "make", "pnpm", "npm", "yarn", "bun", "npx", "python", "python3",
    "node", "deno", "curl", "wget", "docker", "podman", "kubectl", "terraform", "aws", "tail", "head", "less", "cat", "grep", "rg",
    "find", "ls", "sleep", "echo", "bash", "sh", "zsh", "timeout", "nohup", "env", "time", "pytest", "uv", "ssh", "scp", "rsync",
    "tmux", "herdr", "termote", "sed", "awk", "jq", "watch", "export", "source", "mkdir", "rm", "cp", "mv", "tee", "xargs", "sudo",
];

/// Whether the server's title is a command line rather than a description.
pub(super) fn looks_like_command(s: &str) -> bool {
    if s.is_empty() {
        return false;
    }
    if ["&&", "||", " | ", "$(", "; ", "`", " > ", "2>&1", " >> "].iter().any(|op| s.contains(op)) {
        return true;
    }
    let first = s.split_whitespace().next().unwrap_or("");
    if is_assignment(first) || first.starts_with('/') || first.starts_with("./") || first.starts_with("~/") || first.starts_with("../") {
        return true;
    }
    PROGRAMS.contains(&first)
}

/// `NAME=value`, a shell assignment.
fn is_assignment(w: &str) -> bool {
    match w.split_once('=') {
        Some((name, _)) => {
            !name.is_empty()
                && name.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        }
        None => false,
    }
}

/// A name whose value is likely a secret.
fn secret_name(name: &str) -> bool {
    let n = name.trim_start_matches('-').to_ascii_uppercase().replace('-', "_");
    ["TOKEN", "SECRET", "PASSWORD", "PASSWD", "PASS", "KEY", "AUTH", "CREDENTIAL", "COOKIE", "SESSION", "SIG"].iter().any(|s| n.contains(s))
}

/// Flags whose next word is a secret.
fn secret_flag(w: &str) -> bool {
    w.starts_with("--") && secret_name(w)
}

/// The command for the tooltip, one line, its secrets replaced by ***:
/// assignments and `--flag=value` of a secret-like name, the word after a
/// secret flag, an Authorization/Cookie header's value, a URL's password
/// and secret query values, and a MySQL-style `-pPASSWORD`.
pub(super) fn mask_command(s: &str) -> String {
    let mysql = s.contains("mysql") || s.contains("mariadb");
    let mut out: Vec<String> = Vec::new();
    let mut mask_next = false;
    let mut in_header = false;
    for w in s.split_whitespace() {
        if in_header {
            let closes = w.ends_with('"') || w.ends_with('\'');
            out.push(if closes { format!("***{}", &w[w.len() - 1..]) } else { "***".into() });
            in_header = !closes;
            continue;
        }
        if mask_next {
            mask_next = false;
            out.push("***".into());
            continue;
        }
        let bare = w.trim_matches(|c| c == '"' || c == '\'').to_ascii_lowercase();
        if ["authorization:", "cookie:", "x-api-key:", "private-token:", "proxy-authorization:"].contains(&bare.as_str()) {
            out.push(w.to_string());
            in_header = true;
            continue;
        }
        if secret_flag(w) && !w.contains('=') {
            out.push(w.to_string());
            mask_next = true;
            continue;
        }
        if mysql && w.starts_with("-p") && w.len() > 2 {
            out.push("-p***".into());
            continue;
        }
        out.push(mask_word(w));
    }
    out.join(" ")
}

/// One word with its secrets masked: `NAME=…`, `--name=…`, a URL's
/// `user:password@` and secret query values.
fn mask_word(w: &str) -> String {
    let mut w = w.to_string();
    if let Some(i) = w.find("://") {
        let rest = &w[i + 3..];
        let host_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        if let Some(at) = rest[..host_end].rfind('@') {
            if rest[..at].contains(':') {
                w = format!("{}://***@{}", &w[..i], &rest[at + 1..]);
            }
        }
    }
    if let Some(q) = w.find('?') {
        let (head, query) = w.split_at(q + 1);
        let masked: Vec<String> = query
            .split('&')
            .map(|p| match p.split_once('=') {
                Some((k, _)) if secret_name(k) => format!("{k}=***"),
                _ => p.to_string(),
            })
            .collect();
        w = format!("{head}{}", masked.join("&"));
    } else if let Some((name, _)) = w.split_once('=') {
        let n = name.trim_start_matches(['"', '\'']);
        if (is_assignment(&format!("{}=", n.trim_start_matches('-'))) || n.starts_with("--")) && secret_name(n) {
            return format!("{name}=***");
        }
    }
    w
}

/// Shell words, quotes removed, split into steps at `&&`, `||`, `;`, `|`
/// and `&` outside quotes and `$( )`.
fn steps(s: &str) -> Vec<Vec<String>> {
    let mut steps: Vec<Vec<String>> = vec![Vec::new()];
    let mut word = String::new();
    let mut has_word = false;
    let (mut single, mut double) = (false, false);
    let mut depth = 0usize;
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    let end_word = |steps: &mut Vec<Vec<String>>, word: &mut String, has_word: &mut bool| {
        if *has_word {
            steps.last_mut().unwrap().push(std::mem::take(word));
            *has_word = false;
        }
    };
    while i < chars.len() {
        let c = chars[i];
        if single {
            if c == '\'' {
                single = false;
            } else {
                word.push(c);
            }
        } else if double {
            if c == '"' {
                double = false;
            } else {
                word.push(c);
            }
        } else if depth > 0 {
            word.push(c);
            if c == '(' {
                depth += 1;
            } else if c == ')' {
                depth -= 1;
            }
        } else {
            match c {
                '\'' => {
                    single = true;
                    has_word = true;
                }
                '"' => {
                    double = true;
                    has_word = true;
                }
                '$' if chars.get(i + 1) == Some(&'(') => {
                    word.push_str("$(");
                    has_word = true;
                    depth = 1;
                    i += 1;
                }
                // 2>&1, &>: part of a redirection, not an operator
                '&' if word.ends_with('>') || chars.get(i + 1) == Some(&'>') => {
                    word.push(c);
                    has_word = true;
                }
                ';' | '|' | '&' | '\n' => {
                    end_word(&mut steps, &mut word, &mut has_word);
                    if matches!(chars.get(i + 1), Some('&') | Some('|')) && c != ';' {
                        i += 1;
                    }
                    if !steps.last().unwrap().is_empty() {
                        steps.push(Vec::new());
                    }
                }
                c if c.is_whitespace() => end_word(&mut steps, &mut word, &mut has_word),
                c => {
                    word.push(c);
                    has_word = true;
                }
            }
        }
        i += 1;
    }
    end_word(&mut steps, &mut word, &mut has_word);
    steps.retain(|s| !s.is_empty());
    steps
}

/// A word's last path component: "/a/b/build.log" → "build.log".
fn base(w: &str) -> &str {
    let w = w.trim_end_matches('/');
    w.rsplit('/').next().unwrap_or(w)
}

/// A step without its redirections, leading assignments, wrappers
/// (nohup, env, time, timeout N, exec, command, sudo) and shell keywords
/// (if, then, do, !, {, ().
fn core(step: &[String]) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    let mut skip_target = false;
    for w in step {
        if skip_target {
            skip_target = false;
            continue;
        }
        let redir = w.trim_start_matches(|c: char| c.is_ascii_digit());
        if redir.starts_with('>') || redir.starts_with('<') || redir.starts_with("&>") {
            // "> file" takes the next word; ">file", "2>&1" don't
            if redir.trim_start_matches(['>', '<', '&']).is_empty() && !redir.contains('&') {
                skip_target = true;
            }
            continue;
        }
        words.push(w.clone());
    }
    loop {
        let Some(first) = words.first() else { break };
        let n = match first.as_str() {
            "if" | "then" | "else" | "elif" | "do" | "!" | "{" | "(" | "nohup" | "env" | "time" | "exec" | "command" | "sudo" => 1,
            "timeout" => {
                // timeout [-k 5s | -s SIG | --flag] DURATION CMD
                let mut n = 1;
                while words.get(n).is_some_and(|w| w.starts_with('-')) {
                    n += if matches!(words[n].as_str(), "-k" | "-s" | "--kill-after" | "--signal") { 2 } else { 1 };
                }
                n + 1
            }
            w if is_assignment(w) => 1,
            _ => 0,
        };
        if n == 0 {
            break;
        }
        words.drain(..n.min(words.len()));
    }
    words
}

/// Steps that set things up rather than do the work.
const SETUP: &[&str] = &[
    "echo", "printf", "sleep", "true", "false", "cd", "export", "set", "unset", "source", ".", ":", "break", "continue", "exit", "wait",
    "clear", "trap", "fi", "done", "}", ")", "then", "else", "mkdir", "local", "read", "shift", "return",
];

/// The summary of a command line, at most SUMMARY_MAX characters.
pub(super) fn command_summary(cmd: &str) -> String {
    let steps = steps(cmd);
    let mut vars: Vec<(String, String)> = Vec::new();
    let mut dir: Option<String> = None;
    // The plain steps, with what the setup ones tell: the folder (cd) and
    // the variables a later step names ($L).
    let mut cores: Vec<Vec<String>> = Vec::new();
    for s in &steps {
        for w in s.iter().take_while(|w| is_assignment(w)) {
            let (k, v) = w.split_once('=').unwrap();
            vars.push((k.to_string(), v.to_string()));
        }
        let c = core(s);
        if c.first().is_some_and(|w| w == "cd") {
            if let Some(d) = c.get(1).filter(|d| !d.starts_with('$') && *d != "-") {
                dir = Some(if d == "~" { "home".into() } else { base(d).to_string() });
            }
            continue;
        }
        if !c.is_empty() {
            cores.push(c);
        }
    }
    let first = steps.first().and_then(|s| core(s).first().cloned()).unwrap_or_default();
    let what = if matches!(first.as_str(), "for" | "while" | "until") {
        loop_summary(&first, &cores, &vars)
    } else {
        main_summary(&cores, &vars, &mut dir)
    };
    let what = if what.is_empty() { first_word_summary(cmd) } else { what };
    let full = match dir {
        Some(d) if !d.is_empty() => format!("{what} · in {d}"),
        _ => what,
    };
    cut(&capitalize(&full), SUMMARY_MAX)
}

/// The first step doing the work, summed up.
fn main_summary(cores: &[Vec<String>], vars: &[(String, String)], dir: &mut Option<String>) -> String {
    let pick = cores.iter().find(|c| !SETUP.contains(&c[0].as_str())).or_else(|| cores.first());
    match pick {
        Some(c) => step_summary(c, vars, dir),
        None => String::new(),
    }
}

/// `for … do BODY done`, `while COND; do BODY done`: what repeats, as
/// "Wait: …" when it sleeps between rounds (a poll), else "Repeat: …".
fn loop_summary(kw: &str, cores: &[Vec<String>], vars: &[(String, String)]) -> String {
    let mut body: Vec<Vec<String>> = Vec::new();
    let mut sleeps = false;
    for (i, c) in cores.iter().enumerate() {
        let mut c = c.clone();
        if i == 0 {
            // the loop's own head: a for's list is not work; a while's
            // condition is
            c.remove(0);
            if kw == "for" {
                continue;
            }
        }
        while c.first().is_some_and(|w| w == "do") {
            c.remove(0);
        }
        if c.is_empty() || c[0] == "done" {
            continue;
        }
        if c[0] == "sleep" {
            sleeps = true;
            continue;
        }
        body.push(c);
    }
    let mut dir = None;
    let inner = main_summary(&body, vars, &mut dir);
    match (sleeps, inner.is_empty()) {
        (_, true) if sleeps => "Wait".into(),
        (_, true) => "Loop".into(),
        (true, false) => format!("Wait: {}", capitalize(&inner)),
        (false, false) => format!("Repeat: {}", capitalize(&inner)),
    }
}

/// The arguments that are not flags, flags' values skipped where known.
fn args(words: &[String], valued: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < words.len() {
        let w = &words[i];
        if w.starts_with('-') {
            if valued.contains(&w.as_str()) {
                i += 1;
            }
        } else {
            out.push(w.clone());
        }
        i += 1;
    }
    out
}

/// A `$NAME` or `${NAME}` word: the variable's value's last component
/// when it is a path and not a secret, else the name.
fn resolve(w: &str, vars: &[(String, String)]) -> String {
    let name = w.trim_start_matches('$').trim_start_matches('{').trim_end_matches('}');
    if w.starts_with('$') {
        if let Some((_, v)) = vars.iter().rev().find(|(k, _)| k == name) {
            if v.contains('/') && !secret_name(name) {
                return base(v).to_string();
            }
        }
        return name.to_string();
    }
    base(w).to_string()
}

/// One step summed up: a known program's verb, else "program arg".
fn step_summary(c: &[String], vars: &[(String, String)], dir: &mut Option<String>) -> String {
    let prog = base(&c[0]).to_string();
    let rest = &c[1..];
    let sub = |valued: &[&str]| args(rest, valued);
    match prog.as_str() {
        "cargo" => {
            let a = sub(&["-p", "--package", "--manifest-path", "--target", "--features", "-j", "--bin", "--test"]);
            match a.first().map(String::as_str) {
                Some("build" | "b") => "Build (cargo)".into(),
                Some("test" | "t" | "nextest") => "Run tests (cargo)".into(),
                Some("check" | "c") => "Check (cargo)".into(),
                Some("clippy") => "Lint (clippy)".into(),
                Some("run" | "r") => "Run (cargo)".into(),
                Some("fmt") => "Format (cargo)".into(),
                Some(s) => format!("cargo {s}"),
                None => "cargo".into(),
            }
        }
        "go" => match sub(&["-run", "-o", "-tags", "-count", "-timeout", "-C"]).first().map(String::as_str) {
            Some("test") => "Run tests (go)".into(),
            Some("build") => "Build (go)".into(),
            Some("vet") => "Vet (go)".into(),
            Some("run") => "Run (go)".into(),
            Some(s) => format!("go {s}"),
            None => "go".into(),
        },
        "pnpm" | "npm" | "yarn" | "bun" => {
            if let Some(i) = rest.iter().position(|w| w == "-C" || w == "--dir" || w == "--prefix") {
                if dir.is_none() {
                    *dir = rest.get(i + 1).map(|d| base(d).to_string());
                }
            }
            let a = sub(&["--filter", "-F", "-C", "--dir", "--prefix", "-w", "--workspace"]);
            let p = prog.as_str();
            match a.first().map(String::as_str) {
                Some("test" | "t") => format!("Run tests ({p})"),
                Some("install" | "i" | "ci" | "add") => format!("Install packages ({p})"),
                Some("build") => format!("Build ({p})"),
                Some("run" | "run-script") => a.get(1).map(|s| format!("Run {s} ({p})")).unwrap_or_else(|| format!("Run ({p})")),
                Some("exec" | "dlx" | "x") => a.get(1).map(|s| format!("Run {}", tool_name(s))).unwrap_or_else(|| p.to_string()),
                Some(s) => format!("Run {s} ({p})"),
                None => p.to_string(),
            }
        }
        "npx" | "bunx" | "uvx" => sub(&["-p", "--package"]).first().map(|s| format!("Run {}", tool_name(s))).unwrap_or_else(|| prog.clone()),
        "make" | "gmake" | "just" => {
            if let Some(i) = rest.iter().position(|w| w == "-C") {
                if dir.is_none() {
                    *dir = rest.get(i + 1).map(|d| base(d).to_string());
                }
            }
            match sub(&["-C", "-f", "-j"]).iter().find(|a| !a.contains('=')) {
                Some(t) => format!("Make {t}"),
                None => "Make".into(),
            }
        }
        "pytest" => "Run tests (pytest)".into(),
        "python" | "python3" | "node" | "deno" | "ruby" | "bash" | "sh" | "zsh" | "uv" => {
            if let Some(i) = rest.iter().position(|w| w == "-c") {
                return match rest.get(i + 1) {
                    Some(inner) if prog.ends_with("sh") => {
                        let mut d = None;
                        let s = main_summary(&steps(inner).iter().map(|s| core(s)).filter(|c| !c.is_empty()).collect::<Vec<_>>(), vars, &mut d);
                        if s.is_empty() { format!("Run {prog} code") } else { s }
                    }
                    _ => format!("Run {prog} code"),
                };
            }
            if let Some(i) = rest.iter().position(|w| w == "-m") {
                return match rest.get(i + 1).map(String::as_str) {
                    Some("pytest") => "Run tests (pytest)".into(),
                    Some(m) => format!("Run {m}"),
                    None => format!("Run {prog}"),
                };
            }
            if prog == "uv" {
                if let Some(pos) = rest.iter().position(|w| w == "run") {
                    let inner: Vec<String> = rest[pos + 1..].to_vec();
                    if !inner.is_empty() {
                        return step_summary(&inner, vars, dir);
                    }
                }
            }
            match sub(&[]).first() {
                Some(script) => format!("Run {}", resolve(script, vars)),
                None => format!("Run {prog}"),
            }
        }
        "git" => {
            if let Some(i) = rest.iter().position(|w| w == "-C") {
                if dir.is_none() {
                    *dir = rest.get(i + 1).map(|d| base(d).to_string());
                }
            }
            let a = sub(&["-C", "-c", "-m", "-b", "-B", "--format", "-n", "--depth"]);
            match a.first().map(String::as_str) {
                Some("clone") => a.get(1).map(|r| format!("Git clone {}", base(r).trim_end_matches(".git"))).unwrap_or_else(|| "Git clone".into()),
                Some(s) => format!("Git {s}"),
                None => "Git".into(),
            }
        }
        "gh" => {
            let a = sub(&["-R", "--repo", "--json", "--jq", "-q", "-t", "--title", "-b", "--body", "-F", "-f", "--interval", "-i"]);
            let words: Vec<&str> = a.iter().map(String::as_str).filter(|w| !w.contains('/') && !w.starts_with('$')).take(3).collect();
            if words.is_empty() { "GitHub".into() } else { format!("GitHub {}", words.join(" ")) }
        }
        "docker" | "podman" => {
            let a = sub(&["-f", "-t", "--tag", "-p", "-v", "-e", "--name", "-w", "--network"]);
            let name = if prog == "docker" { "Docker" } else { "Podman" };
            match (a.first(), a.get(1)) {
                (Some(s), Some(x)) if matches!(s.as_str(), "run" | "pull" | "push" | "logs" | "exec" | "stop" | "rm") => format!("{name} {s} {}", base(x)),
                (Some(s), _) => format!("{name} {s}"),
                _ => name.into(),
            }
        }
        "kubectl" | "terraform" | "helm" => {
            let a = sub(&["-n", "--namespace", "-f", "-o", "--context", "-l", "-var", "-var-file"]);
            let label = match prog.as_str() {
                "terraform" => "Terraform",
                "helm" => "Helm",
                _ => "kubectl",
            };
            let words: Vec<&str> = a.iter().map(String::as_str).take(2).collect();
            if words.is_empty() { label.into() } else { format!("{label} {}", words.join(" ")) }
        }
        "aws" => {
            let a = sub(&["--profile", "--region", "--output", "--query"]);
            let words: Vec<&str> = a.iter().map(String::as_str).filter(|w| !w.contains("://")).take(2).collect();
            if words.is_empty() { "AWS".into() } else { format!("AWS {}", words.join(" ")) }
        }
        "curl" | "wget" | "http" | "xh" => {
            let valued = ["-X", "-H", "-d", "--data", "-o", "-u", "--header", "-w", "-m", "--max-time", "-A", "--connect-timeout"];
            let host = rest.iter().find(|w| w.contains("://")).map(|u| host_of(u)).or_else(|| sub(&valued).first().map(|u| host_of(u)));
            match host {
                Some(h) if !h.is_empty() => format!("Fetch {h}"),
                _ => "Fetch a URL".into(),
            }
        }
        "tail" => {
            let follow = rest.iter().any(|w| w == "-f" || w == "-F" || w == "--follow" || (w.starts_with('-') && !w.starts_with("--") && w.contains('f')));
            let file = sub(&["-n", "-c", "--lines", "--pid", "-s"]).last().map(|f| resolve(f, vars));
            match (follow, file) {
                (true, Some(f)) => format!("Follow {f}"),
                (true, None) => "Follow output".into(),
                (false, Some(f)) => format!("Read the end of {f}"),
                (false, None) => "Read the end".into(),
            }
        }
        "less" | "cat" | "head" | "more" | "bat" => match sub(&["-n", "-c"]).first() {
            Some(f) => format!("Read {}", resolve(f, vars)),
            None => "Read".into(),
        },
        "grep" | "rg" | "ag" | "ack" => match sub(&["-e", "-f", "-g", "--glob", "-t", "--type", "-A", "-B", "-C", "-m", "--max-count"]).first() {
            Some(p) => format!("Search “{}”", cut(p, 24)),
            None => "Search".into(),
        },
        "find" | "fd" => "Find files".into(),
        "ls" | "tree" => match sub(&[]).first() {
            Some(d) => format!("List {}", base(d)),
            None => "List files".into(),
        },
        "ssh" => match sub(&["-p", "-i", "-o", "-l", "-J", "-F"]).first() {
            Some(h) => format!("SSH {}", h.rsplit('@').next().unwrap_or(h)),
            None => "SSH".into(),
        },
        "scp" | "rsync" => format!("Copy files ({prog})"),
        "watch" => {
            let mut i = 0;
            while rest.get(i).is_some_and(|w| w.starts_with('-')) {
                i += if matches!(rest[i].as_str(), "-n" | "--interval") { 2 } else { 1 };
            }
            let inner: Vec<String> = rest.get(i..).map(|r| r.to_vec()).unwrap_or_default();
            if inner.is_empty() { "Watch".into() } else { format!("Repeat: {}", capitalize(&step_summary(&inner, vars, dir))) }
        }
        "sleep" => match rest.first() {
            Some(n) => format!("Wait {n}{}", if n.chars().all(|c| c.is_ascii_digit()) { " s" } else { "" }),
            None => "Wait".into(),
        },
        "tmux" | "herdr" | "termote" | "systemctl" | "brew" | "apt" | "pip" | "pip3" => match sub(&["-L", "-S", "-t", "--session", "-s"]).first() {
            Some(s) => format!("{prog} {s}"),
            None => prog.clone(),
        },
        _ if c[0].contains('/') || c[0].ends_with(".sh") || c[0].ends_with(".py") => format!("Run {}", base(&c[0])),
        _ => match sub(&[]).first() {
            Some(a) => format!("{prog} {}", resolve(a, vars)),
            None => prog.clone(),
        },
    }
}

/// A package's tool name: "dprint@0.60.1" → "dprint", "@scope/x" → "x".
fn tool_name(s: &str) -> String {
    let s = s.strip_prefix('@').map(|r| r.split_once('/').map(|(_, n)| n).unwrap_or(r)).unwrap_or(s);
    s.split('@').next().unwrap_or(s).to_string()
}

/// A URL's host (and port): "https://user:pw@api.x.com:8443/a?b" →
/// "api.x.com:8443".
fn host_of(u: &str) -> String {
    let rest = u.split_once("://").map(|(_, r)| r).unwrap_or(u);
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    host.rsplit('@').next().unwrap_or(host).to_string()
}

/// The first word, when nothing better was found.
fn first_word_summary(cmd: &str) -> String {
    cmd.split_whitespace().next().map(|w| base(w).to_string()).unwrap_or_default()
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// At most `max` characters, "…" at the end when cut.
fn cut(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sum(s: &str) -> String {
        task_title(s).title
    }

    #[test]
    fn screenshot_rows() {
        assert_eq!(sum("cd /home/h2903/w/tyd && cargo test --workspace 2>&1 | tail -5"), "Run tests (cargo) · in tyd");
        assert_eq!(
            sum("L=/tmp/claude-1000/s/1/scratchpad/build.log; ./build-windows.sh --out /mnt/c/x > $L 2>&1; tail -3 $L"),
            "Run build-windows.sh"
        );
        assert_eq!(sum("L=/tmp/claude-1000/s/1/build.log; tail -f $L"), "Follow build.log");
        assert_eq!(
            sum("for i in $(seq 1 60); do curl -s http://127.0.0.1:7680/api/mux/health && break; sleep 5; done"),
            "Wait: Fetch 127.0.0.1:7680"
        );
        assert_eq!(sum("for f in a b c; do gh pr view $f; done"), "Repeat: GitHub pr view");
        assert_eq!(sum("until git fetch origin; do sleep 10; done"), "Wait: Git fetch");
    }

    #[test]
    fn known_programs() {
        assert_eq!(sum("cargo build --release -p termote-gpui"), "Build (cargo)");
        assert_eq!(sum("cargo clippy --workspace"), "Lint (clippy)");
        assert_eq!(sum("cd server && go test ./..."), "Run tests (go) · in server");
        assert_eq!(sum("pnpm --filter termote test:e2e"), "Run test:e2e (pnpm)");
        assert_eq!(sum("pnpm install --frozen-lockfile"), "Install packages (pnpm)");
        assert_eq!(sum("npm run build"), "Run build (npm)");
        assert_eq!(sum("npx --yes dprint@0.60.1 check README.md"), "Run dprint");
        assert_eq!(sum("make -C desktop test-desktop"), "Make test-desktop · in desktop");
        assert_eq!(sum("git -C /home/x/repo fetch -q origin"), "Git fetch · in repo");
        assert_eq!(sum("gh pr checks 36 --watch --repo a/b"), "GitHub pr checks 36");
        assert_eq!(sum("gh run watch 123456 -R kingboy2903/termote"), "GitHub run watch 123456");
        assert_eq!(sum("curl -fsS -H 'Accept: x' https://api.github.com/repos/a/b"), "Fetch api.github.com");
        assert_eq!(sum("./scripts/termote.sh restart"), "Run termote.sh");
        assert_eq!(sum("python3 -m pytest tests/"), "Run tests (pytest)");
        assert_eq!(sum("python3 tools/gen.py --out x"), "Run gen.py");
        assert_eq!(sum("timeout 600 nohup docker build -t app ."), "Docker build");
        assert_eq!(sum("aws s3 ls s3://bucket/path"), "AWS s3 ls");
        assert_eq!(sum("sleep 300"), "Wait 300 s");
        assert_eq!(sum("bash -c 'cd /srv/app && make deploy'"), "Make deploy");
        assert_eq!(sum("watch -n 5 kubectl get pods"), "Repeat: Kubectl get pods");
    }

    #[test]
    fn descriptions_kept() {
        assert_eq!(task_title("Run the server tests"), TaskTitle { title: "Run the server tests".into(), command: None });
        assert_eq!(task_title("Windows build (release)").command, None);
        assert!(!looks_like_command("Build, commit, push"));
        assert!(looks_like_command("cd x && ls"));
        assert!(looks_like_command("FOO=1 make"));
    }

    #[test]
    fn secrets_masked() {
        let t = task_title("GITHUB_TOKEN=ghp_abc123 API_KEY=xyz gh api /user");
        assert_eq!(t.title, "GitHub api");
        let c = t.command.unwrap();
        assert!(!c.contains("ghp_abc123") && !c.contains("xyz"), "{c}");
        assert!(c.starts_with("GITHUB_TOKEN=*** API_KEY=***"), "{c}");
        let c = mask_command("curl -H 'Authorization: Bearer s3cr3t' https://u:pw@h.io/a?token=t0k&x=1 --password hunter2");
        assert!(!c.contains("s3cr3t") && !c.contains(":pw@") && !c.contains("t0k") && !c.contains("hunter2"), "{c}");
        assert!(c.contains("x=1") && c.contains("h.io"), "{c}");
        assert_eq!(mask_command("mysql -uroot -pSecret db"), "mysql -uroot -p*** db");
        assert_eq!(mask_command("deploy --api-key=abc --env prod"), "deploy --api-key=*** --env prod");
        // a summary never shows an assignment's value
        assert_eq!(sum("SECRET=/a/b/c.txt tail -f $SECRET"), "Follow SECRET");
    }

    #[test]
    fn long_input_cut() {
        let long = format!("cd /x && ./{}.sh", "a".repeat(200));
        let t = task_title(&long);
        assert!(t.title.chars().count() <= SUMMARY_MAX && t.title.ends_with('…'), "{}", t.title);
        let huge = format!("echo {} && make", "b ".repeat(400));
        let c = task_title(&huge).command.unwrap();
        assert!(c.chars().count() <= COMMAND_MAX && c.ends_with('…'));
        assert_eq!(task_title(&huge).title, "Make");
    }
}

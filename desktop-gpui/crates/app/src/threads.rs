//! Threads in the Chat (docs/chat-threads.md), without their drawing: what a
//! thread is, where it hangs in an answer, its first message, where its own
//! messages start in a forked conversation, which tabs are threads', and the
//! file that keeps them.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};
use termote_client::types::{Entry, Group, Tab};
use unicode_segmentation::UnicodeSegmentation;

/// The server's limit on a message: 16 KB of UTF-8.
pub const TEXT_LIMIT: usize = 16 * 1024;
/// The quote kept and sent, in characters.
const QUOTE_MAX: usize = 300;
/// Threads kept for one server.
const THREADS_MAX: usize = 300;
/// What ends the first message.
const NOTE: &str =
    "(Side question about the quoted part of your answer. Answer it here. Don't change files or continue earlier work.)";
/// What a thread's tab is called.
pub const TAB_PREFIX: &str = "Thread: ";
/// And how long: in characters of the quote, and in bytes of the whole (the
/// server's limit on a name).
const TAB_QUOTE: usize = 28;
const TAB_BYTES: usize = 64;
/// A pane opened for a thread shows its agent within this, or its tab shows
/// as any other.
pub const FRESH: Duration = Duration::from_secs(60);

/// What the thread's agent knows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// The whole conversation: a fork of the session.
    #[default]
    Fork,
    /// Only the answer: a new agent.
    Answer,
}

/// Where a thread hangs: a block of an answer (markdown::block_texts).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Anchor {
    pub entry: String,
    pub block: usize,
    pub hash: u64,
    pub quote: String,
}

impl Anchor {
    pub fn new(entry: &str, block: usize, text: &str) -> Anchor {
        Anchor { entry: entry.into(), block, hash: hash(text), quote: quote(text) }
    }

    /// The same block, for only the part of its answer selected there (it may
    /// run on into later blocks).
    pub fn selecting(self, selected: &str) -> Anchor {
        Anchor { quote: quote(selected), ..self }
    }

    /// The block it names among the answer's: the one it was made on, else
    /// the same text elsewhere; None: no longer there.
    pub fn place(&self, blocks: &[String]) -> Option<usize> {
        if blocks.get(self.block).is_some_and(|b| hash(b) == self.hash) {
            return Some(self.block);
        }
        blocks.iter().position(|b| hash(b) == self.hash)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Thread {
    pub id: String,
    pub agent: String,
    pub parent_session: String,
    /// The pane the parent conversation was last seen in.
    pub parent_pane: String,
    pub anchor: Anchor,
    pub mode: Mode,
    /// Its agent is the read-only fork this app started, and nothing here
    /// let it edit since. Not saved: after a restart the app can't tell that
    /// it is still that process.
    #[serde(skip)]
    pub read_only: bool,
    /// The thread's own session and pane; empty until started, the pane once
    /// ended too.
    pub session: String,
    pub pane: String,
    /// Its first message's id.
    pub first_id: String,
    /// Questions answered, and when last (Unix seconds).
    pub replies: usize,
    pub last_reply_at: i64,
    /// The last reply the panel showed (SEEN_NONE: it showed, with none yet);
    /// 0: not known, as no reply counts as new.
    pub seen_at: i64,
    pub created_at: i64,
}

/// `seen_at` before any reply.
const SEEN_NONE: i64 = 1;

impl Thread {
    /// The panel shows it as it is now. Returns whether that is news.
    pub fn see(&mut self) -> bool {
        let at = self.last_reply_at.max(SEEN_NONE);
        std::mem::replace(&mut self.seen_at, at) != at
    }

    /// A reply came that the panel has not shown.
    pub fn unseen(&self) -> bool {
        self.seen_at > 0 && self.last_reply_at > self.seen_at
    }

    /// Closing these panes takes its parent conversation away and leaves its
    /// own agent running. `sessions`: the one read in each pane.
    pub fn outlives(&self, closing: &HashSet<String>, sessions: &HashMap<String, String>) -> bool {
        !self.pane.is_empty()
            && !closing.contains(&self.pane)
            && closing.contains(&self.parent_pane)
            && sessions.get(&self.parent_pane).is_none_or(|s| *s == self.parent_session)
    }

    /// Its first message was seen in a session of its own: worth keeping.
    pub fn started(&self) -> bool {
        !self.session.is_empty() && !self.first_id.is_empty()
    }
}

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// FNV-1a of the text with its white space evened out: the same on every
/// build, as the file keeps it.
fn hash(text: &str) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for (i, word) in text.split_whitespace().enumerate() {
        let sep: &[u8] = if i > 0 { b" " } else { b"" };
        for b in sep.iter().chain(word.as_bytes()) {
            h = (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    h
}

fn quote(text: &str) -> String {
    let text = text.trim();
    if text.chars().count() <= QUOTE_MAX {
        return text.to_string();
    }
    let mut out: String = text.chars().take(QUOTE_MAX - 1).collect();
    out.push('…');
    out
}

/// The quote as a markdown quote.
fn quoted(quote: &str) -> String {
    quote.lines().map(|l| if l.is_empty() { ">".into() } else { format!("> {l}") }).collect::<Vec<_>>().join("\n")
}

/// A message box's text with a reply added as a quote, the caret's place on
/// the line after it.
pub fn with_quote(text: &str, reply: &str) -> String {
    let text = text.trim_end();
    let gap = if text.is_empty() { "" } else { "\n\n" };
    format!("{text}{gap}{}\n", quoted(reply.trim()))
}

/// The thread's first message. `answer`: the whole answer, for an agent that
/// has not seen the conversation, cut so that the message still fits. None
/// when the question alone is too long.
pub fn first_message(answer: Option<&str>, quote: &str, question: &str) -> Option<String> {
    let tail = format!("{}\n\n{}\n\n{NOTE}", quoted(quote), question.trim());
    if tail.len() > TEXT_LIMIT {
        return None;
    }
    let Some(answer) = answer.map(str::trim).filter(|a| !a.is_empty()) else { return Some(tail) };
    const HEAD: &str = "An answer from another conversation:\n\n";
    const CUT: &str = "\n\n[…]";
    let room = TEXT_LIMIT.saturating_sub(tail.len() + HEAD.len() + 2);
    if answer.len() <= room {
        return Some(format!("{HEAD}{answer}\n\n{tail}"));
    }
    let Some(mut end) = room.checked_sub(CUT.len()).filter(|n| *n > 0) else { return Some(tail) };
    while !answer.is_char_boundary(end) {
        end -= 1;
    }
    Some(format!("{HEAD}{}{CUT}\n\n{tail}", &answer[..end]))
}

/// The question in a first message: what its bubble shows.
pub fn shown_question(text: &str, quote: &str) -> String {
    let text = text.trim().strip_suffix(NOTE).unwrap_or(text).trim();
    let q = quoted(quote);
    match text.rfind(&q) {
        Some(at) if !q.is_empty() => text[at + q.len()..].trim().to_string(),
        _ => text.to_string(),
    }
}

/// The name of a thread's tab: one line, no tab group ("/"), no unsafe or
/// leading characters the server refuses, cut between characters as the
/// reader sees them.
pub fn tab_name(quote: &str) -> String {
    let clean: String = quote.chars().map(|c| if c.is_control() || matches!(c, '/' | ';') { ' ' } else { c }).collect();
    let line = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut name = TAB_PREFIX.to_string();
    let mut chars = 0;
    for g in line.graphemes(true) {
        chars += g.chars().count();
        if chars > TAB_QUOTE || name.len() + g.len() > TAB_BYTES {
            break;
        }
        name.push_str(g);
    }
    name.truncate(name.trim_end().len());
    name
}

// --- the thread's own messages ------------------------------------------------

/// A message of the user's (an entry of tool results only is the agent's).
fn said(e: &Entry) -> bool {
    e.role == "user" && e.parts.iter().any(|p| p.kind != "tool")
}

pub fn text_of(e: &Entry) -> String {
    e.parts.iter().filter(|p| p.kind == "text").map(|p| p.text.as_str()).collect::<Vec<_>>().join("\n")
}

pub fn even(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What is known of where a thread starts.
#[derive(Clone, Debug, Default)]
pub struct Cut {
    /// The first message's id, once found.
    pub first_id: String,
    /// The ids the parent had just before the fork.
    pub old: HashSet<String>,
    /// A new agent's conversation: nothing comes before the thread.
    pub whole: bool,
    /// The question asked, and what it is about.
    pub question: String,
    pub quote: String,
    /// The message was taken a while ago: in a new agent's conversation the
    /// first message is the thread's, however the agent wrote it down.
    pub settled: bool,
}

#[derive(Debug, PartialEq)]
pub enum Start {
    /// The thread starts at this entry.
    At(usize),
    /// Every entry is the thread's: a long one's newest part.
    All,
    /// Only the parent's messages so far.
    NotYet,
}

/// The start of the question is enough to know it by.
const ASKED_MAX: usize = 200;

impl Cut {
    pub fn find(&self, entries: &[Entry]) -> Start {
        if !self.first_id.is_empty() {
            return entries.iter().position(|e| e.id == self.first_id).map_or(Start::All, Start::At);
        }
        let question = even(&self.question);
        let mut said = (0..entries.len()).filter(|i| said(&entries[*i]));
        let found = if self.whole {
            let own = |i: &usize| even(&text_of(&entries[*i])).contains(&question);
            said.clone().find(own).or_else(|| self.settled.then(|| said.next()).flatten())
        } else {
            // The fork may hold what the parent was told after the ids were
            // read: only a message this app wrote is the thread's.
            let last = entries.iter().rposition(|e| self.old.contains(&e.id));
            let asked = format!("{} {}", even(&quoted(&self.quote)), question.chars().take(ASKED_MAX).collect::<String>());
            let asks = |text: &str| !self.quote.is_empty() && text.contains(asked.trim_end());
            match last {
                Some(last) => said.find(|i| {
                    let text = even(&text_of(&entries[*i]));
                    *i > last && (text.contains(NOTE) || asks(&text))
                }),
                // None of the parent's ids here: its own messages may be,
                // and it may have been a thread. The newest that asks this.
                None => said.filter(|i| asks(&even(&text_of(&entries[*i])))).last(),
            }
        };
        found.map_or(Start::NotYet, Start::At)
    }
}

/// The questions answered among a thread's entries, and when the last answer
/// came.
pub fn replies(entries: &[Entry]) -> (usize, i64) {
    let (mut n, mut at, mut asked) = (0, 0, false);
    for e in entries {
        if said(e) {
            asked = true;
        } else if e.role == "assistant" && e.parts.iter().any(|p| p.kind == "text" && !p.text.trim().is_empty()) {
            n += usize::from(std::mem::take(&mut asked));
            at = crate::ui::parse_time(&e.ts).unwrap_or(at);
        }
    }
    (n, at)
}

impl Thread {
    /// Takes the counts of the entries read: all of the thread's (`whole`),
    /// or its newest ones, which say only "at least". Returns whether
    /// anything changed.
    pub fn count(&mut self, entries: &[Entry], whole: bool) -> bool {
        let (n, at) = replies(entries);
        let next = (if whole { n } else { n.max(self.replies) }, at.max(self.last_reply_at));
        let changed = next != (self.replies, self.last_reply_at);
        (self.replies, self.last_reply_at) = next;
        changed
    }
}

// --- tabs ------------------------------------------------------------------------

/// What is known of the panes, to tell which tabs are surely threads'.
pub struct Known<'a> {
    /// The session read in each pane.
    pub sessions: &'a HashMap<String, String>,
    /// The threads whose pane the server opened for them, and when.
    pub fresh: &'a HashMap<String, Instant>,
    /// The panes on screen, or asked to be.
    pub shown: &'a HashSet<String>,
    pub now: Instant,
}

impl Known<'_> {
    fn runs(&self, pane: &str, session: &str) -> bool {
        !session.is_empty() && self.sessions.get(pane).is_some_and(|s| s == session)
    }

    /// The thread whose agent surely runs in this pane.
    pub fn thread_of<'t>(&self, p: &termote_client::types::Pane, threads: &'t [Thread]) -> Option<&'t Thread> {
        threads.iter().find(|t| {
            let same = p.agent.as_ref().map(|a| a.name.eq_ignore_ascii_case(&t.agent));
            t.pane == p.id
                && match self.fresh.get(&t.id) {
                    Some(at) if self.now.saturating_duration_since(*at) < FRESH => same.unwrap_or(true),
                    // A dialog of the agent's start may hold it longer.
                    Some(_) if !t.started() => same == Some(true),
                    _ => same == Some(true) && self.runs(&p.id, &t.session),
                }
        })
    }
}

/// The tabs left out of the tab bar: (group, tab, thread), each a tab that
/// holds only the pane of a thread whose parent conversation is open in the
/// same workspace. Anything less sure shows.
pub fn hidden_tabs(groups: &[Group], threads: &[Thread], known: &Known) -> Vec<(usize, usize, String)> {
    let mut out = Vec::new();
    if threads.iter().all(|t| t.pane.is_empty()) {
        return out;
    }
    for (gi, g) in groups.iter().enumerate() {
        for (ti, tab) in g.tabs.iter().enumerate() {
            let [p] = tab.panes.as_slice() else { continue };
            if known.shown.contains(&p.id) {
                continue;
            }
            let Some(t) = known.thread_of(p, threads) else { continue };
            let parent = g.tabs.iter().flat_map(|t| &t.panes).any(|p| {
                p.id == t.parent_pane && p.id != t.pane && p.agent.is_some() && known.runs(&p.id, &t.parent_session)
            });
            if parent {
                out.push((gi, ti, t.id.clone()));
            }
        }
    }
    out
}

/// The thread whose panel a pane's tab belongs in, by the rule that leaves it
/// out of the tab bar, whether or not it is on screen: None for any other
/// pane, or with its parent not surely open.
pub fn panel_thread(groups: &[Group], threads: &[Thread], sessions: &HashMap<String, String>, fresh: &HashMap<String, Instant>, pane: &str) -> Option<String> {
    let known = Known { sessions, fresh, shown: &HashSet::new(), now: Instant::now() };
    let of = |(gi, ti, _): &(usize, usize, String)| groups[*gi].tabs[*ti].panes.iter().any(|p| p.id == pane);
    hidden_tabs(groups, threads, &known).into_iter().find(of).map(|(_, _, id)| id)
}

/// Closing the panes in `closing` closes every tab of a group, of which
/// `tabs` are all (hidden ones too).
pub fn closes_all(tabs: &[&Tab], closing: &HashSet<String>) -> bool {
    !tabs.is_empty() && tabs.iter().all(|t| !t.panes.is_empty() && t.panes.iter().all(|p| closing.contains(&p.id)))
}

/// The tab of a group with no other, whose closing closes the group. Never in
/// "Other terminals", which is no workspace.
pub fn only_tab<'a>(groups: &'a [Group], tab: &str) -> Option<&'a Group> {
    groups.iter().find(|g| !g.other && matches!(g.tabs.as_slice(), [t] if t.id == tab))
}

/// The tab a thread's pane is in, in a snapshot just read: None when the pane
/// is gone, an error when it is not surely the thread's. Where a pane is named
/// by its tab's place (psmux), closing one tab may give its name to another:
/// there a pane gone may only have moved, and a thread with no conversation
/// of its own yet has nothing to tell it by.
pub fn tab_to_close<'a>(groups: &'a [Group], t: &Thread) -> Result<Option<&'a Tab>, &'static str> {
    let tabs = || groups.iter().flat_map(|g| &g.tabs);
    let by_place = tabs().any(|t| t.panes.iter().any(|p| p.id == t.id));
    let Some((tab, p)) = tabs().find_map(|tab| tab.panes.iter().find(|p| p.id == t.pane).map(|p| (tab, p))) else {
        return if by_place { Err("its tab has moved. Try again in a moment.") } else { Ok(None) };
    };
    if !p.agent.as_ref().is_some_and(|a| a.name.eq_ignore_ascii_case(&t.agent)) {
        return Err("its agent no longer runs in its tab.");
    }
    if by_place && !t.started() {
        return Err("it has no conversation yet to tell its tab by. Close the tab yourself.");
    }
    Ok(Some(tab))
}

// --- the file ----------------------------------------------------------------------

/// Keeps at most THREADS_MAX: the oldest ended ones go first.
pub fn bound(list: &mut Vec<Thread>) {
    while list.len() > THREADS_MAX {
        let oldest = |ended: bool| {
            list.iter().enumerate().filter(|(_, t)| t.pane.is_empty() || !ended).min_by_key(|(_, t)| t.created_at).map(|(i, _)| i)
        };
        let Some(i) = oldest(true).or_else(|| oldest(false)) else { return };
        list.remove(i);
    }
}

/// threads.json, beside settings.json: every server's threads, read once and
/// then written from memory, off the UI thread, through a temporary file.
/// Another copy of the app may write it too: what it added or changed since
/// is kept, by thread id.
pub mod store {
    use super::{QUOTE_MAX, Thread, bound};
    use serde_json::{Value, json};
    use std::collections::BTreeMap;
    use std::io::Write;
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

    const VERSION: u64 = 1;

    #[derive(Default)]
    struct State {
        read: bool,
        servers: BTreeMap<String, Vec<Thread>>,
        /// `servers` as this app last read or wrote them.
        base: BTreeMap<String, Vec<Thread>>,
        /// A file that could not be read nor copied is left alone.
        keep_file: bool,
        dirty: bool,
        writing: bool,
    }

    pub struct Store {
        dir: PathBuf,
        state: Mutex<State>,
        /// Held while the file is written: one write at a time.
        file: Mutex<()>,
    }

    fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
        m.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The threads of a file, and whether all of it was understood.
    fn parse(bytes: &[u8]) -> (BTreeMap<String, Vec<Thread>>, bool) {
        let v: Value = serde_json::from_slice(bytes).unwrap_or(Value::Null);
        let Some(servers) = v.get("servers").and_then(Value::as_object).filter(|_| v["version"] == json!(VERSION)) else {
            return (BTreeMap::new(), false);
        };
        let mut whole = true;
        let servers = servers
            .iter()
            .map(|(server, list)| {
                let all = list.as_array().map(Vec::as_slice).unwrap_or_default();
                let mut list: Vec<Thread> = all
                    .iter()
                    .filter_map(|t| serde_json::from_value::<Thread>(t.clone()).ok())
                    .filter(|t| t.started() && !t.id.is_empty() && t.anchor.quote.chars().count() <= QUOTE_MAX)
                    .collect();
                whole &= list.len() == all.len();
                bound(&mut list);
                (server.clone(), list)
            })
            .collect();
        (servers, whole)
    }

    /// What to write: this app's threads (`ours`) and those only the file has
    /// (a started thread is never deleted). Of one in both, the file's when
    /// this app has not changed it since `base`.
    fn merge(
        mut ours: BTreeMap<String, Vec<Thread>>,
        base: &BTreeMap<String, Vec<Thread>>,
        file: BTreeMap<String, Vec<Thread>>,
    ) -> BTreeMap<String, Vec<Thread>> {
        for (server, list) in file {
            let was = base.get(&server).map(Vec::as_slice).unwrap_or_default();
            let mine = ours.entry(server).or_default();
            for t in list {
                match mine.iter_mut().find(|m| m.id == t.id) {
                    None => mine.push(t),
                    Some(m) if was.iter().any(|b| b == m) => *m = t,
                    Some(_) => {}
                }
            }
            bound(mine);
        }
        ours
    }

    /// Writes for this user alone (Windows: %APPDATA% is already theirs).
    fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        options.open(path)?.write_all(bytes)
    }

    impl Store {
        pub fn new(dir: PathBuf) -> Arc<Store> {
            Arc::new(Store { dir, state: Mutex::default(), file: Mutex::default() })
        }

        fn path(&self) -> PathBuf {
            self.dir.join("threads.json")
        }

        /// The file's threads. A broken file, or one of a version this build
        /// does not know, is copied aside, for what of it was understood.
        /// None: it could not be read nor copied, and must be left alone.
        fn read_file(&self) -> Option<BTreeMap<String, Vec<Thread>>> {
            let bytes = match std::fs::read(self.path()) {
                Ok(bytes) => bytes,
                Err(e) => return (e.kind() == std::io::ErrorKind::NotFound).then(BTreeMap::new),
            };
            let (servers, whole) = parse(&bytes);
            let aside = || self.dir.join(format!("threads.broken-{}.json", super::now()));
            (whole || write_private(&aside(), &bytes).is_ok()).then_some(servers)
        }

        /// A server's threads; reads the file the first time (not on the UI
        /// thread).
        pub fn load(&self, server: &str) -> Vec<Thread> {
            let mut s = lock(&self.state);
            if !s.read {
                s.read = true;
                match self.read_file() {
                    Some(servers) => (s.base, s.servers) = (servers.clone(), servers),
                    None => s.keep_file = true,
                }
            }
            s.servers.get(server).cloned().unwrap_or_default()
        }

        /// Keeps a server's threads and writes them on a thread of its own.
        pub fn save(self: &Arc<Self>, server: &str, list: Vec<Thread>) {
            {
                let mut s = lock(&self.state);
                if s.servers.get(server).map(Vec::as_slice).unwrap_or_default() == list.as_slice() {
                    return;
                }
                s.servers.insert(server.into(), list);
                s.dirty = true;
                if std::mem::replace(&mut s.writing, true) {
                    return;
                }
            }
            let me = self.clone();
            let spawned = std::thread::Builder::new().name("threads-writer".into()).spawn(move || while me.write_pending() {});
            if spawned.is_err() {
                // No thread: written here rather than lost.
                while self.write_pending() {}
            }
        }

        /// Writes what changed; false when nothing was left to write.
        fn write_pending(&self) -> bool {
            // The file first: whoever holds it writes the newest state.
            let _file = lock(&self.file);
            let (ours, base) = {
                let mut s = lock(&self.state);
                if !std::mem::take(&mut s.dirty) {
                    s.writing = false;
                    return false;
                }
                if s.keep_file {
                    return true;
                }
                (s.servers.clone(), s.base.clone())
            };
            let Some(file) = self.read_file() else { return true };
            let servers = merge(ours.clone(), &base, file);
            let _ = std::fs::create_dir_all(&self.dir);
            let tmp = self.dir.join(format!("threads.json.{}.tmp", std::process::id()));
            let bytes = serde_json::to_vec_pretty(&json!({"version": VERSION, "servers": servers})).unwrap_or_default();
            if write_private(&tmp, &bytes).and_then(|_| std::fs::rename(&tmp, self.path())).is_err() {
                let _ = std::fs::remove_file(&tmp);
            } else {
                lock(&self.state).base = ours;
            }
            true
        }
    }

    /// The app's own store, beside its settings.
    pub fn app() -> Option<&'static Arc<Store>> {
        static STORE: OnceLock<Option<Arc<Store>>> = OnceLock::new();
        STORE.get_or_init(|| crate::settings::config_dir().map(Store::new)).as_ref()
    }

    /// Writes a save still waiting (at quit).
    pub fn flush() {
        if let Some(s) = app() {
            while s.write_pending() {}
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn dir(name: &str) -> PathBuf {
            let d = std::env::temp_dir().join(format!("termote-threads-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            d
        }

        fn thread(id: &str) -> Thread {
            Thread { id: id.into(), session: "s".into(), first_id: "m".into(), ..Default::default() }
        }

        #[test]
        fn saves_each_server_and_reads_it_back() {
            let d = dir("save");
            let s = Store::new(d.clone());
            assert!(s.load("local").is_empty());
            for i in 0..50 {
                s.save("local", vec![Thread { replies: i, ..thread("1") }]);
            }
            s.save("wsl:Ubuntu", vec![thread("w")]);
            while s.write_pending() {}
            let again = Store::new(d.clone());
            assert_eq!(again.load("local"), [Thread { replies: 49, ..thread("1") }]);
            assert_eq!(again.load("wsl:Ubuntu")[0].id, "w");
            let names: Vec<_> = std::fs::read_dir(&d).unwrap().map(|e| e.unwrap().file_name()).collect();
            assert_eq!(names, ["threads.json"]);
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(std::fs::metadata(again.path()).unwrap().permissions().mode() & 0o777, 0o600);
            }
            std::fs::remove_dir_all(&d).unwrap();
        }

        #[test]
        fn two_copies_of_the_app_keep_each_others_threads() {
            let d = dir("two");
            let write = |s: &Arc<Store>, list: Vec<Thread>| {
                s.save("local", list);
                while s.write_pending() {}
            };
            let a = Store::new(d.clone());
            a.load("local");
            write(&a, vec![thread("1")]);
            let b = Store::new(d.clone());
            b.load("local");
            // Each adds one, and b's knows more of the first.
            let one = Thread { replies: 3, ..thread("1") };
            write(&b, vec![one.clone(), thread("b")]);
            write(&a, vec![thread("1"), thread("a")]);
            assert_eq!(Store::new(d.clone()).load("local"), [one, thread("a"), thread("b")]);
            // Changed here since: this app's counts.
            let one = Thread { replies: 4, ..thread("1") };
            write(&a, vec![one.clone(), thread("a")]);
            assert_eq!(Store::new(d.clone()).load("local")[0], one);
            std::fs::remove_dir_all(&d).unwrap();
        }

        #[test]
        fn read_only_is_not_saved() {
            let d = dir("read-only");
            let s = Store::new(d.clone());
            s.save("local", vec![Thread { read_only: true, ..thread("1") }]);
            while s.write_pending() {}
            assert_eq!(Store::new(d.clone()).load("local"), [thread("1")]);
            std::fs::remove_dir_all(&d).unwrap();
        }

        #[test]
        fn a_broken_or_newer_file_is_kept_aside() {
            for text in ["{nope", r#"{"version":9,"servers":{}}"#, r#"{"version":1,"servers":{"a":[{"id":7}]}}"#] {
                let d = dir("broken");
                std::fs::write(d.join("threads.json"), text).unwrap();
                let s = Store::new(d.clone());
                assert!(s.load("a").is_empty());
                let copy = std::fs::read_dir(&d).unwrap().map(|e| e.unwrap().path()).find(|p| p.to_string_lossy().contains("broken-")).unwrap();
                assert_eq!(std::fs::read_to_string(copy).unwrap(), text);
                s.save("a", vec![thread("1")]);
                while s.write_pending() {}
                assert_eq!(Store::new(d.clone()).load("a").len(), 1);
                std::fs::remove_dir_all(&d).unwrap();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use termote_client::types::{Agent, Pane, Part, Tab};

    fn entry(id: &str, role: &str, text: &str) -> Entry {
        let part = Part { kind: "text".into(), text: text.into(), ..Default::default() };
        Entry { id: id.into(), role: role.into(), parts: vec![part], ts: "1970-01-01T00:01:00Z".into(), command: None }
    }

    fn ids(list: &[&str]) -> HashSet<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn an_anchor_finds_its_block() {
        let blocks: Vec<String> = ["Intro", "1. one", "2. two  items"].iter().map(|s| s.to_string()).collect();
        let a = Anchor::new("e", 2, "2. two items");
        assert_eq!(a.place(&blocks), Some(2));
        // The block moved, then went.
        assert_eq!(a.place(&blocks[1..]), Some(1));
        assert_eq!(a.place(&blocks[..2]), None);
        let long = Anchor::new("e", 0, &"é".repeat(400));
        assert_eq!(long.quote.chars().count(), 300);
        assert!(long.quote.ends_with('…'));
    }

    #[test]
    fn a_selection_quotes_its_text_at_its_first_block() {
        let a = Anchor::new("e", 1, "1. one two").selecting("one\ntwo");
        assert_eq!((a.quote.as_str(), a.place(&["Intro".into(), "1. one two".into()])), ("one\ntwo", Some(1)));
        assert_eq!(a.selecting(&"x".repeat(400)).quote.chars().count(), 300);
    }

    #[test]
    fn a_copied_reply_goes_after_what_is_typed() {
        assert_eq!(with_quote("", " Yes.\n\nWait 5 s.\n"), "> Yes.\n>\n> Wait 5 s.\n");
        assert_eq!(with_quote("So:\n", "Yes."), "So:\n\n> Yes.\n");
        assert_eq!(with_quote(&with_quote("", "a"), "b"), "> a\n\n> b\n");
    }

    #[test]
    fn only_a_reply_after_the_last_one_shown_is_new() {
        let mut t = Thread { last_reply_at: 100, ..Default::default() };
        // Saved before replies were noted as seen.
        assert!(!t.unseen());
        assert!(t.see() && !t.see() && !t.unseen());
        t.last_reply_at = 101;
        assert!(t.unseen() && t.see() && !t.unseen());
        // Shown before its first reply.
        let mut t = Thread::default();
        assert!(t.see() && !t.unseen());
        t.last_reply_at = 100;
        assert!(t.unseen());
    }

    #[test]
    fn closing_asks_only_about_threads_it_leaves_running() {
        let t = Thread { parent_pane: "p1".into(), parent_session: "main".into(), pane: "p2".into(), ..Default::default() };
        let main = HashMap::from([("p1".to_string(), "main".to_string())]);
        assert!(t.outlives(&ids(&["p1"]), &main) && t.outlives(&ids(&["p1"]), &HashMap::new()));
        // Another tab; its own closes too; its parent left that pane; ended.
        assert!(!t.outlives(&ids(&["p3"]), &main));
        assert!(!t.outlives(&ids(&["p1", "p2"]), &main));
        assert!(!t.outlives(&ids(&["p1"]), &HashMap::from([("p1".to_string(), "other".to_string())])));
        assert!(!Thread { pane: String::new(), ..t.clone() }.outlives(&ids(&["p1"]), &main));
    }

    #[test]
    fn the_first_message_and_the_question_it_shows() {
        let quote = "2. NULL?\n\n```sql\nselect 1";
        let m = first_message(None, quote, " when?\n\n> not a quote\n").unwrap();
        assert_eq!(m, format!("> 2. NULL?\n>\n> ```sql\n> select 1\n\nwhen?\n\n> not a quote\n\n{NOTE}"));
        assert_eq!(shown_question(&m, quote), "when?\n\n> not a quote");
        let m = first_message(Some("All of it.\n\n> an old quote"), "it", "why?").unwrap();
        assert!(m.starts_with("An answer from another conversation:\n\nAll of it."));
        assert_eq!(shown_question(&m, "it"), "why?");
        // The answer is cut to the limit, never the question.
        let m = first_message(Some(&"é".repeat(TEXT_LIMIT)), "q", "why?").unwrap();
        assert!(m.len() <= TEXT_LIMIT && m.len() > TEXT_LIMIT - 4 && m.contains("[…]") && m.ends_with(NOTE));
        assert_eq!(first_message(None, "q", &"x".repeat(TEXT_LIMIT)), None);
        let full = "x".repeat(TEXT_LIMIT - NOTE.len() - 12);
        assert!(first_message(Some("whole text"), "q", &full).is_some_and(|m| m.len() <= TEXT_LIMIT && !m.contains("whole")));
    }

    #[test]
    fn tab_names_are_plain() {
        assert_eq!(tab_name("2. a/b;\nc"), "Thread: 2. a b c");
        assert_eq!(tab_name(&"x".repeat(99)).len(), TAB_PREFIX.len() + 28);
        assert_eq!(tab_name(""), "Thread:");
        // At most 64 bytes, between characters: 18 of three bytes each.
        assert_eq!(tab_name(&"日本語の質問".repeat(5)), format!("Thread: {}", "日本語の質問".repeat(3)));
        // A decomposed Vietnamese letter keeps its marks.
        let name = tab_name(&"e\u{302}\u{301} ".repeat(20));
        assert_eq!(name, format!("Thread: {}", vec!["e\u{302}\u{301}"; 7].join(" ")));
        // A cut after a space leaves none.
        assert_eq!(tab_name(&format!("{} b", "x".repeat(27))), format!("Thread: {}", "x".repeat(27)));
        // Nothing fits: one letter with more marks than the room.
        assert_eq!(tab_name(&format!("e{}", "\u{301}".repeat(40))), "Thread:");
    }

    #[test]
    fn the_cut_after_the_parents_ids() {
        let cut = Cut { old: ids(&["1", "2"]), quote: "yes".into(), question: "why  so?".into(), settled: true, ..Default::default() };
        let mut e = vec![entry("1", "user", "hi"), entry("2", "assistant", "yes")];
        assert_eq!(cut.find(&e), Start::NotYet);
        // The parent went on between the ids read and the fork, with the
        // same words even: never the thread's, however long it takes.
        e.push(entry("3", "user", "go on, and why so?"));
        assert_eq!(cut.find(&e), Start::NotYet);
        e.push(entry("4", "user", &first_message(None, "yes", "why  so?").unwrap()));
        e.push(entry("5", "user", &first_message(None, "yes", "why  so?").unwrap()));
        assert_eq!(cut.find(&e), Start::At(3));
        // Edited in the terminal before it went: the app's note says whose.
        let edited = Cut { question: "something else".into(), ..cut.clone() };
        assert_eq!(edited.find(&e), Start::At(3));
        // Without the note (cut by the agent), by what it asks.
        e[3] = entry("4", "user", "> yes\n\nwhy so?");
        assert_eq!(cut.find(&e), Start::At(3));
    }

    #[test]
    fn the_cut_with_a_first_id() {
        // The first message's own id decides, whatever was held before.
        let cut = Cut { first_id: "7".into(), old: ids(&["1", "7", "8"]), ..Default::default() };
        let e = [entry("1", "user", "hi"), entry("7", "user", "q"), entry("8", "assistant", "a")];
        assert_eq!(cut.find(&e), Start::At(1));
        // A long thread's newest page.
        assert_eq!(cut.find(&e[2..]), Start::All);
        assert_eq!(cut.find(&[]), Start::All);
    }

    #[test]
    fn the_cut_without_shared_ids() {
        let other = first_message(None, "old", "how?").unwrap();
        let e = [entry("a", "user", &other), entry("b", "assistant", "so"), entry("c", "user", "> so\n\nwhy?")];
        let fork = Cut { old: ids(&["1"]), quote: "so".into(), question: "why?".into(), settled: true, ..Default::default() };
        assert_eq!(fork.find(&e), Start::At(2));
        // Never a guess among what may be the parent's messages.
        assert_eq!(Cut { question: "other".into(), ..fork.clone() }.find(&e), Start::NotYet);
        // A new agent's conversation has nothing to cut.
        let new = Cut { whole: true, question: "other".into(), settled: true, ..Default::default() };
        assert_eq!(new.find(&e), Start::At(0));
        assert_eq!(new.find(&[]), Start::NotYet);
    }

    #[test]
    fn replies_are_questions_answered() {
        let mut tool = entry("t", "user", "");
        tool.parts[0].kind = "tool".into();
        let e = [entry("1", "user", "q"), entry("2", "assistant", "step"), tool, entry("3", "assistant", "done"), entry("4", "user", "more")];
        assert_eq!(replies(&e), (1, 60));
        let mut t = Thread { replies: 5, last_reply_at: 10, ..Default::default() };
        assert!(t.count(&e, false));
        assert_eq!((t.replies, t.last_reply_at), (5, 60));
        assert!(t.count(&e, true) && !t.count(&e, true));
        assert_eq!(t.replies, 1);
    }

    fn tab(panes: &[(&str, Option<&str>)]) -> Tab {
        let pane = |(id, agent): &(&str, Option<&str>)| Pane {
            id: id.to_string(),
            agent: agent.map(|a| Agent { name: a.into(), ..Default::default() }),
            ..Default::default()
        };
        Tab { id: format!("t{}", panes[0].0), panes: panes.iter().map(pane).collect(), ..Default::default() }
    }

    #[test]
    fn a_close_that_takes_every_tab_is_known() {
        let (main, side, two) = (tab(&[("p1", None)]), tab(&[("p2", None)]), tab(&[("p2", None), ("p3", None)]));
        assert!(closes_all(&[&main], &ids(&["p1"])));
        assert!(closes_all(&[&main, &side], &ids(&["p1", "p2"])));
        // A thread left running, another tab, or another pane beside it.
        assert!(!closes_all(&[&main, &side], &ids(&["p1"])));
        assert!(!closes_all(&[&main, &side, &tab(&[("p4", None)])], &ids(&["p1", "p2"])));
        assert!(!closes_all(&[&main, &two], &ids(&["p1", "p2"])));
        assert!(!closes_all(&[], &ids(&["p1"])));

        let group = |tabs: Vec<Tab>, other| Group { id: "g".into(), tabs, other, ..Default::default() };
        assert!(only_tab(&[group(vec![side.clone()], false)], "tp2").is_some());
        assert!(only_tab(&[group(vec![main, side.clone()], false)], "tp2").is_none());
        assert!(only_tab(&[group(vec![side], true)], "tp2").is_none());
    }

    #[test]
    fn only_the_tab_that_surely_runs_the_thread_closes() {
        let new = Thread { agent: "claude".into(), pane: "p2".into(), ..Default::default() };
        let old = Thread { session: "side".into(), first_id: "m".into(), ..new.clone() };
        let groups = |tabs: Vec<Tab>| [Group { tabs, ..Default::default() }];
        let at = |g: &[Group], t: &Thread| tab_to_close(g, t).map(|t| t.map(|t| t.id.clone()));
        let g = groups(vec![tab(&[("p1", Some("claude"))]), tab(&[("p2", Some("Claude"))])]);
        assert_eq!(at(&g, &old), Ok(Some("tp2".into())));
        assert_eq!(at(&g, &new), Ok(Some("tp2".into())));
        // The pane is gone; it runs something else now.
        assert_eq!(at(&g[..0], &old), Ok(None));
        for agent in [None, Some("codex")] {
            assert!(at(&groups(vec![tab(&[("p2", agent)])]), &old).is_err());
        }
        // psmux: a pane is named by its tab's place.
        let place = |id: &str| Tab { id: id.into(), ..tab(&[(id, Some("claude"))]) };
        let g = groups(vec![place("p1"), place("p2")]);
        assert_eq!(at(&g, &old), Ok(Some("p2".into())));
        assert!(at(&g, &new).is_err());
        assert!(at(&groups(vec![place("p1")]), &old).is_err());
    }

    #[test]
    fn only_a_sure_thread_tab_is_hidden() {
        let t = Thread {
            id: "x".into(),
            agent: "claude".into(),
            parent_session: "main".into(),
            parent_pane: "p1".into(),
            pane: "p2".into(),
            session: "side".into(),
            ..Default::default()
        };
        let threads = [t];
        let group = |tabs: Vec<Tab>| Group { id: "g".into(), tabs, ..Default::default() };
        let groups = [group(vec![tab(&[("p1", Some("claude"))]), tab(&[("p2", Some("claude"))])])];
        let map = |l: &[(&str, &str)]| -> HashMap<String, String> { l.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect() };
        let now = Instant::now();
        let none = HashMap::new();
        let hidden = |groups: &[Group], sessions: &[(&str, &str)], fresh: &HashMap<String, Instant>, shown: Option<&str>| {
            hidden_tabs(groups, &threads, &Known { sessions: &map(sessions), fresh, shown: &ids(shown.as_slice()), now }).len()
        };
        let both = [("p1", "main"), ("p2", "side")];
        assert_eq!(hidden(&groups, &both, &none, None), 1);
        // On screen; not read yet; another session in either pane.
        assert_eq!(hidden(&groups, &both, &none, Some("p2")), 0);
        // On screen all the same, its Chat is its panel's, beside its parent.
        let panel = |groups: &[Group], sessions: &[(&str, &str)], pane: &str| panel_thread(groups, &threads, &map(sessions), &none, pane);
        assert_eq!(panel(&groups, &both, "p2").as_deref(), Some("x"));
        // Not the parent's tab, nor where the parent is closed or runs
        // another conversation: that is a tab as any other.
        assert_eq!(panel(&groups, &both, "p1"), None);
        assert_eq!(panel(&[group(vec![tab(&[("p2", Some("claude"))])])], &both, "p2"), None);
        assert_eq!(panel(&groups, &[("p1", "cleared"), ("p2", "side")], "p2"), None);
        assert_eq!(hidden(&groups, &[("p1", "main")], &none, None), 0);
        assert_eq!(hidden(&groups, &[("p1", "main"), ("p2", "other")], &none, None), 0);
        assert_eq!(hidden(&groups, &[("p1", "cleared"), ("p2", "side")], &none, None), 0);
        // The parent's tab closed, or in another workspace.
        assert_eq!(hidden(&[group(vec![tab(&[("p2", Some("claude"))])])], &both, &none, None), 0);
        let apart = [group(vec![tab(&[("p1", Some("claude"))])]), group(vec![tab(&[("p2", Some("claude"))])])];
        assert_eq!(hidden(&apart, &both, &none, None), 0);
        // A pane split off in it, another agent, or the agent gone.
        let parent = || tab(&[("p1", Some("claude"))]);
        assert_eq!(hidden(&[group(vec![parent(), tab(&[("p2", Some("claude")), ("p3", None)])])], &both, &none, None), 0);
        assert_eq!(hidden(&[group(vec![parent(), tab(&[("p2", Some("codex"))])])], &both, &none, None), 0);
        let shell = [group(vec![parent(), tab(&[("p2", None)])])];
        assert_eq!(hidden(&shell, &both, &none, None), 0);
        // Just opened for the thread: no agent or session needed yet.
        let fresh = HashMap::from([("x".to_string(), now)]);
        assert_eq!(hidden(&shell, &[("p1", "main")], &fresh, None), 1);
        assert_eq!(hidden(&groups, &[("p1", "main")], &fresh, None), 1);
        let late = Known { sessions: &map(&both), fresh: &fresh, shown: &HashSet::new(), now: now + FRESH };
        assert!(hidden_tabs(&shell, &threads, &late).is_empty());
    }

    #[test]
    fn the_oldest_ended_threads_go_first() {
        let t = |i: i64, pane: &str| Thread { id: i.to_string(), created_at: i, pane: pane.into(), ..Default::default() };
        let mut l: Vec<Thread> = (0..THREADS_MAX as i64).map(|i| t(i, if i < 2 { "p" } else { "" })).collect();
        l.push(t(900, ""));
        bound(&mut l);
        assert_eq!(l.len(), THREADS_MAX);
        assert!(l.iter().any(|t| t.id == "0") && !l.iter().any(|t| t.id == "2"));
        let mut l: Vec<Thread> = (0..=THREADS_MAX as i64).map(|i| t(i, "p")).collect();
        bound(&mut l);
        assert_eq!((l.len(), l[0].id.as_str()), (THREADS_MAX, "1"));
    }
}

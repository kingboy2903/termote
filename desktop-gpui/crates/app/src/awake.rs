//! Keeping the computer awake while agents work (upstream's Wails app:
//! desktop/internal/core/awake*.go, with #1424's log lines and #1548's
//! pending work). While at least one agent of the server works, the app holds
//! the OS's "no idle sleep": Windows' SetThreadExecutionState(ES_CONTINUOUS |
//! ES_SYSTEM_REQUIRED), macOS's PreventUserIdleSystemSleep assertion. The
//! display may still turn off, and closing a laptop's lid still sleeps it.
//! Elsewhere the app does not run (main.rs), so there is no hold.
//!
//! The count comes from the snapshot the workspace already reads (its poll
//! and the server's events): no timer of its own. Once no agent works, the
//! hold goes on for a bounded while as long as the server says work is about
//! to go on by itself (GET /api/mux/pending-work: a wakeup an agent set, a
//! command in the background, upstream's next job or check). The server is
//! asked only then, at most every ASK_EVERY, and the app alone bounds the
//! hold: PENDING_MOST after the last agent worked, UNTIL_MOST for work with a
//! time of its own (never a check's), whatever the server says. An older
//! server has no such route: no pending work. One that gives no answer twice
//! in a row lets go; once, it only keeps a hold there is.
//!
//! Each hold, each change between holding for agents and for pending work,
//! and each release logs one line (app_log.rs): `awake: holding (2 working,
//! on battery false)`, `awake: holding (pending wakeup, on battery false)`,
//! `awake: let go (noAgents)`. Counts and fixed names only.

use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use termote_client::types::PendingWork;

/// What the OS's tools show for the hold where they show a reason (macOS's
/// pmset -g assertions): fixed, never translated. Windows' execution state
/// carries none.
#[cfg_attr(windows, allow(dead_code))]
pub const REASON: &str = "Termote: coding agents are working";

/// How long the computer is held at most after the last agent worked; for
/// work with a time of its own, until that time but never past UNTIL_MOST.
pub const PENDING_MOST: Duration = Duration::from_secs(60 * 60);
pub const UNTIL_MOST: Duration = Duration::from_secs(65 * 60);
/// The least time between two asks of the server, and how long one may take.
pub const ASK_EVERY: Duration = Duration::from_secs(15);
pub const ASK_TIMEOUT: Duration = Duration::from_secs(3);

/// What the decision rests on, besides the pending work.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Inputs {
    /// Settings: hold while agents work (on by default).
    pub enabled: bool,
    /// Settings: hold on battery too (off by default).
    pub on_battery_too: bool,
    pub on_battery: bool,
    /// The working agents of the last snapshot; None when it could not be read.
    pub working: Option<usize>,
}

/// What the watcher does now (Settings shows it).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    Holding(usize),
    HoldingPending,
    Off,
    Battery,
    NoAgents,
    Unreachable,
    Unsupported,
    Failed,
}

impl State {
    /// The fixed name logged when the app lets go for this.
    fn name(self) -> &'static str {
        match self {
            State::Holding(_) | State::HoldingPending => "holding",
            State::Off => "off",
            State::Battery => "battery",
            State::NoAgents => "noAgents",
            State::Unreachable => "unreachable",
            State::Unsupported => "unsupported",
            State::Failed => "failed",
        }
    }

    /// Settings' line for it.
    pub fn label(self) -> String {
        match self {
            State::Holding(1) => "Keeping this computer awake: 1 agent is working".into(),
            State::Holding(n) => format!("Keeping this computer awake: {n} agents are working"),
            State::HoldingPending => "Keeping this computer awake: more work is about to run".into(),
            State::Off => "Off".into(),
            State::Battery => "Not now: on battery".into(),
            State::NoAgents => "Not now: no agent is working".into(),
            State::Unreachable => "Not now: the server cannot be read".into(),
            State::Unsupported => "This system offers no way to keep it awake".into(),
            State::Failed => "The system refused to keep it awake".into(),
        }
    }
}

/// The server's answers since an agent last worked.
#[derive(Clone, Debug, PartialEq)]
enum Answer {
    /// Not asked yet: a hold there is stays until it answers.
    Awaiting,
    Got(PendingWork),
    /// One ask got no answer; the last answer, if any.
    Missed(Option<PendingWork>),
    /// Two in a row got none.
    Unanswered,
}

/// What the pending work says of the hold.
#[derive(Debug, PartialEq)]
enum Pend {
    None,
    /// It may hold, for this kind of work.
    May(&'static str),
    /// It may keep a hold there is, not start one.
    KeepOnly(&'static str),
    /// It does not hold, for this (logged) reason.
    End(&'static str),
}

/// The OS's "no idle sleep".
pub trait Blocker {
    fn hold(&mut self) -> Result<(), HoldError>;
    fn release(&mut self);
}

#[derive(Debug)]
pub enum HoldError {
    /// No way to hold here (only where the app does not run, and the tests).
    #[cfg_attr(any(windows, target_os = "macos"), allow(dead_code))]
    Unsupported,
    Failed(String),
}

/// Keeps the computer awake for one server's agents.
pub struct Awake {
    blocker: Box<dyn Blocker>,
    held: Option<State>,
    /// Wall time, not Instant: a monotonic clock may stand still while the
    /// computer sleeps.
    worked: Option<SystemTime>,
    answer: Answer,
    asking: bool,
    asked_at: Option<Instant>,
    /// The last hold failed: logged once until one succeeds.
    failed: bool,
    unsupported: bool,
    last: Inputs,
    state: State,
}

impl Awake {
    pub fn new() -> Awake {
        Awake::with(Box::new(OsBlocker { held: false }))
    }

    pub fn with(blocker: Box<dyn Blocker>) -> Awake {
        Awake {
            blocker,
            held: None,
            worked: None,
            answer: Answer::Awaiting,
            asking: false,
            asked_at: None,
            failed: false,
            unsupported: false,
            last: Inputs::default(),
            state: State::NoAgents,
        }
    }

    pub fn state(&self) -> State {
        self.state
    }

    /// Decides with `i` at `now`, holds or lets go, and reports whether the
    /// server is to be asked for pending work now (then `answered` follows).
    pub fn check(&mut self, i: Inputs, now: SystemTime, mono: Instant) -> bool {
        self.last = i;
        if i.working.is_some_and(|n| n > 0) {
            self.worked = Some(now);
            self.answer = Answer::Awaiting;
            self.asked_at = None;
        }
        let pend = if i.working == Some(0) { self.pending(now) } else { Pend::None };
        let (hold, mut state) = match () {
            _ if !i.enabled => (false, State::Off),
            _ if i.on_battery && !i.on_battery_too => (false, State::Battery),
            _ if self.unsupported => (false, State::Unsupported),
            _ => match i.working {
                None => (false, State::Unreachable),
                Some(n) if n > 0 => (true, State::Holding(n)),
                Some(_) => match pend {
                    Pend::May(_) => (true, State::HoldingPending),
                    Pend::KeepOnly(_) if self.held.is_some() => (true, State::HoldingPending),
                    _ => (false, State::NoAgents),
                },
            },
        };
        let kind = match pend {
            Pend::May(k) | Pend::KeepOnly(k) => k,
            _ => "",
        };
        if hold {
            let pending = state == State::HoldingPending;
            match self.held {
                None => match self.blocker.hold() {
                    Ok(()) => {
                        self.failed = false;
                        self.held = Some(state);
                        log_holding(state, kind, i.on_battery);
                    }
                    Err(HoldError::Unsupported) => {
                        self.unsupported = true;
                        state = State::Unsupported;
                    }
                    Err(HoldError::Failed(e)) => {
                        if !self.failed {
                            crate::app_log::line(&format!("awake: hold: {e}"));
                        }
                        self.failed = true;
                        state = State::Failed;
                    }
                },
                Some(was) => {
                    if (was == State::HoldingPending) != pending {
                        log_holding(state, kind, i.on_battery);
                    }
                    self.held = Some(state);
                }
            }
        } else {
            let why = match pend {
                Pend::End(r) if state == State::NoAgents => r,
                _ => state.name(),
            };
            self.let_go(why);
        }
        self.state = state;

        let ask = i.enabled
            && (!i.on_battery || i.on_battery_too)
            && !self.unsupported
            && i.working == Some(0)
            && self.worked.is_some_and(|w| within(w, now, UNTIL_MOST))
            && !self.asking
            && self.asked_at.is_none_or(|a| mono.duration_since(a) >= ASK_EVERY);
        if ask {
            self.asking = true;
            self.asked_at = Some(mono);
        }
        ask
    }

    /// The server's answer to the ask `check` asked for: Some (a 4xx, an
    /// older server's 404 included, is no pending work), or None when it gave
    /// none (unreachable, too slow, a 5xx, unreadable). Decides again, and
    /// reports whether to ask again now (as `check`).
    pub fn answered(&mut self, p: Option<PendingWork>, now: SystemTime, mono: Instant) -> bool {
        self.asking = false;
        self.answer = match (p, std::mem::replace(&mut self.answer, Answer::Awaiting)) {
            (Some(p), _) => Answer::Got(p),
            (None, Answer::Awaiting) => Answer::Missed(None),
            (None, Answer::Got(p)) => Answer::Missed(Some(p)),
            (None, Answer::Missed(_) | Answer::Unanswered) => Answer::Unanswered,
        };
        // The ask was just made (asked_at): this check asks nothing new.
        self.asked_at = self.asked_at.or(Some(mono));
        self.check(self.last, now, mono)
    }

    /// Decides again with the last inputs (a setting changed).
    pub fn recheck(&mut self, enabled: bool, on_battery_too: bool, on_battery: bool, now: SystemTime, mono: Instant) -> bool {
        let i = Inputs { enabled, on_battery_too, on_battery, ..self.last };
        self.check(i, now, mono)
    }

    /// What the pending work says at `now`, while no agent works.
    fn pending(&self, now: SystemTime) -> Pend {
        // With no agent seen working, nothing pending holds (this fork's
        // server has no job dispatcher, upstream's only reason for that).
        let Some(worked) = self.worked else { return Pend::None };
        if !within(worked, now, UNTIL_MOST) {
            return Pend::End("limit");
        }
        let allows = |p: &PendingWork| {
            p.pending
                && (within(worked, now, PENDING_MOST)
                    || p.reason != "check" && p.until.as_deref().and_then(parse_rfc3339).is_some_and(|u| now < u))
        };
        match &self.answer {
            Answer::Awaiting if within(worked, now, PENDING_MOST) => Pend::KeepOnly("asking"),
            Answer::Awaiting => Pend::End("limit"),
            Answer::Got(p) if allows(p) => Pend::May(kind_name(&p.reason)),
            Answer::Got(p) if p.pending => Pend::End("limit"),
            Answer::Got(_) => Pend::None,
            Answer::Missed(last) => {
                let mut p = last.clone().unwrap_or_default();
                p.pending = true;
                if allows(&p) { Pend::KeepOnly("unanswered") } else { Pend::End("limit") }
            }
            Answer::Unanswered => Pend::End("unanswered"),
        }
    }

    fn let_go(&mut self, why: &str) {
        if self.held.take().is_some() {
            self.blocker.release();
            crate::app_log::line(&format!("awake: let go ({why})"));
        }
    }
}

impl Drop for Awake {
    /// The workspace closed (signed out, the link lost, another target).
    fn drop(&mut self) {
        self.let_go("closed");
    }
}

/// now is in [from, from + span): a clock set back before `from` is not.
fn within(from: SystemTime, now: SystemTime, span: Duration) -> bool {
    now >= from && now < from + span
}

/// The server's reason as logged: one of the fixed names, never its text.
fn kind_name(reason: &str) -> &'static str {
    match reason {
        "job" => "job",
        "check" => "check",
        "wakeup" => "wakeup",
        "background" => "background",
        _ => "other",
    }
}

fn log_holding(state: State, kind: &str, on_battery: bool) {
    match state {
        State::Holding(n) => crate::app_log::line(&format!("awake: holding ({n} working, on battery {on_battery})")),
        _ => crate::app_log::line(&format!("awake: holding (pending {kind}, on battery {on_battery})")),
    }
}

/// An RFC 3339 time as the server writes it (2026-12-13T01:46:00Z, with a
/// fraction or an offset too).
pub fn parse_rfc3339(s: &str) -> Option<SystemTime> {
    let b = s.as_bytes();
    if b.len() < 20 || b[4] != b'-' || b[7] != b'-' || !matches!(b[10], b'T' | b't') || b[13] != b':' || b[16] != b':' {
        return None;
    }
    let num = |r: std::ops::Range<usize>| -> Option<i64> {
        let t = s.get(r)?;
        t.bytes().all(|c| c.is_ascii_digit()).then(|| t.parse().ok())?
    };
    let (y, mo, d) = (num(0..4)?, num(5..7)?, num(8..10)?);
    let (h, mi, sec) = (num(11..13)?, num(14..16)?, num(17..19)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || sec > 60 {
        return None;
    }
    let mut rest = &s[19..];
    if let Some(f) = rest.strip_prefix('.') {
        let n = f.bytes().take_while(u8::is_ascii_digit).count();
        if n == 0 {
            return None;
        }
        rest = &f[n..];
    }
    let offset = match rest {
        "Z" | "z" => 0,
        _ => {
            let rb = rest.as_bytes();
            if rb.len() != 6 || !matches!(rb[0], b'+' | b'-') || rb[3] != b':' {
                return None;
            }
            let oh: i64 = rest[1..3].parse().ok()?;
            let om: i64 = rest[4..6].parse().ok()?;
            let o = oh * 3600 + om * 60;
            if rb[0] == b'-' { -o } else { o }
        }
    };
    let days = crate::app_log::days_from_civil(y, mo as u32, d as u32);
    let secs = days * 86_400 + h * 3600 + mi * 60 + sec - offset;
    u64::try_from(secs).ok().map(|s| UNIX_EPOCH + Duration::from_secs(s))
}

// --- the OS's hold ---------------------------------------------------------------

/// How many watchers hold (one per open workspace): the OS hold is taken by
/// the first, given back by the last, and at quit.
static HOLDERS: Mutex<usize> = Mutex::new(0);

struct OsBlocker {
    held: bool,
}

impl Blocker for OsBlocker {
    fn hold(&mut self) -> Result<(), HoldError> {
        if self.held {
            return Ok(());
        }
        let mut n = HOLDERS.lock().unwrap_or_else(|e| e.into_inner());
        if *n == 0 {
            sys::hold()?;
        }
        *n += 1;
        self.held = true;
        Ok(())
    }

    fn release(&mut self) {
        if !std::mem::take(&mut self.held) {
            return;
        }
        let mut n = HOLDERS.lock().unwrap_or_else(|e| e.into_inner());
        if *n == 1 {
            sys::release();
        }
        *n = n.saturating_sub(1);
    }
}

/// The app quits: lets go at once (the OS would at the process's end too),
/// and logs it.
pub fn on_quit() {
    let mut n = HOLDERS.lock().unwrap_or_else(|e| e.into_inner());
    if *n > 0 {
        sys::release();
        *n = 0;
        crate::app_log::line("awake: let go (quit)");
    }
}

/// Whether the computer runs on battery: false when it cannot tell.
pub fn on_battery() -> bool {
    sys::on_battery().unwrap_or(false)
}

/// Windows: the calling thread's execution state, set and cleared on the UI
/// thread (every check runs there). ES_SYSTEM_REQUIRED keeps the system from
/// sleeping while idle; the display may still turn off (no
/// ES_DISPLAY_REQUIRED). powercfg /requests shows the process.
#[cfg(windows)]
mod sys {
    use super::HoldError;

    const ES_CONTINUOUS: u32 = 0x8000_0000;
    const ES_SYSTEM_REQUIRED: u32 = 0x0000_0001;

    /// SYSTEM_POWER_STATUS.
    #[repr(C)]
    #[derive(Default)]
    struct SystemPowerStatus {
        ac_line_status: u8,
        battery_flag: u8,
        battery_life_percent: u8,
        system_status_flag: u8,
        battery_life_time: u32,
        battery_full_life_time: u32,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetThreadExecutionState(flags: u32) -> u32;
        fn GetSystemPowerStatus(status: *mut SystemPowerStatus) -> i32;
    }

    pub fn hold() -> Result<(), HoldError> {
        // SAFETY: plain flags, no pointers.
        if unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) } == 0 {
            return Err(HoldError::Failed(format!("SetThreadExecutionState: {}", std::io::Error::last_os_error())));
        }
        Ok(())
    }

    pub fn release() {
        // SAFETY: plain flags, no pointers.
        unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
    }

    /// ACLineStatus: 0 on battery, 1 plugged in, 255 unknown.
    pub fn on_battery() -> Option<bool> {
        let mut s = SystemPowerStatus::default();
        // SAFETY: s is a SYSTEM_POWER_STATUS the call fills.
        if unsafe { GetSystemPowerStatus(&mut s) } == 0 {
            return None;
        }
        match s.ac_line_status {
            0 => Some(true),
            1 => Some(false),
            _ => None,
        }
    }
}

/// macOS: an IOKit assertion of type PreventUserIdleSystemSleep, named
/// REASON: the system does not sleep while idle, the display may. It belongs
/// to the process and ends with it; pmset -g assertions shows it.
#[cfg(target_os = "macos")]
mod sys {
    use super::HoldError;
    use std::ffi::{CString, c_char, c_void};
    use std::sync::Mutex;

    type CFStringRef = *const c_void;
    type CFTypeRef = *const c_void;
    const UTF8: u32 = 0x0800_0100;
    const LEVEL_ON: u32 = 255;

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFStringCreateWithCString(alloc: *const c_void, s: *const c_char, encoding: u32) -> CFStringRef;
        fn CFStringGetCString(s: CFStringRef, buf: *mut c_char, size: isize, encoding: u32) -> u8;
        fn CFRelease(cf: CFTypeRef);
    }

    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        fn IOPMAssertionCreateWithName(kind: CFStringRef, level: u32, name: CFStringRef, id: *mut u32) -> i32;
        fn IOPMAssertionRelease(id: u32) -> i32;
        fn IOPSCopyPowerSourcesInfo() -> CFTypeRef;
        fn IOPSGetProvidingPowerSourceType(info: CFTypeRef) -> CFStringRef;
    }

    static ID: Mutex<Option<u32>> = Mutex::new(None);

    fn cf(s: &str) -> CFStringRef {
        let c = CString::new(s).unwrap_or_default();
        // SAFETY: a NUL-ended UTF-8 string; the result is released by the caller.
        unsafe { CFStringCreateWithCString(std::ptr::null(), c.as_ptr(), UTF8) }
    }

    pub fn hold() -> Result<(), HoldError> {
        let mut held = ID.lock().unwrap_or_else(|e| e.into_inner());
        if held.is_some() {
            return Ok(());
        }
        let (kind, name) = (cf("PreventUserIdleSystemSleep"), cf(super::REASON));
        if kind.is_null() || name.is_null() {
            // SAFETY: only the strings made above.
            unsafe {
                if !kind.is_null() {
                    CFRelease(kind);
                }
                if !name.is_null() {
                    CFRelease(name);
                }
            }
            return Err(HoldError::Failed("CFStringCreateWithCString".into()));
        }
        let mut id = 0u32;
        // SAFETY: two CFStrings and an out pointer to a u32.
        let rc = unsafe { IOPMAssertionCreateWithName(kind, LEVEL_ON, name, &mut id) };
        // SAFETY: created above, not used after.
        unsafe {
            CFRelease(kind);
            CFRelease(name);
        }
        if rc != 0 {
            return Err(HoldError::Failed(format!("IOPMAssertionCreateWithName: 0x{:x}", rc as u32)));
        }
        *held = Some(id);
        Ok(())
    }

    pub fn release() {
        if let Some(id) = ID.lock().unwrap_or_else(|e| e.into_inner()).take() {
            // SAFETY: an assertion this process created.
            unsafe { IOPMAssertionRelease(id) };
        }
    }

    /// The providing power source: AC Power, Battery Power or UPS Power.
    pub fn on_battery() -> Option<bool> {
        // SAFETY: info is released below; the type string is not owned (Get rule).
        unsafe {
            let info = IOPSCopyPowerSourcesInfo();
            if info.is_null() {
                return None;
            }
            let kind = IOPSGetProvidingPowerSourceType(info);
            let mut buf = [0 as c_char; 64];
            let ok = !kind.is_null() && CFStringGetCString(kind, buf.as_mut_ptr(), buf.len() as isize, UTF8) != 0;
            CFRelease(info);
            if !ok {
                return None;
            }
            match std::ffi::CStr::from_ptr(buf.as_ptr()).to_str().ok()? {
                "AC Power" => Some(false),
                "Battery Power" | "UPS Power" => Some(true),
                _ => None,
            }
        }
    }
}

/// Elsewhere the app does not run (main.rs): no way to hold.
#[cfg(not(any(windows, target_os = "macos")))]
mod sys {
    use super::HoldError;

    pub fn hold() -> Result<(), HoldError> {
        Err(HoldError::Unsupported)
    }

    pub fn release() {}

    pub fn on_battery() -> Option<bool> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[derive(Clone, Default)]
    struct Fake {
        log: Rc<RefCell<Vec<&'static str>>>,
        fail: Option<bool>,
    }

    impl Blocker for Fake {
        fn hold(&mut self) -> Result<(), HoldError> {
            match self.fail {
                Some(true) => Err(HoldError::Unsupported),
                Some(false) => Err(HoldError::Failed("no".into())),
                None => {
                    self.log.borrow_mut().push("hold");
                    Ok(())
                }
            }
        }
        fn release(&mut self) {
            self.log.borrow_mut().push("release");
        }
    }

    fn on(working: Option<usize>) -> Inputs {
        Inputs { enabled: true, on_battery_too: false, on_battery: false, working }
    }

    fn pend(reason: &str, until: Option<&str>) -> Option<PendingWork> {
        Some(PendingWork { pending: true, reason: reason.into(), until: until.map(Into::into) })
    }

    struct T {
        a: Awake,
        log: Rc<RefCell<Vec<&'static str>>>,
        now: SystemTime,
        mono: Instant,
    }

    impl T {
        fn new() -> T {
            let f = Fake::default();
            let log = f.log.clone();
            T { a: Awake::with(Box::new(f)), log, now: UNIX_EPOCH + Duration::from_secs(1_800_000_000), mono: Instant::now() }
        }
        fn at(&mut self, d: Duration) {
            self.now += d;
            self.mono += d;
        }
        fn check(&mut self, i: Inputs) -> bool {
            self.a.check(i, self.now, self.mono)
        }
        /// The answer; whether it asks again at once (only when it came
        /// ASK_EVERY after its ask, which the timeout rules out).
        fn answer(&mut self, p: Option<PendingWork>) -> bool {
            self.a.answered(p, self.now, self.mono)
        }
        fn log(&self) -> Vec<&'static str> {
            self.log.borrow().clone()
        }
    }

    #[test]
    fn holds_while_working_and_lets_go() {
        let mut t = T::new();
        assert!(!t.check(on(Some(0))), "no agent worked yet: no ask");
        assert_eq!(t.a.state(), State::NoAgents);
        assert!(t.log().is_empty());
        t.check(on(Some(2)));
        assert_eq!(t.a.state(), State::Holding(2));
        t.check(on(Some(1)));
        assert_eq!(t.log(), ["hold"], "held once");
        // None works: kept until the server answers.
        assert!(t.check(on(Some(0))));
        assert_eq!(t.a.state(), State::HoldingPending);
        assert!(!t.check(on(Some(0))), "one ask at a time");
        // An older server: 404 is no pending work.
        assert!(!t.answer(Some(PendingWork::default())), "an answer asks nothing at once");
        assert_eq!(t.a.state(), State::NoAgents);
        assert_eq!(t.log(), ["hold", "release"]);
    }

    #[test]
    fn settings_and_battery() {
        let mut t = T::new();
        t.check(on(Some(1)));
        t.check(Inputs { on_battery: true, ..on(Some(1)) });
        assert_eq!(t.a.state(), State::Battery);
        t.check(Inputs { on_battery: true, on_battery_too: true, ..on(Some(1)) });
        assert_eq!(t.a.state(), State::Holding(1));
        t.check(Inputs { enabled: false, ..on(Some(1)) });
        assert_eq!(t.a.state(), State::Off);
        assert!(!t.a.recheck(true, false, false, t.now, t.mono));
        assert_eq!(t.a.state(), State::Holding(1));
        assert_eq!(t.log(), ["hold", "release", "hold", "release", "hold"]);
        t.check(on(None));
        assert_eq!(t.a.state(), State::Unreachable);
    }

    #[test]
    fn pending_work_holds_within_bounds() {
        let mut t = T::new();
        t.check(on(Some(1)));
        assert!(t.check(on(Some(0))));
        t.answer(pend("background", None));
        assert_eq!(t.a.state(), State::HoldingPending);
        // No new ask before ASK_EVERY.
        t.at(Duration::from_secs(5));
        assert!(!t.check(on(Some(0))));
        t.at(ASK_EVERY);
        assert!(t.check(on(Some(0))));
        t.answer(pend("background", None));
        // Past PENDING_MOST, a background command no longer holds.
        t.at(PENDING_MOST);
        t.check(on(Some(0)));
        assert_eq!(t.a.state(), State::NoAgents);
        assert_eq!(t.log(), ["hold", "release"]);
    }

    #[test]
    fn a_wakeup_holds_to_its_time_but_not_past_until_most() {
        let mut t = T::new();
        let start = t.now;
        t.check(on(Some(1)));
        t.check(on(Some(0)));
        let until = crate::app_log::utc(start + Duration::from_secs(63 * 60));
        t.answer(pend("wakeup", Some(&until)));
        t.at(Duration::from_secs(61 * 60));
        t.check(on(Some(0)));
        assert_eq!(t.a.state(), State::HoldingPending, "until its time");
        t.answer(pend("wakeup", Some(&until)));
        t.at(Duration::from_secs(2 * 60));
        t.check(on(Some(0)));
        assert_eq!(t.a.state(), State::NoAgents, "its time is over");
        // A check's time does not stretch the bound.
        let mut t = T::new();
        t.check(on(Some(1)));
        t.check(on(Some(0)));
        let far = crate::app_log::utc(t.now + Duration::from_secs(64 * 60));
        t.at(Duration::from_secs(61 * 60));
        t.answer(pend("check", Some(&far)));
        assert_eq!(t.a.state(), State::NoAgents);
        // Nothing past UNTIL_MOST, whatever the server says.
        let mut t = T::new();
        t.check(on(Some(1)));
        t.check(on(Some(0)));
        let later = crate::app_log::utc(t.now + Duration::from_secs(5 * 3600));
        t.at(UNTIL_MOST);
        t.answer(pend("wakeup", Some(&later)));
        assert_eq!(t.a.state(), State::NoAgents);
        assert!(!t.check(on(Some(0))), "no ask past the bound");
    }

    #[test]
    fn no_answer_keeps_once_then_lets_go() {
        let mut t = T::new();
        t.check(on(Some(1)));
        t.check(on(Some(0)));
        t.answer(pend("background", None));
        t.at(ASK_EVERY);
        assert!(t.check(on(Some(0))));
        t.answer(None);
        assert_eq!(t.a.state(), State::HoldingPending);
        t.at(ASK_EVERY);
        assert!(t.check(on(Some(0))));
        t.answer(None);
        assert_eq!(t.a.state(), State::NoAgents);
        assert_eq!(t.log(), ["hold", "release"]);
        // An answer may hold again.
        t.at(ASK_EVERY);
        assert!(t.check(on(Some(0))));
        t.answer(pend("background", None));
        assert_eq!(t.a.state(), State::HoldingPending);
    }

    #[test]
    fn a_miss_does_not_start_a_hold() {
        let mut t = T::new();
        t.check(Inputs { on_battery: true, ..on(Some(1)) });
        assert!(t.log().is_empty());
        t.check(on(Some(0)));
        t.answer(None);
        assert_eq!(t.a.state(), State::NoAgents);
        assert!(t.log().is_empty());
    }

    #[test]
    fn unsupported_and_failed() {
        let mut a = Awake::with(Box::new(Fake { fail: Some(true), ..Default::default() }));
        let now = SystemTime::now();
        a.check(on(Some(1)), now, Instant::now());
        assert_eq!(a.state(), State::Unsupported);
        assert!(!a.check(on(Some(0)), now, Instant::now()), "nothing asked");
        let mut a = Awake::with(Box::new(Fake { fail: Some(false), ..Default::default() }));
        a.check(on(Some(1)), now, Instant::now());
        assert_eq!(a.state(), State::Failed);
    }

    #[test]
    fn drop_lets_go() {
        let f = Fake::default();
        let log = f.log.clone();
        let mut a = Awake::with(Box::new(f));
        a.check(on(Some(1)), SystemTime::now(), Instant::now());
        drop(a);
        assert_eq!(*log.borrow(), ["hold", "release"]);
    }

    #[test]
    fn rfc3339() {
        let t = |s| parse_rfc3339(s).map(crate::app_log::utc);
        assert_eq!(t("2026-12-13T01:46:00Z").as_deref(), Some("2026-12-13T01:46:00Z"));
        assert_eq!(t("2026-12-13T01:46:00.123456789Z").as_deref(), Some("2026-12-13T01:46:00Z"));
        assert_eq!(t("2026-12-13T08:46:00+07:00").as_deref(), Some("2026-12-13T01:46:00Z"));
        for bad in ["", "2026-12-13", "2026-13-13T01:46:00Z", "2026-12-13T01:46:00", "2026-12-13T01:46:00.Z", "x026-12-13T01:46:00Z"] {
            assert_eq!(parse_rfc3339(bad), None, "{bad}");
        }
    }

    #[test]
    fn os_holders_count() {
        // Linux test host: sys::hold is unsupported, the count stays 0.
        let mut b = OsBlocker { held: false };
        assert!(matches!(b.hold(), Err(HoldError::Unsupported)) || cfg!(any(windows, target_os = "macos")));
        b.release();
        assert_eq!(*HOLDERS.lock().unwrap(), 0);
    }
}

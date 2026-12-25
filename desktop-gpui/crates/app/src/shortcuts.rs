//! The app's shortcuts, which Settings → Shortcuts lists and changes: each
//! one's default keys, the keys a user picked instead (saved in the
//! settings file as `shortcuts`, id → keys), the checks a new key goes
//! through, and the keymap built from them (bound again at each change).
//!
//! Keys are written as GPUI writes them, in one order: "ctrl-alt-cmd-shift-
//! key" ("ctrl-shift-w", "cmd-,", "ctrl--" for Ctrl+-). A user's pick is one
//! key and replaces all of the shortcut's defaults; Reset brings them back.

use crate::actions::*;
use gpui::{App, KeyBinding, Keystroke};
use std::collections::BTreeMap;

const MAC: bool = cfg!(target_os = "macos");

/// The key context of the app's own keys, everywhere in the window.
const WORKSPACE: Option<&str> = Some("Workspace");
/// Keys the terminal takes (its copy, paste and scrolling).
const TERMINAL: Option<&str> = Some("Terminal");

pub struct Shortcut {
    pub id: &'static str,
    pub name: &'static str,
    /// The key context the keys work in (None: the whole app).
    pub context: Option<&'static str>,
    pub defaults: &'static [&'static str],
}

/// `other` everywhere but macOS, where the app's keys use Cmd.
fn pick(other: &'static [&'static str], mac: &'static [&'static str]) -> &'static [&'static str] {
    if MAC { mac } else { other }
}

fn s(id: &'static str, name: &'static str, context: Option<&'static str>, defaults: &'static [&'static str]) -> Shortcut {
    Shortcut { id, name, context, defaults }
}

/// Every shortcut Settings lists, in its order. The Mac's own Cmd+T, Cmd+W,
/// Cmd+Shift+] and Cmd+Shift+[ are extra defaults of their shortcut.
pub fn all() -> Vec<Shortcut> {
    vec![
        s("new_tab", "New tab", WORKSPACE, pick(&["ctrl-shift-t"], &["cmd-shift-t", "cmd-t"])),
        s("close_tab", "Close tab", WORKSPACE, pick(&["ctrl-shift-w"], &["cmd-shift-w", "cmd-w"])),
        s("next_tab", "Next tab", WORKSPACE, pick(&["ctrl-tab"], &["ctrl-tab", "cmd-shift-]"])),
        s("prev_tab", "Previous tab", WORKSPACE, pick(&["ctrl-shift-tab"], &["ctrl-shift-tab", "cmd-shift-["])),
        s("split_right", "Split right", WORKSPACE, pick(&["ctrl-shift-d"], &["cmd-shift-d"])),
        s("split_down", "Split down", WORKSPACE, pick(&["ctrl-shift-e"], &["cmd-shift-e"])),
        s("zoom_pane", "Zoom the pane", WORKSPACE, pick(&["ctrl-shift-z"], &["cmd-shift-z"])),
        s("close_pane", "Close the pane", WORKSPACE, pick(&["ctrl-shift-x"], &["cmd-shift-x"])),
        s("toggle_sidebar", "Show or hide the sidebar", WORKSPACE, pick(&["ctrl-shift-b"], &["cmd-shift-b"])),
        s("settings", "Settings", WORKSPACE, pick(&["ctrl-,"], &["cmd-,"])),
        s("font_bigger", "Terminal font bigger", WORKSPACE, pick(&["ctrl-=", "ctrl-shift-="], &["cmd-=", "cmd-shift-="])),
        s("font_smaller", "Terminal font smaller", WORKSPACE, pick(&["ctrl--"], &["cmd--"])),
        s("font_reset", "Terminal font back to its size", WORKSPACE, pick(&["ctrl-0"], &["cmd-0"])),
        s("reconnect", "Reconnect the terminal", WORKSPACE, pick(&["ctrl-shift-r"], &["cmd-shift-r"])),
        s("refresh", "Refresh", Some("Workspace && !Terminal"), &["f5"]),
        s("copy", "Copy in the terminal", TERMINAL, pick(&["ctrl-shift-c"], &["cmd-c"])),
        s("paste", "Paste in the terminal", TERMINAL, pick(&["ctrl-shift-v"], &["cmd-v"])),
        s("scroll_up", "Scroll the terminal up", TERMINAL, &["shift-pageup"]),
        s("scroll_down", "Scroll the terminal down", TERMINAL, &["shift-pagedown"]),
        s("quit", "Quit", None, pick(&["alt-f4"], &["cmd-q"])),
        // No key until the user gives it one.
        s("copy_pane_link", "Copy link to this pane", WORKSPACE, &[]),
    ]
}

pub fn find(id: &str) -> Option<Shortcut> {
    all().into_iter().find(|s| s.id == id)
}

/// The keys a shortcut has now: the user's pick, else its defaults.
pub fn keys_of(s: &Shortcut, custom: &BTreeMap<String, String>) -> Vec<String> {
    match custom.get(s.id) {
        Some(k) => vec![k.clone()],
        None => s.defaults.iter().map(|k| k.to_string()).collect(),
    }
}

/// A key's modifiers and key, from its written form.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
struct Mods {
    ctrl: bool,
    alt: bool,
    cmd: bool,
    shift: bool,
}

fn split(k: &str) -> Option<(Mods, &str)> {
    let (mods, key) = if k == "-" {
        ("", "-")
    } else if let Some(m) = k.strip_suffix("--") {
        (m, "-")
    } else {
        match k.rsplit_once('-') {
            Some((m, key)) => (m, key),
            None => ("", k),
        }
    };
    if key.is_empty() || key.chars().any(|c| c.is_whitespace() || c == '>') {
        return None;
    }
    let mut m = Mods::default();
    for part in mods.split('-').filter(|p| !p.is_empty()) {
        match part {
            "ctrl" => m.ctrl = true,
            "alt" => m.alt = true,
            "cmd" | "super" | "win" => m.cmd = true,
            "shift" => m.shift = true,
            _ => return None,
        }
    }
    if ["shift", "control", "alt", "platform", "function"].contains(&key) {
        return None;
    }
    Some((m, key))
}

fn join(m: Mods, key: &str) -> String {
    let mut out = String::new();
    for (on, name) in [(m.ctrl, "ctrl-"), (m.alt, "alt-"), (m.cmd, "cmd-"), (m.shift, "shift-")] {
        if on {
            out.push_str(name);
        }
    }
    out.push_str(&key.to_lowercase());
    out
}

/// A key in the one written order, or None when it is not one.
pub fn canonical(k: &str) -> Option<String> {
    split(k).map(|(m, key)| join(m, key))
}

/// The key a key press makes; None for a modifier pressed alone.
pub fn from_keystroke(ks: &Keystroke) -> Option<String> {
    if ks.is_modifier_key() || ks.key.is_empty() {
        return None;
    }
    let m = &ks.modifiers;
    canonical(&join(Mods { ctrl: m.control, alt: m.alt, cmd: m.platform, shift: m.shift }, &ks.key))
}

/// A key as Settings shows it: "Ctrl+Shift+W", "Shift+PgUp", "Cmd+,".
pub fn label(k: &str) -> String {
    let Some((m, key)) = split(k) else { return k.to_string() };
    let mut parts: Vec<String> = Vec::new();
    for (on, name) in [(m.ctrl, "Ctrl"), (m.alt, "Alt"), (m.cmd, if MAC { "Cmd" } else { "Win" }), (m.shift, "Shift")] {
        if on {
            parts.push(name.into());
        }
    }
    let named = match key {
        "pageup" => "PgUp".to_string(),
        "pagedown" => "PgDn".to_string(),
        "escape" => "Esc".to_string(),
        "delete" => "Del".to_string(),
        "insert" => "Ins".to_string(),
        k if k.chars().count() == 1 => k.to_uppercase(),
        k if k.starts_with('f') && k[1..].parse::<u8>().is_ok() => k.to_uppercase(),
        k => {
            let mut c = k.chars();
            c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
        }
    };
    parts.push(named);
    parts.join("+")
}

/// The keys of a shortcut as Settings writes them in a sentence.
pub fn labels_of(id: &str, custom: &BTreeMap<String, String>) -> String {
    find(id).map(|s| keys_of(&s, custom).iter().map(|k| label(k)).collect::<Vec<_>>().join(" or ")).unwrap_or_default()
}

fn function_key(key: &str) -> bool {
    key.strip_prefix('f').is_some_and(|n| n.parse::<u8>().is_ok_and(|n| (1..=24).contains(&n)))
}

/// What a shell does with a Ctrl key the app would take from it.
fn shell_use(key: &str) -> Option<&'static str> {
    Some(match key {
        "w" => "deletes the word before the cursor",
        "c" => "stops the running program",
        "d" => "ends the input (exits a shell)",
        "z" => "suspends the program",
        "r" => "searches the history",
        "l" => "clears the screen",
        "a" => "goes to the line's start",
        "e" => "goes to the line's end",
        "u" => "deletes the line before the cursor",
        "k" => "deletes the line after the cursor",
        _ => return None,
    })
}

/// Whether `key` can be shortcut `id`: Err with why not, Ok with a warning
/// to show (or none). The key is in the written order (canonical).
pub fn check(id: &str, key: &str, custom: &BTreeMap<String, String>) -> Result<Option<String>, String> {
    let Some((m, k)) = split(key) else { return Err("Not a key this app can bind".into()) };
    let name = label(key);
    if m.cmd && !MAC {
        return Err(format!("{name}: the Windows key belongs to the system. Use Ctrl, Alt or Shift"));
    }
    let nav = ["pageup", "pagedown", "home", "end", "insert"].contains(&k);
    if !(m.ctrl || m.alt || m.cmd) && !function_key(k) && !(m.shift && nav) {
        return Err(format!("{name} alone is typed into the Chat and the terminal: add Ctrl or Alt"));
    }
    for other in all().iter().filter(|s| s.id != id) {
        if keys_of(other, custom).iter().any(|o| o == key) {
            return Err(format!("{name} is already the shortcut of \"{}\"", other.name));
        }
    }
    // The terminal gets Ctrl and Alt keys (on macOS Cmd keys never reach
    // it); Ctrl+Shift ones are the app's.
    let reaches_terminal = if MAC { m.ctrl || m.alt } else { (m.ctrl && !m.shift) || (m.alt && !m.ctrl) };
    Ok(reaches_terminal.then(|| {
        let what = match (m.ctrl && !m.alt && !m.shift, shell_use(k)) {
            (true, Some(u)) => format!(" (in a shell, {name} {u})"),
            _ => String::new(),
        };
        format!("{name} no longer reaches the program in the terminal{what}. Reset brings the default back")
    }))
}

/// The saved picks, kept only where they are a known shortcut's, a key,
/// allowed, and not another shortcut's keys: of two that clash, the one
/// later in the list goes (one at a time, so a swap of two keys stays).
pub fn checked(saved: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    let order = all();
    let mut out: BTreeMap<String, String> =
        order.iter().filter_map(|s| Some((s.id.to_string(), saved.get(s.id).and_then(|k| canonical(k))?))).collect();
    // A pick equal to the only default is no pick.
    out.retain(|id, k| find(id).is_none_or(|s| s.defaults != [k.as_str()]));
    while let Some(bad) = order.iter().rev().find(|s| out.get(s.id).is_some_and(|k| check(s.id, k, &out).is_err())) {
        out.remove(bad.id);
    }
    out
}

/// A key as the `&'static str` KeyBinding::new takes: the defaults are, a
/// user's pick is kept once for the app's life (a few bytes per key ever
/// picked).
fn intern(k: &str) -> &'static str {
    use std::sync::Mutex;
    static KEPT: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(s) = kept.iter().find(|s| **s == k) {
        return s;
    }
    let s: &'static str = Box::leak(k.to_string().into_boxed_str());
    kept.push(s);
    s
}

fn binding(id: &str, key: &'static str, ctx: Option<&str>) -> Option<KeyBinding> {
    Some(match id {
        "new_tab" => KeyBinding::new(key, NewTab, ctx),
        "close_tab" => KeyBinding::new(key, CloseTab, ctx),
        "next_tab" => KeyBinding::new(key, NextTab, ctx),
        "prev_tab" => KeyBinding::new(key, PrevTab, ctx),
        "split_right" => KeyBinding::new(key, SplitRight, ctx),
        "split_down" => KeyBinding::new(key, SplitDown, ctx),
        "zoom_pane" => KeyBinding::new(key, ToggleZoom, ctx),
        "close_pane" => KeyBinding::new(key, ClosePane, ctx),
        "toggle_sidebar" => KeyBinding::new(key, ToggleSidebar, ctx),
        "settings" => KeyBinding::new(key, OpenSettings, ctx),
        "font_bigger" => KeyBinding::new(key, FontBigger, ctx),
        "font_smaller" => KeyBinding::new(key, FontSmaller, ctx),
        "font_reset" => KeyBinding::new(key, FontReset, ctx),
        "reconnect" => KeyBinding::new(key, Reconnect, ctx),
        "refresh" => KeyBinding::new(key, Refresh, ctx),
        "copy" => KeyBinding::new(key, TerminalCopy, ctx),
        "paste" => KeyBinding::new(key, TerminalPaste, ctx),
        "scroll_up" => KeyBinding::new(key, ScrollPageUp, ctx),
        "scroll_down" => KeyBinding::new(key, ScrollPageDown, ctx),
        "quit" => KeyBinding::new(key, Quit, ctx),
        "copy_pane_link" => KeyBinding::new(key, CopyPaneLink, ctx),
        _ => return None,
    })
}

/// The whole keymap: the shortcuts with the user's picks, then the keys no
/// one changes (Esc, the text fields' editing keys). Bound again, from
/// nothing, each time a pick changes.
pub fn bind_all(cx: &mut App, custom: &BTreeMap<String, String>) {
    cx.clear_key_bindings();
    let mut keys = Vec::new();
    for s in all() {
        for k in keys_of(&s, custom) {
            // A saved pick went through `checked`; a key GPUI would refuse
            // never reaches KeyBinding::new, which panics on one.
            if Keystroke::parse(intern(&k)).is_ok() {
                keys.extend(binding(s.id, intern(&k), s.context));
            }
        }
    }
    cx.bind_keys(keys);
    crate::actions::bind_fixed_keys(cx);
    crate::text_input::bind_keys(cx);
    crate::text_area::bind_keys(cx);
    crate::selectable_text::bind_keys(cx);
    crate::files::bind_keys(cx);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picks(p: &[(&str, &str)]) -> BTreeMap<String, String> {
        p.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    #[test]
    fn defaults_are_written_once_and_never_shared() {
        let mut seen = std::collections::HashSet::new();
        for s in all() {
            assert!(binding(s.id, "f1", None).is_some(), "{} has no action", s.id);
            for k in s.defaults {
                assert_eq!(canonical(k).as_deref(), Some(*k), "{} is not in the written order", k);
                assert!(seen.insert(*k), "{k} is the default of two shortcuts");
                assert!(check(s.id, k, &BTreeMap::new()).is_ok(), "{} refuses its own default {k}", s.id);
            }
        }
    }

    #[test]
    fn close_tab_defaults_to_ctrl_shift_w() {
        let close = find("close_tab").unwrap();
        let want = if MAC { "cmd-shift-w" } else { "ctrl-shift-w" };
        assert_eq!(close.defaults[0], want);
        assert_eq!(keys_of(&close, &BTreeMap::new())[0], want);
        assert_eq!(label(want), if MAC { "Cmd+Shift+W" } else { "Ctrl+Shift+W" });
        // Ctrl+W is no shortcut until the user makes it one.
        assert!(all().iter().all(|s| !s.defaults.contains(&"ctrl-w")));
        assert_eq!(keys_of(&close, &picks(&[("close_tab", "ctrl-w")])), ["ctrl-w"]);
    }

    #[test]
    fn written_order_and_labels() {
        assert_eq!(canonical("shift-ctrl-W").as_deref(), Some("ctrl-shift-w"));
        assert_eq!(canonical("ctrl--").as_deref(), Some("ctrl--"));
        assert_eq!(canonical("-").as_deref(), Some("-"));
        assert_eq!(canonical("ctrl-shift"), None);
        assert_eq!(canonical("hyper-x"), None);
        assert_eq!(label("ctrl--"), "Ctrl+-");
        assert_eq!(label("shift-pageup"), "Shift+PgUp");
        assert_eq!(label("f5"), "F5");
        assert_eq!(label("ctrl-tab"), "Ctrl+Tab");
        assert_eq!(label("alt-f4"), "Alt+F4");
    }

    #[test]
    fn a_taken_or_bare_key_is_refused() {
        let none = BTreeMap::new();
        let taken = if MAC { "cmd-shift-t" } else { "ctrl-shift-t" };
        let err = check("close_tab", taken, &none).unwrap_err();
        assert!(err.contains("\"New tab\""), "{err}");
        // Its own default again is fine.
        assert!(check("new_tab", taken, &none).is_ok());
        // A pick takes the key from nothing else: Ctrl+W, once Close tab's,
        // is refused for New tab.
        let p = picks(&[("close_tab", "ctrl-w")]);
        assert!(check("new_tab", "ctrl-w", &p).unwrap_err().contains("\"Close tab\""));
        assert!(check("new_tab", "w", &none).is_err());
        assert!(check("new_tab", "shift-w", &none).is_err());
        assert!(check("new_tab", "f7", &none).is_ok());
        if !MAC {
            assert!(check("new_tab", "cmd-t", &none).is_err());
        }
    }

    #[test]
    fn a_key_the_terminal_would_get_warns() {
        let none = BTreeMap::new();
        let w = check("close_tab", "ctrl-w", &none).unwrap().expect("a warning");
        assert!(w.contains("Ctrl+W no longer reaches the program in the terminal"), "{w}");
        assert!(w.contains("deletes the word"), "{w}");
        assert_eq!(check("close_tab", if MAC { "cmd-shift-q" } else { "ctrl-shift-q" }, &none), Ok(None));
    }

    #[test]
    fn saved_picks_are_checked() {
        let saved = picks(&[
            ("close_tab", "ctrl-w"),
            ("nope", "ctrl-shift-y"),
            ("split_right", "q"),
            ("split_down", "ctrl-w"),
            ("zoom_pane", if MAC { "cmd-shift-z" } else { "ctrl-shift-z" }),
        ]);
        // Unknown id, a bare key, a key Close tab took first, and a pick
        // equal to the default all go.
        assert_eq!(checked(&saved), picks(&[("close_tab", "ctrl-w")]));
        // A pick equal to another shortcut's default goes too, unless that
        // one was given another key: then both stay.
        let late = picks(&[("new_tab", "shift-pageup")]);
        assert!(checked(&late).is_empty());
        let swap = picks(&[("new_tab", "shift-pageup"), ("scroll_up", "ctrl-alt-pageup")]);
        assert_eq!(checked(&swap), swap);
    }
}

//! The app's shortcuts, which Settings → Shortcuts lists and changes: each
//! one's default keys, the keys a user picked instead (saved in the
//! settings file as `shortcuts`, id → keys), the checks a new key goes
//! through, and the keymap built from them (bound again at each change).
//!
//! Keys are written as GPUI writes them, in one order: "ctrl-alt-cmd-shift-
//! key" ("ctrl-shift-w", "cmd-,", "ctrl--" for Ctrl+-). A user's pick is one
//! key and replaces all of the shortcut's defaults; Reset brings them back.
//!
//! Files' shortcuts (VS Code's keys) work only while the Files panel has
//! focus: the terminal never sees them, so they may share a key with the
//! terminal's own (Ctrl+Shift+V pastes there, toggles the preview in Files),
//! and one that is also an app key runs the Files one while Files has focus
//! (Ctrl+Shift+E focuses the tree there, splits down elsewhere).

use crate::actions::*;
use crate::files;
use gpui::{App, KeyBinding, Keystroke};
use std::collections::BTreeMap;

const MAC: bool = cfg!(target_os = "macos");

/// The key context of the app's own keys, everywhere in the window.
const WORKSPACE: Option<&str> = Some("Workspace");
/// Keys the terminal takes (its copy, paste and scrolling).
const TERMINAL: Option<&str> = Some("Terminal");
/// Keys of the Files panel (shortcuts.rs's Files group).
const FILES: Option<&str> = Some(crate::files::VIEW_CONTEXT);
/// Keys of Files' tree, while no text field in it has focus.
const FILES_TREE: Option<&str> = Some(crate::files::TREE_CONTEXT);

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

/// VS Code's own key for each of Windows, Linux and macOS.
fn per_os(windows: &'static [&'static str], linux: &'static [&'static str], mac: &'static [&'static str]) -> &'static [&'static str] {
    if MAC {
        mac
    } else if cfg!(windows) {
        windows
    } else {
        linux
    }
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
        // Files, VS Code's keys.
        s("files_quick_open", "Go to file", FILES, pick(&["ctrl-p"], &["cmd-p"])),
        s("files_find", "Find in the file", FILES, pick(&["ctrl-f"], &["cmd-f"])),
        s("files_find_next", "Next match", FILES, pick(&["f3"], &["cmd-g", "f3"])),
        s("files_find_prev", "Previous match", FILES, pick(&["shift-f3"], &["cmd-shift-g", "shift-f3"])),
        s("files_goto_line", "Go to line", FILES, &["ctrl-g"]),
        s("files_focus_tree", "Focus the tree", FILES, pick(&["ctrl-shift-e"], &["cmd-shift-e"])),
        s("files_toggle_tree", "Show or hide the tree", FILES, pick(&["ctrl-b"], &["cmd-b"])),
        s("files_toggle_preview", "Markdown preview or source", FILES, pick(&["ctrl-shift-v"], &["cmd-shift-v"])),
        s("files_back", "Back to the file before", FILES, pick(&["alt-left"], &["ctrl--"])),
        s("files_forward", "Forward to the next file", FILES, pick(&["alt-right"], &["ctrl-shift--"])),
        s("files_copy_path", "Copy path", FILES, per_os(&["alt-shift-c"], &["ctrl-alt-c"], &["alt-cmd-c"])),
        s("files_copy_relative_path", "Copy relative path", FILES, per_os(&["ctrl-alt-shift-c"], &["ctrl-alt-shift-c"], &["alt-cmd-shift-c"])),
        s("files_open_in_editor", "Open in the default editor", FILES, &[]),
        s("files_tree_up", "Tree: up", FILES_TREE, &["up"]),
        s("files_tree_down", "Tree: down", FILES_TREE, &["down"]),
        s("files_tree_collapse", "Tree: close the folder, or go to its parent", FILES_TREE, &["left"]),
        s("files_tree_expand", "Tree: open the folder, or go into it", FILES_TREE, &["right"]),
        s("files_tree_open", "Tree: open the file or folder", FILES_TREE, &["enter", "space"]),
        s("files_tree_first", "Tree: first row", FILES_TREE, &["home"]),
        s("files_tree_last", "Tree: last row", FILES_TREE, &["end"]),
    ]
}

/// Where a shortcut's keys work.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Scope {
    /// Everywhere, before any view's own keys (no key context).
    Global,
    /// The workspace, the terminal and the Chat in it.
    Workspace,
    Terminal,
    /// The Files panel (it is in the workspace, never in the terminal).
    Files,
}

fn scope(context: Option<&str>) -> Scope {
    match context {
        None => Scope::Global,
        Some(c) if c.starts_with("Files") => Scope::Files,
        Some(c) if c.starts_with("Terminal") => Scope::Terminal,
        Some(_) => Scope::Workspace,
    }
}

/// What one key given to two shortcuts does.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Overlap {
    /// Both would take it in one place: refused.
    Clash,
    /// The Files one runs while Files has focus, the other elsewhere.
    FilesFirst,
    /// Never both in one place (Files and the terminal).
    Apart,
}

fn overlap(a: Option<&str>, b: Option<&str>) -> Overlap {
    match (scope(a), scope(b)) {
        (Scope::Files, Scope::Terminal) | (Scope::Terminal, Scope::Files) => Overlap::Apart,
        (Scope::Files, Scope::Workspace) | (Scope::Workspace, Scope::Files) => Overlap::FilesFirst,
        _ => Overlap::Clash,
    }
}

/// The group Settings lists a shortcut in.
pub fn group(s: &Shortcut) -> &'static str {
    if scope(s.context) == Scope::Files { "Files" } else { "App" }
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
    let context = find(id).and_then(|s| s.context);
    // The tree's keys work only while no text field has focus: a bare key
    // is never typed there.
    let bare_ok = context.is_some_and(|c| c.contains("!TextInput"));
    let nav = ["pageup", "pagedown", "home", "end", "insert"].contains(&k);
    if !bare_ok && !(m.ctrl || m.alt || m.cmd) && !function_key(k) && !(m.shift && nav) {
        return Err(format!("{name} alone is typed into the Chat and the terminal: add Ctrl or Alt"));
    }
    let mut shared = None;
    for other in all().iter().filter(|s| s.id != id) {
        if keys_of(other, custom).iter().any(|o| o == key) {
            match overlap(context, other.context) {
                Overlap::Clash => return Err(format!("{name} is already the shortcut of \"{}\"", other.name)),
                Overlap::FilesFirst if scope(context) == Scope::Files => {
                    shared = Some(format!("While Files has focus, {name} no longer does \"{}\"", other.name));
                }
                Overlap::FilesFirst => shared = Some(format!("While Files has focus, {name} does \"{}\" instead", other.name)),
                Overlap::Apart => {}
            }
        }
    }
    // Files has the focus when its keys work: the terminal does not.
    if scope(context) == Scope::Files {
        return Ok(shared);
    }
    // The terminal gets Ctrl and Alt keys (on macOS Cmd keys never reach
    // it); Ctrl+Shift ones are the app's.
    let reaches_terminal = if MAC { m.ctrl || m.alt } else { (m.ctrl && !m.shift) || (m.alt && !m.ctrl) };
    if !reaches_terminal {
        return Ok(shared);
    }
    Ok(Some({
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
        "files_quick_open" => KeyBinding::new(key, files::QuickOpen, ctx),
        "files_find" => KeyBinding::new(key, files::FindInFile, ctx),
        "files_find_next" => KeyBinding::new(key, files::FindNext, ctx),
        "files_find_prev" => KeyBinding::new(key, files::FindPrev, ctx),
        "files_goto_line" => KeyBinding::new(key, files::GotoLine, ctx),
        "files_focus_tree" => KeyBinding::new(key, files::FocusTree, ctx),
        "files_toggle_tree" => KeyBinding::new(key, files::ToggleTree, ctx),
        "files_toggle_preview" => KeyBinding::new(key, files::TogglePreview, ctx),
        "files_back" => KeyBinding::new(key, files::NavBack, ctx),
        "files_forward" => KeyBinding::new(key, files::NavForward, ctx),
        "files_copy_path" => KeyBinding::new(key, files::CopyPath, ctx),
        "files_copy_relative_path" => KeyBinding::new(key, files::CopyRelativePath, ctx),
        "files_open_in_editor" => KeyBinding::new(key, files::OpenInEditor, ctx),
        "files_tree_up" => KeyBinding::new(key, files::TreeUp, ctx),
        "files_tree_down" => KeyBinding::new(key, files::TreeDown, ctx),
        "files_tree_collapse" => KeyBinding::new(key, files::TreeLeft, ctx),
        "files_tree_expand" => KeyBinding::new(key, files::TreeRight, ctx),
        "files_tree_open" => KeyBinding::new(key, files::TreeOpen, ctx),
        "files_tree_first" => KeyBinding::new(key, files::TreeFirst, ctx),
        "files_tree_last" => KeyBinding::new(key, files::TreeLast, ctx),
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
    fn defaults_are_written_once_and_never_clash() {
        let mut seen: std::collections::HashMap<&str, Shortcut> = std::collections::HashMap::new();
        let mut ids = std::collections::HashSet::new();
        for s in all() {
            assert!(ids.insert(s.id), "{} is listed twice", s.id);
            assert!(binding(s.id, "f1", None).is_some(), "{} has no action", s.id);
            for k in s.defaults {
                assert_eq!(canonical(k).as_deref(), Some(*k), "{} is not in the written order", k);
                assert!(Keystroke::parse(k).is_ok(), "{k} is no key GPUI takes");
                if let Some(other) = seen.get(k) {
                    // Only Files may share a key, with the app or the terminal.
                    assert_ne!(overlap(s.context, other.context), Overlap::Clash, "{k} is the default of {} and {}", s.id, other.id);
                }
                assert!(check(s.id, k, &BTreeMap::new()).is_ok(), "{} refuses its own default {k}", s.id);
                seen.insert(*k, Shortcut { id: s.id, name: s.name, context: s.context, defaults: s.defaults });
            }
        }
    }

    #[test]
    fn files_keys_are_vs_codes_and_scoped_to_files() {
        let none = BTreeMap::new();
        let key = |id: &str| keys_of(&find(id).unwrap(), &none);
        let m = if MAC { "cmd" } else { "ctrl" };
        assert_eq!(key("files_quick_open"), [format!("{m}-p")]);
        assert_eq!(key("files_find"), [format!("{m}-f")]);
        assert_eq!(key("files_goto_line"), ["ctrl-g"]);
        assert_eq!(key("files_toggle_tree"), [format!("{m}-b")]);
        assert_eq!(key("files_focus_tree"), [format!("{m}-shift-e")]);
        assert_eq!(key("files_toggle_preview"), [format!("{m}-shift-v")]);
        assert!(key("files_find_next").contains(&"f3".to_string()));
        assert!(key("files_find_prev").contains(&"shift-f3".to_string()));
        assert_eq!(key("files_tree_open"), ["enter", "space"]);
        assert!(key("files_open_in_editor").is_empty());
        if cfg!(windows) {
            assert_eq!(key("files_copy_path"), ["alt-shift-c"]);
            assert_eq!(key("files_back"), ["alt-left"]);
        }
        for s in all() {
            let files = s.id.starts_with("files_");
            assert_eq!(group(&s) == "Files", files, "{}", s.id);
            if files {
                let c = s.context.unwrap();
                assert!(c == crate::files::VIEW_CONTEXT || c == crate::files::TREE_CONTEXT, "{} works outside Files", s.id);
            }
        }
    }

    #[test]
    fn a_files_key_shares_with_the_app_but_not_within_files() {
        let none = BTreeMap::new();
        let m = if MAC { "cmd" } else { "ctrl" };
        // Split down's key focuses the tree inside Files: allowed, said.
        let w = check("files_focus_tree", &format!("{m}-shift-e"), &none).unwrap().expect("a note");
        assert!(w.contains("While Files has focus") && w.contains("\"Split down\""), "{w}");
        let w = check("split_down", &format!("{m}-shift-e"), &none).unwrap().expect("a note");
        assert!(w.contains("\"Focus the tree\" instead"), "{w}");
        // The terminal's paste key toggles the preview: never in one place.
        let paste = if MAC { "cmd-v" } else { "ctrl-shift-v" };
        assert_eq!(check("files_toggle_preview", paste, &none), Ok(None));
        // Two Files shortcuts, or Files and a key of the whole app: refused.
        assert!(check("files_goto_line", &format!("{m}-p"), &none).unwrap_err().contains("\"Go to file\""));
        let quit = if MAC { "cmd-q" } else { "alt-f4" };
        assert!(check("files_goto_line", quit, &none).unwrap_err().contains("\"Quit\""));
        // A Files key never warns about the terminal: it has no focus then.
        assert_eq!(check("files_goto_line", "ctrl-w", &none), Ok(None));
    }

    #[test]
    fn files_contexts_win_inside_files_and_spare_its_text_fields() {
        use gpui::{KeyBindingContextPredicate as P, KeyContext};
        let stack = |names: &[&str]| names.iter().map(|n| KeyContext::parse(n).unwrap()).collect::<Vec<_>>();
        let view = P::parse(crate::files::VIEW_CONTEXT).unwrap();
        let tree = P::parse(crate::files::TREE_CONTEXT).unwrap();
        let workspace = P::parse("Workspace").unwrap();
        // Focus in the tree: the tree's keys, and Files' over the app's.
        let in_tree = stack(&["Workspace", "FilesView", "FilesTree"]);
        assert!(tree.depth_of(&in_tree).is_some());
        assert!(view.depth_of(&in_tree) > workspace.depth_of(&in_tree));
        // Focus in the Filter box: no bare tree key, the panel's keys still.
        let in_filter = stack(&["Workspace", "FilesView", "FilesTree", "TextInput"]);
        assert_eq!(tree.depth_of(&in_filter), None);
        assert!(view.depth_of(&in_filter).is_some());
        assert!(P::parse("FilesTree > TextInput").unwrap().depth_of(&in_filter).is_some());
        // The terminal and the Chat never see a Files key.
        assert_eq!(view.depth_of(&stack(&["Workspace", "Terminal"])), None);
        assert_eq!(view.depth_of(&stack(&["Workspace", "ChatView", "TextArea"])), None);
    }

    #[test]
    fn only_the_trees_keys_may_be_bare() {
        let none = BTreeMap::new();
        assert_eq!(check("files_tree_down", "j", &none), Ok(None));
        assert_eq!(check("files_tree_open", "o", &none), Ok(None));
        // Go to file works in the Filter box too: a bare key would be typed.
        assert!(check("files_quick_open", "p", &none).is_err());
        // The tree's own keys still never clash with one another.
        assert!(check("files_tree_down", "up", &none).unwrap_err().contains("\"Tree: up\""));
        assert!(check("files_tree_down", "f3", &none).unwrap_err().contains("\"Next match\""));
        assert_eq!(checked(&picks(&[("files_tree_down", "j"), ("files_tree_up", "k")])), picks(&[("files_tree_down", "j"), ("files_tree_up", "k")]));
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

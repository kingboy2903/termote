//! The app's actions and their keys. Only Ctrl+Shift combinations, Ctrl+Tab,
//! the font keys and Ctrl+W once Settings turns it on: the rest of the
//! keyboard belongs to the terminal. On macOS the app's keys use Cmd instead
//! of Ctrl (Cmd+Shift+T, Cmd+,), so every Ctrl key goes to the terminal, and
//! the Mac's own Cmd+T, Cmd+W and Cmd+Q are added.

use gpui::{App, KeyBinding, actions};

/// A key with the app's own modifier: `sec!("shift-t")` is "cmd-shift-t" on
/// macOS, "ctrl-shift-t" elsewhere. A macro, as KeyBinding takes a &'static str.
#[cfg(target_os = "macos")]
macro_rules! sec {
    ($k:literal) => {
        concat!("cmd-", $k)
    };
}
#[cfg(not(target_os = "macos"))]
macro_rules! sec {
    ($k:literal) => {
        concat!("ctrl-", $k)
    };
}
pub(crate) use sec;

/// That modifier as a shortcut's label writes it.
pub const MOD: &str = if cfg!(target_os = "macos") { "Cmd" } else { "Ctrl" };

/// A label with `Mod+` for the app's modifier: "Mod+Shift+T" is
/// "Cmd+Shift+T" on macOS, "Ctrl+Shift+T" elsewhere.
pub fn key_label(s: &str) -> String {
    s.replace("Mod+", &format!("{MOD}+"))
}

actions!(
    termote,
    [
        Quit,
        NewTab,
        CloseTab,
        CloseTabCtrlW,
        NextTab,
        PrevTab,
        SplitRight,
        SplitDown,
        ToggleZoom,
        ClosePane,
        ToggleSidebar,
        OpenSettings,
        FontBigger,
        FontSmaller,
        FontReset,
        Refresh,
        Reconnect,
        Dismiss,
    ]
);

pub fn bind_keys(cx: &mut App) {
    #[allow(unused_mut)]
    let mut keys = vec![
        KeyBinding::new(sec!("shift-t"), NewTab, Some("Workspace")),
        KeyBinding::new(sec!("shift-w"), CloseTab, Some("Workspace")),
        // Only while Settings turns it on: off, the workspace propagates it
        // and the terminal's key handler sends ^W (Workspace::on_ctrl_w).
        KeyBinding::new("ctrl-w", CloseTabCtrlW, Some("Workspace")),
        KeyBinding::new("ctrl-tab", NextTab, Some("Workspace")),
        KeyBinding::new("ctrl-shift-tab", PrevTab, Some("Workspace")),
        KeyBinding::new(sec!("shift-d"), SplitRight, Some("Workspace")),
        KeyBinding::new(sec!("shift-e"), SplitDown, Some("Workspace")),
        KeyBinding::new(sec!("shift-z"), ToggleZoom, Some("Workspace")),
        KeyBinding::new(sec!("shift-x"), ClosePane, Some("Workspace")),
        KeyBinding::new(sec!("shift-b"), ToggleSidebar, Some("Workspace")),
        KeyBinding::new(sec!(","), OpenSettings, Some("Workspace")),
        KeyBinding::new(sec!("="), FontBigger, Some("Workspace")),
        KeyBinding::new(sec!("shift-="), FontBigger, Some("Workspace")),
        KeyBinding::new(sec!("-"), FontSmaller, Some("Workspace")),
        KeyBinding::new(sec!("0"), FontReset, Some("Workspace")),
        KeyBinding::new("f5", Refresh, Some("Workspace && !Terminal")),
        KeyBinding::new(sec!("shift-r"), Reconnect, Some("Workspace")),
        KeyBinding::new("escape", Dismiss, Some("Workspace && !Terminal")),
        KeyBinding::new("alt-f4", Quit, None),
    ];
    // The Mac's own: Cmd+W never reaches the terminal, so it always closes
    // the tab (after the same question as its ✕).
    #[cfg(target_os = "macos")]
    keys.extend([
        KeyBinding::new("cmd-t", NewTab, Some("Workspace")),
        KeyBinding::new("cmd-w", CloseTab, Some("Workspace")),
        KeyBinding::new("cmd-shift-]", NextTab, Some("Workspace")),
        KeyBinding::new("cmd-shift-[", PrevTab, Some("Workspace")),
        KeyBinding::new("cmd-q", Quit, None),
    ]);
    cx.bind_keys(keys);
}

/// macOS's menu bar: the app menu, with Settings and Quit (Cmd+Q).
#[cfg(target_os = "macos")]
pub fn set_menus(cx: &mut App) {
    use gpui::{Menu, MenuItem, SystemMenuType};
    cx.set_menus([Menu::new(crate::app_name::APP_NAME).items([
        MenuItem::action("Settings…", OpenSettings),
        MenuItem::separator(),
        MenuItem::os_submenu("Services", SystemMenuType::Services),
        MenuItem::separator(),
        MenuItem::action(format!("Quit {}", crate::app_name::APP_NAME), Quit),
    ])]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_and_keys_use_the_platform_modifier() {
        let (label, key) = if cfg!(target_os = "macos") { ("Cmd", "cmd-") } else { ("Ctrl", "ctrl-") };
        assert_eq!(key_label("Mod+Shift+T, Ctrl+Tab"), format!("{label}+Shift+T, Ctrl+Tab"));
        assert_eq!(sec!("shift-t"), format!("{key}shift-t"));
    }
}

//! The app's actions. Their keys are in shortcuts.rs, where Settings can
//! change them: by default only Ctrl+Shift combinations, Ctrl+Tab and the
//! font keys, as the rest of the keyboard belongs to the terminal. On macOS
//! the app's keys use Cmd instead of Ctrl (Cmd+Shift+T, Cmd+,), so every
//! Ctrl key goes to the terminal, and the Mac's own Cmd+T, Cmd+W and Cmd+Q
//! are added.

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
        TerminalCopy,
        TerminalPaste,
        ScrollPageUp,
        ScrollPageDown,
        CopyPaneLink,
    ]
);

/// The keys Settings does not list: Esc closes what is open.
pub fn bind_fixed_keys(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("escape", Dismiss, Some("Workspace && !Terminal"))]);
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

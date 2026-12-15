//! The app's actions and their keys. Only Ctrl+Shift combinations, Ctrl+Tab,
//! the font keys and Ctrl+W once Settings turns it on: the rest of the
//! keyboard belongs to the terminal.

use gpui::{App, KeyBinding, actions};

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
    cx.bind_keys([
        KeyBinding::new("ctrl-shift-t", NewTab, Some("Workspace")),
        KeyBinding::new("ctrl-shift-w", CloseTab, Some("Workspace")),
        // Only while Settings turns it on: off, the workspace propagates it
        // and the terminal's key handler sends ^W (Workspace::on_ctrl_w).
        KeyBinding::new("ctrl-w", CloseTabCtrlW, Some("Workspace")),
        KeyBinding::new("ctrl-tab", NextTab, Some("Workspace")),
        KeyBinding::new("ctrl-shift-tab", PrevTab, Some("Workspace")),
        KeyBinding::new("ctrl-shift-d", SplitRight, Some("Workspace")),
        KeyBinding::new("ctrl-shift-e", SplitDown, Some("Workspace")),
        KeyBinding::new("ctrl-shift-z", ToggleZoom, Some("Workspace")),
        KeyBinding::new("ctrl-shift-x", ClosePane, Some("Workspace")),
        KeyBinding::new("ctrl-shift-b", ToggleSidebar, Some("Workspace")),
        KeyBinding::new("ctrl-,", OpenSettings, Some("Workspace")),
        KeyBinding::new("ctrl-=", FontBigger, Some("Workspace")),
        KeyBinding::new("ctrl-shift-=", FontBigger, Some("Workspace")),
        KeyBinding::new("ctrl--", FontSmaller, Some("Workspace")),
        KeyBinding::new("ctrl-0", FontReset, Some("Workspace")),
        KeyBinding::new("f5", Refresh, Some("Workspace && !Terminal")),
        KeyBinding::new("ctrl-shift-r", Reconnect, Some("Workspace")),
        KeyBinding::new("escape", Dismiss, Some("Workspace && !Terminal")),
        KeyBinding::new("alt-f4", Quit, None),
    ]);
}

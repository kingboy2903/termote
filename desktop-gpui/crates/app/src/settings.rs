//! The app's own settings and where it keeps them: %APPDATA%\Termote GPUI
//! on Windows, ~/Library/Application Support/Termote GPUI on macOS,
//! $XDG_CONFIG_HOME/termote-gpui elsewhere.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use termote_client::Target;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// The target's id (Target::id).
    pub target: String,
    /// The theme's base is dark. Written for older builds, which read only
    /// this; a file without `theme` takes Dark or Light from it.
    pub dark: bool,
    /// The theme (theme::THEMES): light, dark, soft-dark or custom. Empty
    /// when the file has none, or not a string: `dark` then picks.
    #[serde(default, deserialize_with = "lenient_string")]
    pub theme: String,
    /// The custom theme: its base and the parts given colours of their own.
    /// Read leniently: a wrong shape never costs the other settings.
    pub custom_theme: crate::theme::CustomTheme,
    /// The accent colour, as the PWA names it (theme::ACCENTS).
    pub accent: String,
    /// The interface's font.
    pub ui_font: String,
    /// The interface's zoom in percent, as the desktop app's (75 to 125).
    pub ui_scale: u32,
    pub font_family: String,
    pub font_size: f32,
    pub sidebar: bool,
    /// The sidebar's width in px at 100% zoom (208 to 560, as the PWA's).
    pub sidebar_width: f32,
    /// The Files and Git panels' width (px at 100% zoom), dragged from their
    /// left edge; side_panel_wide_width while they show a file or a diff
    /// (0: none dragged yet, 62% of the window).
    pub side_panel_width: f32,
    pub side_panel_wide_width: f32,
    /// The width of a Chat thread's panel, dragged the same way.
    pub thread_panel_width: f32,
    /// Seconds between snapshots when the server's events do not come.
    pub poll_seconds: u64,
    /// The view a pane opens on the first time it shows: "chat" (when the
    /// pane offers it: an agent the Chat reads, or a shell it runs commands
    /// in) or "terminal" (the PWA's newTabView).
    pub new_tab_view: String,
    /// What the new-tab dialog picks first: the last kind used (claude,
    /// codex, opencode or terminal).
    pub new_tab_kind: String,
    /// The header's CPU and memory chip of the machine running Termote.
    pub show_host_chip: bool,
    /// Keep this computer from sleeping while the server's agents work, and
    /// a bounded while after as more work is about to run (awake.rs; upstream
    /// desktop's awake.whileWorking, on by default).
    pub keep_awake: bool,
    /// Keep it awake on battery too (upstream's awake.onBattery, off by default).
    pub keep_awake_on_battery: bool,
    /// Chat: "ctrl-enter" (Enter adds a line) or "enter" (Shift+Enter adds a
    /// line), the PWA's chatSendKey.
    pub chat_send_key: String,
    /// Chat: the conversation's text size in px (CHAT_TEXT_SIZES).
    pub chat_text_size: u32,
    /// Chat: how wide the conversation is (CHAT_WIDTHS).
    pub chat_width: String,
    /// Chat: text selected with the mouse is copied when the button is
    /// released (the PWA's copyOnSelect, here for the Chat; on by default).
    pub chat_copy_on_select: bool,
    /// Chat: an answer's leading "**Corrected message:** …" paragraph shows
    /// as a small note above it (on by default); off, it is hidden.
    pub chat_show_corrected: bool,
    /// Tab groups: a tab named "review/PR 1" shows under the group "review"
    /// in the tab bar (the PWA's tabGroups).
    pub tab_groups: bool,
    /// "inline" (each group's chip before its tabs) or "row" (the groups on
    /// a line above the tab bar), the PWA's tabGroupsLayout.
    pub tab_groups_layout: String,
    /// The header's tabs in the order of their names (tab_groups::order):
    /// groups and tabs in no group by name, a group's tabs by label. Off:
    /// the server's order. It replaces the older `tab_groups_sort` (off by
    /// default, groups only), which a saved file may still hold: that key
    /// is no longer read, so sorting starts on.
    pub sort_tabs: bool,
    /// The folded groups, as "<workspace id>\n<group>".
    pub tab_groups_collapsed: Vec<String>,
    /// Older builds' switch for Ctrl+W closing the tab: read once, it
    /// becomes Close tab's key in `shortcuts`, and is no longer written.
    #[serde(skip_serializing)]
    pub ctrl_w_closes_tab: bool,
    /// The tab to show once a tab is closed: "next" (the one to its right)
    /// or "previous".
    pub after_close_tab: String,
    /// The keys picked in Settings → Shortcuts, by shortcut id
    /// (shortcuts.rs): "close_tab" → "ctrl-w". A shortcut not here has its
    /// default keys.
    #[serde(deserialize_with = "lenient_keys")]
    pub shortcuts: std::collections::BTreeMap<String, String>,
    /// The editor Files' "Open in" opens a folder or file with first:
    /// "zed" or "vscode" (DEFAULT_EDITORS); the other is under Open with.
    #[serde(default, deserialize_with = "lenient_string")]
    pub default_editor: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            target: String::new(),
            dark: true,
            theme: "dark".into(),
            custom_theme: Default::default(),
            accent: "orange".into(),
            ui_font: "Fira Code".into(),
            ui_scale: 80,
            // The PWA's terminal stack falls to Consolas on Windows.
            font_family: "Consolas".into(),
            font_size: 14.0,
            sidebar: true,
            sidebar_width: 256.0,
            side_panel_width: crate::panel_resize::DEFAULT_NARROW,
            side_panel_wide_width: 0.0,
            thread_panel_width: crate::panel_resize::DEFAULT_THREAD,
            poll_seconds: 5,
            new_tab_view: "chat".into(),
            new_tab_kind: "claude".into(),
            show_host_chip: true,
            keep_awake: true,
            keep_awake_on_battery: false,
            chat_send_key: "ctrl-enter".into(),
            chat_text_size: 16,
            // The PWA's default is "wide"; this app's Chat fills the window.
            chat_width: "full".into(),
            chat_copy_on_select: true,
            chat_show_corrected: true,
            tab_groups: true,
            tab_groups_layout: "inline".into(),
            sort_tabs: true,
            tab_groups_collapsed: Vec::new(),
            ctrl_w_closes_tab: false,
            after_close_tab: "next".into(),
            shortcuts: Default::default(),
            default_editor: "zed".into(),
        }
    }
}

/// What the new-tab dialog can start.
pub const NEW_TAB_KINDS: &[&str] = &["claude", "codex", "opencode", "terminal"];

/// Where the tab groups show (tab-groups-layout.ts).
pub const TAB_GROUPS_LAYOUTS: &[&str] = &["inline", "row"];

/// The zooms the desktop app offers (pwa/src/utils/ui-scale.ts).
pub const UI_SCALES: &[u32] = &[75, 80, 90, 100, 110, 125];
/// The poll intervals Settings offers, in seconds (use-settings.ts).
pub const POLL_INTERVALS: &[u64] = &[3, 5, 10, 15, 30, 60, 120, 300];
/// Chat text sizes in px (utils/chat-text-size.ts).
pub const CHAT_TEXT_SIZES: &[u32] = &[12, 13, 14, 15, 16, 17, 18];
/// Chat widths (chat-width.ts).
pub const CHAT_WIDTHS: &[&str] = &["narrow", "default", "wide", "full"];
pub const NEW_TAB_VIEWS: &[&str] = &["chat", "terminal"];
pub const CHAT_SEND_KEYS: &[&str] = &["ctrl-enter", "enter"];
/// Where the app goes once a tab is closed.
pub const AFTER_CLOSE_TAB: &[&str] = &["next", "previous"];

/// The editors Files opens a folder or file in (files::open_with::Editor).
pub const DEFAULT_EDITORS: &[&str] = &["zed", "vscode"];

pub fn config_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join("Termote GPUI"))
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Library/Application Support/Termote GPUI"))
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
            .map(|d| d.join("termote-gpui"))
    }
}

/// A string field added after older builds, read so that any other value
/// (null, a number, an object) becomes empty instead of failing the file.
fn lenient_string<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(serde_json::Value::deserialize(d)?.as_str().unwrap_or_default().to_string())
}

/// The picked keys, read so that a wrong shape (not an object, a key that
/// is not a string) costs only those, never the other settings.
fn lenient_keys<'de, D: serde::Deserializer<'de>>(d: D) -> Result<std::collections::BTreeMap<String, String>, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    let map = v.as_object().map(|o| o.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect());
    Ok(map.unwrap_or_default())
}

impl Settings {
    pub fn load() -> Settings {
        config_dir()
            .and_then(|d| std::fs::read(d.join("settings.json")).ok())
            .map(|b| Settings::from_json(&b))
            .unwrap_or_default()
    }

    /// A saved file read: a field it lacks takes its default, and a value
    /// out of range or unknown is put back in range.
    pub fn from_json(bytes: &[u8]) -> Settings {
        serde_json::from_slice::<Settings>(bytes).unwrap_or_default().checked()
    }

    fn checked(self) -> Settings {
        let mut s = self;
        s.font_size = s.font_size.clamp(8.0, 32.0);
        s.poll_seconds = s.poll_seconds.clamp(2, 300);
        s.sidebar_width = if s.sidebar_width.is_finite() { s.sidebar_width.clamp(208.0, 560.0) } else { 256.0 };
        s.side_panel_width = crate::panel_resize::checked_saved(s.side_panel_width, crate::panel_resize::DEFAULT_NARROW);
        s.side_panel_wide_width = crate::panel_resize::checked_saved(s.side_panel_wide_width, 0.0);
        s.thread_panel_width = crate::panel_resize::checked_saved(s.thread_panel_width, crate::panel_resize::DEFAULT_THREAD);
        let d = Settings::default();
        // The first builds' default, before the app followed the PWA's look.
        if s.font_family.trim().is_empty() || s.font_family == "Cascadia Mono" {
            s.font_family = d.font_family.clone();
        }
        if !UI_SCALES.contains(&s.ui_scale) {
            s.ui_scale = d.ui_scale;
        }
        if s.ui_font.trim().is_empty() {
            s.ui_font = d.ui_font.clone();
        }
        if !crate::theme::THEMES.iter().any(|t| t.0 == s.theme) {
            // Saved before themes had names, or by a newer build.
            s.theme = if s.dark { "dark" } else { "light" }.into();
        }
        s.custom_theme = s.custom_theme.checked();
        s.dark = s.theme_is_dark();
        if !crate::theme::ACCENTS.iter().any(|a| a.0 == s.accent) {
            s.accent = d.accent.clone();
        }
        if !NEW_TAB_VIEWS.contains(&s.new_tab_view.as_str()) {
            s.new_tab_view = d.new_tab_view.clone();
        }
        if !NEW_TAB_KINDS.contains(&s.new_tab_kind.as_str()) {
            s.new_tab_kind = d.new_tab_kind.clone();
        }
        if !CHAT_SEND_KEYS.contains(&s.chat_send_key.as_str()) {
            s.chat_send_key = d.chat_send_key.clone();
        }
        if !CHAT_WIDTHS.contains(&s.chat_width.as_str()) {
            s.chat_width = d.chat_width.clone();
        }
        if !CHAT_TEXT_SIZES.contains(&s.chat_text_size) {
            s.chat_text_size = d.chat_text_size;
        }
        if !TAB_GROUPS_LAYOUTS.contains(&s.tab_groups_layout.as_str()) {
            s.tab_groups_layout = d.tab_groups_layout.clone();
        }
        if !AFTER_CLOSE_TAB.contains(&s.after_close_tab.as_str()) {
            s.after_close_tab = d.after_close_tab.clone();
        }
        if !DEFAULT_EDITORS.contains(&s.default_editor.as_str()) {
            s.default_editor = d.default_editor.clone();
        }
        // Ctrl+W turned on in an older build: Close tab's key now.
        if std::mem::take(&mut s.ctrl_w_closes_tab) {
            s.shortcuts.entry("close_tab".into()).or_insert_with(|| "ctrl-w".into());
        }
        s.shortcuts = crate::shortcuts::checked(&s.shortcuts);
        s
    }

    /// The theme's base is dark (Dark, Soft dark, or Custom on either).
    pub fn theme_is_dark(&self) -> bool {
        match self.theme.as_str() {
            "light" => false,
            "custom" => self.custom_theme.base() != crate::theme::Base::Light,
            _ => true,
        }
    }

    /// Writes the settings now, on this thread (see [`writer`]).
    pub fn save(&self) {
        if let Some(dir) = config_dir() {
            writer::save_now(&dir, self);
        }
    }

    /// Writes the settings on the writer's thread, the newest of a burst
    /// once (see [`writer`]); [`writer::flush`] writes a pending one at quit.
    pub fn save_later(&self) {
        if let Some(dir) = config_dir() {
            writer::save_later(dir, self.clone());
        }
    }

    pub fn target(&self) -> Option<Target> {
        Target::from_id(&self.target)
    }
}

/// Where a target's cookies are kept.
pub fn cookie_path(target: &Target) -> Option<PathBuf> {
    let name: String = target
        .id()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '.' { c } else { '_' })
        .collect();
    config_dir().map(|d| d.join("cookies").join(format!("{name}.json")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults() {
        let d = Settings::default();
        assert_eq!((d.new_tab_view.as_str(), d.show_host_chip, d.chat_send_key.as_str()), ("chat", true, "ctrl-enter"));
        assert_eq!((d.chat_text_size, d.chat_width.as_str(), d.poll_seconds), (16, "full", 5));
        assert!(UI_SCALES.contains(&d.ui_scale) && POLL_INTERVALS.contains(&d.poll_seconds));
        // Kept awake while agents work, not on battery (upstream's defaults).
        assert!(d.keep_awake && !d.keep_awake_on_battery);
    }

    #[test]
    fn old_file_without_new_fields_loads() {
        let old = br#"{"target":"wsl:Ubuntu","dark":false,"accent":"teal","ui_font":"Fira Code","ui_scale":90,
            "font_family":"Cascadia Mono","font_size":13.0,"sidebar":true,"sidebar_width":361.0,"poll_seconds":15}"#;
        let s = Settings::from_json(old);
        assert_eq!((s.target.as_str(), s.dark, s.accent.as_str(), s.ui_scale), ("wsl:Ubuntu", false, "teal", 90));
        assert_eq!((s.sidebar_width, s.poll_seconds), (361.0, 15));
        // The first builds' default font moves to the new one.
        assert_eq!(s.font_family, "Consolas");
        assert_eq!((s.new_tab_view.as_str(), s.show_host_chip, s.chat_text_size), ("chat", true, 16));
        assert!(s.chat_copy_on_select);
        assert!(s.chat_show_corrected);
        assert_eq!(s.new_tab_kind, "claude");
        assert!(s.keep_awake && !s.keep_awake_on_battery);
    }

    #[test]
    fn out_of_range_values_are_clamped() {
        let bad = br#"{"font_size":99,"poll_seconds":0,"sidebar_width":5,"ui_scale":33,"accent":"mauve","ui_font":" ",
            "new_tab_view":"files","chat_send_key":"alt","chat_text_size":40,"chat_width":"huge",
            "new_tab_kind":"bash"}"#;
        let s = Settings::from_json(bad);
        let d = Settings::default();
        assert_eq!((s.font_size, s.poll_seconds, s.sidebar_width), (32.0, 2, 208.0));
        assert_eq!((s.ui_scale, s.accent.as_str(), s.ui_font.as_str()), (d.ui_scale, d.accent.as_str(), d.ui_font.as_str()));
        assert_eq!((s.new_tab_view, s.chat_send_key, s.chat_text_size, s.chat_width), (d.new_tab_view, d.chat_send_key, d.chat_text_size, d.chat_width));
        assert_eq!(s.new_tab_kind, d.new_tab_kind);
        // Not JSON at all: the defaults.
        assert_eq!(Settings::from_json(b"nope").poll_seconds, d.poll_seconds);
    }

    #[test]
    fn side_panel_widths_round_trip() {
        let d = Settings::default();
        assert_eq!((d.side_panel_width, d.side_panel_wide_width), (crate::panel_resize::DEFAULT_NARROW, 0.0));
        let mut s = d.clone();
        (s.side_panel_width, s.side_panel_wide_width, s.thread_panel_width) = (412.0, 900.0, 500.0);
        let back = Settings::from_json(&serde_json::to_vec(&s).unwrap());
        assert_eq!((back.side_panel_width, back.side_panel_wide_width, back.thread_panel_width), (412.0, 900.0, 500.0));
        let bad = Settings::from_json(br#"{"side_panel_width":-3,"side_panel_wide_width":1e9,"thread_panel_width":7}"#);
        assert_eq!(bad.thread_panel_width, crate::panel_resize::DEFAULT_THREAD);
        assert_eq!((bad.side_panel_width, bad.side_panel_wide_width), (crate::panel_resize::DEFAULT_NARROW, 0.0));
    }

    #[test]
    fn tab_group_settings() {
        // The PWA's defaults; an old file without them takes them.
        let s = Settings::from_json(br#"{"dark":true}"#);
        assert_eq!((s.tab_groups, s.tab_groups_layout.as_str(), s.sort_tabs), (true, "inline", true));
        assert!(s.tab_groups_collapsed.is_empty());
        let s = Settings::from_json(br#"{"tab_groups":false,"tab_groups_layout":"row","sort_tabs":false,"tab_groups_collapsed":["w\ng"]}"#);
        assert_eq!((s.tab_groups, s.tab_groups_layout.as_str(), s.sort_tabs), (false, "row", false));
        assert_eq!(s.tab_groups_collapsed, ["w\ng"]);
        // A file saved before sort_tabs, with the old groups-only switch
        // off: sorting is on all the same.
        assert!(Settings::from_json(br#"{"tab_groups_sort":false}"#).sort_tabs);
        // A layout this version does not know: the default.
        assert_eq!(Settings::from_json(br#"{"tab_groups_layout":"grid"}"#).tab_groups_layout, "inline");
    }

    #[test]
    fn theme_settings() {
        // A file from before named themes keeps its Light or Dark.
        assert_eq!(Settings::from_json(br#"{"dark":false}"#).theme, "light");
        assert_eq!(Settings::from_json(br#"{"dark":true}"#).theme, "dark");
        assert_eq!(Settings::default().theme, "dark");
        let s = Settings::from_json(br#"{"dark":true,"theme":"soft-dark"}"#);
        assert_eq!((s.theme.as_str(), s.dark), ("soft-dark", true));
        // An unknown theme: Dark or Light from `dark`.
        assert_eq!(Settings::from_json(br#"{"dark":false,"theme":"sepia"}"#).theme, "light");
        // A custom theme on Light writes dark: false for older builds.
        let s = Settings::from_json(br##"{"dark":true,"theme":"custom","custom_theme":{"base":"light","colors":{"chat":"#EEE","text":"x","nope":"#123456"}}}"##);
        assert_eq!((s.theme.as_str(), s.dark, s.custom_theme.base.as_str()), ("custom", false, "light"));
        assert_eq!(s.custom_theme.colors.len(), 1);
        assert_eq!(s.custom_theme.colors["chat"], "#eeeeee");
        // Saved and read back the same.
        let mut s = Settings::default();
        s.theme = "custom".into();
        s.custom_theme.colors.insert("user_msg".into(), "#3a4048".into());
        let back = Settings::from_json(&serde_json::to_vec(&s).unwrap());
        assert_eq!((back.theme, back.custom_theme), (s.theme, s.custom_theme));
    }

    #[test]
    fn a_bad_theme_value_keeps_the_other_settings() {
        // Each shape alone would have failed the whole file before.
        for bad in [
            r#""custom_theme":null"#,
            r#""custom_theme":"soft-dark""#,
            r#""custom_theme":{"colors":{"chat":123}}"#,
            r#""custom_theme":{"base":1}"#,
            r#""custom_theme":{"colors":[1,2]}"#,
            r#""custom_theme":{"colors":{"chat":{"r":1,"g":2,"b":3}}}"#,
            r#""theme":5"#,
            r#""theme":null"#,
        ] {
            let json = format!(r#"{{"target":"wsl:Ubuntu","font_size":15.0,"dark":false,{bad}}}"#);
            let s = Settings::from_json(json.as_bytes());
            assert_eq!((s.target.as_str(), s.font_size), ("wsl:Ubuntu", 15.0), "{bad}");
            assert_eq!(s.custom_theme.base, "soft-dark", "{bad}");
            assert!(s.custom_theme.colors.is_empty(), "{bad}");
        }
        // Good colours beside a bad one are kept.
        let s = Settings::from_json(br##"{"theme":"custom","custom_theme":{"base":"light","colors":{"chat":"#eeeeee","text":7}}}"##);
        assert_eq!((s.theme.as_str(), s.custom_theme.base.as_str()), ("custom", "light"));
        assert_eq!(s.custom_theme.colors.len(), 1);
        // A theme that is no string: Dark or Light from `dark`.
        assert_eq!(Settings::from_json(br#"{"dark":false,"theme":5}"#).theme, "light");
    }

    #[test]
    fn ctrl_w_settings() {
        // Close tab has its default keys, and goes to the next tab.
        let d = Settings::default();
        assert_eq!((d.shortcuts.is_empty(), d.after_close_tab.as_str()), (true, "next"));
        let old = Settings::from_json(br#"{"target":"wsl:Ubuntu","font_size":13.0}"#);
        assert_eq!((old.shortcuts.is_empty(), old.after_close_tab.as_str()), (true, "next"));
        // An older build's Ctrl+W switch becomes Close tab's key, and is
        // not written again.
        let on = Settings::from_json(br#"{"ctrl_w_closes_tab":true,"after_close_tab":"previous"}"#);
        assert_eq!((on.shortcuts.get("close_tab").map(String::as_str), on.after_close_tab.as_str()), (Some("ctrl-w"), "previous"));
        assert!(!on.ctrl_w_closes_tab);
        assert!(!String::from_utf8(serde_json::to_vec(&on).unwrap()).unwrap().contains("ctrl_w_closes_tab"));
        // A key picked since wins over the old switch.
        let both = Settings::from_json(br#"{"ctrl_w_closes_tab":true,"shortcuts":{"close_tab":"ctrl-alt-w"}}"#);
        assert_eq!(both.shortcuts.get("close_tab").map(String::as_str), Some("ctrl-alt-w"));
        // A value this version does not know: the next tab.
        assert_eq!(Settings::from_json(br#"{"after_close_tab":"first"}"#).after_close_tab, "next");
    }

    #[test]
    fn default_editor_is_zed() {
        assert_eq!(Settings::default().default_editor, "zed");
        assert_eq!(Settings::from_json(br#"{"font_size":13.0}"#).default_editor, "zed");
        assert_eq!(Settings::from_json(br#"{"default_editor":"vscode"}"#).default_editor, "vscode");
        // Unknown or not a string: Zed, the other settings kept.
        assert_eq!(Settings::from_json(br#"{"default_editor":"vim"}"#).default_editor, "zed");
        let s = Settings::from_json(br#"{"default_editor":3,"font_size":15.0}"#);
        assert_eq!((s.default_editor.as_str(), s.font_size), ("zed", 15.0));
    }

    #[test]
    fn custom_shortcuts_round_trip() {
        let mut s = Settings::default();
        s.shortcuts.insert("close_tab".into(), "ctrl-w".into());
        s.shortcuts.insert("split_right".into(), "ctrl-alt-right".into());
        let back = Settings::from_json(&serde_json::to_vec(&s).unwrap());
        assert_eq!(back.shortcuts, s.shortcuts);
        // A wrong shape costs only the keys; a pick that is not a key, or
        // another shortcut's, is dropped on reading.
        let bad = Settings::from_json(br#"{"font_size":13.0,"shortcuts":["ctrl-w"]}"#);
        assert_eq!((bad.font_size, bad.shortcuts.is_empty()), (13.0, true));
        let clash = Settings::from_json(br#"{"shortcuts":{"close_tab":"ctrl-w","new_tab":"ctrl-w","zoom_pane":7,"quit":"x"}}"#);
        // Of the two with Ctrl+W, the one later in Settings' list goes.
        assert_eq!(clash.shortcuts.into_iter().collect::<Vec<_>>(), [("new_tab".to_string(), "ctrl-w".to_string())]);
    }
}

/// Every write of the settings file goes through here, so that writes from
/// the UI thread and the background never mix up: each snapshot takes a
/// number when it is asked for, the writes are serial (one lock), a write
/// older than the last one written is skipped, and each goes through a tmp
/// file of its own before its rename. Background saves keep only the newest
/// snapshot waiting, written by one thread that ends when none waits.
pub mod writer {
    use super::Settings;
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(1);

    struct Written {
        generation: u64,
    }
    static WRITE: Mutex<Written> = Mutex::new(Written { generation: 0 });

    struct Pending {
        next: Option<(PathBuf, u64, Settings)>,
        running: bool,
    }
    static PENDING: Mutex<Pending> = Mutex::new(Pending { next: None, running: false });

    /// Writes `s` as generation `generation` into `dir`, unless a newer one
    /// was written already. Returns whether it wrote.
    fn write(dir: &Path, generation: u64, s: &Settings) -> bool {
        let mut w = WRITE.lock().unwrap_or_else(|e| e.into_inner());
        if generation <= w.generation {
            return false;
        }
        let _ = std::fs::create_dir_all(dir);
        let Ok(bytes) = serde_json::to_vec_pretty(s) else { return false };
        let tmp = dir.join(format!("settings.json.{}.{generation}.tmp", std::process::id()));
        if std::fs::write(&tmp, bytes).is_ok() && std::fs::rename(&tmp, dir.join("settings.json")).is_ok() {
            w.generation = generation;
            true
        } else {
            let _ = std::fs::remove_file(&tmp);
            false
        }
    }

    pub fn save_now(dir: &Path, s: &Settings) {
        let generation = NEXT.fetch_add(1, Ordering::SeqCst);
        // A waiting background save is older: it is dropped.
        {
            let mut p = PENDING.lock().unwrap_or_else(|e| e.into_inner());
            if p.next.as_ref().is_some_and(|(_, g, _)| *g < generation) {
                p.next = None;
            }
        }
        write(dir, generation, s);
    }

    pub fn save_later(dir: PathBuf, s: Settings) {
        let generation = NEXT.fetch_add(1, Ordering::SeqCst);
        let mut p = PENDING.lock().unwrap_or_else(|e| e.into_inner());
        p.next = Some((dir, generation, s));
        if p.running {
            return;
        }
        p.running = true;
        drop(p);
        let spawned = std::thread::Builder::new().name("settings-writer".into()).spawn(|| {
            loop {
                let next = {
                    let mut p = PENDING.lock().unwrap_or_else(|e| e.into_inner());
                    match p.next.take() {
                        Some(n) => n,
                        None => {
                            p.running = false;
                            return;
                        }
                    }
                };
                write(&next.0, next.1, &next.2);
            }
        });
        if spawned.is_err() {
            // No thread: write here rather than lose it.
            flush();
        }
    }

    /// Writes a waiting background save now (at quit).
    pub fn flush() {
        let next = {
            let mut p = PENDING.lock().unwrap_or_else(|e| e.into_inner());
            p.next.take()
        };
        if let Some((dir, generation, s)) = next {
            write(&dir, generation, &s);
        }
        // A write in progress on the writer's thread ends before this
        // returns: wait for the lock it holds.
        drop(WRITE.lock().unwrap_or_else(|e| e.into_inner()));
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_burst_of_saves_leaves_the_newest_parsed() {
            let dir = std::env::temp_dir().join(format!("termote-settings-test-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            let mut s = Settings::default();
            for i in 0..200u32 {
                s.sidebar_width = 208.0 + i as f32;
                if i % 7 == 0 {
                    save_now(&dir, &s);
                } else {
                    save_later(dir.clone(), s.clone());
                }
            }
            flush();
            // The writer thread may still be finishing its own last write.
            for _ in 0..100 {
                if !PENDING.lock().unwrap().running {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            let text = std::fs::read_to_string(dir.join("settings.json")).unwrap();
            let read: Settings = serde_json::from_str(&text).unwrap();
            assert_eq!(read.sidebar_width, 208.0 + 199.0);
            let leftovers = std::fs::read_dir(&dir).unwrap().filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().ends_with(".tmp")).count();
            assert_eq!(leftovers, 0);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}

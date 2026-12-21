//! The icons, logos and fonts built into the exe (assets/). Icons: Lucide
//! (ISC, assets/icons/LICENSE-lucide); agent logos: lobe-icons (MIT), as the PWA
//! draws them; font: Fira Code (OFL, assets/fonts/LICENSE-fira-code.txt), the
//! interface font the PWA ships.

use gpui::{AssetSource, SharedString};
use std::borrow::Cow;

macro_rules! files { ($($p:literal),* $(,)?) => { &[$(($p, include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/", $p)) as &[u8])),*] } }

static FILES: &[(&str, &[u8])] = files![
    "app-icon.svg",
    "icons/arrow-down.svg",
    "icons/arrow-up.svg",
    "icons/bot.svg",
    "icons/check.svg",
    "icons/chevron-down.svg",
    "icons/chevron-left.svg",
    "icons/chevron-right.svg",
    "icons/circle-alert.svg",
    "icons/circle-check.svg",
    "icons/circle-dot.svg",
    "icons/columns-2.svg",
    "icons/command.svg",
    "icons/copy.svg",
    "icons/ellipsis.svg",
    "icons/eye-off.svg",
    "icons/file-braces.svg",
    "icons/file-code.svg",
    "icons/file-image.svg",
    "icons/file-text.svg",
    "icons/file.svg",
    "icons/folder-open.svg",
    "icons/folder-plus.svg",
    "icons/folder-tree.svg",
    "icons/folder.svg",
    "icons/gauge.svg",
    "icons/git-branch.svg",
    "icons/git-compare.svg",
    "icons/house.svg",
    "icons/info.svg",
    "icons/keyboard.svg",
    "icons/layout-dashboard.svg",
    "icons/loader-circle.svg",
    "icons/lock.svg",
    "icons/log-out.svg",
    "icons/maximize.svg",
    "icons/message-square.svg",
    "icons/messages-square.svg",
    "icons/minimize.svg",
    "icons/minus.svg",
    "icons/monitor-smartphone.svg",
    "icons/palette.svg",
    "icons/panel-left-close.svg",
    "icons/panel-left-open.svg",
    "icons/panel-left.svg",
    "icons/pencil.svg",
    "icons/plus.svg",
    "icons/refresh-cw.svg",
    "icons/rows-2.svg",
    "icons/search.svg",
    "icons/send-horizontal.svg",
    "icons/server.svg",
    "icons/settings.svg",
    "icons/smartphone.svg",
    "icons/square-terminal.svg",
    "icons/termote.svg",
    "icons/undo-2.svg",
    "icons/wifi-off.svg",
    "icons/wifi.svg",
    "icons/workflow.svg",
    "icons/x.svg",
    "logos/claude.svg",
    "logos/codex.svg",
    "logos/copilot.svg",
    "logos/gemini.svg",
];

pub static FONTS: &[&[u8]] = &[
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/fonts/FiraCode-Regular.ttf")),
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/fonts/FiraCode-Medium.ttf")),
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/fonts/FiraCode-SemiBold.ttf")),
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/fonts/FiraCode-Bold.ttf")),
];

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        Ok(FILES.iter().find(|(p, _)| *p == path).map(|(_, b)| Cow::Borrowed(*b)))
    }

    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        Ok(FILES.iter().filter(|(p, _)| p.starts_with(path)).map(|(p, _)| SharedString::from(*p)).collect())
    }
}

/// The app's own icon: the owl in a rust-coloured cog (scripts/make-app-icon.mjs),
/// drawn in its colours with img(), not tinted as svg() would.
pub const APP_ICON: &str = "app-icon.svg";

/// The path of a Lucide icon by its name (assets/icons).
pub fn icon(name: &str) -> SharedString {
    format!("icons/{name}.svg").into()
}

/// The logo of an agent by the name the server reports, if there is one.
pub fn agent_logo(name: &str) -> Option<SharedString> {
    let n = name.to_ascii_lowercase();
    ["claude", "codex", "gemini", "copilot"]
        .into_iter()
        .find(|k| n == *k || n.starts_with(k))
        .map(|k| format!("logos/{k}.svg").into())
}

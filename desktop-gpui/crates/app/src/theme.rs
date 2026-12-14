//! The app's colours: the PWA's "neutral" style (pwa/src/index.css), dark and
//! light, with its accent colours (pwa/src/ui-style.ts) and the terminal's
//! xterm palette (pwa/src/components/terminal-view.tsx).

use gpui::{App, Global, Hsla, Rgba, rgb};
use termote_term::Palette;

#[derive(Clone)]
pub struct Theme {
    pub dark: bool,
    // --tm-bg, --tm-surface, --tm-surface-raised, --tm-term-bg
    pub bg: Hsla,
    pub surface: Hsla,
    pub raised: Hsla,
    pub term_bg: Hsla,
    // --tm-fg, --tm-fg-muted, --tm-fg-subtle
    pub text: Hsla,
    pub muted: Hsla,
    pub subtle: Hsla,
    pub border: Hsla,
    pub border_strong: Hsla,
    pub accent: Hsla,
    /// Text on the accent (--tm-accent-fg).
    pub accent_fg: Hsla,
    /// A selected item's accent text (--tm-accent-text).
    pub accent_text_sel: Hsla,
    pub accent_soft: Hsla,
    pub overlay: Hsla,
    pub ok: Hsla,
    pub warn: Hsla,
    pub danger: Hsla,
    pub info: Hsla,
    pub avatars: [Hsla; 8],
    // Older names the screens use.
    pub sidebar_bg: Hsla,
    pub panel_bg: Hsla,
    pub input_bg: Hsla,
    pub hover: Hsla,
    pub selected: Hsla,
    pub accent_text: Hsla,
    pub selection: Hsla,
    pub term: Palette,
    pub term_selection: Hsla,
}

impl Global for Theme {}

fn h(c: u32) -> Hsla {
    rgb(c).into()
}

fn rgba(c: u32, a: f32) -> Hsla {
    Rgba { r: ((c >> 16) & 0xff) as f32 / 255.0, g: ((c >> 8) & 0xff) as f32 / 255.0, b: (c & 0xff) as f32 / 255.0, a }
        .into()
}

/// The accent colours a user can pick, as the PWA names them: (id, light
/// [accent, accent-fg, accent-text], dark [...]). "auto" is the style's own.
pub const ACCENTS: &[(&str, [u32; 3], [u32; 3])] = &[
    ("auto", [0x4f46e5, 0xffffff, 0x4f46e5], [0x818cf8, 0x0b0b1a, 0x909af9]),
    ("indigo", [0x4f46e5, 0xffffff, 0x4f46e5], [0x818cf8, 0x0b0b1a, 0x97a0f9]),
    ("blue", [0x0062cc, 0xffffff, 0x0060c8], [0x4c9cf8, 0x050d18, 0x67abf9]),
    ("teal", [0x0f766e, 0xffffff, 0x0e7069], [0x2dd4bf, 0x04201c, 0x2dd4bf]),
    ("green", [0x0d7a41, 0xffffff, 0x0c733d], [0x3ddc84, 0x04140b, 0x3ddc84]),
    ("orange", [0xb83f0b, 0xffffff, 0xb03c0b], [0xfb923c, 0x1f0d02, 0xfb923c]),
    ("pink", [0xbe185d, 0xffffff, 0xbc185c], [0xf472b6, 0x22061a, 0xf581be]),
    ("violet", [0x7c3aed, 0xffffff, 0x7834ec], [0xa78bfa, 0x120a26, 0xb299fb]),
];

impl Theme {
    pub fn new(dark: bool, accent: &str) -> Theme {
        let (id, light_a, dark_a) = ACCENTS.iter().find(|a| a.0 == accent).copied().unwrap_or(ACCENTS[0]);
        let [acc, acc_fg, acc_text] = if dark { dark_a } else { light_a };
        let custom = id != "auto";
        let soft = rgba(acc, if dark { 0.14 } else { 0.08 });
        if dark {
            let surface = h(0x202024);
            let raised = h(0x29292e);
            Theme {
                dark,
                bg: h(0x1a1a1d),
                surface,
                raised,
                term_bg: h(0x0c0c0e),
                text: h(0xc5c5cb),
                muted: h(0xa4a4ae),
                subtle: h(0x93939c),
                border: h(0x2f2f34),
                border_strong: h(0x424249),
                accent: h(acc),
                accent_fg: h(acc_fg),
                accent_text_sel: h(acc_text),
                accent_soft: soft,
                overlay: rgba(0x000000, 0.6),
                ok: h(0x4ade80),
                warn: h(0xfbbf24),
                danger: h(0xf87171),
                info: h(0x60a5fa),
                avatars: [0x991b1b, 0x9a3412, 0x854d0e, 0x166534, 0x115e59, 0x075985, 0x4338ca, 0x86198f].map(h),
                sidebar_bg: surface,
                panel_bg: surface,
                input_bg: raised,
                hover: raised,
                selected: soft,
                accent_text: h(acc_fg),
                selection: rgba(acc, 0.32),
                term: Palette {
                    fg: 0xd2d2d2,
                    bg: 0x0c0c0e,
                    cursor: if custom { acc } else { 0xadadad },
                    ansi: [
                        0x000000, 0xf22200, 0x5ea702, 0xcfae00, 0x457fba, 0x95709a, 0x00a7aa, 0xdbded8, 0x7b7d79,
                        0xf54235, 0x99e343, 0xfdeb61, 0x84b0d8, 0xbc94b7, 0x37e6e8, 0xf1f1f0,
                    ],
                },
                term_selection: if custom { rgba(acc, 0.32) } else { rgba(0xffffff, 0.2) },
            }
        } else {
            let surface = h(0xf0f0f2);
            let raised = h(0xffffff);
            Theme {
                dark,
                bg: h(0xf7f7f8),
                surface,
                raised,
                term_bg: h(0xf7f7f8),
                text: h(0x27272a),
                muted: h(0x52525b),
                subtle: h(0x63636b),
                border: h(0xe1e1e5),
                border_strong: h(0xd1d1d6),
                accent: h(acc),
                accent_fg: h(acc_fg),
                accent_text_sel: h(acc_text),
                accent_soft: soft,
                overlay: rgba(0x09090b, 0.35),
                ok: h(0x15773a),
                warn: h(0x975c06),
                danger: h(0xc81e1e),
                info: h(0x2563eb),
                avatars: [0xb91c1c, 0xc2410c, 0xa16207, 0x15803d, 0x0f766e, 0x0369a1, 0x4f46e5, 0xa21caf].map(h),
                sidebar_bg: surface,
                panel_bg: surface,
                input_bg: raised,
                hover: raised,
                selected: soft,
                accent_text: h(acc_fg),
                selection: rgba(acc, 0.28),
                term: Palette {
                    fg: 0x24292e,
                    bg: 0xf7f7f8,
                    cursor: if custom { acc } else { 0x24292e },
                    ansi: [
                        0x24292e, 0xd42d3d, 0x208037, 0x8c6c00, 0x0366d6, 0x6f42c1, 0x1b7c83, 0x68707a, 0x586069,
                        0xb11f2b, 0x19682b, 0x705805, 0x0052b0, 0x582fa3, 0x226475, 0x545b63,
                    ],
                },
                term_selection: if custom { rgba(acc, 0.28) } else { rgba(0x0366d6, 0.3) },
            }
        }
    }

    pub fn set(dark: bool, accent: &str, cx: &mut App) {
        cx.set_global(Theme::new(dark, accent));
    }

    /// A group's avatar colour, as the PWA picks it (utils/group-avatar.ts):
    /// FNV-1a over the name's UTF-16 units, modulo 8.
    pub fn avatar(&self, name: &str) -> Hsla {
        let mut hash: u32 = 0x811c9dc5;
        for u in name.encode_utf16() {
            hash ^= u as u32;
            hash = hash.wrapping_mul(0x01000193);
        }
        self.avatars[(hash % 8) as usize]
    }
}

/// A 0xRRGGBB colour as GPUI's.
pub fn color(c: u32) -> Hsla {
    rgb(c).into()
}

/// The UI's radii (neutral style): controls, panels, sheets.
pub const RADIUS_CONTROL: f32 = 7.0;
pub const RADIUS_PANEL: f32 = 10.0;

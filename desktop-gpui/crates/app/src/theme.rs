//! The app's colours: the PWA's "neutral" style (pwa/src/index.css), dark and
//! light, with its accent colours (pwa/src/ui-style.ts) and the terminal's
//! xterm palette (pwa/src/components/terminal-view.tsx); a soft dark theme of
//! this app's own (calm mid-dark surfaces, no pure white, muted accents); and
//! a custom theme: one of those as its base, with the colours of chosen parts
//! replaced (docs/themes.md).
//!
//! A theme is built once, when it is picked or edited, and kept as a global:
//! drawing only reads it.

use gpui::{App, Global, Hsla, Rgba, rgb};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use termote_term::Palette;

#[derive(Clone)]
pub struct Theme {
    /// The base is dark (Dark, Soft dark, or a custom theme on either).
    pub dark: bool,
    // --tm-bg, --tm-surface, --tm-surface-raised, --tm-term-bg
    pub bg: Hsla,
    pub surface: Hsla,
    /// Menus, dialogs, cards, tooltips.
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
    /// Text and marks on an avatar's or a tab group's colour, and a switch's
    /// knob: white, or off-white in Soft dark.
    pub on_color: Hsla,
    // The parts a custom theme can colour (PARTS).
    /// The left panel: the workspaces.
    pub sidebar_bg: Hsla,
    /// The Agents panel, under the workspaces.
    pub agents_bg: Hsla,
    /// The Chat's (and a thread's) background.
    pub chat_bg: Hsla,
    pub user_msg_bg: Hsla,
    /// How much of the accent tints the user's messages by default.
    pub user_tint: f32,
    pub ai_msg_bg: Hsla,
    /// The message box (composer) and the Chat's other text fields.
    pub composer_bg: Hsla,
    /// The right-hand vertical rail.
    pub rail_bg: Hsla,
    /// The Files and Git panels on the right.
    pub side_bg: Hsla,
    /// The header: the tabs.
    pub tab_bar_bg: Hsla,
    /// Code blocks, tables, tool output.
    pub code_bg: Hsla,
    /// A shell's command output in the Chat: Dark and Light keep their
    /// surface; it follows the code blocks' colour once that is chosen.
    pub output_bg: Hsla,
    /// A code block's language line.
    pub code_head_bg: Hsla,
    /// The text fields inside cards and sheets (a question's own answer, a
    /// new job's task); they follow the typing area once that is chosen.
    pub field_bg: Hsla,
    // Older names the screens use.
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

/// A GPUI colour as 0xRRGGBB (its alpha left out).
pub fn to_u32(c: Hsla) -> u32 {
    let Rgba { r, g, b, .. } = c.to_rgb();
    let q = |v: f32| (v.clamp(0., 1.) * 255.).round() as u32;
    (q(r) << 16) | (q(g) << 8) | q(b)
}

/// `top` over `under` at `a` (0: under, 1: top), in sRGB as a browser blends.
pub fn mix(under: u32, top: u32, a: f32) -> u32 {
    let ch = |c: u32, s: u32| ((c >> s) & 0xff) as f32;
    let one = |s: u32| ((ch(under, s) * (1. - a) + ch(top, s) * a).round().clamp(0., 255.) as u32) << s;
    one(16) | one(8) | one(0)
}

/// Two colours a rounding apart (each channel within 1).
fn near(a: u32, b: u32) -> bool {
    [16, 8, 0].iter().all(|s| (((a >> s) & 0xff) as i32 - ((b >> s) & 0xff) as i32).abs() <= 1)
}

/// "#1a2b3c", "1a2b3c", "#abc" or "abc" (spaces around ignored) as
/// 0xRRGGBB; None for anything else.
pub fn parse_hex(s: &str) -> Option<u32> {
    let s = s.trim();
    let s = s.strip_prefix('#').unwrap_or(s);
    if !s.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    match s.len() {
        6 => u32::from_str_radix(s, 16).ok(),
        3 => {
            let v = u32::from_str_radix(s, 16).ok()?;
            let (r, g, b) = ((v >> 8) & 0xf, (v >> 4) & 0xf, v & 0xf);
            Some(((r * 17) << 16) | ((g * 17) << 8) | (b * 17))
        }
        _ => None,
    }
}

/// 0xRRGGBB as "#rrggbb".
pub fn hex(c: u32) -> String {
    format!("#{:06x}", c & 0xffffff)
}

/// WCAG 2's relative luminance of 0xRRGGBB.
pub fn luminance(c: u32) -> f32 {
    let lin = |s: u32| {
        let v = ((c >> s) & 0xff) as f32 / 255.;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * lin(16) + 0.7152 * lin(8) + 0.0722 * lin(0)
}

/// WCAG 2's contrast ratio of two colours, 1 to 21.
pub fn contrast(a: u32, b: u32) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// The contrast WCAG AA asks of body text.
pub const AA_TEXT: f32 = 4.5;
/// Below this a custom colour is refused where it would put text on a
/// background: it could no longer be read (AA's floor for large text).
pub const MIN_TEXT: f32 = 3.0;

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

/// A built-in theme, which a custom theme starts from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Base {
    Dark,
    SoftDark,
    Light,
}

impl Base {
    pub const ALL: [Base; 3] = [Base::Dark, Base::SoftDark, Base::Light];

    pub fn id(self) -> &'static str {
        match self {
            Base::Dark => "dark",
            Base::SoftDark => "soft-dark",
            Base::Light => "light",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Base::Dark => "Dark",
            Base::SoftDark => "Soft dark",
            Base::Light => "Light",
        }
    }

    pub fn from_id(id: &str) -> Option<Base> {
        Base::ALL.into_iter().find(|b| b.id() == id)
    }
}

/// The themes Settings offers, as saved (Settings::theme), with their names.
pub const THEMES: &[(&str, &str)] = &[("light", "Light"), ("dark", "Dark"), ("soft-dark", "Soft dark"), ("custom", "Custom")];

/// A custom theme as saved: its base and the parts given a colour of their
/// own ("#rrggbb" by part id, PARTS). Read leniently (its Deserialize): a
/// value of the wrong shape, by hand or from another build, is left out and
/// never costs the other settings.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CustomTheme {
    pub base: String,
    pub colors: BTreeMap<String, String>,
}

impl Default for CustomTheme {
    fn default() -> Self {
        CustomTheme { base: Base::SoftDark.id().into(), colors: BTreeMap::new() }
    }
}

impl<'de> Deserialize<'de> for CustomTheme {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = serde_json::Value::deserialize(d)?;
        let mut c = CustomTheme::default();
        if let Some(b) = v.get("base").and_then(|b| b.as_str()) {
            c.base = b.to_string();
        }
        if let Some(colors) = v.get("colors").and_then(|m| m.as_object()) {
            c.colors = colors.iter().filter_map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_string()))).collect();
        }
        Ok(c)
    }
}

impl CustomTheme {
    /// A saved one read: an unknown base becomes Soft dark; a part this
    /// version does not know, or a value that is no colour, is dropped; the
    /// colours kept are written "#rrggbb".
    pub fn checked(mut self) -> CustomTheme {
        if Base::from_id(&self.base).is_none() {
            self.base = Base::SoftDark.id().into();
        }
        self.colors = std::mem::take(&mut self.colors)
            .into_iter()
            .filter(|(k, _)| part(k).is_some())
            .filter_map(|(k, v)| parse_hex(&v).map(|c| (k, hex(c))))
            .collect();
        self
    }

    pub fn base(&self) -> Base {
        Base::from_id(&self.base).unwrap_or(Base::SoftDark)
    }

    /// The part's own colour, if it has one.
    pub fn color(&self, id: &str) -> Option<u32> {
        self.colors.get(id).and_then(|v| parse_hex(v))
    }
}

/// What a part's colour is, for its presets and the contrast check.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PartKind {
    /// A background the interface's text is drawn on.
    Background,
    /// The interface's text.
    Text,
    /// Secondary text (hints, times).
    Muted,
    /// Buttons, links, the selection.
    Accent,
    Border,
    TermBg,
    TermFg,
}

/// A part of the window a custom theme can colour.
pub struct Part {
    pub id: &'static str,
    pub label: &'static str,
    pub kind: PartKind,
    get: fn(&Theme) -> Hsla,
    set: fn(&mut Theme, u32),
}

impl Part {
    pub fn get(&self, t: &Theme) -> u32 {
        to_u32((self.get)(t))
    }
}

fn set_accent(t: &mut Theme, c: u32) {
    let bg = to_u32(t.chat_bg);
    let soft_a = if t.dark { 0.14 } else { 0.08 };
    // A user message that showed the accent's tint follows it.
    let tinted = near(to_u32(t.user_msg_bg), mix(bg, to_u32(t.accent), t.user_tint));
    t.accent = h(c);
    t.accent_text_sel = h(c);
    // The dark or the light text that reads better on it.
    let fg = if contrast(c, 0x111111) >= contrast(c, 0xffffff) { 0x111111 } else { 0xffffff };
    t.accent_fg = h(fg);
    t.accent_text = h(fg);
    t.accent_soft = rgba(c, soft_a);
    t.selected = t.accent_soft;
    t.selection = rgba(c, 0.3);
    t.term.cursor = c;
    t.term_selection = rgba(c, 0.3);
    if tinted {
        t.user_msg_bg = h(mix(bg, c, t.user_tint));
    }
}

/// The Chat's colour; the user's messages that showed the accent's tint
/// over it keep showing it over the new one.
fn set_chat(t: &mut Theme, c: u32) {
    let tinted = near(to_u32(t.user_msg_bg), mix(to_u32(t.chat_bg), to_u32(t.accent), t.user_tint));
    t.chat_bg = h(c);
    if tinted {
        t.user_msg_bg = h(mix(c, to_u32(t.accent), t.user_tint));
    }
}

/// The parts a custom theme can colour, in the order Settings lists them.
/// The accent comes before the user's messages, whose default tint follows
/// it.
pub const PARTS: &[Part] = &[
    Part { id: "sidebar", label: "Left panel (workspaces)", kind: PartKind::Background, get: |t| t.sidebar_bg, set: |t, c| t.sidebar_bg = h(c) },
    Part { id: "agents", label: "Agents panel", kind: PartKind::Background, get: |t| t.agents_bg, set: |t, c| t.agents_bg = h(c) },
    Part { id: "tab_bar", label: "Tab bar", kind: PartKind::Background, get: |t| t.tab_bar_bg, set: |t, c| t.tab_bar_bg = h(c) },
    Part { id: "accent", label: "Accent", kind: PartKind::Accent, get: |t| t.accent, set: set_accent },
    Part { id: "chat", label: "Chat background", kind: PartKind::Background, get: |t| t.chat_bg, set: set_chat },
    Part { id: "user_msg", label: "Your messages", kind: PartKind::Background, get: |t| t.user_msg_bg, set: |t, c| t.user_msg_bg = h(c) },
    Part { id: "ai_msg", label: "Agent messages", kind: PartKind::Background, get: |t| t.ai_msg_bg, set: |t, c| t.ai_msg_bg = h(c) },
    Part {
        id: "composer",
        label: "Typing area",
        kind: PartKind::Background,
        get: |t| t.composer_bg,
        set: |t, c| {
            t.composer_bg = h(c);
            t.field_bg = h(c);
        },
    },
    Part {
        id: "code",
        label: "Code blocks and tables",
        kind: PartKind::Background,
        get: |t| t.code_bg,
        set: |t, c| {
            t.code_bg = h(c);
            t.output_bg = h(c);
            t.code_head_bg = h(mix(c, to_u32(t.text), 0.04));
        },
    },
    Part { id: "rail", label: "Right rail", kind: PartKind::Background, get: |t| t.rail_bg, set: |t, c| t.rail_bg = h(c) },
    Part { id: "side", label: "Files and Git panels", kind: PartKind::Background, get: |t| t.side_bg, set: |t, c| t.side_bg = h(c) },
    Part {
        id: "raised",
        label: "Menus, dialogs and cards",
        kind: PartKind::Background,
        get: |t| t.raised,
        set: |t, c| {
            t.raised = h(c);
            t.hover = h(c);
            t.input_bg = h(c);
        },
    },
    Part {
        id: "window",
        label: "Window background",
        kind: PartKind::Background,
        get: |t| t.bg,
        set: |t, c| {
            let (old_bg, old_surface) = (to_u32(t.bg), to_u32(t.surface));
            t.bg = h(c);
            t.surface = h(mix(c, to_u32(t.text), 0.03));
            t.panel_bg = t.surface;
            // The fields that showed the window's colours follow them.
            let follow = |f: &mut Hsla, was: u32, now: Hsla| {
                if near(to_u32(*f), was) {
                    *f = now;
                }
            };
            follow(&mut t.output_bg, old_surface, t.surface);
            follow(&mut t.code_head_bg, old_surface, t.surface);
            follow(&mut t.field_bg, old_bg, t.bg);
        },
    },
    Part { id: "text", label: "Text", kind: PartKind::Text, get: |t| t.text, set: |t, c| t.text = h(c) },
    Part {
        id: "muted",
        label: "Muted text",
        kind: PartKind::Muted,
        get: |t| t.muted,
        set: |t, c| {
            t.muted = h(c);
            t.subtle = h(mix(c, to_u32(t.chat_bg), 0.12));
        },
    },
    Part {
        id: "border",
        label: "Borders",
        kind: PartKind::Border,
        get: |t| t.border,
        set: |t, c| {
            t.border = h(c);
            t.border_strong = h(mix(c, to_u32(t.text), 0.12));
        },
    },
    Part {
        id: "term_bg",
        label: "Terminal background",
        kind: PartKind::TermBg,
        get: |t| t.term_bg,
        set: |t, c| {
            t.term_bg = h(c);
            t.term.bg = c;
        },
    },
    Part { id: "term_fg", label: "Terminal text", kind: PartKind::TermFg, get: |t| h(t.term.fg), set: |t, c| t.term.fg = c },
];

pub fn part(id: &str) -> Option<&'static Part> {
    PARTS.iter().find(|p| p.id == id)
}

/// The colours the editor offers under a part, by what it is and whether
/// the base is dark.
pub fn presets(kind: PartKind, dark: bool) -> &'static [u32] {
    match (kind, dark) {
        (PartKind::Background | PartKind::TermBg, true) => &[
            0x1e2125, 0x25292e, 0x2b2f34, 0x30343a, 0x363a41, 0x3a3f47, 0x2f2b28, 0x34302c, 0x2a3130, 0x2c2f3a, 0x313744,
        ],
        (PartKind::Background | PartKind::TermBg, false) => {
            &[0xf7f7f8, 0xf0f0f2, 0xe9eaec, 0xe4e6e9, 0xefe9df, 0xe8e2d6, 0xe3e9e4, 0xe4e8ef, 0xdcdfe3, 0xd5d9de]
        }
        (PartKind::Text | PartKind::TermFg, true) => &[0xd6d9dc, 0xcdd1d4, 0xc5c5cb, 0xbfc4c9, 0xd9d3c7, 0xe0e2e4],
        (PartKind::Text | PartKind::TermFg, false) => &[0x27272a, 0x2f3338, 0x3a3f45, 0x24292e, 0x3b352d],
        (PartKind::Muted, true) => &[0xaeb3b9, 0xa4a4ae, 0x9ea4ab, 0xb3ada2, 0x98a3ad],
        (PartKind::Muted, false) => &[0x52525b, 0x5a6068, 0x63636b, 0x6b6257],
        (PartKind::Accent, true) => &[0x8fa8c8, 0x82a6cf, 0x86b6b0, 0x9cbf88, 0xd6b878, 0xd49a75, 0xc99aa8, 0xa99cc8],
        (PartKind::Accent, false) => &[0x4f46e5, 0x0062cc, 0x0f766e, 0x0d7a41, 0xb83f0b, 0xbe185d, 0x7c3aed, 0x3d5a80],
        (PartKind::Border, true) => &[0x2f2f34, 0x3c4148, 0x444a52, 0x4a5058, 0x3d3a36],
        (PartKind::Border, false) => &[0xe1e1e5, 0xd1d1d6, 0xc8ccd1, 0xd9d2c6],
    }
}

/// The backgrounds the interface's text is drawn on, as (label, colour).
pub fn text_backgrounds(t: &Theme) -> Vec<(&'static str, u32)> {
    PARTS.iter().filter(|p| p.kind == PartKind::Background).map(|p| (p.label, p.get(t))).collect()
}

/// The lowest contrast of `fg` on the interface's backgrounds, with that
/// background's name.
pub fn worst_contrast(fg: u32, t: &Theme) -> (f32, &'static str) {
    text_backgrounds(t).into_iter().map(|(l, bg)| (contrast(fg, bg), l)).fold((f32::MAX, ""), |a, b| if b.0 < a.0 { b } else { a })
}

/// A part's contrast, and what it is measured against: text on a
/// background, a text colour on its worst background. None for borders.
pub fn part_contrast(p: &Part, t: &Theme) -> Option<(f32, String)> {
    let c = p.get(t);
    match p.kind {
        PartKind::Background => Some((contrast(to_u32(t.text), c), "text on it".into())),
        PartKind::Text | PartKind::Muted => {
            let (r, on) = worst_contrast(c, t);
            Some((r, format!("on {}", on.to_lowercase())))
        }
        PartKind::Accent => Some((contrast(c, to_u32(t.chat_bg)), "as link text on the Chat".into())),
        PartKind::TermBg => Some((contrast(t.term.fg, c), "terminal text on it".into())),
        PartKind::TermFg => Some((contrast(c, t.term.bg), "on the terminal".into())),
        PartKind::Border => None,
    }
}

/// What giving a part a colour does (check).
#[derive(Debug, PartialEq)]
pub enum Verdict {
    /// It may have it.
    Ok,
    /// It may have it with another part's colour changed in the same step,
    /// so that its text still reads: that part, its colour, and what to say.
    With { part: &'static str, color: u32, note: String },
    /// It may not: the text could no longer be read. Says why, and only a
    /// step that would let it.
    No(String),
}

/// `custom` with `id` given `c`.
fn with(custom: &CustomTheme, id: &str, c: u32) -> CustomTheme {
    let mut next = custom.clone();
    next.colors.insert(id.to_string(), hex(c));
    next
}

/// The text colours a background may bring along: the presets of both kinds.
fn text_candidates() -> impl Iterator<Item = u32> {
    presets(PartKind::Text, true).iter().chain(presets(PartKind::Text, false)).copied()
}

/// The lowest contrast of the interface's text with the theme as it is.
fn text_worst(t: &Theme) -> (f32, &'static str) {
    worst_contrast(to_u32(t.text), t)
}

/// The text colour that reads best on every background once the part has
/// `c`, with its lowest contrast.
fn text_for(p: &Part, c: u32, custom: &CustomTheme, accent: &str) -> (f32, u32) {
    let next = with(custom, p.id, c);
    text_candidates()
        .map(|x| (text_worst(&Theme::custom(&with(&next, "text", x), accent)).0, x))
        .fold((0., 0), |a, b| if b.0 > a.0 { b } else { a })
}

/// A step that would let the interface's text read in `custom` (its text
/// already set): resetting the backgrounds it fails on, another base, or
/// both; said as an instruction. None: no such step.
fn text_step(custom: &CustomTheme, accent: &str) -> Option<String> {
    let t = Theme::custom(custom, accent);
    let text = to_u32(t.text);
    // The user's own backgrounds the text fails on.
    let failing: Vec<&Part> = PARTS
        .iter()
        .filter(|p| p.kind == PartKind::Background && custom.colors.contains_key(p.id) && contrast(text, p.get(&t)) < MIN_TEXT)
        .collect();
    let reset = |c: &CustomTheme| {
        let mut c = c.clone();
        for p in &failing {
            c.colors.remove(p.id);
        }
        c
    };
    let names = failing.iter().map(|p| p.label).collect::<Vec<_>>().join(", ");
    let reads = |c: &CustomTheme| text_worst(&Theme::custom(c, accent)).0 >= MIN_TEXT;
    if !failing.is_empty() && reads(&reset(custom)) {
        return Some(format!("Reset {names} first"));
    }
    for b in Base::ALL.into_iter().filter(|b| *b != custom.base()) {
        let mut c = custom.clone();
        c.base = b.id().into();
        if reads(&c) {
            return Some(format!("Pick Start from: {} first", b.label()));
        }
        if !failing.is_empty() && reads(&reset(&c)) {
            return Some(format!("Pick Start from: {} and reset {names} first", b.label()));
        }
    }
    None
}

/// Whether the part may have `c` in the custom theme as it is saved, with
/// the accent picked: a colour that would put the interface's text (or the
/// terminal's) under MIN_TEXT is refused, unless one other colour can change
/// with it to keep it readable. A refusal names only a step that works.
pub fn check(p: &Part, c: u32, custom: &CustomTheme, accent: &str) -> Verdict {
    let next = Theme::custom(&with(custom, p.id, c), accent);
    match p.kind {
        PartKind::Background => {
            let r = contrast(to_u32(next.text), c);
            if r >= MIN_TEXT {
                return Verdict::Ok;
            }
            let (worst, text) = text_for(p, c, custom, accent);
            if worst >= MIN_TEXT {
                return Verdict::With { part: "text", color: text, note: format!("Text changed to {} so it reads on it", hex(text)) };
            }
            // Another base on which it would be taken.
            let step = Base::ALL.into_iter().filter(|b| *b != custom.base()).find(|b| {
                let mut other = custom.clone();
                other.base = b.id().into();
                let t = Theme::custom(&with(&other, p.id, c), accent);
                contrast(to_u32(t.text), c) >= MIN_TEXT || text_for(p, c, &other, accent).0 >= MIN_TEXT
            });
            Verdict::No(match step {
                Some(b) => format!(
                    "Text on it would be {r:.1}:1, and no text colour reads on it and on the other parts too. Pick Start from: {} first",
                    b.label()
                ),
                None => format!("Text on it would be {r:.1}:1, and no text colour reads on it and on the other parts too"),
            })
        }
        PartKind::Text => {
            let (r, on) = worst_contrast(c, &next);
            if r >= MIN_TEXT {
                return Verdict::Ok;
            }
            let why = format!("It would be {r:.1}:1 on {}, too hard to read", on.to_lowercase());
            Verdict::No(match text_step(&with(custom, p.id, c), accent) {
                Some(step) => format!("{why}. {step}"),
                None => format!("{why}, and no background here suits it"),
            })
        }
        PartKind::TermBg => {
            if contrast(next.term.fg, c) >= MIN_TEXT {
                return Verdict::Ok;
            }
            // Black or white always reads; the presets first.
            let best = presets(PartKind::TermFg, true)
                .iter()
                .chain(presets(PartKind::TermFg, false))
                .chain(&[0x000000, 0xffffff])
                .map(|&x| (contrast(x, c), x))
                .fold((0., 0), |a, b| if b.0 > a.0 { b } else { a });
            Verdict::With { part: "term_fg", color: best.1, note: format!("Terminal text changed to {} so it reads on it", hex(best.1)) }
        }
        PartKind::TermFg => {
            let r = contrast(c, next.term.bg);
            if r >= MIN_TEXT {
                return Verdict::Ok;
            }
            Verdict::No(format!(
                "It would be {r:.1}:1 on the terminal, too hard to read. Pick a Terminal background it reads on first: the terminal text changes with it"
            ))
        }
        PartKind::Muted | PartKind::Accent | PartKind::Border => Verdict::Ok,
    }
}

/// The custom theme with the terminal's background and text swapped (a dark
/// terminal made light, or back): always as readable as before.
pub fn swap_terminal(custom: &CustomTheme, accent: &str) -> CustomTheme {
    let t = Theme::custom(custom, accent);
    with(&with(custom, "term_bg", t.term.fg), "term_fg", t.term.bg)
}

/// Soft dark's accent: the dark theme's, less saturated and held to a calm
/// mid tone, so that it does not glare on the mid-dark surfaces.
fn soften(c: u32) -> u32 {
    let mut x = h(c);
    x.s *= 0.55;
    x.l = x.l.clamp(0.62, 0.7);
    to_u32(x)
}

/// Soft dark's own accent ("auto"): a calm steel blue.
const SOFT_AUTO_ACCENT: u32 = 0x8fa8c8;
const SOFT_BG: u32 = 0x2b2f34;
const SOFT_SURFACE: u32 = 0x30343a;
const SOFT_RAISED: u32 = 0x363a41;
const SOFT_CODE: u32 = 0x272a2f;
/// How much of the accent tints a selected item, and the user's messages.
const SOFT_SELECTED: f32 = 0.1;
const SOFT_USER_TINT: f32 = 0.1;
/// What Soft dark's text colours are held to on every surface they are drawn
/// on: AA, with a margin for rounding.
const SOFT_MIN: f32 = 4.6;

/// `c` made lighter, a step at a time, until it reads at SOFT_MIN on every
/// colour `under` gives for it (they may depend on it, as a tint does).
fn lift(c: u32, under: impl Fn(u32) -> Vec<u32>) -> u32 {
    let mut x = h(c);
    loop {
        let v = to_u32(x);
        if x.l >= 0.9 || under(v).iter().all(|&u| contrast(v, u) >= SOFT_MIN) {
            return v;
        }
        x.l = (x.l + 0.01).min(0.9);
    }
}

/// The colours Soft dark draws an accent with (ACCENTS' id): the accent
/// itself, readable as link text on every surface and on the user's
/// messages, and a selected item's accent text, readable on the accent's
/// tint over any surface.
fn soft_accents(id: &str) -> (u32, u32) {
    let (acc, text) = match ACCENTS.iter().find(|a| a.0 == id) {
        Some((id, _, dark)) if *id != "auto" => (soften(dark[0]), soften(dark[2])),
        _ => (SOFT_AUTO_ACCENT, SOFT_AUTO_ACCENT),
    };
    let surfaces = [SOFT_BG, SOFT_SURFACE, SOFT_RAISED, SOFT_CODE];
    let acc = lift(acc, |a| {
        let mut u = surfaces.to_vec();
        u.push(mix(SOFT_BG, a, SOFT_USER_TINT));
        u.extend([SOFT_BG, SOFT_SURFACE, SOFT_RAISED].map(|s| mix(s, a, SOFT_SELECTED)));
        u
    });
    let text = lift(text, |_| {
        let mut u = surfaces.to_vec();
        u.extend([SOFT_BG, SOFT_SURFACE, SOFT_RAISED].map(|s| mix(s, acc, SOFT_SELECTED)));
        u
    });
    (acc, text)
}

/// The colour Soft dark draws an accent with (ACCENTS' id).
pub fn soft_accent(id: &str) -> u32 {
    soft_accents(id).0
}

impl Theme {
    /// The theme the settings pick.
    pub fn from_settings(s: &crate::settings::Settings) -> Theme {
        match s.theme.as_str() {
            "custom" => Theme::custom(&s.custom_theme, &s.accent),
            id => Theme::base(Base::from_id(id).unwrap_or(Base::Dark), &s.accent),
        }
    }

    /// A custom theme: its base, then each part's own colour, in PARTS'
    /// order.
    pub fn custom(custom: &CustomTheme, accent: &str) -> Theme {
        let mut t = Theme::base(custom.base(), accent);
        for p in PARTS {
            if let Some(c) = custom.color(p.id) {
                (p.set)(&mut t, c);
            }
        }
        t
    }

    pub fn base(base: Base, accent: &str) -> Theme {
        match base {
            Base::Dark => Theme::new(true, accent),
            Base::Light => Theme::new(false, accent),
            Base::SoftDark => Theme::soft_dark(accent),
        }
    }

    pub fn new(dark: bool, accent: &str) -> Theme {
        let (id, light_a, dark_a) = ACCENTS.iter().find(|a| a.0 == accent).copied().unwrap_or(ACCENTS[0]);
        let [acc, acc_fg, acc_text] = if dark { dark_a } else { light_a };
        let custom = id != "auto";
        let soft = rgba(acc, if dark { 0.14 } else { 0.08 });
        if dark {
            let bg = 0x1a1a1d;
            let surface = h(0x202024);
            let raised = h(0x29292e);
            Theme {
                dark: true,
                bg: h(bg),
                surface,
                raised,
                term_bg: h(0x0c0c0e),
                text: h(0xc5c5cb),
                muted: h(0xa4a4ae),
                subtle: h(0xadb2b8),
                border: h(0x2f2f34),
                border_strong: h(0x424249),
                accent: h(acc),
                accent_fg: h(acc_fg),
                accent_text_sel: h(acc_text),
                accent_soft: soft,
                // What the dialogs always laid over the window.
                overlay: rgba(0x000000, 0.45),
                ok: h(0x4ade80),
                warn: h(0xfbbf24),
                danger: h(0xf87171),
                info: h(0x60a5fa),
                avatars: [0x991b1b, 0x9a3412, 0x854d0e, 0x166534, 0x115e59, 0x075985, 0x4338ca, 0x86198f].map(h),
                on_color: h(0xffffff),
                sidebar_bg: surface,
                agents_bg: surface,
                chat_bg: h(bg),
                // The accent's tint over the Chat, as the PWA draws it.
                user_msg_bg: h(mix(bg, acc, 0.14)),
                user_tint: 0.14,
                ai_msg_bg: surface,
                composer_bg: raised,
                rail_bg: surface,
                side_bg: h(bg),
                tab_bar_bg: surface,
                code_bg: h(bg),
                output_bg: surface,
                code_head_bg: surface,
                field_bg: h(bg),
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
            let bg = 0xf7f7f8;
            let surface = h(0xf0f0f2);
            let raised = h(0xffffff);
            Theme {
                dark: false,
                bg: h(bg),
                surface,
                raised,
                term_bg: h(0xf7f7f8),
                text: h(0x27272a),
                muted: h(0x52525b),
                subtle: h(0xadb2b8),
                border: h(0xe1e1e5),
                border_strong: h(0xd1d1d6),
                accent: h(acc),
                accent_fg: h(acc_fg),
                accent_text_sel: h(acc_text),
                accent_soft: soft,
                overlay: rgba(0x000000, 0.45),
                ok: h(0x15773a),
                warn: h(0x975c06),
                danger: h(0xc81e1e),
                info: h(0x2563eb),
                avatars: [0xb91c1c, 0xc2410c, 0xa16207, 0x15803d, 0x0f766e, 0x0369a1, 0x4f46e5, 0xa21caf].map(h),
                on_color: h(0xffffff),
                sidebar_bg: surface,
                agents_bg: surface,
                chat_bg: h(bg),
                user_msg_bg: h(mix(bg, acc, 0.08)),
                user_tint: 0.08,
                ai_msg_bg: surface,
                composer_bg: raised,
                rail_bg: surface,
                side_bg: h(bg),
                tab_bar_bg: surface,
                code_bg: h(bg),
                output_bg: surface,
                code_head_bg: surface,
                field_bg: h(bg),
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

    /// Soft dark (docs/themes.md): mid-dark grey-blue surfaces a few steps
    /// apart, off-white text at about 9.5:1, muted accents and status
    /// colours, and a terminal on the same grey, not black.
    pub fn soft_dark(accent: &str) -> Theme {
        let auto = !ACCENTS.iter().any(|a| a.0 == accent && a.0 != "auto");
        let (acc, acc_text) = soft_accents(accent);
        let bg = SOFT_BG;
        let surface = h(SOFT_SURFACE);
        let raised = h(SOFT_RAISED);
        let soft = rgba(acc, SOFT_SELECTED);
        Theme {
            dark: true,
            bg: h(bg),
            surface,
            raised,
            term_bg: h(0x282c31),
            text: h(0xd6d9dc),
            muted: h(0xb6bbc1),
            subtle: h(0xb1b6bc),
            border: h(0x3c4148),
            border_strong: h(0x4a5058),
            accent: h(acc),
            accent_fg: h(0x1f2226),
            accent_text_sel: h(acc_text),
            accent_soft: soft,
            overlay: rgba(0x1a1c1f, 0.5),
            ok: h(0x8cc49a),
            warn: h(0xd9b46a),
            danger: h(0xe39490),
            info: h(0x8fb3d9),
            avatars: [0x8a4f4c, 0x8a5f42, 0x7a6a3c, 0x4d7356, 0x3f6d69, 0x47698a, 0x5b5f94, 0x7b5282].map(h),
            on_color: h(0xe4e6e8),
            sidebar_bg: surface,
            agents_bg: surface,
            chat_bg: h(bg),
            // A lighter tint than Dark's: the bubble stays near the Chat.
            user_msg_bg: h(mix(bg, acc, SOFT_USER_TINT)),
            user_tint: SOFT_USER_TINT,
            ai_msg_bg: surface,
            composer_bg: raised,
            rail_bg: surface,
            side_bg: h(bg),
            tab_bar_bg: surface,
            code_bg: h(0x272a2f),
            output_bg: h(0x272a2f),
            code_head_bg: h(mix(0x272a2f, 0xd6d9dc, 0.04)),
            field_bg: h(bg),
            panel_bg: surface,
            input_bg: raised,
            hover: raised,
            selected: soft,
            accent_text: h(0x1f2226),
            selection: rgba(acc, 0.28),
            term: Palette {
                fg: 0xd0d3d6,
                bg: 0x282c31,
                cursor: if auto { 0xaeb3b9 } else { acc },
                ansi: [
                    0x3a3f46, 0xd98a87, 0x9cbf88, 0xd6b878, 0x82a6cf, 0xb997c4, 0x82bfc0, 0xc3c7cb, 0x7d848d,
                    0xe39d99, 0xb1d09f, 0xe2c78f, 0x9bb9db, 0xc9aad2, 0x9ccfd0, 0xdfe2e5,
                ],
            },
            term_selection: rgba(acc, 0.28),
        }
    }

    pub fn set(s: &crate::settings::Settings, cx: &mut App) {
        cx.set_global(Theme::from_settings(s));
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

/// The UI's control radius (neutral style).
pub const RADIUS_CONTROL: f32 = 7.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_parse_and_format() {
        assert_eq!(parse_hex("#2b2f34"), Some(0x2b2f34));
        assert_eq!(parse_hex(" 2B2F34 "), Some(0x2b2f34));
        assert_eq!(parse_hex("#abc"), Some(0xaabbcc));
        assert_eq!(parse_hex("fff"), Some(0xffffff));
        for bad in ["", "#", "#12345", "#1234567", "zzzzzz", "#12 456", "+12345", "rgb(1,2,3)", "#-12345", "##123456"] {
            assert_eq!(parse_hex(bad), None, "{bad:?}");
        }
        assert_eq!(hex(0x0a0b0c), "#0a0b0c");
        assert_eq!(parse_hex(&hex(0xd6d9dc)), Some(0xd6d9dc));
    }

    #[test]
    fn contrast_ratios() {
        assert!((contrast(0xffffff, 0x000000) - 21.).abs() < 0.01);
        assert!((contrast(0x777777, 0x777777) - 1.).abs() < 0.001);
        // WCAG's own example: #767676 on white is just over 4.5.
        assert!(contrast(0x767676, 0xffffff) >= 4.5);
        assert_eq!(contrast(0x123456, 0xabcdef), contrast(0xabcdef, 0x123456));
    }

    #[test]
    fn colour_round_trip() {
        for c in [0x2b2f34, 0xd6d9dc, 0x000000, 0xffffff, 0x8fa8c8, 0xfb923c, 0x203040, 0x3a3f46] {
            assert_eq!(to_u32(color(c)), c);
        }
        assert_eq!(mix(0x000000, 0xffffff, 0.5), 0x808080);
        assert_eq!(mix(0x123456, 0xabcdef, 0.), 0x123456);
    }

    #[test]
    fn soft_dark_is_mid_dark_and_readable() {
        for (accent, ..) in ACCENTS {
            let t = Theme::base(Base::SoftDark, accent);
            // Settings' swatch shows the colour drawn.
            assert_eq!(soft_accent(accent), to_u32(t.accent));
            let bg = to_u32(t.bg);
            // Not black, not bright: the main surface in #2a2e33..#33373d.
            assert!((0x2a2e33..=0x33373d).contains(&bg));
            let text = to_u32(t.text);
            assert_ne!(text, 0xffffff);
            let acc = to_u32(t.accent);
            // Every surface text is drawn on: the parts, a selected item (the
            // accent's tint over the window, a panel or a menu), the code
            // header, the fields.
            let selected: Vec<(String, u32)> =
                [("window", t.bg), ("panel", t.surface), ("menu", t.raised)].map(|(n, s)| (format!("selected on {n}"), mix(to_u32(s), acc, SOFT_SELECTED))).to_vec();
            let mut surfaces: Vec<(String, u32)> = text_backgrounds(&t).into_iter().map(|(l, c)| (l.to_string(), c)).collect();
            surfaces.extend(selected.clone());
            surfaces.extend([("code header".into(), to_u32(t.code_head_bg)), ("field".into(), to_u32(t.field_bg)), ("output".into(), to_u32(t.output_bg))]);
            for (label, b) in &surfaces {
                for (name, c) in [("text", t.text), ("muted", t.muted), ("subtle", t.subtle)] {
                    assert!(contrast(to_u32(c), *b) >= AA_TEXT, "{accent}: {name} on {label} {:.2}", contrast(to_u32(c), *b));
                }
                // Nothing bright: every surface stays dark; a selected item,
                // a small highlight, only a shade lighter.
                let most = if label.starts_with("selected") { 0.07 } else { 0.06 };
                assert!(luminance(*b) < most, "{label} too bright");
            }
            // Links (the accent as text) on every surface and the user's
            // messages; a selected item's accent text on its tint.
            for (label, b) in surfaces.iter().filter(|(l, _)| !l.starts_with("selected")) {
                assert!(contrast(acc, *b) >= AA_TEXT, "{accent}: link on {label} {:.2}", contrast(acc, *b));
            }
            for (label, b) in selected.iter().chain(surfaces.iter()) {
                let r = contrast(to_u32(t.accent_text_sel), *b);
                assert!(r >= AA_TEXT, "{accent}: selected text on {label} {r:.2}");
            }
            // Status colours on the window, panels, menus and code.
            for c in [t.ok, t.warn, t.danger, t.info] {
                for b in [t.bg, t.surface, t.raised, t.code_bg] {
                    assert!(contrast(to_u32(c), to_u32(b)) >= AA_TEXT, "{accent} {} on {}", hex(to_u32(c)), hex(to_u32(b)));
                }
            }
            // ... but not glaring: well under the 21:1 of white on black.
            assert!(contrast(text, bg) < 11.);
            assert!(contrast(to_u32(t.accent_fg), acc) >= AA_TEXT, "{accent} button text");
            assert!(contrast(t.term.fg, t.term.bg) >= 7.);
            assert!(luminance(t.term.bg) > 0.015, "the terminal is not black");
            // The terminal's colours read on its background, bright black
            // (comments, hints) at the large-text floor.
            for (i, c) in t.term.ansi.iter().enumerate().skip(1) {
                assert!(contrast(*c, t.term.bg) >= if i == 8 { 3.5 } else { 4.5 }, "ansi {i}");
            }
            for a in t.avatars {
                assert!(contrast(to_u32(t.on_color), to_u32(a)) >= 4.0, "avatar letter");
            }
        }
    }

    #[test]
    fn built_in_themes_keep_their_colours() {
        let d = Theme::base(Base::Dark, "auto");
        assert_eq!((to_u32(d.bg), to_u32(d.text), d.term.bg), (0x1a1a1d, 0xc5c5cb, 0x0c0c0e));
        assert_eq!((to_u32(d.sidebar_bg), to_u32(d.chat_bg)), (0x202024, 0x1a1a1d));
        let l = Theme::base(Base::Light, "auto");
        assert_eq!((to_u32(l.bg), to_u32(l.text), to_u32(l.composer_bg)), (0xf7f7f8, 0x27272a, 0xffffff));
        assert!(!l.dark && d.dark && Theme::base(Base::SoftDark, "auto").dark);
        // What the screens drew before themes had parts.
        for t in [&d, &l] {
            assert_eq!(to_u32(t.output_bg), to_u32(t.surface), "shell output");
            assert_eq!(to_u32(t.code_head_bg), to_u32(t.surface), "code header");
            assert_eq!(to_u32(t.field_bg), to_u32(t.bg), "fields in cards");
            assert_eq!((to_u32(t.overlay), t.overlay.a), (0x000000, 0.45), "dialog overlay");
        }
    }

    #[test]
    fn custom_theme_applies_each_part() {
        let mut c = CustomTheme { base: "soft-dark".into(), colors: BTreeMap::new() };
        let base = Theme::custom(&c, "auto");
        assert_eq!(to_u32(base.chat_bg), to_u32(Theme::base(Base::SoftDark, "auto").chat_bg));
        let v = |i: usize| 0x203040 + i as u32 * 0x010101;
        for (i, p) in PARTS.iter().enumerate() {
            assert_ne!(p.get(&base), v(i), "{}", p.id);
            c.colors.insert(p.id.into(), hex(v(i)));
        }
        let t = Theme::custom(&c, "auto");
        for (i, p) in PARTS.iter().enumerate() {
            assert_eq!(p.get(&t), v(i), "{}", p.id);
        }
        // The terminal and the accent's companions follow.
        assert_eq!(t.term.bg, c.color("term_bg").unwrap());
        assert_eq!(t.term.cursor, c.color("accent").unwrap());
    }

    #[test]
    fn custom_accent_moves_the_user_tint_unless_set() {
        let mut c = CustomTheme { base: "dark".into(), colors: BTreeMap::new() };
        c.colors.insert("accent".into(), "#336699".into());
        let t = Theme::custom(&c, "orange");
        assert!(near(to_u32(t.user_msg_bg), mix(0x1a1a1d, 0x336699, 0.14)));
        assert_eq!(to_u32(t.accent_fg), 0xffffff);
        c.colors.insert("user_msg".into(), "#303030".into());
        assert_eq!(to_u32(Theme::custom(&c, "orange").user_msg_bg), 0x303030);
    }

    #[test]
    fn custom_theme_checked_drops_what_it_cannot_use() {
        let mut colors = BTreeMap::new();
        colors.insert("chat".to_string(), "ABC".to_string());
        colors.insert("text".to_string(), "not a colour".to_string());
        colors.insert("sparkles".to_string(), "#123456".to_string());
        let c = CustomTheme { base: "neon".into(), colors }.checked();
        assert_eq!(c.base, "soft-dark");
        assert_eq!(c.colors.len(), 1);
        assert_eq!(c.colors["chat"], "#aabbcc");
    }

    fn custom(base: Base) -> CustomTheme {
        CustomTheme { base: base.id().into(), colors: BTreeMap::new() }
    }

    #[test]
    fn unreadable_colours_are_refused() {
        let c = custom(Base::SoftDark);
        let t = Theme::custom(&c, "auto");
        let chat = part("chat").unwrap();
        // A background that suits the text.
        assert_eq!(check(chat, 0x25292e, &c, "auto"), Verdict::Ok);
        let text = part("text").unwrap();
        assert_eq!(check(text, 0xcdd1d4, &c, "auto"), Verdict::Ok);
        // Dark text on a dark theme: refused, and the step named works.
        let Verdict::No(why) = check(text, 0x3a3f46, &c, "auto") else { panic!() };
        assert!(why.contains("Start from: Light"), "{why}");
        let mut light = c.clone();
        light.base = "light".into();
        assert_eq!(check(text, 0x3a3f46, &light, "auto"), Verdict::Ok);
        // Terminal text that does not read: refused, with its way.
        let Verdict::No(why) = check(part("term_fg").unwrap(), 0x30343a, &c, "auto") else { panic!() };
        assert!(why.contains("Terminal background"), "{why}");
        // Muted text and borders only warn.
        assert_eq!(check(part("muted").unwrap(), 0x30343a, &c, "auto"), Verdict::Ok);
        let (r, what) = part_contrast(chat, &t).unwrap();
        assert!(r > 9. && what == "text on it");
    }

    #[test]
    fn no_dead_ends() {
        let c = custom(Base::SoftDark);
        // A light terminal on Soft dark: its text changes with it.
        let tb = part("term_bg").unwrap();
        let Verdict::With { part: "term_fg", color, .. } = check(tb, 0xf7f7f8, &c, "auto") else { panic!() };
        assert!(contrast(color, 0xf7f7f8) >= AA_TEXT);
        // ... and back: swapping is always as readable as before.
        let swapped = swap_terminal(&c, "auto");
        let t = Theme::custom(&swapped, "auto");
        let before = Theme::custom(&c, "auto");
        assert_eq!((t.term.bg, t.term.fg), (before.term.fg, before.term.bg));
        assert_eq!(swap_terminal(&swapped, "auto").color("term_bg"), Some(before.term.bg));
        // A light Chat on Soft dark: no text reads on it and on the dark
        // panels, so the way is another base, where it is taken.
        let chat = part("chat").unwrap();
        let Verdict::No(why) = check(chat, 0xf7f7f8, &c, "auto") else { panic!() };
        assert!(why.contains("Start from: Light"), "{why}");
        assert!(!matches!(check(chat, 0xf7f7f8, &custom(Base::Light), "auto"), Verdict::No(_)));
        // A mid background the text no longer reads on, where another text
        // colour reads everywhere: both change in one step.
        let mut mid = custom(Base::Light);
        mid.colors.insert("text".into(), "#5a6068".into());
        let Verdict::With { part: "text", color, .. } = check(chat, 0x9ea4aa, &mid, "auto") else { panic!() };
        let t = Theme::custom(&with(&with(&mid, "chat", 0x9ea4aa), "text", color), "auto");
        assert!(text_worst(&t).0 >= MIN_TEXT);
        // Text that fails only on the user's own background: reset it.
        let mut own = custom(Base::SoftDark);
        own.colors.insert("code".into(), "#c0c0c0".into());
        own.colors.insert("text".into(), "#24292e".into());
        let Verdict::No(why) = check(part("text").unwrap(), 0xd6d9dc, &own, "auto") else { panic!() };
        assert!(why.contains("Reset Code blocks and tables"), "{why}");
    }

    #[test]
    fn every_preset_is_allowed_on_its_base() {
        for base in Base::ALL {
            let c = custom(base);
            let t = Theme::custom(&c, "auto");
            for p in PARTS {
                for &x in presets(p.kind, t.dark) {
                    assert_eq!(check(p, x, &c, "auto"), Verdict::Ok, "{base:?} {} {}", p.id, hex(x));
                }
            }
        }
    }

    #[test]
    fn a_custom_chat_keeps_the_user_tint() {
        let mut c = custom(Base::SoftDark);
        c.colors.insert("chat".into(), "#3a3f47".into());
        let t = Theme::custom(&c, "auto");
        assert!(near(to_u32(t.user_msg_bg), mix(0x3a3f47, to_u32(t.accent), t.user_tint)));
        // A user message of its own stays.
        c.colors.insert("user_msg".into(), "#303030".into());
        assert_eq!(to_u32(Theme::custom(&c, "auto").user_msg_bg), 0x303030);
        // The code blocks' colour carries the shell output and the code
        // header; the typing area the fields.
        let mut c = custom(Base::Dark);
        c.colors.insert("code".into(), "#222830".into());
        c.colors.insert("composer".into(), "#2a2a30".into());
        let t = Theme::custom(&c, "auto");
        assert_eq!((to_u32(t.output_bg), to_u32(t.field_bg)), (0x222830, 0x2a2a30));
        assert!(near(to_u32(t.code_head_bg), mix(0x222830, to_u32(t.text), 0.04)));
    }

    #[test]
    fn part_ids_are_unique() {
        for (i, p) in PARTS.iter().enumerate() {
            assert!(PARTS[i + 1..].iter().all(|q| q.id != p.id), "{}", p.id);
        }
    }
}

//! Small building blocks shared by the screens, drawn as the PWA draws them
//! (pwa/src/components/ui: Button, IconButton; agent-status-badge.tsx).

use crate::assets;
use crate::theme::{RADIUS_CONTROL, Theme};
use gpui::{
    Animation, AnimationExt, AnyElement, AnyView, App, Context, Div, ElementId, Hsla, Img, SharedString, Stateful, Svg, Transformation, div, img, percentage, prelude::*,
    svg,
};
use unicode_segmentation::UnicodeSegmentation;

/// A length of `x` px at 100% zoom: the window's rem size follows the
/// zoom (Settings::ui_scale), so everything drawn with it scales.
pub fn u(x: f32) -> gpui::Rems {
    gpui::rems(x / 16.0)
}

/// A one-line tooltip: `.tooltip(tip("Settings"))` on a Stateful element.
pub fn tip(text: &'static str) -> impl Fn(&mut gpui::Window, &mut App) -> AnyView {
    tip_text(text)
}

/// A one-line tooltip of text made at run time (a full path, say).
pub fn tip_text(text: impl Into<SharedString>) -> impl Fn(&mut gpui::Window, &mut App) -> AnyView {
    let text = text.into();
    move |_, cx| {
        let text = text.clone();
        cx.new(|_| Tip(text)).into()
    }
}

struct Tip(SharedString);

impl Render for Tip {
    fn render(&mut self, _: &mut gpui::Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.global::<Theme>();
        div()
            .px(u(8.))
            .py(u(4.))
            .rounded(u(6.))
            .border_1()
            .border_color(t.border)
            .bg(t.raised)
            .text_size(u(12.))
            .text_color(t.text)
            .shadow_md()
            .child(self.0.clone())
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Primary,
    Plain,
    Danger,
    Ghost,
}

/// A button (h-9, px-3.5, 14px medium); give it .on_click.
pub fn button(id: impl Into<ElementId>, label: impl Into<SharedString>, kind: Kind, cx: &App) -> Stateful<Div> {
    let t = cx.global::<Theme>();
    let (bg, fg, border) = match kind {
        Kind::Primary => (t.accent, t.accent_fg, t.accent),
        Kind::Danger => (t.danger, t.accent_fg, t.danger),
        Kind::Plain => (t.raised, t.text, t.border),
        Kind::Ghost => (gpui::transparent_black(), t.text, gpui::transparent_black()),
    };
    let hover = t.raised;
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .gap(u(6.))
        .px(u(14.))
        .h(u(36.))
        .rounded(u(RADIUS_CONTROL))
        .border_1()
        .border_color(border)
        .bg(bg)
        .text_color(fg)
        .text_size(u(14.))
        .font_weight(gpui::FontWeight::MEDIUM)
        .cursor_pointer()
        .when(kind == Kind::Ghost || kind == Kind::Plain, move |d| d.hover(move |s| s.bg(hover)))
        .when(kind == Kind::Primary || kind == Kind::Danger, |d| d.hover(|s| s.opacity(0.9)))
        .child(label.into())
}

/// A Lucide icon, tinted.
pub fn icon(name: &str, size: f32, color: Hsla) -> Svg {
    svg().path(assets::icon(name)).size(u(size)).flex_none().text_color(color)
}

/// A ghost icon button: a square of `box_size` with a Lucide icon of
/// `icon_size` in the muted colour, raised on hover.
pub fn icon_btn(id: impl Into<ElementId>, name: &str, box_size: f32, icon_size: f32, cx: &App) -> Stateful<Div> {
    let t = cx.global::<Theme>();
    let (hover_bg, hover_fg) = (t.raised, t.text);
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(u(box_size))
        .rounded(u(RADIUS_CONTROL))
        .text_color(t.muted)
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg).text_color(hover_fg))
        .child(svg().path(assets::icon(name)).size(u(icon_size)).text_color(t.muted))
}

/// The older glyph button some dialogs still use.
pub fn icon_button(id: impl Into<ElementId>, glyph: &'static str, cx: &App) -> Stateful<Div> {
    let t = cx.global::<Theme>();
    let hover = t.raised;
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .size(u(24.))
        .rounded(u(RADIUS_CONTROL))
        .text_color(t.muted)
        .text_sm()
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .child(glyph)
}

/// The colour of an agent's status (agent-status-badge.tsx).
pub fn status_color(status: &str, t: &Theme) -> Hsla {
    match status {
        "working" => t.warn,
        "blocked" | "error" => t.danger,
        "done" => t.ok,
        _ => t.subtle,
    }
}

/// How the PWA orders statuses when it names one for many agents: blocked,
/// working, done, idle.
pub fn status_rank(status: &str) -> u8 {
    match status {
        "blocked" | "error" => 0,
        "working" => 1,
        "done" => 2,
        _ => 3,
    }
}

/// An agent's status icon; "working" spins once a second, animated by GPUI
/// each frame (only this icon repaints), in step with every other spinner.
/// id names the animation: unique among its siblings.
pub fn status_badge_id(id: impl Into<ElementId>, status: &str, size: f32, t: &Theme) -> AnyElement {
    let name = match status {
        "working" => "loader-circle",
        "done" => "circle-check",
        "blocked" | "error" => "circle-alert",
        _ => "circle-dot",
    };
    let s = icon(name, size, status_color(status, t));
    if status == "working" {
        s.with_animation(id, Animation::new(std::time::Duration::from_secs(1)).repeat_synced(), |s, delta| {
            s.with_transformation(Transformation::rotate(percentage(delta)))
        })
        .into_any_element()
    } else {
        s.into_any_element()
    }
}

/// An agent's logo, or None when the PWA has none for it.
pub fn agent_logo(name: &str, size: f32) -> Option<Img> {
    assets::agent_logo(name).map(|p| img(p).size(u(size)).flex_none())
}

/// A group's avatar: a coloured square with its first letter.
pub fn avatar(name: &str, t: &Theme) -> Div {
    let letter = name
        .graphemes(true)
        .find(|g| !g.trim().is_empty())
        .map(|g| g.to_uppercase())
        .unwrap_or_else(|| "?".into());
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(u(20.))
        .rounded(u(5.))
        .bg(t.avatar(name))
        .text_color(gpui::white())
        .text_size(u(11.))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .child(letter)
}

/// A labelled field row.
pub fn field(label: &'static str, input: impl IntoElement, cx: &App) -> Div {
    let t = cx.global::<Theme>();
    div()
        .flex()
        .flex_col()
        .gap_1()
        .w_full()
        .child(div().text_xs().text_color(t.muted).child(label))
        .child(input)
}

/// "just now", "3 min ago" (utils/format-ago.ts), from seconds.
pub fn ago(secs: i64) -> String {
    match secs {
        s if s < 60 => "just now".into(),
        s if s < 3600 => format!("{} min ago", s / 60),
        s if s < 48 * 3600 => format!("{} h ago", s / 3600),
        s => format!("{} d ago", s / 86400),
    }
}

/// Unix seconds of an RFC 3339 time ("2026-12-14T06:21:00.5+07:00").
pub fn parse_time(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() < 19 || b[4] != b'-' || b[7] != b'-' || b[13] != b':' || b[16] != b':' {
        return None;
    }
    let n = |r: std::ops::Range<usize>| s.get(r)?.parse::<i64>().ok();
    let (y, mo, d, h, mi, se) = (n(0..4)?, n(5..7)?, n(8..10)?, n(11..13)?, n(14..16)?, n(17..19)?);
    // Days from 1970-01-01 (Howard Hinnant's days_from_civil).
    let y2 = if mo <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * (mo + if mo > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    let mut rest = &s[19..];
    if let Some(r) = rest.strip_prefix('.') {
        rest = r.trim_start_matches(|c: char| c.is_ascii_digit());
    }
    let offset = match rest.as_bytes().first() {
        Some(b'+') | Some(b'-') if rest.len() >= 6 => {
            let sign = if rest.starts_with('-') { -1 } else { 1 };
            sign * (rest.get(1..3)?.parse::<i64>().ok()? * 3600 + rest.get(4..6)?.parse::<i64>().ok()? * 60)
        }
        _ => 0,
    };
    Some(days * 86400 + h * 3600 + mi * 60 + se - offset)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_times() {
        assert_eq!(parse_time("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_time("2026-12-14T06:21:00.123Z"), Some(1797229260));
        assert_eq!(parse_time("2026-12-14T13:21:00+07:00"), Some(1797229260));
        assert_eq!(parse_time("nope"), None);
        assert_eq!(ago(30), "just now");
        assert_eq!(ago(180), "3 min ago");
        assert_eq!(ago(3 * 86400), "3 d ago");
    }
}

//! The Settings dialog, laid out as the PWA's (settings-modal.tsx) that the
//! desktop app shows: a 768 by 544 dialog, the pages in a rail on the left
//! (general ones, then Connections, then About), and each page a card of
//! rows with the title and hint on the left and the control on the right,
//! or under them for a choice of several. Only settings this app applies are
//! here; the PWA's others need features it does not have yet.

use super::{Workspace, WorkspaceEvent};
use crate::app_name::APP_NAME;
use crate::shortcuts;
use crate::settings::{AFTER_CLOSE_TAB, DEFAULT_EDITORS, CHAT_TEXT_SIZES, CHAT_WIDTHS, POLL_INTERVALS, UI_SCALES};
use crate::text_input::TextInputEvent;
use crate::theme::{self as theme, ACCENTS, AA_TEXT, Base, PARTS, PartKind, RADIUS_CONTROL, THEMES, Theme, Verdict, color};
use crate::ui::{Kind, ago, button, icon, icon_btn, parse_time, u};
use gpui::{
    AnyElement, Context, Div, FontWeight, Hsla, InteractiveElement, IntoElement, ParentElement, SharedString, Stateful,
    StatefulInteractiveElement, Styled, Focusable, Window, anchored, deferred, div, prelude::FluentBuilder, px, relative,
};
use std::rc::Rc;

/// A page of Settings, in the order of the rail.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Page {
    Appearance,
    Layout,
    Chat,
    Terminal,
    Shortcuts,
    Server,
    Devices,
    About,
}

const PAGES: [Page; 8] =
    [Page::Appearance, Page::Layout, Page::Chat, Page::Terminal, Page::Shortcuts, Page::Server, Page::Devices, Page::About];

impl Page {
    fn title(self) -> &'static str {
        match self {
            Page::Appearance => "Appearance",
            Page::Layout => "Sidebar & tabs",
            Page::Chat => "Chat",
            Page::Terminal => "Terminal",
            Page::Shortcuts => "Shortcuts",
            Page::Server => "Termote on this computer",
            Page::Devices => "Devices & sign-in",
            Page::About => "About",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Page::Appearance => "palette",
            Page::Layout => "panel-left",
            Page::Chat => "message-square",
            Page::Terminal => "square-terminal",
            Page::Shortcuts => "command",
            Page::Server => "server",
            Page::Devices => "smartphone",
            Page::About => "info",
        }
    }

    /// The rail's runs: general (no heading), Connections, then more (a gap).
    fn cluster(self) -> u8 {
        match self {
            Page::Server | Page::Devices => 1,
            Page::About => 2,
            _ => 0,
        }
    }
}

/// The accent's name, as the PWA's Settings shows it under the swatches.
fn accent_name(id: &str) -> String {
    if id == "auto" {
        return "Follow style".into();
    }
    let mut c = id.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// "5s", "2m" (settings.pollSeconds, settings.pollMinutes).
fn seconds_label(s: u64) -> String {
    if s >= 60 && s % 60 == 0 { format!("{}m", s / 60) } else { format!("{s}s") }
}

fn chat_width_label(w: &str) -> &'static str {
    match w {
        "narrow" => "Narrow",
        "default" => "Default",
        "wide" => "Wide",
        _ => "Full",
    }
}

/// What a font list shows: a heading, a font, or Other….
#[derive(Clone)]
enum FontOpt {
    Heading(String),
    Font(String, String),
    Other,
}

/// The PWA's lists (utils/font-detect.ts): only the installed ones show.
const UI_FONTS: &[&str] = &[
    "Segoe UI",
    "Segoe UI Variable Text",
    "Inter",
    "Roboto",
    "Noto Sans",
    "Open Sans",
    "Lato",
    "Source Sans 3",
    "IBM Plex Sans",
    "Fira Sans",
    "Be Vietnam Pro",
    "Ubuntu",
    "Cantarell",
    "Arial",
    "Calibri",
    "Tahoma",
    "Verdana",
];
const MONO_FONTS: &[&str] = &[
    "Cascadia Code",
    "Cascadia Mono",
    "CaskaydiaCove Nerd Font",
    "Consolas",
    "JetBrains Mono",
    "JetBrainsMono Nerd Font",
    "Fira Code",
    "FiraCode Nerd Font",
    "Source Code Pro",
    "Hack",
    "Hack Nerd Font",
    "MesloLGS NF",
    "Iosevka",
    "Roboto Mono",
    "Inconsolata",
    "Geist Mono",
    "Victor Mono",
    "Noto Sans Mono",
    "Lucida Console",
    "IBM Plex Mono",
    "Ubuntu Mono",
    "DejaVu Sans Mono",
];
/// Fonts built into this app (assets/fonts).
const BUNDLED: &[&str] = &["Fira Code"];
/// What Default means: the system's interface font, and the terminal's
/// Windows fallback (the PWA's stack ends at Consolas there).
pub(super) const UI_DEFAULT: &str = ".SystemUIFont";
pub(super) const TERMINAL_DEFAULT: &str = "Consolas";

/// The options of a font list: Default, the fonts built in, those of the
/// list installed here (not the default again), Other….
fn font_options(installed: &[String], list: &[&str], default: &str) -> Vec<FontOpt> {
    let mut out = vec![FontOpt::Font(default.to_string(), "Default".into())];
    out.push(FontOpt::Heading(format!("Built into {APP_NAME}")));
    out.extend(BUNDLED.iter().map(|f| FontOpt::Font(f.to_string(), f.to_string())));
    let here: Vec<&str> = list
        .iter()
        .copied()
        .filter(|f| *f != default && !BUNDLED.contains(f) && installed.iter().any(|i| i.eq_ignore_ascii_case(f)))
        .collect();
    if !here.is_empty() {
        out.push(FontOpt::Heading("On this device".into()));
        out.extend(here.into_iter().map(|f| FontOpt::Font(f.to_string(), f.to_string())));
    }
    out.push(FontOpt::Other);
    out
}

/// The label a font list shows for a value, or None when it is not listed.
fn font_label(opts: &[FontOpt], value: &str) -> Option<String> {
    opts.iter().find_map(|o| match o {
        FontOpt::Font(v, l) if v == value => Some(l.clone()),
        _ => None,
    })
}

type OnPick = Rc<dyn Fn(&mut Workspace, usize, &mut Window, &mut Context<Workspace>)>;

impl Workspace {
    /// A setting changed: saved by the app, and drawn again.
    fn changed(&mut self, cx: &mut Context<Self>) {
        self.push_all_chat_options(cx);
        cx.emit(WorkspaceEvent::SettingsChanged(self.settings.clone()));
        cx.notify();
    }

    /// The theme or one of its colours changed: built once, every view
    /// drawn again with it, and saved.
    fn set_theme(&mut self, cx: &mut Context<Self>) {
        self.settings.dark = self.settings.theme_is_dark();
        Theme::set(&self.settings, cx);
        for term in self.terminals.values().cloned().chain(self.thread_terminals(cx)) {
            term.update(cx, |_, cx| cx.notify());
        }
        self.changed(cx);
    }

    /// Opens a part in the custom theme editor (or closes it), its colour
    /// in the hex field.
    fn open_theme_part(&mut self, id: &'static str, cx: &mut Context<Self>) {
        self.theme_error = None;
        self.theme_note = None;
        if self.theme_part == Some(id) {
            self.theme_part = None;
        } else {
            self.theme_part = Some(id);
            let current = theme::part(id).map(|p| theme::hex(p.get(cx.global::<Theme>()))).unwrap_or_default();
            // Typing replaces it.
            self.theme_hex.update(cx, |i, cx| {
                i.set_text(current, cx);
                i.select_all_text(cx);
            });
        }
        cx.notify();
    }

    /// Gives the open part `c`, unless the text could no longer be read; or
    /// with the one other colour that keeps it readable, which it says.
    fn set_theme_color(&mut self, c: u32, cx: &mut Context<Self>) {
        let Some(p) = self.theme_part.and_then(theme::part) else { return };
        self.theme_note = None;
        match theme::check(p, c, &self.settings.custom_theme, &self.settings.accent) {
            Verdict::No(why) => {
                self.theme_error = Some(why);
                cx.notify();
                return;
            }
            Verdict::With { part, color, note } => {
                self.settings.custom_theme.colors.insert(part.to_string(), theme::hex(color));
                self.theme_note = Some(note);
            }
            Verdict::Ok => {}
        }
        self.theme_error = None;
        self.settings.custom_theme.colors.insert(p.id.to_string(), theme::hex(c));
        self.set_theme(cx);
    }

    /// The terminal's background and text swapped, in one step.
    fn swap_terminal_colors(&mut self, cx: &mut Context<Self>) {
        self.settings.custom_theme = theme::swap_terminal(&self.settings.custom_theme, &self.settings.accent);
        self.theme_error = None;
        self.theme_note = None;
        self.set_theme(cx);
        if let Some(p) = self.theme_part.and_then(theme::part) {
            let current = theme::hex(p.get(cx.global::<Theme>()));
            self.theme_hex.update(cx, |i, cx| i.set_text(current, cx));
        }
    }

    /// Esc in the hex field: the open part closes and the keys go back to
    /// Settings, where the next Esc closes a menu, then Settings itself.
    fn close_theme_part(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.theme_part = None;
        self.theme_error = None;
        self.theme_note = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// The hex field: a whole #rrggbb shows at once; Enter takes #rgb too,
    /// or says why the text is no colour.
    pub(super) fn on_theme_hex(&mut self, ev: &TextInputEvent, cx: &mut Context<Self>) {
        let text = self.theme_hex.read(cx).text();
        let digits = text.trim().trim_start_matches('#');
        match ev {
            TextInputEvent::Changed if digits.len() == 6 => match theme::parse_hex(&text) {
                Some(c) => self.set_theme_color(c, cx),
                None => {
                    self.theme_error = Some("Not a colour: use #rrggbb, digits 0-9 and a-f".into());
                    cx.notify();
                }
            },
            TextInputEvent::Changed => {
                if self.theme_error.take().is_some() {
                    cx.notify();
                }
            }
            TextInputEvent::Submit => match theme::parse_hex(&text) {
                Some(c) => {
                    self.set_theme_color(c, cx);
                    if self.theme_error.is_none() {
                        self.theme_hex.update(cx, |i, cx| i.set_text(theme::hex(c), cx));
                    }
                }
                None => {
                    self.theme_error = Some("Not a colour: use #rrggbb or #rgb, digits 0-9 and a-f".into());
                    cx.notify();
                }
            },
            // Esc is taken before the field sees it (close_theme_part);
            // this is only a fallback, and closes the part alone.
            TextInputEvent::Cancel => {
                self.theme_part = None;
                cx.notify();
            }
            _ => {}
        }
    }

    /// Takes a part's own colour away (all of them with None).
    fn reset_theme_colors(&mut self, id: Option<&'static str>, cx: &mut Context<Self>) {
        match id {
            Some(id) => {
                self.settings.custom_theme.colors.remove(id);
            }
            None => self.settings.custom_theme.colors.clear(),
        }
        self.theme_error = None;
        self.theme_note = None;
        self.set_theme(cx);
        if let Some(p) = self.theme_part.and_then(theme::part) {
            let current = theme::hex(p.get(cx.global::<Theme>()));
            self.theme_hex.update(cx, |i, cx| i.set_text(current, cx));
        }
    }

    // --- controls ----------------------------------------------------------------

    /// One line of a page: the title (and hint) on the left and the control
    /// on the right; `stack` puts the control under them.
    fn row(t: &Theme, title: impl Into<SharedString>, desc: Option<String>, stack: bool, control: impl IntoElement) -> Div {
        let text = div()
            .flex()
            .flex_col()
            .gap(u(2.))
            .child(div().text_size(u(15.)).text_color(t.text).child(title.into()))
            .when_some(desc, |d, x| d.child(div().text_size(u(12.)).text_color(t.muted).child(x)));
        if stack {
            div().flex().flex_col().gap(u(8.)).px(u(16.)).py(u(10.)).child(text).child(div().flex().child(control))
        } else {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x(u(12.))
                .gap_y(u(8.))
                .min_h(u(56.))
                .px(u(16.))
                .py(u(10.))
                .child(text.flex_1().min_w(u(160.)))
                .child(control)
        }
    }

    /// The rows of a page in one card, a hairline between them.
    fn card(t: &Theme, rows: Vec<AnyElement>) -> Div {
        div()
            .mx(u(16.))
            .flex()
            .flex_col()
            .rounded(u(10.))
            .border_1()
            .border_color(t.border)
            .overflow_hidden()
            .children(rows.into_iter().enumerate().map(|(i, r)| div().when(i > 0, |d| d.border_t_1().border_color(t.border)).child(r)))
    }

    /// A titled card (Devices & sign-in has several).
    fn titled_card(t: &Theme, title: &'static str, rows: Vec<AnyElement>) -> Div {
        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .px(u(16.))
                    .pb(u(6.))
                    .text_size(u(11.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.subtle)
                    .child(title.to_uppercase()),
            )
            .child(Self::card(t, rows))
    }

    /// A row of segment buttons, the chosen one raised.
    fn segmented(&self, id: &'static str, opts: Vec<(String, bool)>, cx: &mut Context<Self>, on: OnPick) -> Div {
        let t = cx.global::<Theme>().clone();
        div()
            .flex()
            .flex_wrap()
            .gap(u(2.))
            .p(u(2.))
            .rounded(u(RADIUS_CONTROL))
            .border_1()
            .border_color(t.border)
            .bg(t.bg)
            .children(opts.into_iter().enumerate().map(|(i, (label, on_it))| {
                let on = on.clone();
                div()
                    .id((id, i))
                    .h(u(32.))
                    .min_w(u(36.))
                    .px(u(8.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(u(RADIUS_CONTROL - 2.))
                    .text_size(u(13.))
                    .cursor_pointer()
                    .map(|d| {
                        if on_it {
                            d.bg(t.raised).text_color(t.text).shadow_sm()
                        } else {
                            d.text_color(t.muted).hover(|s| s.text_color(t.text))
                        }
                    })
                    .child(label)
                    .on_click(cx.listener(move |this, _, w, cx| on(this, i, w, cx)))
            }))
    }

    /// An on/off switch.
    fn switch(&self, id: &'static str, on: bool, cx: &mut Context<Self>, toggle: impl Fn(&mut Workspace, &mut Context<Workspace>) + 'static) -> Stateful<Div> {
        let t = cx.global::<Theme>().clone();
        div()
            .id(id)
            .relative()
            .flex_none()
            .w(u(48.))
            .h(u(28.))
            .rounded_full()
            .bg(if on { t.accent } else { t.border_strong })
            .cursor_pointer()
            .child(
                div()
                    .absolute()
                    .top(u(3.))
                    .left(u(if on { 23. } else { 3. }))
                    .size(u(22.))
                    .rounded_full()
                    .bg(t.on_color)
                    .shadow_sm(),
            )
            .on_click(cx.listener(move |this, _, _, cx| toggle(this, cx)))
    }

    /// A drop-down list: the button shows `current`; the list opens under it.
    /// `fonts`: each item is a font's name, drawn in that font.
    fn dropdown(&self, id: &'static str, current: String, items: Vec<FontOpt>, fonts: bool, cx: &mut Context<Self>, on: OnPick) -> Div {
        let t = cx.global::<Theme>().clone();
        let open = self.settings_menu == Some(id);
        let list = open.then(|| {
            let mut n = 0usize;
            let rows: Vec<AnyElement> = items
                .iter()
                .map(|o| match o {
                    FontOpt::Heading(h) => div()
                        .px(u(10.))
                        .pt(u(8.))
                        .pb(u(2.))
                        .text_size(u(11.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.subtle)
                        .child(h.to_uppercase())
                        .into_any_element(),
                    o => {
                        let i = n;
                        n += 1;
                        let (label, family) = match o {
                            FontOpt::Font(v, l) => (l.clone(), Some(v.clone())),
                            _ => ("Other…".to_string(), None),
                        };
                        let chosen = label == current;
                        let on = on.clone();
                        div()
                            .id((id, 100 + i))
                            .h(u(32.))
                            .px(u(10.))
                            .flex()
                            .items_center()
                            .rounded(u(RADIUS_CONTROL - 2.))
                            .text_size(u(13.))
                            .cursor_pointer()
                            .map(|d| if chosen { d.bg(t.accent_soft) } else { d.hover(|s| s.bg(t.surface)) })
                            // Each font shown in itself, as the PWA's list.
                            .when_some(family.filter(|f| fonts && f != UI_DEFAULT), |d, f| d.font_family(SharedString::from(f)))
                            .child(label)
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.settings_menu = None;
                                on(this, i, w, cx)
                            }))
                            .into_any_element()
                    }
                })
                .collect();
            deferred(
                anchored().snap_to_window_with_margin(px(8.)).child(
                    div()
                        .id((id, 99usize))
                        .occlude()
                        .mt(u(4.))
                        .w(u(220.))
                        .max_h(u(300.))
                        .overflow_y_scroll()
                        .p(u(4.))
                        .flex()
                        .flex_col()
                        .rounded(u(10.))
                        .border_1()
                        .border_color(t.border_strong)
                        .bg(t.raised)
                        .shadow_lg()
                        .text_color(t.text)
                        .children(rows),
                ),
            )
            .with_priority(2)
        });
        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .id(id)
                    .w(u(176.))
                    .h(u(36.))
                    .px(u(8.))
                    .flex()
                    .items_center()
                    .gap(u(6.))
                    .rounded(u(RADIUS_CONTROL))
                    .border_1()
                    .border_color(if open { t.accent } else { t.border })
                    .bg(t.bg)
                    .text_size(u(13.))
                    .text_color(t.text)
                    .cursor_pointer()
                    .child(div().flex_1().min_w_0().truncate().child(current))
                    .child(icon("chevron-down", 14., t.muted))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        // Not to the dialog's click, which closes an open list.
                        cx.stop_propagation();
                        this.settings_menu = if this.settings_menu == Some(id) { None } else { Some(id) };
                        cx.notify();
                    })),
            )
            .children(list)
    }

    /// A font row's control: the list, and the name field under Other….
    fn font_control(&self, ui: bool, cx: &mut Context<Self>) -> Div {
        let (value, opts) = if ui {
            (self.settings.ui_font.clone(), font_options(&self.font_names, UI_FONTS, UI_DEFAULT))
        } else {
            (self.settings.font_family.clone(), font_options(&self.font_names, MONO_FONTS, TERMINAL_DEFAULT))
        };
        let slot = ui as usize;
        let listed = font_label(&opts, &value);
        let other = self.font_other[slot] || listed.is_none();
        let current = if other { "Other…".to_string() } else { listed.unwrap_or_default() };
        let picks: Vec<Option<String>> = opts
            .iter()
            .filter_map(|o| match o {
                FontOpt::Font(v, _) => Some(Some(v.clone())),
                FontOpt::Other => Some(None),
                FontOpt::Heading(_) => None,
            })
            .collect();
        let on: OnPick = Rc::new(move |this: &mut Workspace, i, window, cx| match picks.get(i).cloned().flatten() {
            Some(family) => {
                this.font_other[slot] = false;
                if ui {
                    this.settings.ui_font = family;
                    this.changed(cx);
                } else {
                    this.settings.font_family = family;
                    this.apply_font(cx);
                }
            }
            None => {
                this.font_other[slot] = true;
                let input = if ui { this.input2.clone() } else { this.input.clone() };
                window.focus(&input.focus_handle(cx), cx);
                cx.notify();
            }
        });
        let t = cx.global::<Theme>().clone();
        let input = if ui { self.input2.clone() } else { self.input.clone() };
        div()
            .flex()
            .flex_wrap()
            .items_start()
            .justify_end()
            .gap(u(8.))
            .child(self.dropdown(if ui { "ui-font" } else { "terminal-font" }, current, opts, true, cx, on))
            .when(other, |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(u(6.))
                        .child(
                            div()
                                .w(u(176.))
                                .h(u(36.))
                                .px(u(8.))
                                .flex()
                                .items_center()
                                .rounded(u(RADIUS_CONTROL))
                                .border_1()
                                .border_color(t.border)
                                .bg(t.bg)
                                .text_size(u(13.))
                                .child(input),
                        )
                        .child(button(if ui { "ui-font-save" } else { "terminal-font-save" }, "Save", Kind::Plain, cx).on_click(
                            cx.listener(|this, _, _, cx| this.confirm_dialog(cx)),
                        )),
                )
            })
    }

    // --- pages -------------------------------------------------------------------

    fn page_appearance(&self, t: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let dark = self.settings.dark;
        let soft = self.settings.theme == "soft-dark" || (self.settings.theme == "custom" && self.settings.custom_theme.base() == Base::SoftDark);
        let accent = self.settings.accent.clone();
        let swatches = div()
            .flex()
            .flex_col()
            .gap(u(6.))
            .child(div().flex().flex_wrap().gap(u(8.)).children(ACCENTS.iter().enumerate().map(|(i, (id, light, dark_c))| {
                // The colour the theme draws it with (Soft dark softens it).
                let c = color(if soft { theme::soft_accent(id) } else if dark { dark_c[0] } else { light[0] });
                let chosen = accent == *id;
                div()
                    .id(("accent", i))
                    .size(u(36.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .border_2()
                    .border_color(if chosen { t.text } else { gpui::transparent_black() })
                    .hover(|s| s.border_color(t.border_strong))
                    .cursor_pointer()
                    .child(div().size(u(28.)).rounded_full().bg(c))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.settings.accent = id.to_string();
                        this.set_theme(cx);
                    }))
            })))
            .child(div().text_size(u(12.)).text_color(t.muted).child(accent_name(&accent)));
        let mut rows = vec![
            Self::row(
                t,
                "Accent color",
                Some("Buttons, links, the selected item and the terminal cursor. Follow style keeps the style's own color.".into()),
                true,
                swatches,
            )
            .into_any_element(),
            Self::row(
                t,
                "Theme",
                Some("Soft dark: calm mid-dark grey surfaces, off-white text, muted colours; nothing bright or black. Custom: pick the colour of each part".into()),
                true,
                self.segmented(
                    "theme",
                    THEMES.iter().map(|(id, label)| (label.to_string(), self.settings.theme == *id)).collect(),
                    cx,
                    Rc::new(|this, i, _, cx| {
                        this.settings.theme = THEMES[i].0.to_string();
                        this.theme_part = None;
                        this.theme_error = None;
                        this.set_theme(cx);
                    }),
                ),
            )
            .into_any_element(),
            Self::row(
                t,
                "Interface size",
                Some("The size of everything in this window, the terminal too: smaller shows more on the screen".into()),
                true,
                self.segmented(
                    "ui-scale",
                    UI_SCALES.iter().map(|&z| (format!("{z}%"), z == self.settings.ui_scale)).collect(),
                    cx,
                    Rc::new(|this, i, _, cx| {
                        this.settings.ui_scale = UI_SCALES[i];
                        this.apply_font(cx);
                    }),
                ),
            )
            .into_any_element(),
            Self::row(
                t,
                "Interface font",
                Some(format!("A font for menus, lists and Chat: the one built into {APP_NAME}, or one installed on this device; Default keeps the system's, Other… takes any name. The terminal keeps its monospace font (Terminal font)")),
                false,
                self.font_control(true, cx),
            )
            .into_any_element(),
        ];
        if self.settings.theme == "custom" {
            // Under the theme's row.
            let editor = self.custom_theme_editor(t, cx);
            rows.splice(2..2, editor);
        }
        rows
    }

    /// Settings → Appearance's custom theme: the base, then each part with
    /// its swatch and hex; the open part has the hex field, presets, its
    /// contrast and a reset.
    fn custom_theme_editor(&self, t: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let custom = &self.settings.custom_theme;
        let base = custom.base();
        let mut out = vec![
            Self::row(
                t,
                "Custom theme: start from",
                Some("The colours a part keeps until you give it one of its own".into()),
                true,
                self.segmented(
                    "theme-base",
                    Base::ALL.iter().map(|b| (b.label().to_string(), *b == base)).collect(),
                    cx,
                    Rc::new(|this, i, _, cx| {
                        // Taken whatever the colours: the lines below say if
                        // text no longer reads, and how to fix it.
                        this.settings.custom_theme.base = Base::ALL[i].id().to_string();
                        this.theme_error = None;
                        this.theme_note = None;
                        this.set_theme(cx);
                        if let Some(p) = this.theme_part.and_then(theme::part) {
                            let current = theme::hex(p.get(cx.global::<Theme>()));
                            this.theme_hex.update(cx, |i, cx| i.set_text(current, cx));
                        }
                    }),
                ),
            )
            .into_any_element(),
        ];
        // The text's worst contrast, said once above the parts; and, when
        // it can no longer be read (after another base), how to fix it.
        let (worst, on) = theme::worst_contrast(theme::to_u32(t.text), t);
        let warn = worst < AA_TEXT;
        let line = |text: String, warn: bool| {
            div()
                .flex()
                .items_center()
                .gap(u(6.))
                .px(u(4.))
                .pb(u(4.))
                .text_size(u(12.))
                .text_color(if warn { t.warn } else { t.muted })
                .when(warn, |d| d.child(icon("circle-alert", 14., t.warn)))
                .child(text)
                .into_any_element()
        };
        let mut list: Vec<AnyElement> = vec![line(
            if worst < theme::MIN_TEXT {
                format!("Text is {worst:.1}:1 on {}, too hard to read: give Text another colour, or Reset all colours", on.to_lowercase())
            } else {
                format!(
                    "Text contrast: at least {worst:.1}:1 (lowest on {}){}",
                    on.to_lowercase(),
                    if warn { ", under the 4.5:1 body text needs" } else { "" }
                )
            },
            warn,
        )];
        let term = theme::contrast(t.term.fg, t.term.bg);
        if term < theme::MIN_TEXT {
            list.push(line(format!("Terminal text is {term:.1}:1 on its background, too hard to read: open Terminal text and pick one, or Reset all colours"), true));
        }
        for (i, p) in PARTS.iter().enumerate() {
            let value = p.get(t);
            let own = custom.colors.contains_key(p.id);
            let open = self.theme_part == Some(p.id);
            let id = p.id;
            list.push(
                div()
                    .id(("theme-part", i))
                    .h(u(32.))
                    .px(u(6.))
                    .flex()
                    .items_center()
                    .gap(u(10.))
                    .rounded(u(RADIUS_CONTROL - 2.))
                    .cursor_pointer()
                    .when(open, |d| d.bg(t.accent_soft))
                    .when(!open, |d| d.hover(|s| s.bg(t.surface)))
                    .child(div().size(u(20.)).flex_none().rounded(u(4.)).border_1().border_color(t.border_strong).bg(color(value)))
                    .child(div().flex_1().min_w_0().truncate().text_size(u(13.)).text_color(t.text).child(p.label))
                    .child(
                        div()
                            .font_family(SharedString::from(self.settings.font_family.clone()))
                            .text_size(u(12.))
                            .text_color(if own { t.text } else { t.subtle })
                            .child(if own { theme::hex(value) } else { format!("{} (base)", theme::hex(value)) }),
                    )
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.open_theme_part(id, cx);
                        if this.theme_part.is_some() {
                            w.focus(&this.theme_hex.focus_handle(cx), cx);
                        }
                    }))
                    .into_any_element(),
            );
            if open {
                list.push(self.theme_part_panel(p, own, t, cx).into_any_element());
            }
        }
        list.push(
            div()
                .pt(u(6.))
                .flex()
                .child(
                    button("theme-reset-all", "Reset all colours", Kind::Plain, cx)
                        .on_click(cx.listener(|this, _, _, cx| this.reset_theme_colors(None, cx))),
                )
                .into_any_element(),
        );
        out.push(
            Self::row(
                t,
                "Colours",
                Some("Click a part to change it: type a hex colour (#rrggbb) or pick one below. It shows at once and is saved".into()),
                true,
                div().w_full().flex().flex_col().gap(u(2.)).children(list),
            )
            .into_any_element(),
        );
        out
    }

    /// The open part: the hex field, its presets, its contrast or why a
    /// colour was refused, and its reset.
    fn theme_part_panel(&self, p: &'static theme::Part, own: bool, t: &Theme, cx: &mut Context<Self>) -> Div {
        let current = p.get(t);
        let contrast = theme::part_contrast(p, t);
        let presets = theme::presets(p.kind, t.dark);
        div()
            .ml(u(36.))
            .mb(u(6.))
            .flex()
            .flex_col()
            .gap(u(8.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(8.))
                    .child(
                        div()
                            .w(u(120.))
                            .h(u(32.))
                            .px(u(8.))
                            .flex()
                            .items_center()
                            .rounded(u(RADIUS_CONTROL))
                            .border_1()
                            .border_color(if self.theme_error.is_some() { t.danger } else { t.border })
                            .bg(t.bg)
                            .text_size(u(13.))
                            .font_family(SharedString::from(self.settings.font_family.clone()))
                            // Esc closes the part, not all of Settings.
                            .capture_action(cx.listener(|this, _: &crate::text_input::Cancel, w, cx| {
                                cx.stop_propagation();
                                this.close_theme_part(w, cx);
                            }))
                            .child(self.theme_hex.clone()),
                    )
                    .children(presets.iter().enumerate().map(|(i, &c)| {
                        div()
                            .id(("theme-preset", i))
                            .size(u(22.))
                            .rounded(u(4.))
                            .border_1()
                            .border_color(if c == current { t.text } else { t.border_strong })
                            .bg(color(c))
                            .cursor_pointer()
                            .hover(|s| s.border_color(t.text))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.set_theme_color(c, cx);
                                if this.theme_error.is_none() {
                                    this.theme_hex.update(cx, |i, cx| i.set_text(theme::hex(c), cx));
                                }
                            }))
                    }))
                    .when(own, |d| {
                        let id = p.id;
                        d.child(
                            button("theme-reset-part", "Reset", Kind::Ghost, cx)
                                .on_click(cx.listener(move |this, _, _, cx| this.reset_theme_colors(Some(id), cx))),
                        )
                    })
                    // A light terminal on a dark theme, or back, in one step.
                    .when(matches!(p.kind, PartKind::TermBg | PartKind::TermFg), |d| {
                        d.child(
                            button("theme-swap-terminal", "Swap terminal colours", Kind::Ghost, cx)
                                .on_click(cx.listener(|this, _, _, cx| this.swap_terminal_colors(cx))),
                        )
                    }),
            )
            .children(self.theme_note.clone().filter(|_| self.theme_error.is_none()).map(|n| {
                div().flex().items_center().gap(u(6.)).text_size(u(12.)).text_color(t.muted).child(icon("info", 14., t.muted)).child(n)
            }))
            .children(self.theme_error.clone().map(|e| {
                div().flex().items_center().gap(u(6.)).text_size(u(12.)).text_color(t.danger).child(icon("circle-alert", 14., t.danger)).child(e)
            }))
            .when(self.theme_error.is_none(), |d| {
                d.children(contrast.map(|(r, what)| {
                    let low = r < AA_TEXT;
                    div()
                        .flex()
                        .items_center()
                        .gap(u(6.))
                        .text_size(u(12.))
                        .text_color(if low { t.warn } else { t.muted })
                        .when(low, |d| d.child(icon("circle-alert", 14., t.warn)))
                        .child(format!("Contrast {r:.1}:1 {what}{}", if low { ": low, body text needs 4.5:1" } else { "" }))
                }))
            })
    }

    fn page_layout(&self, t: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let chat = self.settings.new_tab_view == "chat";
        let poll = self.settings.poll_seconds;
        let mut intervals: Vec<u64> = POLL_INTERVALS.to_vec();
        if !intervals.contains(&poll) {
            intervals.push(poll);
            intervals.sort_unstable();
        }
        let items = intervals.iter().map(|&s| FontOpt::Font(s.to_string(), seconds_label(s))).collect();
        let picks = intervals.clone();
        let mut rows = vec![
            Self::row(
                t,
                "New tabs open on",
                Some("The view a pane opens on the first time you show it here: Chat (the default) or Terminal. Chat reads a pane running Claude Code, Codex or OpenCode; in a plain shell, what you send there runs as a command (when the server reads the pane's text and this device may type). Another program has no Chat and opens on Terminal. The rail switches views any time, and a pane you left on a view comes back on it".into()),
                true,
                self.segmented(
                    "new-tab-view",
                    vec![("Chat".into(), chat), ("Terminal".into(), !chat)],
                    cx,
                    Rc::new(|this, i, _, cx| {
                        this.settings.new_tab_view = if i == 0 { "chat" } else { "terminal" }.into();
                        this.sync_chat(cx);
                        this.changed(cx);
                    }),
                ),
            )
            .into_any_element(),
            Self::row(
                t,
                "Host stats in the header",
                Some("Show the CPU and memory of the machine running Termote".into()),
                false,
                self.switch("host-chip", self.settings.show_host_chip, cx, |this, cx| {
                    this.settings.show_host_chip = !this.settings.show_host_chip;
                    this.changed(cx);
                }),
            )
            .into_any_element(),
            Self::row(
                t,
                "Tab groups",
                Some("Group tabs named like review/PR 1 under a coloured name in the tab bar".into()),
                false,
                self.switch("tab-groups", self.settings.tab_groups, cx, |this, cx| {
                    this.settings.tab_groups = !this.settings.tab_groups;
                    this.changed(cx);
                }),
            )
            .into_any_element(),
            Self::row(
                t,
                "Tab groups layout",
                Some("Inline shows each group before its tabs in the tab bar. Row above lists the groups on a line above it and shows the tabs of the picked one".into()),
                true,
                self.segmented(
                    "tab-groups-layout",
                    vec![
                        ("Inline".into(), self.settings.tab_groups_layout != "row"),
                        ("Row above".into(), self.settings.tab_groups_layout == "row"),
                    ],
                    cx,
                    Rc::new(|this, i, _, cx| {
                        this.settings.tab_groups_layout = if i == 0 { "inline" } else { "row" }.into();
                        this.changed(cx);
                    }),
                ),
            )
            .into_any_element(),
            Self::row(
                t,
                "Sort tabs by name",
                Some("Tabs and tab groups in the order of their names, a group's tabs too (PR 2 before PR 10). Off: the order the tabs were made in".into()),
                false,
                self.switch("sort-tabs", self.settings.sort_tabs, cx, |this, cx| {
                    this.settings.sort_tabs = !this.settings.sort_tabs;
                    this.changed(cx);
                }),
            )
            .into_any_element(),
            Self::row(
                t,
                "Session poll interval",
                Some(format!("How often to sync session list ({})", seconds_label(poll))),
                false,
                self.dropdown(
                    "poll",
                    seconds_label(poll),
                    items,
                    false,
                    cx,
                    Rc::new(move |this, i, _, cx| {
                        if let Some(&s) = picks.get(i) {
                            this.settings.poll_seconds = s;
                            this.changed(cx);
                        }
                    }),
                ),
            )
            .into_any_element(),
            Self::row(
                t,
                "Default editor",
                Some("What Files' right-click Open in opens a folder or file with; the other is under Open with".into()),
                false,
                self.segmented(
                    "default-editor",
                    vec![("Zed".into(), self.settings.default_editor != "vscode"), ("VS Code".into(), self.settings.default_editor == "vscode")],
                    cx,
                    Rc::new(|this, i, _, cx| {
                        this.settings.default_editor = DEFAULT_EDITORS[i].to_string();
                        this.changed(cx);
                    }),
                ),
            )
            .into_any_element(),
        ];
        rows.extend(self.keep_awake_rows(t, cx));
        rows
    }

    /// Keeping the computer awake while agents work (awake.rs), with what it
    /// does now.
    fn keep_awake_rows(&self, t: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let on = self.settings.keep_awake;
        let now = self.awake.state().label();
        let mut rows = vec![
            Self::row(
                t,
                "Keep this computer awake while agents work",
                Some(format!(
                    "While an agent of this server works, and up to an hour after while more work is about to run by itself (a wakeup an agent set, a command in the background), this computer does not go to sleep on its own. The display may still turn off, and closing a laptop's lid still sleeps it. Now: {now}"
                )),
                false,
                self.switch("keep-awake", on, cx, |this, cx| {
                    this.settings.keep_awake = !this.settings.keep_awake;
                    this.awake_settings_changed(cx);
                    this.changed(cx);
                }),
            )
            .into_any_element(),
        ];
        if on {
            rows.push(
                Self::row(
                    t,
                    "Also on battery",
                    Some("Keep it awake on battery power too. Off: only while plugged in".into()),
                    false,
                    self.switch("keep-awake-battery", self.settings.keep_awake_on_battery, cx, |this, cx| {
                        this.settings.keep_awake_on_battery = !this.settings.keep_awake_on_battery;
                        this.awake_settings_changed(cx);
                        this.changed(cx);
                    }),
                )
                .into_any_element(),
            );
        }
        rows
    }

    fn page_chat(&self, t: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let ctrl = self.settings.chat_send_key != "enter";
        vec![
            Self::row(
                t,
                "Chat text size",
                Some("The size of the conversation's text in Chat, in px; 16 is the usual size. The terminal keeps its own (Terminal font size)".into()),
                true,
                self.segmented(
                    "chat-text-size",
                    CHAT_TEXT_SIZES.iter().map(|&s| (s.to_string(), s == self.settings.chat_text_size)).collect(),
                    cx,
                    Rc::new(|this, i, _, cx| {
                        this.settings.chat_text_size = CHAT_TEXT_SIZES[i];
                        this.changed(cx);
                    }),
                ),
            )
            .into_any_element(),
            Self::row(
                t,
                "Chat width",
                Some("How wide the conversation and the message box are, centered. Full uses the whole view.".into()),
                true,
                self.segmented(
                    "chat-width",
                    CHAT_WIDTHS.iter().map(|w| (chat_width_label(w).to_string(), *w == self.settings.chat_width)).collect(),
                    cx,
                    Rc::new(|this, i, _, cx| {
                        this.settings.chat_width = CHAT_WIDTHS[i].into();
                        this.changed(cx);
                    }),
                ),
            )
            .into_any_element(),
            Self::row(
                t,
                "Send messages and comments with",
                Some(if ctrl { "Enter starts a new line; Ctrl+Enter sends" } else { "Enter sends; Shift+Enter starts a new line" }.into()),
                false,
                self.segmented(
                    "chat-send",
                    vec![("Ctrl+Enter".into(), ctrl), ("Enter".into(), !ctrl)],
                    cx,
                    Rc::new(|this, i, _, cx| {
                        this.settings.chat_send_key = if i == 0 { "ctrl-enter" } else { "enter" }.into();
                        this.changed(cx);
                    }),
                ),
            )
            .into_any_element(),
            Self::row(
                t,
                "Copy on select",
                Some(crate::actions::key_label("Copy the text you select with the mouse in Chat as soon as you release the button. Mod+C copies too").into()),
                false,
                self.switch("chat-copy-on-select", self.settings.chat_copy_on_select, cx, |this, cx| {
                    this.settings.chat_copy_on_select = !this.settings.chat_copy_on_select;
                    this.changed(cx);
                }),
            )
            .into_any_element(),
            Self::row(
                t,
                "Show the corrected-message line",
                Some("Show an answer's leading \"Corrected message\" line as a small note above it. Off, it is hidden".into()),
                false,
                self.switch("chat-show-corrected", self.settings.chat_show_corrected, cx, |this, cx| {
                    this.settings.chat_show_corrected = !this.settings.chat_show_corrected;
                    this.changed(cx);
                }),
            )
            .into_any_element(),
        ]
    }

    fn page_terminal(&self, t: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let size = self.settings.font_size;
        let stepper = div()
            .flex()
            .items_center()
            .gap(u(2.))
            .p(u(2.))
            .rounded(u(RADIUS_CONTROL))
            .border_1()
            .border_color(t.border)
            .bg(t.bg)
            .child(
                div()
                    .id("font-smaller")
                    .size(u(32.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(u(RADIUS_CONTROL - 2.))
                    .text_size(u(16.))
                    .text_color(t.muted)
                    .cursor_pointer()
                    .hover(|s| s.bg(t.raised).text_color(t.text))
                    .child("−")
                    .on_click(cx.listener(|this, _, w, cx| this.on_font_smaller(&crate::actions::FontSmaller, w, cx))),
            )
            .child(div().w(u(40.)).flex().justify_center().text_size(u(13.)).child(format!("{size}")))
            .child(
                icon_btn("font-bigger", "plus", 32., 14., cx)
                    .on_click(cx.listener(|this, _, w, cx| this.on_font_bigger(&crate::actions::FontBigger, w, cx))),
            );
        vec![
            Self::row(
                t,
                "Terminal font",
                Some(format!("A monospace font: the one built into {APP_NAME}, one installed on this device such as a Nerd Font, or any name under Other…")),
                false,
                self.font_control(false, cx),
            )
            .into_any_element(),
            Self::row(
                t,
                "Terminal font size",
                Some(format!(
                    "At 100% interface size; {} and {} change it too, {} puts it back",
                    shortcuts::labels_of("font_bigger", &self.settings.shortcuts),
                    shortcuts::labels_of("font_smaller", &self.settings.shortcuts),
                    shortcuts::labels_of("font_reset", &self.settings.shortcuts),
                )),
                false,
                stepper,
            )
            .into_any_element(),
        ]
    }

    /// Where the app goes after a tab is closed.
    fn page_shortcut_options(&self, t: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let next = self.settings.after_close_tab != "previous";
        vec![Self::row(
            t,
            "After closing a tab, go to",
            Some("The tab beside it; with none on that side, the one on the other side".into()),
            false,
            self.segmented(
                "after-close-tab",
                vec![("Next tab".into(), next), ("Previous tab".into(), !next)],
                cx,
                Rc::new(|this, i, _, cx| {
                    this.settings.after_close_tab = AFTER_CLOSE_TAB[i].to_string();
                    this.changed(cx);
                }),
            ),
        )
        .into_any_element()]
    }

    /// A key press while a shortcut is being recorded: taken (true), so no
    /// binding runs it. Esc gives up; a key refused leaves the recording on
    /// with why under the shortcut.
    pub(super) fn record_shortcut(&mut self, ks: &gpui::Keystroke, _: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(id) = self.shortcut_recording else { return false };
        if !matches!(self.dialog, Some(super::Dialog::Settings)) || self.settings_page != Page::Shortcuts {
            self.shortcut_recording = None;
            return false;
        }
        // A modifier alone: still waiting for the key.
        let Some(key) = shortcuts::from_keystroke(ks) else { return true };
        if key == "escape" {
            self.shortcut_recording = None;
            self.shortcut_note = None;
            cx.notify();
            return true;
        }
        match shortcuts::check(id, &key, &self.settings.shortcuts) {
            Err(why) => self.shortcut_note = Some((id, why, true)),
            Ok(warning) => {
                let default = shortcuts::find(id).is_some_and(|s| s.defaults == [key.as_str()]);
                if default {
                    self.settings.shortcuts.remove(id);
                } else {
                    self.settings.shortcuts.insert(id.to_string(), key);
                }
                self.shortcut_recording = None;
                self.shortcut_note = warning.map(|w| (id, w, false));
                self.changed(cx);
            }
        }
        cx.notify();
        true
    }

    fn page_shortcuts(&self, t: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let custom = &self.settings.shortcuts;
        let chip = |text: String, accent: bool| {
            div()
                .px(u(6.))
                .h(u(24.))
                .flex()
                .items_center()
                .rounded(u(5.))
                .border_1()
                .border_color(if accent { t.accent } else { t.border_strong })
                .bg(t.surface)
                .text_size(u(12.))
                .text_color(if accent { t.text } else { t.muted })
                .child(text)
        };
        let mut rows = vec![div()
            .px(u(16.))
            .py(u(10.))
            .text_size(u(12.))
            .text_color(t.muted)
            .child(
                "Click a shortcut, then press its new keys (Esc keeps the old ones). A key the terminal would get, such as Ctrl+W, \
                 no longer reaches the program in it.",
            )
            .into_any_element()];
        let mut group = "App";
        for sc in shortcuts::all() {
            let id = sc.id;
            if shortcuts::group(&sc) != group {
                group = shortcuts::group(&sc);
                rows.push(
                    div()
                        .px(u(16.))
                        .pt(u(18.))
                        .pb(u(4.))
                        .flex()
                        .flex_col()
                        .gap(u(2.))
                        .child(div().text_size(u(13.)).font_weight(gpui::FontWeight::SEMIBOLD).child(group))
                        .child(div().text_size(u(12.)).text_color(t.muted).child(crate::actions::key_label(
                            "VS Code's keys. They work only while the Files panel has focus, and there they come first: \
                             Mod+Shift+E focuses the tree instead of splitting down. The terminal never gets them.",
                        )))
                        .into_any_element(),
                );
            }
            let recording = self.shortcut_recording == Some(id);
            let picked = custom.contains_key(id);
            let note = self.shortcut_note.as_ref().filter(|n| n.0 == id).map(|n| (n.1.clone(), n.2));
            let hint = match id {
                "copy" if !cfg!(target_os = "macos") => Some("Ctrl+C copies too while text is selected"),
                "paste" if !cfg!(target_os = "macos") => Some("Ctrl+V pastes too"),
                "files_find_next" => Some("Enter in the find box too"),
                "files_find_prev" => Some("Shift+Enter in the find box too"),
                "files_copy_path" | "files_copy_relative_path" | "files_open_in_editor" => {
                    Some("The tree's row while the tree has focus, else the open file")
                }
                "files_tree_up" | "files_tree_down" => Some("The arrows also move the tree from the Filter box"),
                _ => None,
            };
            let unbound = shortcuts::keys_of(&sc, custom).is_empty();
            let keys: Vec<AnyElement> = if recording {
                vec![chip("Press the keys…".into(), true).into_any_element()]
            } else if unbound {
                vec![chip("None".into(), false).into_any_element()]
            } else {
                shortcuts::keys_of(&sc, custom).iter().map(|k| chip(shortcuts::label(k), false).into_any_element()).collect()
            };
            let name = div()
                .flex_1()
                .flex()
                .flex_col()
                .gap(u(2.))
                .child(div().text_size(u(14.)).child(sc.name))
                .when_some(hint, |d, h| d.child(div().text_size(u(12.)).text_color(t.muted).child(h)))
                .when_some(note, |d, (text, error)| d.child(div().text_size(u(12.)).text_color(if error { t.danger } else { t.warn }).child(text)));
            let reset = picked.then(|| {
                icon_btn(SharedString::from(format!("shortcut-reset-{id}")), "undo-2", 24., 14., cx)
                    .tooltip(crate::ui::tip("Back to the default"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.settings.shortcuts.remove(id);
                        this.shortcut_recording = None;
                        this.shortcut_note = None;
                        this.changed(cx);
                    }))
            });
            rows.push(
                div()
                    .flex()
                    .items_center()
                    .gap(u(12.))
                    .min_h(u(44.))
                    .px(u(16.))
                    .py(u(6.))
                    .child(name)
                    .child(
                        div()
                            .id(SharedString::from(format!("shortcut-{id}")))
                            .flex()
                            .flex_wrap()
                            .justify_end()
                            .gap(u(6.))
                            .p(u(2.))
                            .rounded(u(6.))
                            .cursor_pointer()
                            .hover(|s| s.bg(t.hover))
                            .tooltip(crate::ui::tip(if recording { "Press the new keys; Esc keeps the old ones" } else { "Change" }))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.settings_menu = None;
                                this.shortcut_note = None;
                                this.shortcut_recording = if this.shortcut_recording == Some(id) { None } else { Some(id) };
                                cx.notify();
                            }))
                            .children(keys),
                    )
                    .children(reset)
                    .into_any_element(),
            );
        }
        rows
    }

    fn page_server(&self, t: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let targets = self.targets.clone();
        let opts = targets.iter().map(|x| (x.label(), *x == self.client.target)).collect();
        vec![
            Self::row(
                t,
                "Termote to reach",
                Some("The Termote this app shows: the one on Windows, or one in a WSL distribution. Another one signs in again (pairing this app on first use)".into()),
                true,
                self.segmented(
                    "target",
                    opts,
                    cx,
                    Rc::new(move |this, i, _, cx| {
                        if let Some(x) = targets.get(i).filter(|x| **x != this.client.target) {
                            cx.emit(WorkspaceEvent::SwitchTarget(x.clone()));
                        }
                    }),
                ),
            )
            .into_any_element(),
            Self::row(t, "Version", Some("What the Termote reached runs".into()), false, div().text_size(u(13.)).text_color(t.muted).child(format!("Termote {}", self.client.server_version())))
                .into_any_element(),
        ]
    }

    fn page_devices(&self, t: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
        let mut rows: Vec<AnyElement> = vec![div()
            .px(u(16.))
            .py(u(10.))
            .text_size(u(12.))
            .text_color(t.muted)
            .child("A paired device signs in without the password. Changing the password (termote start --fresh) revokes every one.")
            .into_any_element()];
        if self.devices.is_empty() {
            rows.push(div().px(u(16.)).py(u(10.)).text_size(u(14.)).text_color(t.muted).child("No device is paired yet.").into_any_element());
        }
        for (i, dev) in self.devices.iter().enumerate() {
            let used = parse_time(&dev.last_used_at)
                .filter(|&s| s > 0)
                .map(|s| format!("used {}", ago(now - s)))
                .or_else(|| parse_time(&dev.created_at).map(|s| format!("paired {}", ago(now - s))))
                .unwrap_or_default();
            let role = if dev.role == "full" { "Full" } else { "View only" };
            let validity = if dev.expired {
                Some("Expired".to_string())
            } else {
                dev.valid_until.as_ref().filter(|v| !v.is_empty()).map(|v| format!("Valid until {}", v.get(..10).unwrap_or(v)))
            };
            let asking = self.revoking.as_deref() == Some(dev.id.as_str());
            let id = dev.id.clone();
            let id2 = dev.id.clone();
            rows.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(u(8.))
                    .px(u(16.))
                    .py(u(8.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(u(12.))
                            .min_h(u(44.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(u(8.))
                                            .text_size(u(15.))
                                            .child(div().truncate().child(dev.name.clone()))
                                            .when(dev.current, |d| {
                                                d.child(
                                                    div()
                                                        .px(u(6.))
                                                        .rounded(u(5.))
                                                        .bg(t.accent_soft)
                                                        .text_size(u(11.))
                                                        .text_color(t.accent_text_sel)
                                                        .child("This device"),
                                                )
                                            }),
                                    )
                                    .child(div().text_size(u(12.)).text_color(t.muted).child(format!("{role} · {used}")))
                                    .when_some(validity, |d, v| {
                                        d.child(div().text_size(u(12.)).text_color(if dev.expired { t.danger } else { t.muted }).child(v))
                                    }),
                            )
                            .when(!dev.current && !asking, |d| {
                                d.child(button(("revoke", i), "Revoke", Kind::Plain, cx).on_click(cx.listener(move |this, _, _, cx| {
                                    this.revoking = Some(id.clone());
                                    cx.notify();
                                })))
                            }),
                    )
                    .when(asking, |d| {
                        d.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(u(8.))
                                .p(u(10.))
                                .rounded(u(RADIUS_CONTROL))
                                .border_1()
                                .border_color(t.danger.opacity(0.4))
                                .child(div().text_size(u(14.)).font_weight(FontWeight::MEDIUM).child("Revoke this device?"))
                                .child(div().text_size(u(13.)).text_color(t.muted).child(format!(
                                    "{} is signed out at its next request, and its open terminals close.",
                                    dev.name
                                )))
                                .child(
                                    div()
                                        .flex()
                                        .justify_end()
                                        .gap(u(8.))
                                        .child(button(("revoke-no", i), "Cancel", Kind::Plain, cx).on_click(cx.listener(|this, _, _, cx| {
                                            this.revoking = None;
                                            cx.notify();
                                        })))
                                        .child(button(("revoke-yes", i), "Revoke", Kind::Danger, cx).on_click(cx.listener(move |this, _, _, cx| {
                                            this.revoking = None;
                                            this.revoke_device(id2.clone(), cx);
                                        }))),
                                ),
                        )
                    })
                    .into_any_element(),
            );
        }
        let sign_out = vec![Self::row(
            t,
            "Log out",
            Some("Signs this app out of the server. Its sign-in page then offers Pair automatically, or another user with a pairing code or the password.".into()),
            false,
            button("log-out", "Log out", Kind::Plain, cx).on_click(cx.listener(|this, _, _, cx| this.sign_out(cx))),
        )
        .into_any_element()];
        vec![
            div()
                .flex()
                .flex_col()
                .gap(u(20.))
                .child(Self::titled_card(t, "Paired devices", rows))
                .child(Self::titled_card(t, "Sign out", sign_out))
                .into_any_element(),
        ]
    }

    fn revoke_device(&mut self, id: String, cx: &mut Context<Self>) {
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let r = client.revoke_device(&id).await;
            let _ = this.update(cx, |this, cx| {
                if let Err(e) = r {
                    this.error = Some(e.to_string());
                }
                this.load_devices(cx);
            });
        })
        .detach();
    }

    fn page_about(&self, t: &Theme) -> Vec<AnyElement> {
        vec![
            Self::row(t, APP_NAME, Some("This app".into()), false, div().text_size(u(13.)).text_color(t.muted).child(env!("CARGO_PKG_VERSION")))
                .into_any_element(),
            Self::row(t, "Termote", Some("The server this app reaches".into()), false, div().text_size(u(13.)).text_color(t.muted).child(self.client.server_version().to_string()))
                .into_any_element(),
        ]
    }

    // --- the dialog ----------------------------------------------------------------

    fn settings_rail(&self, t: &Theme, cx: &mut Context<Self>) -> Stateful<Div> {
        let mut items: Vec<AnyElement> = Vec::new();
        let mut last = 0;
        for (i, p) in PAGES.into_iter().enumerate() {
            let cluster = p.cluster();
            if cluster != last {
                last = cluster;
                items.push(if cluster == 1 {
                    div()
                        .px(u(12.))
                        .pt(u(12.))
                        .pb(u(4.))
                        .text_size(u(11.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.subtle)
                        .child("CONNECTIONS")
                        .into_any_element()
                } else {
                    div().h(u(12.)).into_any_element()
                });
            }
            let on = p == self.settings_page;
            let accent_text: Hsla = t.accent_text_sel;
            items.push(
                div()
                    .id(("settings-page", i))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(u(10.))
                    .min_h(u(36.))
                    .px(u(12.))
                    .py(u(6.))
                    .rounded(u(RADIUS_CONTROL))
                    .text_size(u(14.))
                    .cursor_pointer()
                    .map(|d| {
                        if on {
                            d.bg(t.accent_soft).font_weight(FontWeight::SEMIBOLD).text_color(t.text)
                        } else {
                            d.text_color(t.muted).hover(|s| s.bg(t.surface).text_color(t.text))
                        }
                    })
                    .child(icon(p.icon(), 16., if on { accent_text } else { t.muted }))
                    .child(div().min_w_0().child(p.title()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.settings_page = p;
                        this.settings_menu = None;
                        this.revoking = None;
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        div()
            .id("settings-rail")
            .w(u(192.))
            .flex_none()
            .flex()
            .flex_col()
            .gap(u(2.))
            .p(u(8.))
            .border_r_1()
            .border_color(t.border)
            .overflow_y_scroll()
            .children(items)
    }

    pub(super) fn settings_dialog(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.global::<Theme>().clone();
        let page = self.settings_page;
        let rows = match page {
            Page::Appearance => Self::card(&t, self.page_appearance(&t, cx)).into_any_element(),
            Page::Layout => Self::card(&t, self.page_layout(&t, cx)).into_any_element(),
            Page::Chat => Self::card(&t, self.page_chat(&t, cx)).into_any_element(),
            Page::Terminal => Self::card(&t, self.page_terminal(&t, cx)).into_any_element(),
            Page::Shortcuts => div()
                .flex()
                .flex_col()
                .gap(u(16.))
                .child(Self::card(&t, self.page_shortcut_options(&t, cx)))
                .child(Self::card(&t, self.page_shortcuts(&t, cx)))
                .into_any_element(),
            Page::Server => Self::card(&t, self.page_server(&t, cx)).into_any_element(),
            Page::Devices => div().children(self.page_devices(&t, cx)).into_any_element(),
            Page::About => Self::card(&t, self.page_about(&t)).into_any_element(),
        };
        div()
            .id("settings-overlay")
            .absolute()
            .inset_0()
            // Takes the mouse, the wheel included: the Chat or terminal
            // under Settings does not scroll with it.
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(t.overlay)
            .on_click(cx.listener(|this, _, w, cx| {
                this.dialog = None;
                this.settings_menu = None;
                this.focus_terminal(w, cx);
                cx.notify();
            }))
            .child(
                div()
                    .id("settings")
                    .w(u(768.))
                    .max_w(relative(0.9))
                    .h(u(544.))
                    .max_h(relative(0.85))
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .rounded(u(14.))
                    .border_1()
                    .border_color(t.border)
                    .bg(t.bg)
                    .shadow_lg()
                    .text_color(t.text)
                    // A click inside stays inside; one outside an open list closes it.
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        if this.settings_menu.take().is_some() {
                            cx.notify();
                        }
                    }))
                    .child(
                        div()
                            .h(u(48.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(u(8.))
                            .px(u(16.))
                            .border_b_1()
                            .border_color(t.border)
                            .child(div().text_size(u(17.)).font_weight(FontWeight::SEMIBOLD).child("Settings"))
                            .child(icon_btn("settings-close", "x", 32., 18., cx).on_click(cx.listener(|this, _, w, cx| {
                                cx.stop_propagation();
                                this.dialog = None;
                                this.settings_menu = None;
                                this.focus_terminal(w, cx);
                                cx.notify();
                            }))),
                    )
                    .child(
                        div().flex_1().min_h_0().flex().child(self.settings_rail(&t, cx)).child(
                            div()
                                .id("settings-page")
                                .flex_1()
                                .min_w_0()
                                .overflow_y_scroll()
                                .pt(u(16.))
                                .pb(u(16.))
                                .child(rows),
                        ),
                    ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn font_options_list_installed_once() {
        let installed = vec!["Consolas".to_string(), "cascadia code".to_string(), "Fira Code".to_string(), "Comic Sans MS".to_string()];
        let opts = font_options(&installed, MONO_FONTS, TERMINAL_DEFAULT);
        let labels: Vec<String> = opts
            .iter()
            .map(|o| match o {
                FontOpt::Heading(h) => format!("#{h}"),
                FontOpt::Font(_, l) => l.clone(),
                FontOpt::Other => "Other…".into(),
            })
            .collect();
        // Consolas is the default and Fira Code is built in: neither again
        // under this device; a font not in the PWA's list is not offered.
        assert_eq!(labels, ["Default", "#Built into T", "Fira Code", "#On this device", "Cascadia Code", "Other…"]);
        assert_eq!(font_label(&opts, "Consolas").as_deref(), Some("Default"));
        assert_eq!(font_label(&opts, "Hack"), None);
    }

    #[test]
    fn labels() {
        assert_eq!(seconds_label(5), "5s");
        assert_eq!(seconds_label(120), "2m");
        assert_eq!(seconds_label(90), "90s");
        assert_eq!(accent_name("auto"), "Follow style");
        assert_eq!(accent_name("orange"), "Orange");
        assert_eq!(chat_width_label("full"), "Full");
    }

    #[test]
    fn rail_order_and_clusters() {
        let clusters: Vec<u8> = PAGES.iter().map(|p| p.cluster()).collect();
        assert_eq!(clusters, [0, 0, 0, 0, 0, 1, 1, 2]);
        assert_eq!(PAGES[1].title(), "Sidebar & tabs");
    }
}

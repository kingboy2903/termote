//! Termote's desktop app drawn with GPUI: the sessions of a Termote server,
//! reached through `termote desktop-link` (no web port), and their terminals.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
#![cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]

mod actions;
mod app_name;
mod assets;
mod chat_view;
mod files;
mod git_panel;
mod image_tokens;
mod markdown;
mod panel_resize;
mod root;
mod selectable_text;
mod settings;
mod terminal_view;
mod text_area;
mod text_input;
mod theme;
mod thread_view;
mod threads;
mod ui;
mod workspace;

#[cfg(any(windows, target_os = "macos"))]
fn main() {
    use gpui::{App, AppContext, Bounds, TitlebarOptions, WindowBounds, WindowOptions, px, size};

    gpui_platform::application().with_assets(assets::Assets).run(|cx: &mut App| {
        let settings = settings::Settings::load();
        let fonts = assets::FONTS.iter().map(|b| std::borrow::Cow::Borrowed(*b)).collect();
        if let Err(e) = cx.text_system().add_fonts(fonts) {
            eprintln!("{} could not load its fonts: {e}", app_name::APP_NAME);
        }
        theme::Theme::set(&settings, cx);
        actions::bind_keys(cx);
        text_input::bind_keys(cx);
        text_area::bind_keys(cx);
        selectable_text::bind_keys(cx);
        files::bind_keys(cx);
        cx.on_action(|_: &actions::Quit, cx| cx.quit());
        #[cfg(target_os = "macos")]
        actions::set_menus(cx);
        let bounds = Bounds::centered(None, size(px(1200.), px(780.)), cx);
        let opened = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                // No title: the title bar shows only the app icon.
                titlebar: Some(TitlebarOptions { title: None, ..Default::default() }),
                window_min_size: Some(size(px(480.), px(320.))),
                ..Default::default()
            },
            |window, cx| cx.new(|cx| root::Root::new(window, cx)),
        );
        cx.spawn(async move |cx| {
            if let Err(e) = opened.await {
                eprintln!("{} could not open its window: {e}", app_name::APP_NAME);
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
        // A save of settings or threads still waiting is written before the app ends.
        cx.on_app_quit(|_| {
            settings::writer::flush();
            threads::store::flush();
            async {}
        })
        .detach();
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.activate(true);
    });
}

/// The app runs on Windows and macOS; elsewhere this crate only builds (cargo check).
#[cfg(not(any(windows, target_os = "macos")))]
fn main() {
    eprintln!("termote-gpui runs on Windows and macOS: build it with desktop-gpui/build-windows.sh or build-macos.sh");
    std::process::exit(2);
}

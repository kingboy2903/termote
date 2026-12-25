//! The window's root: which Termote to reach, the link to it, signing in,
//! and once signed in the workspace.

use crate::settings::{Settings, cookie_path};
use crate::text_input::{TextInput, TextInputEvent};
use crate::theme::Theme;
use crate::ui::{Kind, button, field};
use crate::workspace::{Workspace, WorkspaceEvent};
use gpui::{Context, Entity, Focusable, SharedString, Subscription, Task, Window, div, prelude::*, px};
use termote_client::link::LinkError;
use termote_client::{Client, Link, SigninResult, Target};

enum Screen {
    Connecting,
    /// The link could not start: why, and whether Termote is missing there.
    Failed(String),
    SignIn,
    Main(Entity<Workspace>),
}

pub struct Root {
    settings: Settings,
    targets: Vec<Target>,
    target: Target,
    screen: Screen,
    client: Option<Client>,
    code: Entity<TextInput>,
    username: Entity<TextInput>,
    password: Entity<TextInput>,
    /// The manual sign-in form is shown (else the automatic pairing).
    manual: bool,
    /// No target was ever chosen: when this computer has no Termote, the
    /// first WSL distro is tried.
    auto_target: bool,
    /// The local link failed as not installed, waiting for the WSL list.
    local_missing: bool,
    busy: bool,
    message: Option<String>,
    _subs: Vec<Subscription>,
    _task: Option<Task<()>>,
}

impl Root {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Root {
        let settings = Settings::load();
        let auto_target = settings.target().is_none();
        let target = settings.target().unwrap_or(Target::Local);
        let code = cx.new(|cx| TextInput::new(cx, "XXXXX-XXXXX", false));
        let username = cx.new(|cx| TextInput::new(cx, "admin", false));
        let password = cx.new(|cx| TextInput::new(cx, "Password", true));
        let subs = vec![
            cx.subscribe_in(&code, window, |this, _, ev: &TextInputEvent, _, cx| {
                if matches!(ev, TextInputEvent::Submit) {
                    this.submit_code(cx);
                }
            }),
            cx.subscribe_in(&password, window, |this, _, ev: &TextInputEvent, _, cx| {
                if matches!(ev, TextInputEvent::Submit) {
                    this.submit_password(cx);
                }
            }),
        ];
        let mut root = Root {
            settings,
            targets: vec![Target::Local],
            target,
            screen: Screen::Connecting,
            client: None,
            code,
            username,
            password,
            manual: false,
            auto_target,
            local_missing: false,
            busy: false,
            message: None,
            _subs: subs,
            _task: None,
        };
        root.load_targets(cx);
        root.connect(cx);
        root
    }

    fn load_targets(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let targets = termote_client::target::list_targets().await;
            let _ = this.update(cx, |this, cx| {
                // A saved WSL target that is not listed yet stays offered.
                let mut targets = targets;
                if !targets.contains(&this.target) {
                    targets.push(this.target.clone());
                }
                // First run on Windows with WSL distros and nothing chosen:
                // a server inside WSL is the common case; the user picks.
                this.targets = targets;
                this.try_wsl(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// After the local link found no Termote, on a first run: the first WSL
    /// distro, once the list is known.
    fn try_wsl(&mut self, cx: &mut Context<Self>) {
        if !(self.auto_target && self.local_missing) {
            return;
        }
        if let Some(wsl) = self.targets.iter().find(|t| matches!(t, Target::Wsl(_))).cloned() {
            self.auto_target = false;
            self.local_missing = false;
            self.target = wsl;
            self.connect(cx);
        }
    }

    pub fn switch_target(&mut self, target: Target, cx: &mut Context<Self>) {
        self.auto_target = false;
        if let Some(c) = self.client.take() {
            c.link().close();
        }
        self.target = target;
        self.settings.target = self.target.id();
        self.settings.save();
        self.connect(cx);
    }

    fn connect(&mut self, cx: &mut Context<Self>) {
        if let Some(c) = self.client.take() {
            c.link().close();
        }
        self.screen = Screen::Connecting;
        self.message = None;
        self.busy = false;
        cx.notify();
        let target = self.target.clone();
        self._task = Some(cx.spawn(async move |this, cx| {
            let started = Link::start(&target).await;
            let (link, driver) = match started {
                Ok(l) => l,
                Err(e) => {
                    let msg = match &e {
                        LinkError::Missing(_) => format!(
                            "{e}\n\nInstall Termote {}, then start it with: termote start --web=false",
                            if target.shell() { "inside this WSL distro" } else { "on this computer" }
                        ),
                        LinkError::Old(_) => format!("{e}\n\nUpdate it with: termote update"),
                        LinkError::Failed(_) => format!("{e}\n\nStart the server with: termote start --web=false"),
                    };
                    let missing = matches!(e, LinkError::Missing(_)) && target == Target::Local;
                    let _ = this.update(cx, |this, cx| {
                        this.screen = Screen::Failed(msg);
                        this.local_missing = missing;
                        this.try_wsl(cx);
                        cx.notify();
                    });
                    return;
                }
            };
            cx.background_executor().spawn(driver).detach();
            let client = Client::new(target.clone(), link, cookie_path(&target));
            let health = client.health().await;
            let had_cookies = client.has_cookies().await;
            let _ = this.update(cx, |this, cx| {
                this.client = Some(client);
                if this.auto_target {
                    this.auto_target = false;
                    this.settings.target = this.target.id();
                    this.settings.save();
                }
                match health {
                    Ok(_) => this.open_main(cx),
                    Err(e) if e.unauthorized() => {
                        this.screen = Screen::SignIn;
                        // First run against this target: pair on our own.
                        // After a sign-out, wait for a press.
                        if !had_cookies {
                            this.auto_pair(cx);
                        }
                        cx.notify();
                    }
                    Err(e) => {
                        this.screen = Screen::Failed(e.to_string());
                        cx.notify();
                    }
                }
            });
        }));
    }

    fn open_main(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else { return };
        let settings = self.settings.clone();
        let targets = self.targets.clone();
        let ws = cx.new(|cx| Workspace::new(client, settings, targets, cx));
        let sub = cx.subscribe(&ws, |this, _, ev: &WorkspaceEvent, cx| match ev {
            WorkspaceEvent::SignedOut => {
                this.screen = Screen::SignIn;
                this.manual = false;
                this.message = Some("Signed out.".into());
                cx.notify();
            }
            WorkspaceEvent::Unauthorized => {
                this.screen = Screen::SignIn;
                this.message = Some("This device was signed out. Sign in again.".into());
                cx.notify();
            }
            WorkspaceEvent::LinkLost => this.connect(cx),
            WorkspaceEvent::SwitchTarget(t) => this.switch_target(t.clone(), cx),
            WorkspaceEvent::SettingsChanged(s) => {
                // A shortcut changed in Settings: the keymap is built again.
                if this.settings.shortcuts != s.shortcuts {
                    crate::shortcuts::bind_all(cx, &s.shortcuts);
                }
                this.settings = s.clone();
                // Written off the UI thread: a slow disk never stalls a frame.
                s.save_later();
            }
        });
        self._subs.push(sub);
        self.screen = Screen::Main(ws);
        cx.notify();
    }

    fn after_signin(&mut self, r: SigninResult, cx: &mut Context<Self>) {
        self.busy = false;
        match r {
            SigninResult::Ok => {
                self.message = None;
                self.password.update(cx, |p, cx| p.set_text("", cx));
                self.code.update(cx, |p, cx| p.set_text("", cx));
                self.open_main(cx);
            }
            SigninResult::Wrong => self.message = Some("Wrong or expired code, or wrong password.".into()),
            SigninResult::Busy => self.message = Some("Too many tries: wait a minute.".into()),
            SigninResult::Conflict => self.message = Some("Too many devices are paired: revoke one with `termote devices`.".into()),
            SigninResult::Unavailable => self.message = Some("This server cannot pair devices: sign in with the password.".into()),
            SigninResult::Failed(m) => {
                self.message = Some(m);
                self.manual = true;
            }
        }
        cx.notify();
    }

    fn auto_pair(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else { return };
        self.busy = true;
        self.message = Some("Pairing…".into());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let r = client.auto_pair().await;
            let _ = this.update(cx, |this, cx| this.after_signin(r, cx));
        })
        .detach();
    }

    fn submit_code(&mut self, cx: &mut Context<Self>) {
        let code = self.code.read(cx).text();
        let Some(client) = self.client.clone() else { return };
        if code.trim().is_empty() || self.busy {
            return;
        }
        self.busy = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let r = client.pair(code.trim()).await;
            let _ = this.update(cx, |this, cx| this.after_signin(r, cx));
        })
        .detach();
    }

    fn submit_password(&mut self, cx: &mut Context<Self>) {
        let user = self.username.read(cx).text();
        let pass = self.password.read(cx).text();
        let Some(client) = self.client.clone() else { return };
        if pass.is_empty() || self.busy {
            return;
        }
        self.busy = true;
        cx.notify();
        let user = if user.trim().is_empty() { "admin".to_string() } else { user.trim().to_string() };
        cx.spawn(async move |this, cx| {
            let r = client.login(&user, &pass).await;
            let _ = this.update(cx, |this, cx| this.after_signin(r, cx));
        })
        .detach();
    }

    fn target_picker(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.global::<Theme>().clone();
        div().flex().flex_wrap().gap_2().justify_center().children(self.targets.iter().enumerate().map(|(i, target)| {
            let selected = *target == self.target;
            let target = target.clone();
            button(("target", i), target.label(), if selected { Kind::Primary } else { Kind::Plain }, cx)
                .on_click(cx.listener(move |this, _, _, cx| this.switch_target(target.clone(), cx)))
                .when(selected, |d| d.border_color(t.accent))
        }))
    }

    fn card(&self, cx: &mut Context<Self>, body: impl IntoElement) -> impl IntoElement {
        let t = cx.global::<Theme>().clone();
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(t.bg)
            .text_color(t.text)
            .child(
                div()
                    .w(crate::ui::u(420.))
                    .flex()
                    .flex_col()
                    .gap_4()
                    .p_6()
                    .rounded_lg()
                    .border_1()
                    .border_color(t.border)
                    .bg(t.sidebar_bg)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap_1()
                            .child(div().text_xl().font_weight(gpui::FontWeight::SEMIBOLD).child(crate::app_name::APP_NAME))
                            .child(div().text_xs().text_color(t.muted).child("Desktop (GPUI)")),
                    )
                    .child(self.target_picker(cx))
                    .child(body),
            )
    }
}

impl Render for Root {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The zoom: every length drawn in rems (ui::u) follows it.
        window.set_rem_size(px(16.0 * self.settings.ui_scale as f32 / 100.0));
        let font = SharedString::from(self.settings.ui_font.clone());
        div().size_full().font_family(font).child(self.screen_view(window, cx))
    }
}

impl Root {
    fn screen_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = cx.global::<Theme>().clone();
        match &self.screen {
            Screen::Main(ws) => div().size_full().child(ws.clone()).into_any_element(),
            Screen::Connecting => {
                let label: SharedString = format!("Connecting to {}…", self.target.label()).into();
                self.card(cx, div().flex().justify_center().text_sm().text_color(t.muted).child(label)).into_any_element()
            }
            Screen::Failed(msg) => {
                let msg = msg.clone();
                let body = div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .text_sm()
                            .p_3()
                            .rounded_md()
                            .bg(t.panel_bg)
                            .border_1()
                            .border_color(t.danger)
                            .children(msg.lines().map(|l| div().min_h(px(16.)).child(l.to_string()))),
                    )
                    .child(button("retry", "Try again", Kind::Primary, cx).on_click(cx.listener(|this, _, _, cx| this.connect(cx))));
                self.card(cx, body).into_any_element()
            }
            Screen::SignIn => {
                let message = self.message.clone();
                let busy = self.busy;
                let body = if !self.manual {
                    div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(
                            div()
                                .text_sm()
                                .text_color(t.muted)
                                .child("This app pairs itself as a full device of this Termote, with the same user."),
                        )
                        .child(
                            button("pair", if busy { "Pairing…" } else { "Pair automatically" }, Kind::Primary, cx)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if !this.busy {
                                        this.auto_pair(cx)
                                    }
                                })),
                        )
                        .child(
                            div()
                                .id("manual")
                                .text_xs()
                                .text_color(t.accent)
                                .cursor_pointer()
                                .child("Sign in another way")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.manual = true;
                                    window.focus(&this.code.focus_handle(cx), cx);
                                    cx.notify();
                                })),
                        )
                } else {
                    div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(field("Pairing code (termote pair --role full --expires never)", self.code.clone(), cx))
                        .child(button("pair-code", "Pair", Kind::Primary, cx).on_click(cx.listener(|this, _, _, cx| this.submit_code(cx))))
                        .child(div().h(px(1.)).bg(t.border))
                        .child(field("Username", self.username.clone(), cx))
                        .child(field("Password (Termote keeps no copy; set one: termote restart --password-stdin)", self.password.clone(), cx))
                        .child(
                            button("login", "Sign in", Kind::Plain, cx)
                                .on_click(cx.listener(|this, _, _, cx| this.submit_password(cx))),
                        )
                        .child(
                            div()
                                .id("auto")
                                .text_xs()
                                .text_color(t.accent)
                                .cursor_pointer()
                                .child("Pair automatically")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.manual = false;
                                    cx.notify();
                                })),
                        )
                };
                let body = body.children(message.map(|m| div().text_sm().text_color(t.warn).child(m)));
                let _ = window;
                self.card(cx, body).into_any_element()
            }
        }
    }
}

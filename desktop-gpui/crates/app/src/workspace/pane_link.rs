//! Copy link (upstream #1513): the link another device opens to the pane on
//! screen, or to a tab, on the server's web address (termote_client::
//! web_link). The address is read from the target's own `termote status`
//! at each copy, so a web port turned on or off since is seen; while it is
//! off (start --web=false) or the server is down, nothing is copied and the
//! note says why. The link never carries the password or a sign-in token.

use super::{View, Workspace};
use gpui::{ClipboardItem, Context, SharedString};
use std::time::Duration;
use termote_client::web_link::{WebAddress, pane_link};

/// How long "Link copied" stays.
const NOTICE_FOR: Duration = Duration::from_millis(2500);

/// What a link names: the session, the tab, the pane where the backend
/// picks panes per device (caps.clientSideSelect, as the PWA's currentLink),
/// and the view when it is not the terminal.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct LinkTarget {
    pub group: String,
    pub tab: String,
    pub pane: Option<String>,
    pub view: Option<&'static str>,
}

impl Workspace {
    /// The link target of `tab` in session `group`: its active pane, in the
    /// view that pane shows.
    pub(super) fn link_target(&self, group: &str, tab: &termote_client::types::Tab) -> LinkTarget {
        let per_device = self.snapshot.as_ref().is_some_and(|s| s.caps.client_side_select);
        let pane = tab.active_pane().map(|p| p.id.clone());
        let view = match pane.as_deref().map(|p| self.view_of(p)) {
            Some(View::Chat) => Some("chat"),
            _ => None,
        };
        LinkTarget { group: group.to_string(), tab: tab.id.clone(), pane: pane.filter(|_| per_device), view }
    }

    /// The pane on screen's link target.
    pub(super) fn current_link_target(&self) -> Option<LinkTarget> {
        let g = self.current()?;
        let tab = self.current_tab()?;
        Some(self.link_target(&g.id, tab))
    }

    pub(super) fn on_copy_pane_link(&mut self, _: &crate::actions::CopyPaneLink, _: &mut gpui::Window, cx: &mut Context<Self>) {
        match self.current_link_target() {
            Some(l) => self.copy_link(l, cx),
            None => self.show_notice("No pane to link to.", cx),
        }
    }

    /// Reads the web address, then copies the link on it, or says why not.
    pub(super) fn copy_link(&mut self, target: LinkTarget, cx: &mut Context<Self>) {
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let addr = client.web_address().await;
            let _ = this.update(cx, |this, cx| match addr {
                Ok(WebAddress::Origin(origin)) => {
                    let link = pane_link(&origin, &target.group, &target.tab, target.pane.as_deref(), target.view);
                    cx.write_to_clipboard(ClipboardItem::new_string(link));
                    this.show_notice("Link copied", cx);
                }
                Ok(WebAddress::WebOff) => {
                    this.error = Some(
                        "No link to copy: web access is off, so no other device can open one. Turn it on with \
                         termote restart --web, then copy again."
                            .into(),
                    );
                    cx.notify();
                }
                Ok(WebAddress::NotRunning) => {
                    this.error = Some("No link to copy: the Termote server is not running.".into());
                    cx.notify();
                }
                Err(e) => {
                    log::warn!("copy link: termote status: {e}");
                    this.error = Some("No link to copy: the server's address could not be read.".into());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Shows `text` for a moment.
    pub(super) fn show_notice(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.notice = Some(text.into());
        self.notice_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(NOTICE_FOR).await;
            let _ = this.update(cx, |this, cx| {
                this.notice = None;
                this.notice_task = None;
                cx.notify();
            });
        }));
        cx.notify();
    }
}

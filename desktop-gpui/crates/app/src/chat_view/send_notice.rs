//! Why a message to the agent did not go (chat-composer.tsx noticeFor),
//! shown over the composer until the next send or a click; a transcript read
//! does not clear it, as it clears the connection line. When the terminal's
//! input box already holds text (input_has_draft) it shows that text, with
//! "Send it", "Clear it and send" and "Open terminal".

use super::*;

/// How long the Chat waits for the server to answer a message before it
/// stops showing it as being sent: the server may take about 20 ms a
/// character to see a long paste show in Codex's box, and a few seconds more
/// to read the screen around it. Past this the message may or may not have
/// gone; the transcript shows it if it did.
pub(super) fn send_deadline(text: &str) -> Duration {
    Duration::from_secs(60) + Duration::from_millis(25) * text.chars().count().min(20_000) as u32
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct SendNotice {
    pub text: String,
    /// Drawn as a warning rather than an error.
    pub warn: bool,
    /// Offers "Open terminal": what blocks the message shows there.
    pub terminal: bool,
    /// The text the terminal's input box holds, as the server read it.
    pub draft: Option<String>,
    /// Offers "Clear it and send": the message goes again with replaceDraft.
    pub replace: bool,
}

impl SendNotice {
    pub(super) fn new(text: impl Into<String>) -> SendNotice {
        SendNotice { text: text.into(), warn: true, terminal: false, draft: None, replace: false }
    }
    fn terminal(mut self) -> SendNotice {
        self.terminal = true;
        self
    }
    fn danger(mut self) -> SendNotice {
        self.warn = false;
        self
    }
}

/// The notice for a refused message: its code, the server's message, the
/// draft the refusal carried, the agent's name, and whether it was a
/// starting Codex's first message.
pub(super) fn notice_for(code: Option<&str>, message: &str, draft: Option<&str>, agent: &str, starting: bool) -> SendNotice {
    match code {
        Some("session_changed") if starting => SendNotice::new("The conversation started meanwhile: send again."),
        Some("session_changed") => SendNotice::new("The conversation changed meanwhile: check it, then send again."),
        Some("input_has_draft") => {
            let text = match draft {
                Some(d) => format!("Not sent: the input box in the terminal already holds “{d}”. Send or clear it there."),
                None => "Not sent: the input box in the terminal already holds text. Send or clear it there.".into(),
            };
            SendNotice { draft: draft.map(str::to_string), replace: true, ..SendNotice::new(text).terminal() }
        }
        Some("input_not_ready") => {
            SendNotice::new(format!("Not sent: {agent} can't take a message now. Its screen may show something the Chat can't read: check the terminal.")).terminal()
        }
        Some("input_busy") => SendNotice::new("Not sent: an earlier message to this pane is still going; try again in a moment."),
        Some("paste_not_confirmed") => SendNotice::new(format!(
            "Not sent: the text did not show in {agent}'s input box in time. It may still be there: check the terminal."
        ))
        .terminal(),
        Some("delivered_not_submitted") => {
            SendNotice::new(format!("The text is in {agent}'s input box but was not submitted: press Enter in the terminal.")).terminal()
        }
        Some("partial_paste") => SendNotice::new("Not sent: the input box holds part of this message. Clear it in the terminal.").terminal().danger(),
        Some("target_changed") => SendNotice::new("The pane runs another program now.").danger(),
        Some("view_only") => SendNotice::new("This device may only view.").danger(),
        Some("text_too_long") => SendNotice::new("The message is too long (16 KB at most).").danger(),
        _ => SendNotice::new(format!("Not sent: {message}")).danger(),
    }
}

/// The notice for a command sent beside the draft (the model chip's
/// "/model"): kept until the next send or a click, with "Open terminal"
/// where that helps, but no "Send it" or "Clear it and send", which act on
/// the composer's message, not on the command.
pub(super) fn command_notice(n: SendNotice) -> SendNotice {
    SendNotice { draft: None, replace: false, ..n }
}

impl ChatView {
    /// The notice over the composer, with its actions.
    pub(super) fn send_notice_view(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let n = self.notice.as_ref()?;
        let idle = self.status != "working";
        let color = if n.warn { t.warn } else { t.danger };
        let send_it = n.draft.clone().filter(|_| idle && !self.cursor.is_empty());
        Some(
            div()
                .id("chat-send-notice")
                .mx(u(16.))
                .flex()
                .flex_col()
                .gap(u(6.))
                .text_size(u(12.))
                .text_color(color)
                .child(
                    div()
                        .id("chat-send-notice-text")
                        .max_h(u(96.))
                        .overflow_y_scroll()
                        .cursor_pointer()
                        .child(n.text.clone())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.notice = None;
                            cx.notify();
                        })),
                )
                .when(send_it.is_some() || (n.replace && idle) || n.terminal, |d| {
                    d.child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(u(6.))
                            .children(send_it.map(|draft| {
                                button("chat-notice-send-draft", "Send it", Kind::Plain, cx)
                                    .on_click(cx.listener(move |this, _, _, cx| this.submit_terminal_draft(draft.clone(), cx)))
                            }))
                            .when(n.replace && idle, |d| {
                                d.child(
                                    button("chat-notice-replace", "Clear it and send", Kind::Plain, cx)
                                        .on_click(cx.listener(|this, _, _, cx| this.send_replacing_draft(cx))),
                                )
                            })
                            .when(n.terminal, |d| {
                                d.child(
                                    button("chat-notice-terminal", "Open terminal", Kind::Ghost, cx)
                                        .on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::ShowTerminal))),
                                )
                            }),
                    )
                })
                .into_any_element(),
        )
    }

    /// "Clear it and send": the composer's message again, the terminal's
    /// draft cleared first.
    fn send_replacing_draft(&mut self, cx: &mut Context<Self>) {
        self.notice = None;
        self.send_with(true, cx);
    }

    /// "Send it": the draft the terminal's box holds is submitted as it is,
    /// as Enter there; the composer's own message stays for later.
    fn submit_terminal_draft(&mut self, draft: String, cx: &mut Context<Self>) {
        if self.sending || self.cursor.is_empty() {
            return;
        }
        self.sending = true;
        self.notice = None;
        let (client, pane, cursor, generation) = (self.client.clone(), self.pane.clone(), self.cursor.clone(), self.generation);
        let agent = self.label().to_string();
        cx.spawn(async move |this, cx| {
            let r = client.agent_submit_draft(&pane, &cursor, &draft).await;
            let _ = this.update(cx, |this, cx| {
                this.sending = false;
                if this.generation != generation {
                    return;
                }
                this.notice = Some(match r {
                    Ok(()) => {
                        // Read the transcript at once: the draft shows there.
                        this.fresh_until = Instant::now() + FRESH;
                        SendNotice::new("Sent what the terminal held. Your message is still here; send it when you want.")
                    }
                    Err(e) if e.code.as_deref() == Some("draft_changed") => {
                        SendNotice::new("The terminal's input box no longer holds that text: check the terminal.").terminal()
                    }
                    Err(e) => {
                        if e.unauthorized() {
                            cx.emit(ChatEvent::Unauthorized);
                        }
                        notice_for(e.code.as_deref(), &e.message, None, &agent, false)
                    }
                });
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_draft_refusal_shows_the_draft_and_its_actions() {
        let n = notice_for(Some("input_has_draft"), "the input box already holds a draft", Some("すみません、CSVの…"), "Codex", false);
        assert!(n.text.contains("“すみません、CSVの…”"), "{}", n.text);
        assert_eq!(n.draft.as_deref(), Some("すみません、CSVの…"));
        assert!(n.replace && n.terminal && n.warn);
        // Without the draft read: the same actions, no "Send it".
        let n = notice_for(Some("input_has_draft"), "", None, "Codex", false);
        assert!(n.replace && n.terminal && n.draft.is_none());
    }

    #[test]
    fn refusals_that_leave_text_in_the_box_point_at_the_terminal() {
        for code in ["input_not_ready", "paste_not_confirmed", "delivered_not_submitted", "partial_paste"] {
            let n = notice_for(Some(code), "", None, "Codex", false);
            assert!(n.terminal, "{code}");
            assert!(!n.replace, "{code}");
            assert!(n.text.contains("terminal"), "{code}: {}", n.text);
        }
        assert!(notice_for(Some("paste_not_confirmed"), "", None, "Codex", false).text.contains("Codex's input box"));
    }

    #[test]
    fn other_refusals() {
        assert_eq!(notice_for(Some("session_changed"), "", None, "Codex", true).text, "The conversation started meanwhile: send again.");
        assert_eq!(
            notice_for(Some("session_changed"), "", None, "Codex", false).text,
            "The conversation changed meanwhile: check it, then send again."
        );
        let n = notice_for(Some("view_only"), "", None, "Codex", false);
        assert!(!n.warn && !n.terminal);
        let n = notice_for(None, "Termote is unreachable", None, "Codex", false);
        assert_eq!(n.text, "Not sent: Termote is unreachable");
        assert!(!n.warn);
    }

    #[test]
    fn a_refused_model_command_keeps_only_the_terminal_action() {
        // Codex refusing "/model" (it worked, or its box held a draft): the
        // notice stays, without the actions for the composer's message.
        let n = command_notice(notice_for(Some("input_has_draft"), "", Some("fix it"), "Codex", false));
        assert!(n.text.contains("“fix it”"), "{}", n.text);
        assert!(n.terminal && !n.replace && n.draft.is_none());
        let n = command_notice(notice_for(Some("input_not_ready"), "the agent is working; send a command once it is done", None, "Codex", false));
        assert_eq!(n.text, "Not sent: Codex can't take a message now. Its screen may show something the Chat can't read: check the terminal.");
        assert!(n.terminal);
    }

    #[test]
    fn the_wait_grows_with_the_message() {
        assert_eq!(send_deadline(""), Duration::from_secs(60));
        // 400 Japanese characters: 10 s more, counted in characters, not bytes.
        assert_eq!(send_deadline(&"あ".repeat(400)), Duration::from_secs(70));
        // Bounded however long the text.
        assert_eq!(send_deadline(&"a".repeat(1_000_000)), Duration::from_secs(560));
    }
}

//! An agent updating itself from its own "Update available" menu (Codex's
//! "Update now" runs its installer in the pane and exits): the workspace
//! follows the update and starts the agent again (workspace/agent_update.rs);
//! meanwhile the Chat stays and says so, in the composer's place, instead
//! of handing the pane to its terminal.

use super::*;

/// Where the pane's agent update is, as the Chat shows it.
#[derive(Clone, Debug, PartialEq)]
pub enum UpdateNote {
    /// The installer runs: for `secs` seconds so far, its last line on
    /// screen (one line, already cleaned) when there is one.
    Updating { secs: u64, line: Option<String> },
    /// The update is over: the agent is started again.
    Starting,
}

#[derive(Default)]
pub(super) struct Update {
    /// The session the transcript reads (its id), for a resume after the
    /// update.
    pub(super) session: String,
    note: Option<UpdateNote>,
    /// The agent away updating (codex), while note is Some.
    agent: String,
    /// The agent was just updated and started again: its empty Chat says
    /// so until a conversation shows.
    pub(super) updated: bool,
    /// Focus the composer at the next frame (set without a window).
    focus: bool,
}

/// The line over an empty Chat whose agent runs with no conversation yet;
/// `updated`: it was just updated and started again.
pub(crate) fn no_conversation_note(label: &str, updated: bool) -> String {
    if updated {
        format!("{label} updated and started again: send your first message.")
    } else {
        format!("{label} has no conversation yet.")
    }
}

/// The time an update has run, as the card shows it.
pub(crate) fn elapsed_label(secs: u64) -> String {
    if secs < 60 { format!("{secs} s") } else { format!("{} min {} s", secs / 60, secs % 60) }
}

impl ChatView {
    /// The agent's kind as the header names it (header_agent): the
    /// transcript's or, without a session, the snapshot's (codex, claude,
    /// ...). A transcript read before the agent exited does not count.
    pub fn agent_kind(&self) -> String {
        self.header_agent().0.to_ascii_lowercase()
    }

    /// The session the agent runs now, when the transcript reads one.
    pub fn live_session(&self) -> Option<String> {
        (!self.no_session && !self.update.session.is_empty()).then(|| self.update.session.clone())
    }

    /// The pane's agent update: the agent updating (codex) and where it is.
    pub fn set_update_note(&mut self, note: Option<(String, UpdateNote)>, cx: &mut Context<Self>) {
        let (agent, note) = match note {
            Some((agent, note)) => (agent, Some(note)),
            None => (String::new(), None),
        };
        if self.update.note != note || self.update.agent != agent {
            self.update.note = note;
            self.update.agent = agent;
            cx.notify();
        }
    }

    /// The agent away updating, while an update runs.
    pub(super) fn update_agent(&self) -> Option<&str> {
        self.update.note.as_ref().map(|_| self.update.agent.as_str())
    }

    /// The update is over and the agent runs again: the empty Chat says
    /// so and the composer takes the keys.
    pub fn note_updated(&mut self, cx: &mut Context<Self>) {
        self.update.updated = true;
        self.update.focus = true;
        cx.notify();
    }

    /// Takes the composer focus asked for by note_updated; once.
    pub(super) fn take_update_focus(&mut self) -> bool {
        std::mem::take(&mut self.update.focus)
    }

    /// The pane's agent is being updated (or started again after it).
    pub(super) fn updating(&self) -> bool {
        self.update.note.is_some()
    }

    /// The line over the empty list while the agent is away updating.
    pub(super) fn update_empty_note(&self) -> Option<SharedString> {
        let label = self.label();
        self.update.note.as_ref().map(|n| match n {
            UpdateNote::Updating { .. } => format!("{label} is updating.").into(),
            UpdateNote::Starting => format!("Starting {label}…").into(),
        })
    }

    /// The card in the composer's place while the agent updates.
    pub(super) fn update_card(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let note = self.update.note.as_ref()?;
        let label = self.label();
        let (text, line) = match note {
            UpdateNote::Updating { secs, line } => {
                (format!("Updating {label}… {}: it starts again when the update is done.", elapsed_label(*secs)), line.clone())
            }
            UpdateNote::Starting => (format!("{label} is updated: starting it again…"), None),
        };
        let spin = crate::ui::spin(icon("loader-circle", 16., t.accent));
        Some(
            div()
                .mx(u(16.))
                .mt(u(8.))
                .mb(u(12.))
                .px(u(12.))
                .py(u(10.))
                .flex()
                .items_center()
                .gap(u(10.))
                .rounded(u(10.))
                .border_1()
                .border_color(t.accent.opacity(0.5))
                .bg(t.raised)
                .text_size(u(13.))
                .child(spin)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(u(2.))
                        .child(text)
                        .children(line.map(|l| div().text_size(u(12.)).text_color(t.muted).truncate().child(l))),
                )
                .child(
                    button("update-open", "Open terminal", Kind::Plain, cx)
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::ShowTerminal))),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elapsed() {
        assert_eq!(elapsed_label(0), "0 s");
        assert_eq!(elapsed_label(35), "35 s");
        assert_eq!(elapsed_label(65), "1 min 5 s");
    }

    #[test]
    fn empty_note() {
        assert_eq!(no_conversation_note("Codex", true), "Codex updated and started again: send your first message.");
        assert_eq!(no_conversation_note("Codex", false), "Codex has no conversation yet.");
    }
}

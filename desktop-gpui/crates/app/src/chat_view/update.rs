//! An agent updating itself from its own "Update available" menu (Codex's
//! "Update now" runs its installer in the pane and exits): the workspace
//! follows the update and starts the agent again (workspace/agent_update.rs);
//! meanwhile the Chat stays and says so, in the composer's place, instead
//! of handing the pane to its terminal.

use super::*;

/// Where the pane's agent update is, as the Chat shows it.
#[derive(Clone, Debug, PartialEq)]
pub enum UpdateNote {
    /// The installer runs.
    Updating,
    /// The update is over: the agent is started again.
    Starting,
}

#[derive(Default)]
pub(super) struct Update {
    /// The session the transcript reads (its id), for a resume after the
    /// update.
    pub(super) session: String,
    note: Option<UpdateNote>,
}

impl ChatView {
    /// The agent's kind as the transcript or, without a session, the
    /// snapshot names it (codex, claude, ...).
    pub fn agent_kind(&self) -> String {
        if self.agent.is_empty() { self.pane_agent.0.clone() } else { self.agent.to_ascii_lowercase() }
    }

    /// The session the agent runs now, when the transcript reads one.
    pub fn live_session(&self) -> Option<String> {
        (!self.no_session && !self.update.session.is_empty()).then(|| self.update.session.clone())
    }

    pub fn set_update_note(&mut self, note: Option<UpdateNote>, cx: &mut Context<Self>) {
        if self.update.note != note {
            self.update.note = note;
            cx.notify();
        }
    }

    /// The pane's agent is being updated (or started again after it).
    pub(super) fn updating(&self) -> bool {
        self.update.note.is_some()
    }

    /// The line over the empty list while the agent is away updating.
    pub(super) fn update_empty_note(&self) -> Option<SharedString> {
        let label = self.label();
        self.update.note.as_ref().map(|n| match n {
            UpdateNote::Updating => format!("{label} is updating.").into(),
            UpdateNote::Starting => format!("Starting {label}…").into(),
        })
    }

    /// The card in the composer's place while the agent updates.
    pub(super) fn update_card(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let note = self.update.note.as_ref()?;
        let label = self.label();
        let text = match note {
            UpdateNote::Updating => format!("Updating {label}… it starts again when the update is done."),
            UpdateNote::Starting => format!("{label} is updated: starting it again…"),
        };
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
                .child(icon("loader-circle", 16., t.accent))
                .child(div().flex_1().child(text))
                .child(
                    button("update-open", "Open terminal", Kind::Plain, cx)
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::ShowTerminal))),
                )
                .into_any_element(),
        )
    }
}

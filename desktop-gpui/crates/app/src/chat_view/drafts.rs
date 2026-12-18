//! What was typed in a pane's Chat and not sent, kept for that pane while
//! the Chat shows another one or is closed (another tab, another session,
//! the Terminal view), and given back when it shows that pane again. One
//! Chat serves a session's panes in turn, and goes when its session or
//! view is left: its box alone would lose the text, or show it over
//! another pane's agent. Kept in memory only, for the panes the snapshot
//! still lists.

use super::ChatView;
use super::attach::{Attachments, Settled};
use super::shell_chat::{Typed, joined};
use gpui::Context;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// A pane's box as it was left.
#[derive(Default)]
pub(super) struct Draft {
    pub text: String,
    /// None: at the end (or text was selected).
    pub caret: Option<usize>,
    /// The images pasted for it (their tokens are in the text).
    pub images: Attachments,
    /// Whom the text was typed for, and an agent's message set aside while
    /// the pane runs commands (chat_view/shell_chat.rs).
    pub typed: Typed,
    pub kept: String,
}

impl Draft {
    fn is_empty(&self) -> bool {
        self.text.is_empty() && self.images.is_empty() && self.kept.is_empty()
    }
}

/// The drafts of the panes not on a Chat now, by pane. The workspace owns
/// them (one server's panes) and hands them to each Chat it makes.
#[derive(Clone, Default)]
pub struct Drafts(Rc<RefCell<HashMap<String, Draft>>>, Rc<RefCell<Vec<String>>>);

/// Upload ids kept of images sent while no Chat had their pane.
const MAX_WENT: usize = 50;

impl Drafts {
    /// Keeps a pane's draft; an empty one is nothing to keep.
    pub(super) fn put(&self, pane: &str, draft: Draft) {
        let mut m = self.0.borrow_mut();
        if draft.is_empty() {
            m.remove(pane);
        } else {
            m.insert(pane.to_string(), draft);
        }
    }

    /// Takes a pane's draft out (an empty one when there is none).
    pub(super) fn take(&self, pane: &str) -> Draft {
        self.0.borrow_mut().remove(pane).unwrap_or_default()
    }

    /// Forgets the drafts of panes that are gone.
    pub fn retain(&self, live: &HashSet<String>) {
        self.0.borrow_mut().retain(|p, _| live.contains(p));
    }

    /// An image upload ended after its Chat left the pane: its chip in the
    /// pane's draft says so. False when no draft has it (removed).
    pub(super) fn settle_image(&self, key: u64, how: &Settled) -> bool {
        self.0.borrow_mut().values_mut().any(|d| d.images.settle(key, how))
    }

    /// A message to `pane` was sent after its Chat left the pane: the chips
    /// of its images go, from its draft, or from the box of a Chat that has
    /// the pane again (went).
    pub(super) fn sent(&self, pane: &str, ids: &[String]) {
        let mut m = self.0.borrow_mut();
        if let Some(d) = m.get_mut(pane) {
            d.images.forget(ids);
            if d.is_empty() {
                m.remove(pane);
            }
        }
        let mut went = self.1.borrow_mut();
        went.extend(ids.iter().cloned());
        let over = went.len().saturating_sub(MAX_WENT);
        went.drain(..over);
    }

    /// The upload ids of images that went while no Chat had their pane.
    pub(super) fn take_went(&self) -> Vec<String> {
        std::mem::take(&mut *self.1.borrow_mut())
    }

    /// A message to `pane` did not go after its Chat left the pane: it is
    /// back in its draft, unless something was typed there since; a shell's
    /// box never gets it (as ChatView::put_back).
    pub(super) fn put_back(&self, pane: &str, text: String) {
        let mut m = self.0.borrow_mut();
        match m.get_mut(pane) {
            // Typed for the agent: a shell's box takes it out when it shows.
            None => drop(m.insert(pane.to_string(), Draft { text, typed: Typed::Agent, ..Draft::default() })),
            Some(d) if d.typed == Typed::Shell => d.kept = joined(&d.kept, &text),
            Some(d) if d.text.trim().is_empty() => {
                d.text = text;
                d.caret = None;
            }
            Some(_) => {}
        }
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.0.borrow().len()
    }
}

impl ChatView {
    /// Sets the pane's box aside in the drafts (its text, caret, images,
    /// and an agent's message kept out of a shell's box), leaving it empty:
    /// before the Chat shows another pane, or goes. A thread's box stays
    /// with its panel.
    pub fn stash_draft(&mut self, cx: &mut Context<Self>) {
        if self.thread.is_some() {
            return;
        }
        let (text, caret) = {
            let c = self.composer.read(cx);
            (c.text(), c.caret())
        };
        let draft = Draft {
            caret: caret.filter(|&at| at < text.len()),
            text,
            images: std::mem::take(&mut self.attach),
            typed: std::mem::take(&mut self.shell.typed),
            kept: std::mem::take(&mut self.shell.kept),
        };
        self.drafts.put(&self.pane, draft);
        self.shell.history.reset();
        self.composer.update(cx, |c, cx| c.set_text("", cx));
    }

    /// The pane's draft back in the box, as it was left.
    pub(super) fn restore_draft(&mut self, cx: &mut Context<Self>) {
        if self.thread.is_some() {
            return;
        }
        let d = self.drafts.take(&self.pane);
        self.composer.update(cx, |c, cx| match d.caret {
            Some(at) => c.set_text_caret(d.text, at, cx),
            None => c.set_text(d.text, cx),
        });
        self.attach = d.images;
        self.attach.forget(&self.drafts.take_went());
        self.shell.typed = d.typed;
        self.shell.kept = d.kept;
        self.confirm_shell = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(text: &str) -> Draft {
        Draft { text: text.into(), typed: Typed::Agent, ..Draft::default() }
    }

    #[test]
    fn each_pane_gets_its_own_draft_back_once() {
        let d = Drafts::default();
        d.put("%1", draft("for one"));
        d.put("%2", draft("for two"));
        assert_eq!(d.take("%2").text, "for two");
        assert_eq!(d.take("%1").text, "for one");
        // Taken: shown in its box now, not kept twice.
        assert_eq!(d.take("%1").text, "");
        assert_eq!(d.len(), 0);
    }

    #[test]
    fn an_empty_box_keeps_nothing() {
        let d = Drafts::default();
        d.put("%1", draft("typed"));
        d.put("%1", Draft::default());
        assert_eq!(d.len(), 0);
        // An agent's message set aside is something.
        d.put("%2", Draft { kept: "to the agent".into(), ..Draft::default() });
        assert_eq!(d.len(), 1);
    }

    #[test]
    fn panes_that_are_gone_take_their_drafts() {
        let d = Drafts::default();
        d.put("%1", draft("a"));
        d.put("%2", draft("b"));
        d.retain(&HashSet::from(["%2".to_string()]));
        assert_eq!(d.len(), 1);
        assert_eq!(d.take("%2").text, "b");
    }

    #[test]
    fn its_images_stay_with_the_draft() {
        let d = Drafts::default();
        d.put("%1", Draft { text: "see [Image #1]".into(), images: crate::chat_view::attach::tests::uploading(5), typed: Typed::Agent, ..Draft::default() });
        // The upload ends after the Chat left the pane.
        assert!(!d.settle_image(6, &Settled::Ready("u6".into())));
        assert!(d.settle_image(5, &Settled::Ready("u5".into())));
        let back = d.take("%1");
        assert_eq!(back.images.ready(), [(1, "u5".to_string())]);
        // Sent meanwhile: the chips go, the empty draft with them.
        d.put("%1", Draft { images: back.images, ..Draft::default() });
        d.sent("%1", &["u5".into()]);
        assert_eq!(d.len(), 0);
        // A Chat that has the pane again drops them from its box.
        assert_eq!(d.take_went(), ["u5"]);
        assert!(d.take_went().is_empty());
    }

    #[test]
    fn a_message_that_failed_meanwhile_comes_back_to_its_pane() {
        let d = Drafts::default();
        d.put_back("%1", "did not go".into());
        let back = d.take("%1");
        assert_eq!((back.text.as_str(), back.typed), ("did not go", Typed::Agent));
        // Not over what was typed since.
        d.put("%1", draft("typed since"));
        d.put_back("%1", "did not go".into());
        assert_eq!(d.take("%1").text, "typed since");
        // A shell's box never gets it: it is set aside for the next agent.
        d.put("%1", Draft { text: "ls".into(), typed: Typed::Shell, ..Draft::default() });
        d.put_back("%1", "did not go".into());
        let back = d.take("%1");
        assert_eq!((back.text.as_str(), back.kept.as_str()), ("ls", "did not go"));
    }
}

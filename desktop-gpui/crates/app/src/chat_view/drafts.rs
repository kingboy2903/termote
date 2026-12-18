//! What was typed in a pane's Chat and not sent, kept for that pane while
//! the Chat shows another one or is closed (another tab, another session,
//! the Terminal view), and given back when it shows that pane again. One
//! Chat serves a session's panes in turn, and goes when its session or
//! view is left: its box alone would lose the text, or show it over
//! another pane's agent. Kept in memory only, for the panes the snapshot
//! still lists.

use super::ChatView;
use super::attach::{Attachments, Settled};
use super::send_notice::SendNotice;
use super::shell_chat::{Typed, joined};
use gpui::{AsyncApp, Context, WeakEntity};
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
    /// Why a message sent from it came back meanwhile, shown with it.
    pub notice: Option<SendNotice>,
}

impl Draft {
    fn is_empty(&self) -> bool {
        self.text.is_empty() && self.images.is_empty() && self.kept.is_empty()
    }

    /// What was kept for the pane before, under what its box holds now:
    /// neither is lost.
    fn merge(mut self, old: Draft) -> Draft {
        if self.text.trim().is_empty() {
            self.text = old.text;
            self.caret = old.caret;
        } else if !old.text.trim().is_empty() && old.text != self.text {
            self.text = joined(&self.text, &old.text);
        }
        self.images.append(old.images);
        self.kept = joined(&self.kept, &old.kept);
        self.notice = self.notice.or(old.notice);
        self
    }
}

/// The drafts of the panes not on a Chat now, by pane, and the Chat that
/// shows each other pane. The workspace owns them (one server's panes) and
/// hands them to each Chat it makes. Work that ends after its Chat left the
/// pane (a send, an upload) goes to the Chat that shows the pane now, else
/// to its draft: never to another pane.
#[derive(Clone, Default)]
pub struct Drafts(Rc<RefCell<Inner>>);

#[derive(Default)]
struct Inner {
    kept: HashMap<String, Draft>,
    live: HashMap<String, WeakEntity<ChatView>>,
}

impl Drafts {
    /// Keeps a pane's draft, with what was kept for it already; an empty
    /// one is nothing to keep.
    pub(super) fn put(&self, pane: &str, draft: Draft) {
        let mut i = self.0.borrow_mut();
        let draft = match i.kept.remove(pane) {
            Some(old) => draft.merge(old),
            None => draft,
        };
        if !draft.is_empty() {
            i.kept.insert(pane.to_string(), draft);
        }
    }

    /// Takes a pane's draft out (an empty one when there is none).
    pub(super) fn take(&self, pane: &str) -> Draft {
        self.0.borrow_mut().kept.remove(pane).unwrap_or_default()
    }

    /// Forgets the drafts of panes that are gone.
    pub fn retain(&self, live: &HashSet<String>) {
        self.0.borrow_mut().kept.retain(|p, _| live.contains(p));
    }

    /// The Chat shows this pane now.
    fn show(&self, pane: &str, chat: WeakEntity<ChatView>) {
        self.0.borrow_mut().live.insert(pane.to_string(), chat);
    }

    /// The Chat leaves this pane.
    fn leave(&self, pane: &str, chat: &WeakEntity<ChatView>) {
        let mut i = self.0.borrow_mut();
        if i.live.get(pane).is_some_and(|c| c == chat) {
            i.live.remove(pane);
        }
    }

    fn holds(&self, pane: &str, chat: &WeakEntity<ChatView>) -> bool {
        self.0.borrow().live.get(pane).is_some_and(|c| c == chat)
    }

    fn live(&self, pane: &str) -> Option<WeakEntity<ChatView>> {
        self.0.borrow().live.get(pane).cloned()
    }

    /// An image upload ended after its Chat left the pane: its chip, in the
    /// Chat that shows the pane now or in the pane's draft, says so. False
    /// when none has it (removed).
    pub(super) fn settle_image(&self, key: u64, how: &Settled, fail: Option<String>, cx: &mut AsyncApp) -> bool {
        let chats: Vec<_> = self.0.borrow().live.values().cloned().collect();
        for chat in chats {
            let here = chat.update(cx, |c, cx| {
                if !c.attach.settle(key, how) {
                    return false;
                }
                if let Some(why) = fail.clone() {
                    c.error = Some(why);
                }
                cx.notify();
                true
            });
            if here.unwrap_or(false) {
                return true;
            }
        }
        self.0.borrow_mut().kept.values_mut().any(|d| d.images.settle(key, how))
    }

    /// A message to `pane` was sent, or not, after its Chat left the pane:
    /// the Chat that shows the pane now, else the pane's draft, drops the
    /// chips of its images, or takes the message back with why.
    pub(super) fn ended(&self, pane: &str, sent: Result<&[String], (String, SendNotice)>, cx: &mut AsyncApp) {
        if let Some(chat) = self.live(pane) {
            let done = chat.update(cx, |c, cx| {
                match &sent {
                    Ok(ids) => c.attach.forget(ids),
                    Err((text, notice)) => {
                        c.put_back(text.clone(), cx);
                        c.notice = Some(notice.clone());
                    }
                }
                cx.notify();
            });
            if done.is_ok() {
                return;
            }
        }
        match sent {
            Ok(ids) => self.sent(pane, ids),
            Err((text, notice)) => self.put_back(pane, text, notice),
        }
    }

    /// The draft drops the chips of images that went.
    fn sent(&self, pane: &str, ids: &[String]) {
        let mut i = self.0.borrow_mut();
        if let Some(d) = i.kept.get_mut(pane) {
            d.images.forget(ids);
            if d.is_empty() {
                i.kept.remove(pane);
            }
        }
    }

    /// A message that did not go is back in the pane's draft, after what
    /// was typed there since; a shell's box never gets it (as
    /// ChatView::put_back).
    fn put_back(&self, pane: &str, text: String, notice: SendNotice) {
        let mut i = self.0.borrow_mut();
        let d = i.kept.entry(pane.to_string()).or_insert_with(|| Draft { typed: Typed::Agent, ..Draft::default() });
        if d.typed == Typed::Shell {
            d.kept = joined(&d.kept, &text);
        } else if d.text.trim().is_empty() {
            d.text = text;
            d.caret = None;
        } else {
            d.text = joined(&d.text, &text);
            d.caret = None;
        }
        d.notice = Some(notice);
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.0.borrow().kept.len()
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
            ..Draft::default()
        };
        self.drafts.put(&self.pane, draft);
        self.drafts.leave(&self.pane, &cx.entity().downgrade());
        self.shell.history.reset();
        self.composer.update(cx, |c, cx| c.set_text("", cx));
    }

    /// The Chat shows its pane's box: not one that set it aside to go. A
    /// thread's Chat keeps its own.
    pub(super) fn holds_pane(&self, cx: &Context<Self>) -> bool {
        self.thread.is_some() || self.drafts.holds(&self.pane, &cx.entity().downgrade())
    }

    /// The pane's draft back in the box, as it was left.
    pub(super) fn restore_draft(&mut self, cx: &mut Context<Self>) {
        if self.thread.is_some() {
            return;
        }
        let d = self.drafts.take(&self.pane);
        self.drafts.show(&self.pane, cx.entity().downgrade());
        self.composer.update(cx, |c, cx| match d.caret {
            Some(at) => c.set_text_caret(d.text, at, cx),
            None => c.set_text(d.text, cx),
        });
        self.attach = d.images;
        self.shell.typed = d.typed;
        self.shell.kept = d.kept;
        if d.notice.is_some() {
            self.notice = d.notice;
        }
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

    fn notice() -> SendNotice {
        SendNotice::new("Not sent.")
    }

    #[test]
    fn its_images_stay_with_the_draft() {
        let d = Drafts::default();
        d.put("%1", Draft { text: "see [Image #1]".into(), images: crate::chat_view::attach::tests::uploading(5), typed: Typed::Agent, ..Draft::default() });
        let back = d.take("%1");
        assert_eq!(back.images.not_ready(), Some("Wait until the images finish uploading."));
        // Sent meanwhile: the chips go, the empty draft with them.
        d.put("%1", Draft { images: back.images, ..Draft::default() });
        d.sent("%1", &[]);
        assert_eq!(d.len(), 1);
    }

    #[test]
    fn a_message_that_failed_meanwhile_comes_back_to_its_pane() {
        let d = Drafts::default();
        d.put_back("%1", "did not go".into(), notice());
        let back = d.take("%1");
        assert_eq!((back.text.as_str(), back.typed), ("did not go", Typed::Agent));
        assert_eq!(back.notice, Some(notice()), "no word on why it came back");
        // After what was typed since, not lost.
        d.put("%1", draft("typed since"));
        d.put_back("%1", "did not go".into(), notice());
        assert_eq!(d.take("%1").text, "typed since\n\ndid not go");
        // A shell's box never gets it: it is set aside for the next agent.
        d.put("%1", Draft { text: "ls".into(), typed: Typed::Shell, ..Draft::default() });
        d.put_back("%1", "did not go".into(), notice());
        let back = d.take("%1");
        assert_eq!((back.text.as_str(), back.kept.as_str()), ("ls", "did not go"));
    }

    #[test]
    fn a_box_set_aside_does_not_replace_what_came_back_meanwhile() {
        let d = Drafts::default();
        d.put_back("%1", "did not go".into(), notice());
        // The Chat that shows the pane leaves it with its own text.
        d.put("%1", draft("typed"));
        let back = d.take("%1");
        assert_eq!(back.text, "typed\n\ndid not go");
        assert!(back.notice.is_some());
        // An empty box keeps what came back.
        d.put_back("%1", "again".into(), notice());
        d.put("%1", Draft::default());
        assert_eq!(d.take("%1").text, "again");
    }
}

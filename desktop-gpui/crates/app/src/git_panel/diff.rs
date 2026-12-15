//! The diff beside the Changes list (diff-viewer.tsx): one row per line,
//! drawn only while on screen (a uniform list, as VS Code and Zed draw a
//! diff), with both line numbers, added and removed lines tinted, a hunk's
//! header carrying its own stage / unstage / discard, and long lines
//! scrolled sideways rather than wrapped.

use super::model::{self, DrawnDiff, LineKind, Side};
use super::{Confirm, DiffState, GitPanel, action_icon};
use crate::theme::Theme;
use crate::ui::{icon, icon_btn, u};
use gpui::{Context, ListHorizontalSizingBehavior, SharedString, div, prelude::*, uniform_list};
use std::sync::Arc;
use termote_client::git::ChangeAction;

const LINE_H: f32 = 19.;

impl GitPanel {
    pub(super) fn diff_view(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = cx.global::<Theme>().clone();
        let Some(open) = self.open.as_ref() else { return div().into_any_element() };
        let side = open.side.clone();
        let in_commit = open.commit.is_some();
        // The side's entry: the file's actions (none for a commit's file).
        let entry = (!in_commit).then(|| self.changes.as_ref().and_then(|c| model::find_entry(&c.entries, &side)).cloned()).flatten();
        let actions = entry.as_ref().map(|e| model::actions_of(e, side.staged, self.read_only, self.can_discard)).unwrap_or_default();
        let (dir, name) = model::split_path(&side.path);
        let where_ = match &side.orig {
            Some(o) => format!("{o} → {dir}"),
            None => dir.to_string(),
        };
        let label = if in_commit {
            "Last commit"
        } else if side.staged {
            "Staged"
        } else {
            "Not staged"
        };
        let reveal = open.reveal;
        let header = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(u(8.))
            .h(u(40.))
            .px(u(10.))
            .border_b_1()
            .border_color(t.border)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_baseline()
                    .gap(u(6.))
                    .overflow_hidden()
                    .child(div().flex_none().text_size(u(13.)).font_weight(gpui::FontWeight::MEDIUM).child(crate::chat_view::visible_unsafe(name)))
                    .child(div().min_w_0().truncate().text_size(u(12.)).text_color(t.subtle).child(crate::chat_view::visible_unsafe(&where_)))
                    .child(div().flex_none().text_size(u(11.)).text_color(t.muted).child(label)),
            )
            .children(actions.iter().map(|&a| {
                let e = entry.clone().expect("actions come from an entry");
                let staged = side.staged;
                div()
                    .id(SharedString::from(format!("git-file-{}", a.as_str())))
                    .flex()
                    .items_center()
                    .gap(u(4.))
                    .px(u(8.))
                    .h(u(26.))
                    .rounded(u(6.))
                    .border_1()
                    .border_color(t.border)
                    .text_size(u(12.))
                    .text_color(if a == ChangeAction::Discard { t.danger } else { t.text })
                    .cursor_pointer()
                    .hover(|s| s.bg(t.hover))
                    .when(self.busy, |d| d.opacity(0.5))
                    .child(icon(action_icon(a), 12., if a == ChangeAction::Discard { t.danger } else { t.muted }))
                    .child(model::action_label(a, None))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.busy {
                            this.run(a, e.clone(), staged, None, reveal, cx);
                        }
                    }))
            }))
            .child(icon_btn("git-diff-close", "x", 26., 14., cx).on_click(cx.listener(|this, _, _, cx| this.close_diff(cx))));
        let msg = |s: &str| div().px(u(14.)).py(u(12.)).text_size(u(13.)).text_color(t.muted).child(s.to_string());
        let body = match &open.state {
            DiffState::Loading => msg("Loading…").into_any_element(),
            DiffState::Error(e) => msg(e).text_color(t.danger).into_any_element(),
            DiffState::Sensitive => div()
                .flex()
                .flex_col()
                .gap(u(8.))
                .px(u(14.))
                .py(u(12.))
                .child(div().flex().items_center().gap(u(6.)).text_size(u(13.)).text_color(t.warn).child(icon("lock", 13., t.warn)).child("This file may contain secrets"))
                .when(self.read_only, |d| d.child(div().text_size(u(13.)).text_color(t.muted).child("A view-only device cannot show it")))
                .when(!self.read_only, |d| {
                    d.child(div().flex().child(crate::ui::button("git-show", "Show", crate::ui::Kind::Plain, cx).on_click(cx.listener(|this, _, _, cx| {
                        this.confirm = Some(Confirm::Reveal);
                        cx.notify();
                    }))))
                })
                .into_any_element(),
            DiffState::Ready { lines, notes, .. } => div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .children(notes.iter().map(|n| {
                    div().flex_none().px(u(12.)).py(u(5.)).text_size(u(12.)).text_color(t.muted).border_b_1().border_color(t.border).child(*n)
                }))
                .when(!lines.lines.is_empty(), |d| d.child(self.lines(lines.clone(), entry.clone(), side.clone(), actions.clone(), reveal, cx)))
                .into_any_element(),
        };
        div().flex_1().min_w_0().h_full().flex().flex_col().child(header).child(body).into_any_element()
    }

    fn lines(
        &self,
        lines: Arc<DrawnDiff>,
        entry: Option<termote_client::git::ChangeEntry>,
        side: Side,
        actions: Vec<ChangeAction>,
        reveal: bool,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let count = lines.lines.len();
        let longest = lines.longest;
        let mono = self.mono.clone();
        uniform_list("git-diff-lines", count, cx.processor(move |_this, range: std::ops::Range<usize>, _w, cx| {
            let t = cx.global::<Theme>().clone();
            range
                .map(|i| {
                    let l = &lines.lines[i];
                    let num = |n: Option<u32>| {
                        div().w(u(42.)).flex_none().pr(u(8.)).flex().justify_end().text_color(t.subtle).child(n.map(|n| n.to_string()).unwrap_or_default())
                    };
                    let row = div().id(("git-line", i)).h(u(LINE_H)).flex().items_center().whitespace_nowrap().font_family(mono.clone()).text_size(u(12.));
                    match l.kind {
                        LineKind::Hunk(h) => {
                            let id = lines.hunk_ids.get(h).cloned().flatten();
                            let header = l.text.clone();
                            row.bg(t.info.opacity(0.08))
                                .text_color(t.muted)
                                .pl(u(12.))
                                .gap(u(10.))
                                .child(header.clone())
                                .when_some(id.zip(entry.clone()), |d, (id, e)| {
                                    d.children(actions.iter().map(|&a| {
                                        let (id, e, header) = (id.clone(), e.clone(), header.clone());
                                        let staged = side.staged;
                                        div()
                                            .id(SharedString::from(format!("git-hunk-{h}-{}", a.as_str())))
                                            .flex()
                                            .items_center()
                                            .gap(u(3.))
                                            .px(u(5.))
                                            .rounded(u(4.))
                                            .text_size(u(11.))
                                            .text_color(if a == ChangeAction::Discard { t.danger } else { t.text })
                                            .cursor_pointer()
                                            .hover(|s| s.bg(t.hover))
                                            .child(icon(action_icon(a), 11., if a == ChangeAction::Discard { t.danger } else { t.muted }))
                                            .child(model::action_label(a, Some(h + 1)))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                if !this.busy {
                                                    this.run(a, e.clone(), staged, Some((h + 1, id.clone(), header.clone())), reveal, cx);
                                                }
                                            }))
                                    }))
                                })
                                .into_any_element()
                        }
                        LineKind::NoNewline => row.child(num(None)).child(num(None)).pl(u(16.)).text_color(t.subtle).child(l.text.clone()).into_any_element(),
                        _ => {
                            let (bg, sign, sign_color) = match l.kind {
                                LineKind::Add => (Some(t.ok.opacity(0.13)), "+", t.ok),
                                LineKind::Del => (Some(t.danger.opacity(0.13)), "-", t.danger),
                                _ => (None, " ", t.subtle),
                            };
                            row.when_some(bg, |d, bg| d.bg(bg))
                                .child(num(l.old))
                                .child(num(l.new))
                                .child(div().w(u(14.)).flex_none().text_color(sign_color).child(sign))
                                .child(div().pr(u(16.)).text_color(t.text).child(l.text.clone()))
                                .into_any_element()
                        }
                    }
                })
                .collect::<Vec<_>>()
        }))
        .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
        .with_width_from_item(Some(longest))
        .track_scroll(&self.diff_scroll)
        .flex_1()
        .min_h_0()
        .into_any_element()
    }
}

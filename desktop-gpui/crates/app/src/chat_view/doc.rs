//! A file a link in the Chat names ("[the report](/home/u/w/report.md)",
//! a relative path, a file:// URL), opened on Ctrl+Click (Cmd+Click on
//! macOS) read only over the Chat. A plain click stays a text click: it
//! selects and copies as before.
//!
//! The file is on the server's host, so it is read through the server and
//! never handed to this machine's OS (no open/ShellExecute: that could run
//! an .exe, .bat or .lnk). As the PWA's openFile does (chat-view.tsx,
//! followPathInFiles then openOutsideInFiles): a path under the pane's root
//! is read with files/content; an absolute one elsewhere is asked of
//! files/mentioned, which serves it only when the pane's own agent
//! transcript names it, and only read only. Any refusal is a short notice;
//! the server's text is never shown.

use super::*;
use crate::links::{is_absolute, under_root};
use crate::selectable_text::LinkClick;
use gpui::{App, Hsla, MouseButton, MouseMoveEvent, point};
use termote_client::files::{FileContent, FilesTarget};

/// The most of a file shown: a longer one is cut, with a line saying so.
const SHOW_MAX: usize = 512 * 1024;
/// Lines of a plain text file per selectable block.
const CHUNK_LINES: usize = 200;

pub(super) enum DocState {
    Loading,
    Text { text: String, markdown: bool, cut: bool },
    Notice(&'static str),
}

/// The file open over the Chat.
pub(super) struct DocViewer {
    /// The path as the link names it.
    path: String,
    state: DocState,
    /// Which open this is: an older read's answer is dropped.
    seq: u64,
    focus: FocusHandle,
    sel: Entity<ChatSelection>,
    scroll: ScrollHandle,
}

/// Whether a path is a markdown file (drawn as markdown, not as code).
fn is_markdown(path: &str) -> bool {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    name.rsplit_once('.').is_some_and(|(_, e)| matches!(e.to_ascii_lowercase().as_str(), "md" | "markdown" | "mdx"))
}

/// The paths under the pane's root a link's path may be, in the order the
/// PWA tries them (followPathInFiles): an absolute one as it is; a relative
/// one from the pane's directory first, then from the root. None of them
/// when it is outside the root.
fn candidates(path: &str, root: &str, dir: Option<&str>) -> Vec<String> {
    let dir = dir.filter(|d| !d.is_empty());
    let mut out = Vec::new();
    match dir {
        Some(d) if !is_absolute(path) => {
            out.extend(under_root(&format!("{d}/{path}"), root));
            out.extend(under_root(path, root));
        }
        _ => out.extend(under_root(path, root)),
    }
    out.retain(|p| !p.is_empty());
    out.dedup();
    out
}

/// The notice for a refusal: never the server's or the OS's text.
fn notice_for(e: &ApiError) -> &'static str {
    match (e.code.as_deref(), e.status) {
        (Some("not_mentioned" | "outside"), _) => "Only a file in the pane's folder, or one the agent named, opens here.",
        (Some("sensitive"), _) => "This file usually holds secrets, so it is not shown here.",
        (_, 0) => "The server could not be reached.",
        (_, 401) => "Signed out: sign in again to open the file.",
        (_, 403) => "This file may not be opened.",
        (_, 404) => "The file was not found.",
        _ => "The file could not be opened.",
    }
}

fn outside() -> ApiError {
    ApiError { status: 404, code: Some("outside".into()), message: String::new() }
}

/// Reads the file a link names, as the PWA's openFile finds it.
async fn read(client: &Client, pane: &str, path: &str) -> Result<FileContent, ApiError> {
    let here = FilesTarget { pane: pane.to_string(), place: None };
    let tree = client.files_tree(&here, "", false).await?;
    let mut missing = None;
    for rel in candidates(path, &tree.root, tree.dir.as_deref()) {
        match client.file_content(&here, &rel, false).await {
            Ok(c) => return Ok(c),
            Err(e) if e.status == 404 => missing = Some(e),
            Err(e) => return Err(e),
        }
    }
    // Under the root but missing, or relative: nothing else to ask.
    if !is_absolute(path) || under_root(path, &tree.root).is_some() {
        return Err(missing.unwrap_or_else(outside));
    }
    let m = client.file_mentioned(pane, path).await?;
    client.file_content(&FilesTarget { pane: pane.to_string(), place: Some(m.place) }, &m.path, false).await
}

/// What the viewer shows of an answer.
fn state_of(path: &str, got: Result<FileContent, ApiError>) -> DocState {
    match got {
        Ok(FileContent::Text(f)) => {
            let mut text = f.text;
            let cut = text.len() > SHOW_MAX;
            if cut {
                let mut end = SHOW_MAX;
                while !text.is_char_boundary(end) {
                    end -= 1;
                }
                text.truncate(end);
            }
            DocState::Text { text, markdown: is_markdown(path), cut }
        }
        Ok(FileContent::NotShown { reason, .. }) => DocState::Notice(match reason.as_str() {
            "binary" => "A binary file: not shown.",
            "too-large" => "Too large to show here.",
            _ => "Not a regular file: not shown.",
        }),
        Ok(FileContent::Sensitive { .. }) => DocState::Notice("This file usually holds secrets, so it is not shown here."),
        Err(e) => DocState::Notice(notice_for(&e)),
    }
}

/// A plain text's lines in blocks of CHUNK_LINES, as byte ranges.
fn chunks(text: &str) -> Vec<std::ops::Range<usize>> {
    let mut out = Vec::new();
    let (mut start, mut lines) = (0, 0);
    for (i, _) in text.match_indices('\n') {
        lines += 1;
        if lines == CHUNK_LINES {
            out.push(start..i);
            start = i + 1;
            lines = 0;
        }
    }
    let end = text.trim_end_matches('\n').len();
    if start < end {
        out.push(start..end);
    }
    out
}

impl ChatView {
    /// A click on a link ended: an http(s) link opens in the browser (any
    /// click, as before), a file on Ctrl+Click opens read only here.
    pub(super) fn open_link(&mut self, click: LinkClick, window: &mut Window, cx: &mut Context<Self>) {
        match click.target() {
            Some(crate::links::Target::Web(url)) => cx.open_url(&url),
            Some(crate::links::Target::File(path)) => self.open_doc(path, window, cx),
            None => {}
        }
    }

    fn open_doc(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        self.doc_seq += 1;
        let seq = self.doc_seq;
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let sel = cx.new(|_| ChatSelection::new(focus.clone()));
        self.doc = Some(DocViewer { path: path.clone(), state: DocState::Loading, seq, focus, sel, scroll: ScrollHandle::new() });
        let (client, pane) = (self.client.clone(), self.pane.clone());
        cx.spawn(async move |this, cx| {
            let got = read(&client, &pane, &path).await;
            let unauthorized = got.as_ref().err().is_some_and(|e| e.unauthorized());
            let state = state_of(&path, got);
            let _ = this.update(cx, |this, cx| {
                if let Some(d) = this.doc.as_mut().filter(|d| d.seq == seq) {
                    d.state = state;
                }
                if unauthorized {
                    cx.emit(ChatEvent::Unauthorized);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn close_doc(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.doc.take().is_some() {
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    fn doc_mouse_up(&mut self, cx: &mut Context<Self>) {
        let Some(sel) = self.doc.as_ref().map(|d| d.sel.clone()) else { return };
        let (link, selected) = sel.update(cx, |s, _| s.end_gesture());
        if let Some(text) = copy_on_release(self.copy_on_select, selected) {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
        }
        // Its http(s) links open, as in Files; a file it names is not
        // followed (the PWA follows no link of a file the agent named).
        if let Some(crate::links::Target::Web(url)) = link.and_then(|l| l.target()) {
            cx.open_url(&url);
        }
        cx.notify();
    }

    fn copy_doc(&self, cx: &mut Context<Self>) {
        let Some(d) = &self.doc else { return };
        let text = d.sel.read(cx).selected_text();
        if !text.is_empty() {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
        }
    }

    /// The file open over the Chat, if any.
    pub(super) fn doc_viewer(&self, window: &Window, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let d = self.doc.as_ref()?;
        let vp = window.viewport_size();
        let (vw, vh) = (f32::from(vp.width), f32::from(vp.height));
        let stop = |_: &gpui::MouseDownEvent, _: &mut Window, cx: &mut App| cx.stop_propagation();
        d.sel.update(cx, |s, _| s.begin_frame());
        let centred = |el: AnyElement| div().size_full().flex().flex_col().gap(u(8.)).items_center().justify_center().text_color(t.muted).child(el).into_any_element();
        let mut body: Vec<AnyElement> = Vec::new();
        match &d.state {
            DocState::Loading => body.push(centred(div().flex().items_center().gap(u(8.)).child(icon("loader-circle", 16., t.muted)).child("Opening…").into_any_element())),
            DocState::Notice(n) => body.push(centred(div().flex().items_center().gap(u(8.)).child(icon("circle-alert", 16., t.muted)).child(*n).into_any_element())),
            DocState::Text { text, markdown: true, .. } => {
                let style = markdown::Style { theme: t.clone(), mono: self.mono.clone(), size: self.text_size, sel: d.sel.clone() };
                body.extend(markdown::render(text, &style, "doc-md", None));
            }
            DocState::Text { text, .. } => {
                for (i, r) in chunks(text).into_iter().enumerate() {
                    let chunk = text[r].to_string();
                    let len = chunk.len();
                    body.push(
                        div()
                            .font_family(self.mono.clone())
                            .text_size(u(self.text_size * 0.85))
                            .child(SelectableText::new(format!("doc-text-{i}"), chunk, &d.sel).fonts(vec![(0..len, self.mono.clone())]))
                            .into_any_element(),
                    );
                }
            }
        }
        if let DocState::Text { cut: true, .. } = d.state {
            body.push(div().text_size(u(12.)).text_color(t.muted).child("Only the first 512 KB is shown.").into_any_element());
        }
        let loaded = matches!(d.state, DocState::Text { .. });
        let path = d.path.clone();
        let header = div()
            .h(u(40.))
            .px(u(12.))
            .flex()
            .flex_none()
            .items_center()
            .gap(u(8.))
            .border_b_1()
            .border_color(t.border)
            .child(icon("file-text", 15., t.muted))
            .child(div().flex_1().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().text_size(u(13.)).text_color(t.text).child(d.path.clone()))
            .child(div().text_size(u(11.)).text_color(t.muted).child("Read only"))
            .child(
                div()
                    .id("doc-viewer-copy-path")
                    .size(u(28.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(u(RADIUS_CONTROL))
                    .cursor_pointer()
                    .hover(|s| s.bg(t.hover))
                    .tooltip(tip_text("Copy path"))
                    .on_click(move |_, _, cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string(path.clone())))
                    .child(icon("copy", 14., t.muted)),
            )
            .child(
                div()
                    .id("doc-viewer-close")
                    .size(u(28.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(u(RADIUS_CONTROL))
                    .cursor_pointer()
                    .hover(|s| s.bg(t.hover))
                    .tooltip(tip_text("Close (Esc)"))
                    .on_click(cx.listener(|this, _, window, cx| this.close_doc(window, cx)))
                    .child(icon("x", 15., t.text)),
            );
        let content = div()
            .id("doc-viewer-body")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&d.scroll)
            .px(u(20.))
            .py(u(14.))
            .flex()
            .flex_col()
            .gap(u(10.))
            .text_size(u(self.text_size))
            .text_color(t.text)
            .when(loaded, |el| {
                el.on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| {
                    let Some(sel) = this.doc.as_ref().map(|d| d.sel.clone()) else { return };
                    if ev.pressed_button == Some(MouseButton::Left) && sel.update(cx, |s, _| s.drag_to(ev.position)) {
                        cx.notify();
                    }
                }))
                .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                    // A press beside the text drops the selection.
                    if let Some(d) = &this.doc {
                        d.sel.update(cx, |s, _| s.clear());
                    }
                    cx.notify();
                }))
            })
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| this.doc_mouse_up(cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, _, cx| this.doc_mouse_up(cx)))
            .children(body);
        let panel = div()
            .id("doc-viewer-panel")
            .w(px((vw - 96.).clamp(240., 960.)))
            .h(px((vh - 96.).max(160.)))
            .flex()
            .flex_col()
            .rounded(u(10.))
            .overflow_hidden()
            .bg(t.chat_bg)
            .border_1()
            .border_color(t.border_strong)
            .shadow_lg()
            .on_mouse_down(MouseButton::Left, stop)
            .child(header)
            .child(content);
        let overlay = div()
            .id("doc-viewer")
            .track_focus(&d.focus)
            .w(px(vw))
            .h(px(vh))
            .occlude()
            .bg(Hsla { a: 0.6, ..t.overlay })
            .flex()
            .items_center()
            .justify_center()
            .on_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, window, cx| {
                let k = &ev.keystroke;
                if k.key == "escape" {
                    this.close_doc(window, cx);
                } else if k.key == "c" && k.modifiers.secondary(cx) {
                    this.copy_doc(cx);
                } else {
                    return;
                }
                cx.stop_propagation();
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| this.close_doc(window, cx)))
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .child(panel);
        Some(deferred(anchored().position(point(px(0.), px(0.))).child(overlay)).with_priority(3).into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_link_under_the_root_as_the_pwa() {
        let root = "/home/u/w/tyd";
        assert_eq!(candidates("/home/u/w/tyd/manage/s.md", root, Some("manage")), ["manage/s.md"]);
        assert!(candidates("/home/u/notes/s.md", root, None).is_empty());
        assert_eq!(candidates("s.md", root, Some("manage")), ["manage/s.md", "s.md"]);
        assert_eq!(candidates("s.md", root, None), ["s.md"]);
        assert_eq!(candidates("../s.md", root, Some("manage")), ["s.md"]);
        assert!(candidates("../../x.md", root, Some("manage")).is_empty());
        assert!(candidates("/home/u/w/tyd", root, None).is_empty());
    }

    #[test]
    fn markdown_by_its_extension() {
        assert!(is_markdown("/a/b/Report.MD") && is_markdown("x.markdown") && is_markdown("C:\\a\\b.md"));
        assert!(!is_markdown("a.rs") && !is_markdown("md") && !is_markdown("/a.md/b"));
    }

    #[test]
    fn refusals_say_no_server_text() {
        let e = |status, code: Option<&str>| ApiError { status, code: code.map(str::to_string), message: "open /etc/x: permission denied".into() };
        for (status, code) in [(404, Some("not_mentioned")), (403, None), (404, None), (0, None), (500, Some("internal")), (404, Some("outside"))] {
            let n = notice_for(&e(status, code));
            assert!(!n.contains("permission denied") && !n.contains("/etc"), "{n}");
        }
        assert_eq!(notice_for(&e(404, Some("not_mentioned"))), notice_for(&outside()));
    }

    #[test]
    fn a_large_text_is_cut_and_chunked() {
        let big = "é".repeat(SHOW_MAX);
        let f = FileContent::Text(termote_client::files::TextFile { root: "/r".into(), path: "a.txt".into(), size: 0, text: big, encoding: String::new() });
        match state_of("a.txt", Ok(f)) {
            DocState::Text { text, markdown, cut } => assert!(cut && !markdown && text.len() <= SHOW_MAX),
            _ => panic!("text"),
        }
        let text: String = (0..450).map(|i| format!("line {i}\n")).collect();
        let c = chunks(&text);
        assert_eq!(c.len(), 3);
        assert!(text[c[0].clone()].starts_with("line 0") && text[c[0].clone()].ends_with("line 199"));
        assert!(text[c[2].clone()].ends_with("line 449"));
        assert!(chunks("").is_empty());
    }
}

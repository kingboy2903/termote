//! The images of the conversation, as the PWA's Chat shows them
//! (chat-message.tsx's ImageChip, chat-image-viewer.tsx): each one small in
//! its message, where its "[Image #n]" token was, and full window on a
//! click, stepping through that message's images.
//!
//! An image the user pasted is read with GET …/agent/image?src= (the part's
//! signed reference, server/agent_image.go), through the desktop link with
//! the app's own cookies; nothing on this side names a file. Reads start only
//! when a thumbnail is drawn on screen (the list builds only those rows,
//! rows.rs), two at a time as the server allows (a 429 is tried again after
//! a pause), and what was read is kept by reference, so scrolling back does
//! not read it again.

use super::*;
use gpui::{App, Hsla, Image, ImageFormat, ImageSource, MouseButton, ObjectFit, WeakEntity, canvas, img, point};
use std::cell::Cell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::Arc;

/// The server reads two images at once (agentImageConcurrency).
const READS: usize = 2;
/// Images kept read; the least recently drawn goes first.
const KEEP: usize = 48;
/// A busy server (429) is asked again this many times, after a pause.
const TRIES: u32 = 6;
const BUSY_PAUSE: Duration = Duration::from_millis(700);
/// A thumbnail's height, and its widest, in px at 100% zoom.
pub(super) const THUMB_H: f32 = 160.;
pub(super) const THUMB_MAX_W: f32 = 240.;

/// An image read, with its size in pixels.
#[derive(Clone)]
pub(super) struct Shown {
    pub image: Arc<Image>,
    pub w: u32,
    pub h: u32,
}

impl Shown {
    /// The bytes the server answered, of a raster type it serves (never an
    /// SVG); None for any other type or bytes no decoder reads.
    pub(super) fn decode(bytes: Vec<u8>, mime: &str) -> Option<Shown> {
        let format = match mime {
            "image/png" => ImageFormat::Png,
            "image/jpeg" => ImageFormat::Jpeg,
            "image/gif" => ImageFormat::Gif,
            "image/webp" => ImageFormat::Webp,
            _ => return None,
        };
        let (w, h) = dimensions(&bytes)?;
        Some(Shown { image: Arc::new(Image::from_bytes(format, bytes)), w, h })
    }

    /// An image pasted into the composer, shown in its message until the
    /// transcript has it.
    pub(super) fn of(image: Arc<Image>) -> Option<Shown> {
        let (w, h) = dimensions(&image.bytes)?;
        Some(Shown { image, w, h })
    }
}

/// The image's size, from its header only.
fn dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    let (w, h) = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?.into_dimensions().ok()?;
    (w > 0 && h > 0).then_some((w, h))
}

/// A thumbnail's width for an image of w×h: THUMB_H high, its aspect kept,
/// never wider than THUMB_MAX_W (the image is fitted inside).
pub(super) fn thumb_width(w: u32, h: u32) -> f32 {
    (w as f32 * THUMB_H / h.max(1) as f32).clamp(32., THUMB_MAX_W)
}

/// w×h fitted into max_w×max_h, its aspect kept, never made larger.
pub(super) fn fit(w: u32, h: u32, max_w: f32, max_h: f32) -> (f32, f32) {
    let (w, h) = (w.max(1) as f32, h.max(1) as f32);
    let k = (max_w / w).min(max_h / h).clamp(0., 1.);
    (w * k, h * k)
}

/// An image of a message.
#[derive(Clone)]
pub(super) enum Pic {
    /// Read from the server by its signed reference.
    Remote(String),
    /// Already here (pasted, its message not in the transcript yet).
    Local(Shown),
    /// One the server cannot serve: a plain chip.
    None,
}

impl Pic {
    pub(super) fn of(part: &Part) -> Pic {
        if part.image.is_empty() { Pic::None } else { Pic::Remote(part.image.clone()) }
    }
}

/// Where a read is.
#[derive(Clone)]
pub(super) enum Look<T> {
    /// Not asked for yet.
    Unknown,
    Loading,
    Ready(T),
    Failed,
}

enum Load<T> {
    Waiting,
    Loading,
    Ready(T),
    Failed,
}

struct Kept<T> {
    load: Load<T>,
    used: Cell<u64>,
}

/// The images read, by pane and reference, and the reads waiting.
pub(super) struct Store<T> {
    map: HashMap<String, Kept<T>>,
    queue: VecDeque<(String, String)>,
    running: usize,
    tick: Cell<u64>,
}

impl<T> Default for Store<T> {
    fn default() -> Self {
        Store { map: HashMap::new(), queue: VecDeque::new(), running: 0, tick: Cell::new(0) }
    }
}

fn key(pane: &str, src: &str) -> String {
    format!("{pane}\u{0}{src}")
}

impl<T: Clone> Store<T> {
    /// Where image src of pane is; drawing it counts as a use.
    pub(super) fn look(&self, pane: &str, src: &str) -> Look<T> {
        let Some(k) = self.map.get(&key(pane, src)) else { return Look::Unknown };
        let tick = self.tick.get() + 1;
        self.tick.set(tick);
        k.used.set(tick);
        match &k.load {
            Load::Waiting | Load::Loading => Look::Loading,
            Load::Ready(v) => Look::Ready(v.clone()),
            Load::Failed => Look::Failed,
        }
    }

    /// Asks for image src of pane once; true when it was not asked yet.
    pub(super) fn want(&mut self, pane: &str, src: &str) -> bool {
        let k = key(pane, src);
        if self.map.contains_key(&k) {
            return false;
        }
        self.map.insert(k, Kept { load: Load::Waiting, used: Cell::new(self.tick.get()) });
        self.queue.push_back((pane.to_string(), src.to_string()));
        true
    }

    /// The next read to start, while fewer than READS run.
    pub(super) fn next(&mut self) -> Option<(String, String)> {
        while self.running < READS {
            let (pane, src) = self.queue.pop_front()?;
            // Dropped meanwhile (kept no longer): not read.
            let Some(k) = self.map.get_mut(&key(&pane, &src)) else { continue };
            k.load = Load::Loading;
            self.running += 1;
            return Some((pane, src));
        }
        None
    }

    /// A read ended: what it read, or None.
    pub(super) fn settle(&mut self, pane: &str, src: &str, got: Option<T>) {
        self.running = self.running.saturating_sub(1);
        let tick = self.tick.get() + 1;
        self.tick.set(tick);
        let load = match got {
            Some(v) => Load::Ready(v),
            None => Load::Failed,
        };
        self.map.insert(key(pane, src), Kept { load, used: Cell::new(tick) });
        self.evict();
    }

    /// A failed read is forgotten, to be asked again.
    pub(super) fn retry(&mut self, pane: &str, src: &str) {
        let k = key(pane, src);
        if matches!(self.map.get(&k).map(|k| &k.load), Some(Load::Failed)) {
            self.map.remove(&k);
        }
    }

    /// Over the state of src, for a row's hash: its height depends on it.
    pub(super) fn code(&self, pane: &str, src: &str, size: impl Fn(&T) -> u64) -> u64 {
        match self.map.get(&key(pane, src)).map(|k| &k.load) {
            None | Some(Load::Waiting | Load::Loading) => 1,
            Some(Load::Failed) => 2,
            Some(Load::Ready(v)) => 3 ^ size(v).rotate_left(2),
        }
    }

    /// Only the KEEP images used last stay read.
    fn evict(&mut self) {
        let ready = self.map.values().filter(|k| matches!(k.load, Load::Ready(_))).count();
        if ready <= KEEP {
            return;
        }
        let mut old: Vec<(u64, String)> =
            self.map.iter().filter(|(_, k)| matches!(k.load, Load::Ready(_))).map(|(s, k)| (k.used.get(), s.clone())).collect();
        old.sort();
        for (_, s) in old.into_iter().take(ready - KEEP) {
            self.map.remove(&s);
        }
    }
}

/// The full-window view of one message's images.
pub(super) struct Viewer {
    pics: Vec<Pic>,
    index: usize,
    focus: FocusHandle,
}

/// The thumbnails of one message: its images in order, the ones the viewer
/// steps through.
pub(super) struct Group {
    pub pics: Vec<Pic>,
}

impl Group {
    /// The images that open (those with something to show).
    fn openable(&self) -> Vec<Pic> {
        self.pics.iter().filter(|p| !matches!(p, Pic::None)).cloned().collect()
    }

    /// Where pic i of the message is among those that open.
    fn index_of(&self, i: usize) -> usize {
        self.pics[..i].iter().filter(|p| !matches!(p, Pic::None)).count()
    }
}

/// A thumbnail's label.
fn label(n: Option<u32>) -> String {
    match n {
        Some(n) => format!("Image #{n}"),
        None => "Image".into(),
    }
}

impl ChatView {
    fn look_of(&self, pic: &Pic) -> Look<Shown> {
        match pic {
            Pic::Remote(src) => self.pics.borrow().look(&self.pane, src),
            Pic::Local(s) => Look::Ready(s.clone()),
            Pic::None => Look::Failed,
        }
    }

    /// Over the state of a message's images, for its row's hash.
    pub(super) fn images_hash(&self, h: u64, parts: &[Part]) -> u64 {
        let store = self.pics.borrow();
        parts
            .iter()
            .filter(|p| p.kind == "image" && !p.image.is_empty())
            .fold(h, |h, p| rows::mix(h, store.code(&self.pane, &p.image, |s| (s.w as u64) << 32 | s.h as u64)))
    }

    /// Image src is drawn: it is read, unless it was asked for already.
    pub(super) fn want_image(&mut self, src: &str, cx: &mut Context<Self>) {
        if self.pics.borrow_mut().want(&self.pane, src) {
            self.pump_images(cx);
        }
    }

    /// Starts the reads waiting, as many as may run.
    fn pump_images(&mut self, cx: &mut Context<Self>) {
        loop {
            let Some((pane, src)) = self.pics.borrow_mut().next() else { return };
            let client = self.client.clone();
            cx.spawn(async move |this, cx| {
                let mut tries = 0;
                let (got, unauthorized) = loop {
                    match client.agent_image(&pane, &src).await {
                        Ok((bytes, mime)) => break (Shown::decode(bytes, &mime), false),
                        Err(e) if e.status == 429 && tries < TRIES => {
                            tries += 1;
                            cx.background_executor().timer(BUSY_PAUSE).await;
                        }
                        Err(e) => break (None, e.unauthorized()),
                    }
                };
                let _ = this.update(cx, |this, cx| {
                    this.pics.borrow_mut().settle(&pane, &src, got);
                    if unauthorized {
                        cx.emit(ChatEvent::Unauthorized);
                    }
                    this.pump_images(cx);
                    cx.notify();
                });
            })
            .detach();
        }
    }

    fn open_viewer(&mut self, pics: Vec<Pic>, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if pics.is_empty() {
            return;
        }
        let index = index.min(pics.len() - 1);
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        self.viewer = Some(Viewer { pics, index, focus });
        self.viewer_wants(cx);
        cx.notify();
    }

    /// The image the viewer shows is read (again, after a failure).
    fn viewer_wants(&mut self, cx: &mut Context<Self>) {
        let Some(Pic::Remote(src)) = self.viewer.as_ref().map(|v| v.pics[v.index].clone()) else { return };
        self.pics.borrow_mut().retry(&self.pane, &src);
        self.want_image(&src, cx);
    }

    fn step_viewer(&mut self, by: isize, cx: &mut Context<Self>) {
        let Some(v) = self.viewer.as_mut() else { return };
        let n = v.pics.len() as isize;
        v.index = (v.index as isize + by).rem_euclid(n) as usize;
        self.viewer_wants(cx);
        cx.notify();
    }

    pub(super) fn close_viewer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.viewer.take().is_some() {
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    /// Image i of a message: small, a click opens the message's images full
    /// window; a placeholder while it is read, and a chip that tries again
    /// when it could not be.
    pub(super) fn thumb(&self, id: &str, i: usize, n: Option<u32>, group: &Rc<Group>, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let pic = &group.pics[i];
        let id = SharedString::from(format!("{id}-img{i}"));
        let open = {
            let group = group.clone();
            cx.listener(move |this, _: &gpui::ClickEvent, window, cx| {
                // A failed read is tried again by the viewer.
                this.open_viewer(group.openable(), group.index_of(i), window, cx)
            })
        };
        let chip = |color: Hsla| {
            div()
                .id(id.clone())
                .flex()
                .items_center()
                .gap(u(4.))
                .text_size(u(13.))
                .text_color(color)
                .child(icon("file-image", 13., color))
                .child(label(n))
        };
        let look = self.look_of(pic);
        let (width, shown) = match (&look, pic) {
            (_, Pic::None) => return chip(t.muted).into_any_element(),
            (Look::Failed, _) => {
                return chip(t.accent).cursor_pointer().tooltip(tip_text("Show the image")).on_click(open).into_any_element();
            }
            (Look::Ready(s), _) => (thumb_width(s.w, s.h), Some(s.clone())),
            _ => (THUMB_H, None),
        };
        // Asked for only once it is drawn: the rows off the screen are laid
        // out, never drawn.
        let want = match (&look, pic) {
            (Look::Unknown, Pic::Remote(src)) => {
                let (view, src) = (cx.entity().downgrade(), src.clone());
                Some(canvas(move |_, _, cx| want_later(view, src, cx), |_, _, _, _| {}).absolute().size_full())
            }
            _ => None,
        };
        div()
            .id(id)
            .relative()
            .flex_none()
            .w(u(width))
            .h(u(THUMB_H))
            .flex()
            .items_center()
            .justify_center()
            .rounded(u(RADIUS_CONTROL))
            .border_1()
            .border_color(t.border)
            .bg(t.raised)
            .overflow_hidden()
            .cursor_pointer()
            .tooltip(tip_text("Show the image"))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(open)
            .map(|d| match shown {
                Some(s) => d.child(img(ImageSource::Image(s.image)).size_full().object_fit(ObjectFit::Contain)),
                None => d.child(icon("file-image", 24., t.subtle)),
            })
            .when_some(n, |d, n| {
                d.child(
                    div()
                        .absolute()
                        .top(u(4.))
                        .left(u(4.))
                        .px(u(5.))
                        .rounded(px(3.))
                        .bg(t.overlay)
                        .text_size(u(11.))
                        .text_color(t.on_color)
                        .child(format!("#{n}")),
                )
            })
            .children(want)
            .into_any_element()
    }

    /// Thumbnails next to each other.
    pub(super) fn thumb_run(&self, id: &str, run: &[usize], numbers: &[Option<u32>], group: &Rc<Group>, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .flex_wrap()
            .gap(u(6.))
            .children(run.iter().map(|&i| self.thumb(id, i, numbers.get(i).copied().flatten(), group, t, cx)))
            .into_any_element()
    }

    /// The viewer over the whole window, when open.
    pub(super) fn image_viewer(&self, window: &Window, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let v = self.viewer.as_ref()?;
        let vp = window.viewport_size();
        let (vw, vh) = (f32::from(vp.width), f32::from(vp.height));
        let count = v.pics.len();
        let stop = |_: &gpui::MouseDownEvent, _: &mut Window, cx: &mut App| cx.stop_propagation();
        let body = match self.look_of(&v.pics[v.index]) {
            Look::Ready(s) => {
                let (w, h) = fit(s.w, s.h, (vw - 128.).max(64.), (vh - 112.).max(64.));
                div()
                    .id("image-viewer-img")
                    .w(px(w))
                    .h(px(h))
                    .on_mouse_down(MouseButton::Left, stop)
                    .child(img(ImageSource::Image(s.image)).size_full().object_fit(ObjectFit::Contain))
                    .into_any_element()
            }
            Look::Failed => div()
                .id("image-viewer-failed")
                .p(u(16.))
                .flex()
                .flex_col()
                .items_center()
                .gap(u(10.))
                .rounded(u(10.))
                .bg(t.raised)
                .border_1()
                .border_color(t.border_strong)
                .text_color(t.text)
                .on_mouse_down(MouseButton::Left, stop)
                .child("The image could not be read.")
                .child(button("image-viewer-retry", "Try again", Kind::Plain, cx).on_click(cx.listener(|this, _, _, cx| this.viewer_wants(cx))))
                .into_any_element(),
            Look::Unknown | Look::Loading => div()
                .flex()
                .items_center()
                .gap(u(8.))
                .text_color(t.on_color)
                .child(icon("loader-circle", 18., t.on_color))
                .child("Loading…")
                .into_any_element(),
        };
        let nav = |id: &'static str, name: &'static str, by: isize| {
            div()
                .id(id)
                .size(u(40.))
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(t.raised)
                .border_1()
                .border_color(t.border)
                .cursor_pointer()
                .hover(|s| s.bg(t.hover))
                .on_mouse_down(MouseButton::Left, stop)
                .on_click(cx.listener(move |this, _, _, cx| this.step_viewer(by, cx)))
                .child(icon(name, 20., t.text))
        };
        let close = div()
            .id("image-viewer-close")
            .size(u(32.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(u(RADIUS_CONTROL))
            .bg(t.raised)
            .border_1()
            .border_color(t.border)
            .cursor_pointer()
            .hover(|s| s.bg(t.hover))
            .tooltip(tip_text("Close (Esc)"))
            .on_mouse_down(MouseButton::Left, stop)
            .on_click(cx.listener(|this, _, window, cx| this.close_viewer(window, cx)))
            .child(icon("x", 16., t.text));
        let overlay = div()
            .id("image-viewer")
            .track_focus(&v.focus)
            .w(px(vw))
            .h(px(vh))
            .occlude()
            .bg(Hsla { a: 0.85, ..t.overlay })
            .flex()
            .flex_col()
            .on_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, window, cx| {
                match ev.keystroke.key.as_str() {
                    "escape" => this.close_viewer(window, cx),
                    "left" => this.step_viewer(-1, cx),
                    "right" => this.step_viewer(1, cx),
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| this.close_viewer(window, cx)))
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .h(u(48.))
                    .px(u(12.))
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_between()
                    .text_size(u(13.))
                    .text_color(t.on_color)
                    .child(if count > 1 { format!("{} / {count}", v.index + 1) } else { String::new() })
                    .child(close),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .px(u(12.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(u(12.))
                    .map(|d| if count > 1 { d.child(nav("image-viewer-prev", "chevron-left", -1)) } else { d.child(div()) })
                    .child(div().flex_1().min_w_0().flex().items_center().justify_center().child(body))
                    .map(|d| if count > 1 { d.child(nav("image-viewer-next", "chevron-right", 1)) } else { d.child(div()) }),
            )
            .child(div().h(u(48.)).flex_none());
        Some(deferred(anchored().position(point(px(0.), px(0.))).child(overlay)).with_priority(3).into_any_element())
    }
}

/// After this frame: asks the Chat for image src (it is drawn now).
fn want_later(view: WeakEntity<ChatView>, src: String, cx: &mut App) {
    cx.defer(move |cx| {
        let _ = view.update(cx, |this, cx| this.want_image(&src, cx));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fits_without_growing() {
        assert_eq!(fit(400, 200, 200., 200.), (200., 100.));
        assert_eq!(fit(100, 400, 200., 200.), (50., 200.));
        assert_eq!(fit(50, 40, 200., 200.), (50., 40.));
        assert_eq!(thumb_width(320, 160), THUMB_MAX_W);
        assert_eq!(thumb_width(80, 160), 80.);
        assert_eq!(thumb_width(1, 1000), 32.);
    }

    #[test]
    fn reads_each_image_once_two_at_a_time() {
        let mut s: Store<u32> = Store::default();
        assert!(matches!(s.look("p", "a"), Look::Unknown));
        assert!(s.want("p", "a"));
        assert!(!s.want("p", "a"), "asked once");
        assert!(s.want("p", "b") && s.want("p", "c"));
        assert!(s.want("q", "a"), "another pane's is another image");
        assert_eq!(s.next(), Some(("p".into(), "a".into())));
        assert_eq!(s.next(), Some(("p".into(), "b".into())));
        assert_eq!(s.next(), None, "two at a time");
        assert!(matches!(s.look("p", "c"), Look::Loading));
        s.settle("p", "a", Some(7));
        assert!(matches!(s.look("p", "a"), Look::Ready(7)));
        assert_eq!(s.next(), Some(("p".into(), "c".into())));
        s.settle("p", "b", None);
        assert!(matches!(s.look("p", "b"), Look::Failed));
        assert!(!s.want("p", "b"), "a failure is kept until retried");
        s.retry("p", "b");
        s.retry("p", "a");
        assert!(matches!(s.look("p", "a"), Look::Ready(7)), "only a failure is retried");
        assert!(s.want("p", "b"));
    }

    #[test]
    fn hash_code_follows_the_state() {
        let mut s: Store<u32> = Store::default();
        let code = |s: &Store<u32>| s.code("p", "a", |v| *v as u64);
        let unknown = code(&s);
        s.want("p", "a");
        assert_eq!(code(&s), unknown, "loading looks as unknown: same placeholder");
        s.next();
        s.settle("p", "a", Some(5));
        let five = code(&s);
        assert_ne!(five, unknown);
        s.settle("p", "a", Some(6));
        assert_ne!(code(&s), five);
    }

    #[test]
    fn keeps_the_images_used_last() {
        let mut s: Store<u32> = Store::default();
        for i in 0..KEEP + 2 {
            let src = i.to_string();
            s.want("p", &src);
            s.next();
            s.settle("p", &src, Some(i as u32));
            // The first stays in use.
            let _ = s.look("p", "0");
        }
        assert!(matches!(s.look("p", "0"), Look::Ready(0)));
        assert!(matches!(s.look("p", "1"), Look::Unknown));
        assert!(matches!(s.look("p", "2"), Look::Unknown));
        assert!(matches!(s.look("p", "3"), Look::Ready(3)));
        assert!(s.want("p", "1"), "read again when drawn again");
    }
}

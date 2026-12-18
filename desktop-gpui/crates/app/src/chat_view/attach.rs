//! Images pasted (Ctrl+V) into the composer or the "New agent" dialog, as
//! the PWA's Chat attaches them (use-chat-attachments.ts): each uploads to
//! the host at once (POST /api/mux/uploads), its "[Image #n]" token goes
//! where the caret is, and the message carries the upload ids, each pasted
//! where its token was. A chip above the text shows each, with × to remove.

use super::*;
use crate::image_tokens::{image_tokens_in, remove_image_token};
use gpui::{Image, ImageFormat, ImageSource, ObjectFit, img};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// The server's limit on the images of one message (agentMaxImages).
const MAX_IMAGES: usize = 5;
/// The server's limit on one upload.
const MAX_BYTES: usize = 10 * 1024 * 1024;

static NEXT_KEY: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Target {
    Composer,
    NewAgent,
}

enum State {
    Uploading,
    Ready(String),
    Failed,
}

struct Attached {
    key: u64,
    n: u32,
    thumb: Arc<Image>,
    state: State,
}

#[derive(Default)]
pub(super) struct Attachments {
    items: Vec<Attached>,
}

impl Attachments {
    /// The uploaded images: their token numbers and upload ids.
    pub(super) fn ready(&self) -> Vec<(u32, String)> {
        self.items
            .iter()
            .filter_map(|a| match &a.state {
                State::Ready(id) => Some((a.n, id.clone())),
                _ => None,
            })
            .collect()
    }

    /// The images of a message being sent (its token numbers and upload
    /// ids), to show in it until the transcript has it.
    pub(super) fn shown(&self, images: &[(u32, String)]) -> Vec<(u32, super::images::Shown)> {
        images
            .iter()
            .filter_map(|(n, id)| {
                let a = self.items.iter().find(|a| matches!(&a.state, State::Ready(r) if r == id))?;
                Some((*n, super::images::Shown::of(a.thumb.clone())?))
            })
            .collect()
    }

    /// Why a message cannot go with these images yet.
    pub(super) fn not_ready(&self) -> Option<&'static str> {
        if self.items.iter().any(|a| matches!(a.state, State::Uploading)) {
            Some("Wait until the images finish uploading.")
        } else if self.items.iter().any(|a| matches!(a.state, State::Failed)) {
            Some("An image did not upload: remove it (×) and paste it again.")
        } else {
            None
        }
    }

    /// The images sent with a message: their chips go.
    pub(super) fn forget(&mut self, ids: &[String]) {
        self.items.retain(|a| !matches!(&a.state, State::Ready(id) if ids.contains(id)));
    }

    pub(super) fn clear(&mut self) {
        self.items.clear();
    }

    pub(super) fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Adds another list's images after these (two drafts of one pane).
    pub(super) fn append(&mut self, other: Attachments) {
        self.items.extend(other.items);
    }

    /// Image `key`'s upload ended; false when it is not here.
    pub(super) fn settle(&mut self, key: u64, how: &Settled) -> bool {
        let Some(a) = self.items.iter_mut().find(|a| a.key == key) else { return false };
        a.state = match how {
            Settled::Ready(id) => State::Ready(id.clone()),
            Settled::Failed => State::Failed,
        };
        true
    }
}

/// How an upload ended.
pub(super) enum Settled {
    Ready(String),
    Failed,
}

/// What a pasted image uploads as: its bytes and type. A bitmap (what
/// Windows' clipboard holds for a screenshot) becomes PNG; the server takes
/// PNG, JPEG, GIF and WebP up to 10 MB.
fn upload_form(image: &Image) -> Result<(Vec<u8>, ImageFormat, &'static str), &'static str> {
    let (bytes, format, mime) = match image.format {
        ImageFormat::Png => (image.bytes.clone(), ImageFormat::Png, "image/png"),
        ImageFormat::Jpeg => (image.bytes.clone(), ImageFormat::Jpeg, "image/jpeg"),
        ImageFormat::Gif => (image.bytes.clone(), ImageFormat::Gif, "image/gif"),
        ImageFormat::Webp => (image.bytes.clone(), ImageFormat::Webp, "image/webp"),
        ImageFormat::Bmp => (to_png(&image.bytes).ok_or(UNSUPPORTED)?, ImageFormat::Png, "image/png"),
        _ => return Err(UNSUPPORTED),
    };
    if bytes.len() > MAX_BYTES {
        return Err("The image is larger than 10 MB.");
    }
    Ok((bytes, format, mime))
}

const UNSUPPORTED: &str = "This kind of image cannot be sent: paste a PNG, JPEG, GIF or WebP.";

fn to_png(bytes: &[u8]) -> Option<Vec<u8>> {
    let image = image::load_from_memory(bytes).ok()?;
    let mut out = Vec::new();
    image.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).ok()?;
    Some(out)
}

/// Why an upload failed, by the server's code (upload-image.ts).
fn upload_error(e: &ApiError) -> String {
    match e.code.as_deref() {
        Some("too_large") => "The image is larger than 10 MB.".into(),
        Some("unsupported_image") => UNSUPPORTED.into(),
        Some("busy") => "The host is taking other uploads; paste the image again in a moment.".into(),
        Some("storage_full") => "Upload storage on the host is full. Try again later.".into(),
        Some("uploads_unavailable") => "This server cannot take image uploads.".into(),
        Some("view_only") => "This device may only view.".into(),
        // An old server answers the route with a plain 404
        _ if e.status == 404 => "This server cannot take image uploads.".into(),
        _ => format!("The image did not upload: {}", e.message),
    }
}

impl ChatView {
    fn attachments(&mut self, target: Target) -> &mut Attachments {
        match target {
            Target::Composer => &mut self.attach,
            Target::NewAgent => &mut self.orch.images,
        }
    }

    fn attach_input(&self, target: Target) -> Option<Entity<TextArea>> {
        match target {
            Target::Composer => Some(self.composer.clone()),
            Target::NewAgent => self.orch.modal.as_ref().map(|m| m.input.clone()),
        }
    }

    fn attach_error(&mut self, target: Target, why: String) {
        match target {
            Target::Composer => self.error = Some(why),
            Target::NewAgent => {
                if let Some(m) = self.orch.modal.as_mut() {
                    m.error = Some(why);
                }
            }
        }
    }

    /// An image pasted into target: its token goes at the caret and it
    /// starts uploading.
    pub(super) fn paste_image(&mut self, target: Target, image: Image, cx: &mut Context<Self>) {
        let Some(input) = self.attach_input(target) else { return };
        if self.attachments(target).items.len() >= MAX_IMAGES {
            self.attach_error(target, format!("At most {MAX_IMAGES} images per message."));
            cx.notify();
            return;
        }
        let (bytes, format, mime) = match upload_form(&image) {
            Ok(f) => f,
            Err(why) => {
                self.attach_error(target, why.into());
                cx.notify();
                return;
            }
        };
        // A number no token in the text has (one left from a failed send)
        let taken = image_tokens_in(&input.read(cx).text());
        let list = self.attachments(target);
        let n = list.items.iter().map(|a| a.n).chain(taken).max().unwrap_or(0) + 1;
        let key = NEXT_KEY.fetch_add(1, Ordering::Relaxed);
        let thumb = Arc::new(Image::from_bytes(format, bytes.clone()));
        list.items.push(Attached { key, n, thumb, state: State::Uploading });
        input.update(cx, |a, cx| a.insert_image_token(n, cx));
        let (client, drafts) = (self.client.clone(), self.drafts.clone());
        cx.spawn(async move |this, cx| {
            let r = client.upload_image(bytes, mime).await;
            let how = match &r {
                Ok(u) => Settled::Ready(u.id.clone()),
                Err(_) => Settled::Failed,
            };
            let here = this.update(cx, |this, cx| {
                if let Err(e) = &r {
                    if e.unauthorized() {
                        cx.emit(ChatEvent::Unauthorized);
                    }
                }
                // Not here: removed, or kept in its pane's draft meanwhile
                if !this.attachments(target).settle(key, &how) {
                    return false;
                }
                if let Err(e) = &r {
                    this.attach_error(target, upload_error(e));
                }
                cx.notify();
                true
            });
            // The Chat left the pane, or is gone: the Chat that shows the
            // pane now, or its draft, has the chip.
            if target == Target::Composer && !here.unwrap_or(false) {
                drafts.settle_image(key, &how, r.as_ref().err().map(upload_error), cx);
            }
        })
        .detach();
        cx.notify();
    }

    /// Removes an image and its token from the text.
    fn remove_image(&mut self, target: Target, key: u64, cx: &mut Context<Self>) {
        let list = self.attachments(target);
        let Some(i) = list.items.iter().position(|a| a.key == key) else { return };
        let n = list.items.remove(i).n;
        if let Some(input) = self.attach_input(target) {
            input.update(cx, |a, cx| {
                let text = remove_image_token(&a.text(), n);
                a.set_text(text, cx);
            });
        }
        cx.notify();
    }

    /// The chips of target's images, above its text.
    pub(super) fn attachment_chips(&self, target: Target, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let list = match target {
            Target::Composer => &self.attach,
            Target::NewAgent => &self.orch.images,
        };
        if list.items.is_empty() {
            return None;
        }
        let tag = if target == Target::Composer { "c" } else { "a" };
        let chips = list.items.iter().map(|a| {
            let key = a.key;
            let (state, border) = match a.state {
                State::Uploading => ("uploading", t.border_strong),
                State::Ready(_) => ("ready", t.border_strong),
                State::Failed => ("failed", t.danger),
            };
            div()
                .id(SharedString::from(format!("img-{tag}-{key}")))
                .relative()
                .size(u(56.))
                .flex_none()
                .rounded(u(RADIUS_CONTROL))
                .border_1()
                .border_color(border)
                .bg(t.surface)
                .overflow_hidden()
                .child(
                    img(ImageSource::Image(a.thumb.clone()))
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                        .when(!matches!(a.state, State::Ready(_)), |d| d.opacity(0.5)),
                )
                .child(
                    div()
                        .absolute()
                        .left(u(2.))
                        .bottom(u(2.))
                        .px(u(3.))
                        .rounded(px(3.))
                        .bg(gpui::black().opacity(0.6))
                        .text_size(u(10.))
                        .text_color(t.on_color)
                        .child(format!("#{} {}", a.n, if state == "ready" { "" } else { state }).trim_end().to_string()),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("img-x-{tag}-{key}")))
                        .absolute()
                        .top(u(2.))
                        .right(u(2.))
                        .size(u(18.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(gpui::black().opacity(0.6))
                        .text_size(u(12.))
                        .text_color(t.on_color)
                        .cursor_pointer()
                        .child("×")
                        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |this, _, _, cx| this.remove_image(target, key, cx))),
                )
        });
        Some(div().flex().flex_wrap().gap(u(8.)).px(u(8.)).pt(u(8.)).children(chips).into_any_element())
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    #[test]
    fn bitmap_becomes_png() {
        let mut bmp = Vec::new();
        image::RgbImage::new(2, 2).write_to(&mut std::io::Cursor::new(&mut bmp), image::ImageFormat::Bmp).unwrap();
        let (bytes, format, mime) = upload_form(&Image::from_bytes(ImageFormat::Bmp, bmp)).unwrap();
        assert_eq!((format, mime), (ImageFormat::Png, "image/png"));
        assert!(bytes.starts_with(b"\x89PNG"));
        assert!(upload_form(&Image::from_bytes(ImageFormat::Svg, b"<svg/>".to_vec())).is_err());
        assert!(upload_form(&Image::from_bytes(ImageFormat::Png, vec![0; MAX_BYTES + 1])).is_err());
    }

    #[test]
    fn only_ready_images_go() {
        let thumb = Arc::new(Image::from_bytes(ImageFormat::Png, Vec::new()));
        let item = |key, n, state| Attached { key, n, thumb: thumb.clone(), state };
        let mut l = Attachments { items: vec![item(1, 1, State::Ready("u1".into())), item(2, 2, State::Uploading)] };
        assert!(l.not_ready().is_some());
        l.items.remove(1);
        assert_eq!(l.ready(), [(1, "u1".to_string())]);
        assert!(l.not_ready().is_none());
        l.forget(&["u1".into()]);
        assert!(l.items.is_empty());
    }

    /// An image uploading, its upload key `key` (for chat_view/drafts.rs).
    pub(in crate::chat_view) fn uploading(key: u64) -> Attachments {
        let thumb = Arc::new(Image::from_bytes(ImageFormat::Png, Vec::new()));
        Attachments { items: vec![Attached { key, n: 1, thumb, state: State::Uploading }] }
    }

    #[test]
    fn an_upload_ends_on_its_own_chip() {
        let mut l = uploading(7);
        assert!(!l.settle(8, &Settled::Ready("u8".into())));
        assert!(l.settle(7, &Settled::Ready("u7".into())));
        assert_eq!(l.ready(), [(1, "u7".to_string())]);
        assert!(l.settle(7, &Settled::Failed));
        assert!(l.not_ready().is_some() && l.ready().is_empty() && !l.is_empty());
    }
}

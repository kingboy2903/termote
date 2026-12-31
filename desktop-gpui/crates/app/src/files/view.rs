//! How Files is drawn: its header (the folder or Place, Go to file,
//! Refresh), the tree, and the file opened in it.

use super::*;

impl FilesView {
    fn header(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = cx.global::<Theme>().clone();
        let place = self.target.place.as_ref().and_then(|id| self.places.iter().find(|p| &p.id == id)).map(|p| p.name.clone());
        let name = place.clone().unwrap_or_else(|| {
            let r = self.root.trim_end_matches(['/', '\\']);
            r.rsplit(['/', '\\']).next().filter(|n| !n.is_empty()).unwrap_or("Files").to_string()
        });
        let has_places = !self.places.is_empty();
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(u(4.))
            .h(u(36.))
            .px(u(8.))
            .border_b_1()
            .border_color(t.border)
            .child(
                div()
                    .id("files-root")
                    .flex()
                    .items_center()
                    .gap(u(6.))
                    .min_w_0()
                    .flex_1()
                    .px(u(6.))
                    .py(u(3.))
                    .rounded(u(RADIUS_CONTROL - 2.))
                    .text_size(u(13.))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .child(icon(if place.is_some() { "folder" } else { "folder-tree" }, 14., t.muted))
                    .child(div().truncate().child(name))
                    .when(has_places, |d| {
                        d.cursor_pointer()
                            .hover(|s| s.bg(t.hover))
                            .child(icon("chevron-down", 12., t.muted))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.places_open = !this.places_open;
                                cx.notify();
                            }))
                    }),
            )
            .child(icon_btn("files-goto", "search", 26., 14., cx).on_click(cx.listener(|this, _, w, cx| this.on_quick_open(&QuickOpen, w, cx))))
            .child(icon_btn("files-refresh", "refresh-cw", 26., 14., cx).on_click(cx.listener(|this, _, _, cx| this.refresh(cx))))
            .child(
                icon_btn("files-max", if self.maximized { "minimize" } else { "maximize" }, 26., 14., cx)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(FilesEvent::ToggleMaximize))),
            )
            .child(icon_btn("files-hide", "x", 26., 14., cx).on_click(cx.listener(|_, _, _, cx| cx.emit(FilesEvent::Close))))
    }

    fn places_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.places_open || self.places.is_empty() {
            return None;
        }
        let t = cx.global::<Theme>().clone();
        let item = |id: SharedString, label: String, on: bool| {
            div()
                .id(id)
                .px(u(10.))
                .py(u(6.))
                .rounded(u(6.))
                .text_size(u(13.))
                .truncate()
                .cursor_pointer()
                .when(on, |d| d.bg(t.selected))
                .hover(|s| s.bg(t.hover))
                .child(label)
        };
        let mut list = vec![item("place-pane".into(), "The pane's folder".into(), self.target.place.is_none())
            .on_click(cx.listener(|this, _, _, cx| this.set_place(None, cx)))
            .into_any_element()];
        for p in &self.places {
            let id = p.id.clone();
            list.push(
                item(SharedString::from(format!("place-{}", p.id)), format!("{}  ·  {}", p.name, p.path), self.target.place.as_deref() == Some(&p.id))
                    .on_click(cx.listener(move |this, _, _, cx| this.set_place(Some(id.clone()), cx)))
                    .into_any_element(),
            );
        }
        Some(
            div()
                .id("places-menu")
                .occlude()
                .absolute()
                .top(u(38.))
                .left(u(8.))
                .w(u(300.))
                .p(u(4.))
                .flex()
                .flex_col()
                .rounded(u(8.))
                .border_1()
                .border_color(t.border_strong)
                .bg(t.raised)
                .shadow_lg()
                .child(div().px(u(10.)).py(u(4.)).text_size(u(11.)).text_color(t.muted).child("PLACES"))
                .children(list)
                .into_any_element(),
        )
    }

    fn tree_rows(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = cx.global::<Theme>().clone();
        let open_path = self.file.as_ref().map(|f| f.path.clone());
        range
            .filter_map(|i| self.rows.get(i).cloned().map(|r| (i, r)))
            .map(|(i, row)| {
                let cursor = self.cursor == Some(i);
                let opened = open_path.as_deref() == Some(row.path.as_str());
                let base = div()
                    .id(("tree-row", i))
                    .h(u(26.))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(u(6.))
                    .pl(u(8. + row.depth as f32 * 14.))
                    .pr(u(8.))
                    .text_size(u(13.));
                match &row.kind {
                    RowKind::Note(msg) => base.pl(u(30. + row.depth as f32 * 14.)).text_color(t.muted).text_size(u(12.)).child(msg.clone()).into_any_element(),
                    kind => base
                        .cursor_pointer()
                        .when(opened, |d| d.bg(t.selected))
                        .when(cursor && !opened, |d| d.bg(t.hover))
                        .when(cursor, |d| d.border_l_2().border_color(t.accent))
                        .hover(|s| s.bg(t.hover))
                        .child(match kind {
                            RowKind::Dir { open } => icon(if *open { "chevron-down" } else { "chevron-right" }, 12., t.muted).into_any_element(),
                            _ => div().w(u(12.)).flex_none().into_any_element(),
                        })
                        .child(icon(row_icon(&row), 14., if matches!(kind, RowKind::Dir { .. }) { t.accent } else { t.muted }))
                        .child(div().flex_1().min_w_0().truncate().child(row.name.clone()))
                        .when(row.sensitive, |d| d.child(icon("eye-off", 12., t.muted)))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            window.focus(&this.focus, cx);
                            this.activate(i, cx);
                        }))
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                                window.focus(&this.focus, cx);
                                this.open_row_menu(i, ev.position, cx);
                            }),
                        )
                        .into_any_element(),
                }
            })
            .collect()
    }

    /// The tree's right-click menu: Open in <the default editor>, then
    /// Open with ▸ Zed, VS Code.
    fn row_menu_view(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let menu = self.row_menu.as_ref()?;
        let t = cx.global::<Theme>().clone();
        let can = menu.path.is_some();
        let item = |id: SharedString, label: String| {
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(u(8.))
                .px(u(10.))
                .py(u(6.))
                .rounded(u(6.))
                .text_size(u(13.))
                .whitespace_nowrap()
                .when(can, |d| d.cursor_pointer().hover(|s| s.bg(t.hover)))
                .when(!can, |d| d.text_color(t.muted))
                .child(icon("file-code", 14., t.muted))
                .child(div().flex_1().child(label))
        };
        let frame = |id: &'static str| {
            div()
                .id(id)
                .occlude()
                .w(u(200.))
                .p(u(4.))
                .flex()
                .flex_col()
                .rounded(u(8.))
                .border_1()
                .border_color(t.border_strong)
                .bg(t.raised)
                .shadow_lg()
                .text_color(t.text)
        };
        let default = self.editor;
        let mut main = frame("files-row-menu").child(
            item("open-in-default".into(), format!("Open in {}", default.label()))
                .on_hover(cx.listener(|this, on: &bool, _, cx| {
                    if *on && let Some(m) = this.row_menu.as_mut() {
                        m.sub = false;
                        cx.notify();
                    }
                }))
                .when(can, |d| d.on_click(cx.listener(move |this, _, _, cx| this.open_in(default, cx)))),
        );
        main = main.child(
            item("open-with".into(), "Open with".into())
                .when(menu.sub, |d| d.bg(t.hover))
                .child(icon("chevron-right", 12., t.muted))
                .on_hover(cx.listener(|this, on: &bool, _, cx| {
                    if *on && let Some(m) = this.row_menu.as_mut() {
                        m.sub = true;
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(m) = this.row_menu.as_mut() {
                        m.sub = !m.sub;
                        cx.notify();
                    }
                })),
        );
        if !can {
            main = main.child(div().px(u(10.)).py(u(4.)).text_size(u(11.)).text_color(t.muted).child("This path cannot be opened in an editor."));
        }
        let sub = (menu.sub).then(|| {
            let mut list = frame("files-row-submenu").ml(u(2.));
            for e in Editor::ALL {
                let label = if e == default { format!("{} (default)", e.label()) } else { e.label().to_string() };
                list = list.child(
                    item(SharedString::from(format!("open-with-{}", e.label())), label)
                        .when(can, |d| d.on_click(cx.listener(move |this, _, _, cx| this.open_in(e, cx)))),
                );
            }
            // Lined up with Open with, the menu's second row.
            div().pt(u(34.)).child(list)
        });
        let body = div()
            .flex()
            .items_start()
            .child(main)
            .children(sub)
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.row_menu = None;
                cx.notify();
            }));
        Some(gpui::deferred(gpui::anchored().position(menu.pos).snap_to_window_with_margin(px(8.)).child(body)).with_priority(2).into_any_element())
    }

    fn tree_column(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = cx.global::<Theme>().clone();
        let empty = self.rows.is_empty() && !self.filter_cache.trim().is_empty();
        div()
            .id("files-tree")
            .key_context("FilesTree")
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::on_tree_up))
            .on_action(cx.listener(Self::on_tree_down))
            .on_action(cx.listener(Self::on_tree_left))
            .on_action(cx.listener(Self::on_tree_right))
            .on_action(cx.listener(Self::on_tree_first))
            .on_action(cx.listener(Self::on_tree_last))
            .on_action(cx.listener(Self::on_tree_open))
            .flex()
            .flex_col()
            .h_full()
            .min_h_0()
            .child(
                div()
                    .flex_none()
                    .px(u(8.))
                    .py(u(6.))
                    .child(crate::text_input::clearable("files-filter-clear", &self.filter, cx)),
            )
            .child(if empty {
                div().p(u(12.)).text_size(u(12.)).text_color(t.muted).child(crate::actions::key_label("No loaded name matches. Mod+P searches every file.")).into_any_element()
            } else {
                uniform_list("files-tree-list", self.rows.len(), cx.processor(|this, range, _, cx| this.tree_rows(range, cx)))
                    .track_scroll(&self.tree_scroll)
                    .flex_1()
                    .min_h_0()
                    .into_any_element()
            })
            .children(self.notice.as_ref().map(|(text, _, warn)| {
                let color = if *warn { t.warn } else { t.muted };
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(u(6.))
                    .px(u(10.))
                    .py(u(6.))
                    .border_t_1()
                    .border_color(t.border)
                    .text_size(u(12.))
                    .text_color(color)
                    .child(icon(if *warn { "circle-alert" } else { "check" }, 12., color))
                    .child(div().min_w_0().truncate().child(text.clone()))
            }))
    }

    fn line_rows(&mut self, range: Range<usize>, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = cx.global::<Theme>().clone();
        let Some(Body::Text { doc, lang, .. }) = self.file.as_ref().map(|f| &f.body) else { return Vec::new() };
        let (doc, lang) = (doc.clone(), *lang);
        let row = u(self.row_units());
        let gutter = u(self.gutter_units(doc.lines.len()));
        let size = u(self.font_size);
        let find = self.find.as_ref().map(|f| (f.matches.clone(), f.current));
        let _ = window;
        range
            .filter(|&i| i < doc.lines.len())
            .map(|i| {
                let line = &doc.lines[i];
                let mut layers: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
                if let Some(lang) = lang {
                    for (r, tok) in self.line_tokens(&doc, lang, i) {
                        let color = match tok {
                            Token::Keyword => t.info,
                            Token::String => t.ok,
                            Token::Comment => t.muted,
                            Token::Number => t.warn,
                        };
                        layers.push((r, HighlightStyle { color: Some(color), font_style: matches!(tok, Token::Comment).then_some(gpui::FontStyle::Italic), ..Default::default() }));
                    }
                }
                if let Some((matches, current)) = &find {
                    let from = matches.partition_point(|(l, _)| *l < i);
                    for (k, (_, r)) in matches[from..].iter().take_while(|(l, _)| *l == i).enumerate() {
                        let bg = if from + k == *current { t.accent.opacity(0.55) } else { t.warn.opacity(0.3) };
                        layers.push((r.clone(), HighlightStyle { background_color: Some(bg), ..Default::default() }));
                    }
                }
                if let Some((a, b)) = self.sel {
                    if let Some(r) = doc.selected_in(i, a, b).filter(|r| r.start < r.end) {
                        layers.push((r, HighlightStyle { background_color: Some(t.selection), ..Default::default() }));
                    }
                }
                let spans = segments(&layers, |a, b| a.highlight(*b));
                let selected_empty = line.is_empty() && self.sel.is_some_and(|(a, b)| doc.selected_in(i, a, b).is_some());
                div()
                    .h(row)
                    .flex()
                    .items_center()
                    .whitespace_nowrap()
                    .child(div().w(gutter).flex_none().pr(u(14.)).flex().justify_end().text_color(t.subtle).child((i + 1).to_string()))
                    .child(if line.is_empty() {
                        div().w(u(self.font_size * 0.6)).h_full().when(selected_empty, |d| d.bg(t.selection)).into_any_element()
                    } else {
                        StyledText::new(SharedString::from(line.clone())).with_highlights(spans).into_any_element()
                    })
                    .text_size(size)
                    .into_any_element()
            })
            .collect()
    }

    fn viewer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.global::<Theme>().clone();
        let Some(file) = self.file.as_ref() else {
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_size(u(13.))
                .text_color(t.muted)
                .child(crate::actions::key_label("Pick a file to view it. Mod+P finds one by name."))
                .into_any_element();
        };
        let path = file.path.clone();
        let size = match &file.body {
            Body::NotShown { size, .. } => Some(*size),
            _ => file.size,
        };
        let is_md = matches!(&file.body, Body::Text { markdown: Some(_), .. });
        let is_text = matches!(&file.body, Body::Text { .. });
        let copied = self.copied.is_some_and(|c| c.elapsed() < Duration::from_millis(1300));
        let head = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(u(6.))
            .h(u(34.))
            .px(u(8.))
            .border_b_1()
            .border_color(t.border)
            .text_size(u(12.))
            .child(
                icon_btn("files-tree-toggle", if self.tree_hidden { "panel-left-open" } else { "panel-left-close" }, 24., 14., cx)
                    .tooltip(crate::ui::tip(if self.tree_hidden { "Show the tree" } else { "Hide the tree" }))
                    .on_click(cx.listener(|this, _, w, cx| this.on_toggle_tree(&ToggleTree, w, cx))),
            )
            .child(div().flex_1().min_w_0().truncate().text_color(t.text).child(path.clone()))
            .when(copied, |d| d.child(div().text_color(t.ok).child("Copied")))
            .children(size.map(|s| div().flex_none().text_color(t.muted).child(size_label(s))))
            .when(is_md, |d| {
                let preview = self.preview;
                d.child(
                    button("files-md", if preview { "Source" } else { "Preview" }, Kind::Plain, cx)
                        .on_click(cx.listener(|this, _, w, cx| this.on_toggle_preview(&TogglePreview, w, cx))),
                )
            })
            .when(is_text, |d| d.child(icon_btn("files-find", "search", 24., 14., cx).on_click(cx.listener(|this, _, w, cx| this.on_find(&FindInFile, w, cx)))))
            .child(icon_btn("files-close", "x", 24., 14., cx).on_click(cx.listener(|this, _, w, cx| {
                this.file = None;
                this.find = None;
                this.line_bar = None;
                // The tree is then all the panel shows.
                this.tree_hidden = false;
                window_focus(&this.focus, w, cx);
                cx.notify();
            })));
        let body: AnyElement = match &file.body {
            Body::Loading => note(&t, "Loading…"),
            Body::Failed(msg) => note(&t, msg),
            Body::NotShown { reason, size } => note(
                &t,
                &match reason.as_str() {
                    "binary" => format!("Binary file, {}: not shown.", size_label(*size)),
                    "too-large" => format!("Too large to show here ({}; files up to 4 MB are shown).", size_label(*size)),
                    _ => "Not a regular file: not shown.".to_string(),
                },
            ),
            Body::Sensitive => div()
                .size_full()
                .flex()
                .flex_col()
                .gap(u(10.))
                .items_center()
                .justify_center()
                .text_size(u(13.))
                .text_color(t.muted)
                .child(icon("eye-off", 20., t.muted))
                .child("This file usually holds secrets (keys, passwords), so it is hidden.")
                .child(button("files-reveal", "Show it", Kind::Plain, cx).on_click(cx.listener(move |this, _, _, cx| {
                    let p = path.clone();
                    this.open_file(p, true, cx);
                })))
                .into_any_element(),
            Body::Image(image) => div()
                .id("files-image")
                .size_full()
                .overflow_scroll()
                .p(u(16.))
                .flex()
                .items_center()
                .justify_center()
                .bg(t.term_bg)
                .child(img(ImageSource::Image(image.clone())).max_w_full().max_h_full())
                .into_any_element(),
            Body::Text { markdown: Some(md), .. } if self.preview => {
                let style = markdown::Style { theme: t.clone(), mono: self.mono.clone(), size: 14., sel: self.md_sel.clone() };
                self.md_sel.update(cx, |s, _| s.begin_frame());
                div()
                    .id("files-md")
                    .size_full()
                    .overflow_y_scroll()
                    .px(u(24.))
                    .py(u(16.))
                    .flex()
                    .flex_col()
                    .gap(u(10.))
                    .text_size(u(14.))
                    .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| {
                        if this.md_sel.update(cx, |s, _| s.drag_to(ev.position)) {
                            cx.notify();
                        }
                    }))
                    .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| this.md_mouse_up(cx)))
                    .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, _, cx| this.md_mouse_up(cx)))
                    .children(markdown::render(md, &style, "files-md", None))
                    .into_any_element()
            }
            Body::Text { doc, .. } => {
                self.row_px_cached = window.rem_size() * (self.row_units() / 16.);
                let widest = doc.widest;
                let n = doc.lines.len();
                div()
                    .id("files-text")
                    .key_context("FileText")
                    .track_focus(&self.text_focus)
                    .on_action(cx.listener(Self::on_copy))
                    .on_action(cx.listener(Self::on_select_all))
                    .size_full()
                    .min_h_0()
                    .font_family(self.mono.clone())
                    .bg(t.term_bg)
                    .cursor_text()
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, ev: &MouseDownEvent, w, cx| this.text_mouse_down(ev, w, cx)))
                    .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, w, cx| this.text_mouse_move(ev, w, cx)))
                    .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| this.text_mouse_up(cx)))
                    .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, _, cx| this.text_mouse_up(cx)))
                    .child(
                        uniform_list("files-lines", n, cx.processor(|this, range, window, cx| this.line_rows(range, window, cx)))
                            .track_scroll(&self.doc_scroll)
                            .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
                            .with_width_from_item(Some(widest))
                            .size_full()
                            .py(u(4.)),
                    )
                    .into_any_element()
            }
        };
        div()
            .id("files-viewer")
            .track_focus(&self.view_focus)
            .flex()
            .flex_col()
            .size_full()
            .min_w_0()
            .child(head)
            .children(self.find_bar(cx))
            .children(self.line_bar_view(cx))
            .child(div().flex_1().min_h_0().child(body))
            .into_any_element()
    }

    fn md_mouse_up(&mut self, cx: &mut Context<Self>) {
        let (link, selected) = self.md_sel.update(cx, |s, _| s.end_gesture());
        if let Some(crate::links::Target::Web(url)) = link.and_then(|l| l.target()) {
            cx.open_url(&url);
        }
        if let Some(text) = selected.filter(|t| self.copy_on_select && !t.is_empty()) {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            self.copied = Some(Instant::now());
        }
        cx.notify();
    }

    fn find_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let f = self.find.as_ref()?;
        if !self.showing_source() {
            return None;
        }
        let t = cx.global::<Theme>().clone();
        let count = match f.matches.len() {
            0 => "No results".to_string(),
            n if n >= FIND_CAP => format!("{} of {}+", f.current + 1, n),
            n => format!("{} of {}", f.current + 1, n),
        };
        Some(
            div()
                .key_context("FindBar")
                .on_action(cx.listener(Self::on_find_prev))
                .flex()
                .flex_none()
                .items_center()
                .gap(u(6.))
                .px(u(8.))
                .py(u(4.))
                .border_b_1()
                .border_color(t.border)
                .child(icon("search", 13., t.muted))
                .child(div().flex_1().min_w_0().child(f.input.clone()))
                .child(div().text_size(u(12.)).text_color(t.muted).child(count))
                .child(icon_button("find-prev", "↑", cx).on_click(cx.listener(|this, _, _, cx| this.find_step(false, cx))))
                .child(icon_button("find-next", "↓", cx).on_click(cx.listener(|this, _, _, cx| this.find_step(true, cx))))
                .child(icon_btn("find-close", "x", 22., 12., cx).on_click(cx.listener(|this, _, w, cx| {
                    this.find = None;
                    window_focus(&this.text_focus, w, cx);
                    cx.notify();
                })))
                .into_any_element(),
        )
    }

    /// Go to line's box (Ctrl+G), under the file's bar.
    fn line_bar_view(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let input = self.line_bar.as_ref()?;
        if !self.showing_source() {
            return None;
        }
        let t = cx.global::<Theme>().clone();
        Some(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(u(6.))
                .px(u(8.))
                .py(u(4.))
                .border_b_1()
                .border_color(t.border)
                .child(icon("arrow-down", 13., t.muted))
                .child(div().flex_1().min_w_0().child(input.clone()))
                .child(icon_btn("line-close", "x", 22., 12., cx).on_click(cx.listener(|this, _, w, cx| {
                    this.line_bar = None;
                    window_focus(&this.text_focus, w, cx);
                    cx.notify();
                })))
                .into_any_element(),
        )
    }

    fn goto_panel(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let g = self.goto.as_ref()?;
        let t = cx.global::<Theme>().clone();
        let rows = g.results.iter().enumerate().map(|(i, r)| {
            let path = r.path.clone();
            let (dir, name) = match path.rsplit_once('/') {
                Some((d, n)) => (d.to_string(), n.to_string()),
                None => (String::new(), path.clone()),
            };
            div()
                .id(("goto-row", i))
                .flex()
                .items_center()
                .gap(u(8.))
                .px(u(10.))
                .py(u(5.))
                .rounded(u(6.))
                .text_size(u(13.))
                .cursor_pointer()
                .when(i == g.at, |d| d.bg(t.selected))
                .hover(|s| s.bg(t.hover))
                .child(icon(row_icon(&Row { path: path.clone(), name: name.clone(), depth: 0, kind: RowKind::File, sensitive: false }), 14., t.muted))
                .child(div().flex_none().child(name))
                .child(div().min_w_0().truncate().text_size(u(12.)).text_color(t.muted).child(dir))
                .when(r.ignored, |d| d.child(div().text_size(u(11.)).text_color(t.subtle).child("ignored")))
                .on_click(cx.listener(move |this, _, w, cx| this.goto_pick(path.clone(), w, cx)))
        });
        Some(
            div()
                .id("goto-backdrop")
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .justify_center()
                .pt(u(48.))
                .bg(t.overlay)
                .on_mouse_down(MouseButton::Left, cx.listener(|this, _, w, cx| {
                    this.goto = None;
                    window_focus(&this.focus, w, cx);
                    cx.notify();
                }))
                .child(
                    div()
                        .id("goto")
                        .key_context("QuickOpen")
                        .on_action(cx.listener(|this, _: &TreeUp, _, cx| this.goto_move(false, cx)))
                        .on_action(cx.listener(|this, _: &TreeDown, _, cx| this.goto_move(true, cx)))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .w(u(520.))
                        .max_w(relative(0.94))
                        .max_h(u(440.))
                        .flex()
                        .flex_col()
                        .gap(u(4.))
                        .p(u(8.))
                        .rounded(u(10.))
                        .border_1()
                        .border_color(t.border_strong)
                        .bg(t.raised)
                        .shadow_lg()
                        .child(crate::text_input::clearable("goto-clear", &g.input, cx))
                        .children(g.status.clone().map(|s| div().px(u(10.)).py(u(4.)).text_size(u(12.)).text_color(t.muted).child(s)))
                        .child(div().id("goto-list").flex_1().min_h_0().overflow_y_scroll().flex().flex_col().children(rows)),
                )
                .into_any_element(),
        )
    }
}

fn note(t: &Theme, msg: &str) -> AnyElement {
    div().size_full().flex().items_center().justify_center().p(u(16.)).text_size(u(13.)).text_color(t.muted).child(msg.to_string()).into_any_element()
}

fn window_focus(h: &FocusHandle, window: &mut Window, cx: &mut App) {
    window.focus(h, cx);
}

impl Render for FilesView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.global::<Theme>().clone();
        let show_file = self.file.is_some();
        let show_tree = !show_file || !self.tree_hidden;
        let header = self.header(cx);
        let tree = self.tree_column(cx);
        let viewer = show_file.then(|| self.viewer(window, cx));
        div()
            .key_context("FilesView")
            .on_action(cx.listener(Self::on_quick_open))
            .on_action(cx.listener(Self::on_find))
            .on_action(cx.listener(Self::on_find_next))
            .on_action(cx.listener(Self::on_find_prev))
            .on_action(cx.listener(Self::on_close_find))
            .on_action(cx.listener(Self::on_goto_line))
            .on_action(cx.listener(Self::on_focus_tree))
            .on_action(cx.listener(Self::on_toggle_tree))
            .on_action(cx.listener(Self::on_toggle_preview))
            .on_action(cx.listener(Self::on_back))
            .on_action(cx.listener(Self::on_forward))
            .on_action(cx.listener(Self::on_copy_path))
            .on_action(cx.listener(Self::on_copy_relative_path))
            .on_action(cx.listener(Self::on_open_in_editor))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(t.side_bg)
            .text_color(t.text)
            .child(header)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .when(show_tree, |d| {
                        d.child(
                            div()
                                .h_full()
                                .when(show_file, |d| d.w(u(250.)).flex_none().border_r_1().border_color(t.border))
                                .when(!show_file, |d| d.flex_1().min_w_0())
                                .child(tree),
                        )
                    })
                    .children(viewer.map(|v| div().flex_1().min_w_0().h_full().child(v))),
            )
            .children(self.places_menu(cx))
            .children(self.goto_panel(cx))
            .children(self.row_menu_view(cx))
    }
}

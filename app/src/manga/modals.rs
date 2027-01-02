//! Metadata override editor, ComicInfo.xml writer, confirm guards, and full-screen cover overlay.

use super::*;

impl MangaView {
    pub(super) fn open_edit_override(&mut self, cx: &mut Context<Self>) {
        // Refresh override cover existence off the UI thread so slow/offline paths cannot stall click response.
        let paths: Vec<((String, String), String)> = self
            .store
            .read(cx)
            .all_overrides()
            .iter()
            .filter_map(|(k, ov)| {
                let p = ov.cover_path.trim();
                (!p.is_empty()).then(|| (k.clone(), p.to_string()))
            })
            .collect();
        let store = self.store.clone();
        cx.spawn(async move |_, cx| {
            let exists_map: std::collections::HashMap<(String, String), bool> = cx
                .background_executor()
                .spawn(async move {
                    paths
                        .into_iter()
                        .map(|(k, p)| (k, std::path::Path::new(&p).is_file()))
                        .collect()
                })
                .await;
            store.update(cx, |s, cx| s.apply_override_cover_exists(exists_map, cx));
        })
        .detach();
        let local_info = self.folder.as_ref().and_then(|f| crate::local::read_comic_info(&f.dir));
        let ov = self.store.read(cx).override_for(&self.source.id, self.url()).cloned().unwrap_or_default();
        let seed = |ov_val: String, xml_val: Option<&str>| {
            if !ov_val.trim().is_empty() { ov_val } else { xml_val.unwrap_or_default().to_string() }
        };
        self.ov_title.update(cx, |i, cx| i.set_text(seed(ov.title, local_info.as_ref().and_then(|x| x.title.as_deref())), cx));
        self.ov_author.update(cx, |i, cx| i.set_text(seed(ov.author, local_info.as_ref().and_then(|x| x.author.as_deref())), cx));
        self.ov_artist.update(cx, |i, cx| i.set_text(seed(ov.artist, local_info.as_ref().and_then(|x| x.artist.as_deref())), cx));
        self.ov_genre.update(cx, |i, cx| i.set_text(seed(ov.genre, local_info.as_ref().and_then(|x| x.genre.as_deref())), cx));
        self.ov_desc.update(cx, |i, cx| i.set_text(seed(ov.description, local_info.as_ref().and_then(|x| x.summary.as_deref())), cx));
        self.ov_cover.update(cx, |i, cx| i.set_text(ov.cover_path, cx));
        self.ov_status = ov.status.or_else(|| local_info.as_ref().and_then(|x| x.status));
        self.ov_notes.update(cx, |i, cx| i.set_text(ov.notes, cx));
        self.ov_note = None;
        self.ov_pending_cover = None;
        if let Some(parsed) = local_info {
            self.ov_year.update(cx, |i, cx| i.set_text(parsed.year.map_or_else(String::new, |v| v.to_string()), cx));
            self.ov_month.update(cx, |i, cx| i.set_text(parsed.month.map_or_else(String::new, |v| v.to_string()), cx));
            self.ov_day.update(cx, |i, cx| i.set_text(parsed.day.map_or_else(String::new, |v| v.to_string()), cx));
        } else {
            self.ov_year.update(cx, |i, cx| i.clear(cx));
            self.ov_month.update(cx, |i, cx| i.clear(cx));
            self.ov_day.update(cx, |i, cx| i.clear(cx));
        }
        self.confirm_action = None;
        self.confirm_task = None;
        self.edit_open = true;
        cx.notify();
    }

    pub(super) fn arm_confirm(&mut self, action: String, cx: &mut Context<Self>) {
        let key = action.clone();
        self.confirm_action = Some(action);
        self.confirm_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(crate::ui::CONFIRM_FOR).await;
            let _ = this.update(cx, |this, cx| {
                if this.confirm_action.as_deref() == Some(key.as_str()) {
                    this.confirm_action = None;
                    this.confirm_task = None;
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    pub(super) fn arm_merge_confirm(&mut self, key: (String, String), cx: &mut Context<Self>) {
        self.merge_confirm = Some(key.clone());
        self.merge_confirm_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(crate::ui::CONFIRM_FOR).await;
            let _ = this.update(cx, |this, cx| {
                if this.merge_confirm.as_ref() == Some(&key) {
                    this.merge_confirm = None;
                    this.merge_confirm_task = None;
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    pub(super) fn pick_cover_image(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose cover image".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let is_local_dir = this.read_with(cx, |this, _| this.folder.is_some()).ok().unwrap_or(false);
            let outcome: Result<(Vec<u8>, &'static str, std::path::PathBuf), String> = cx
                .background_executor()
                .spawn(async move {
                    let (bytes, ext) = crate::local::read_validated_cover(&path)?;
                    Ok((bytes, ext, path))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                match outcome {
                    Ok((bytes, ext, path)) => {
                        this.ov_cover.update(cx, |i, cx| i.set_text(path.to_string_lossy().into_owned(), cx));
                        if is_local_dir {
                            // Stage validated bytes until Save so Cancel leaves existing cover.* untouched.
                            this.ov_pending_cover = Some((bytes, ext, path));
                            this.ov_note = Some((format!("Validated {ext} cover. Click Save to replace cover.{ext}."), false));
                        } else {
                            this.ov_pending_cover = None;
                            this.ov_note = Some((format!("Validated {ext} image. Click Save to apply."), false));
                        }
                    }
                    Err(e) => {
                        this.ov_note = Some((format!("Invalid cover image: {e}"), true));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn save_local_comic_info(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        let Some(dir) = self.folder.as_ref().map(|f| f.dir.clone()) else { return Ok(()) };
        let opt_txt = |s: &Entity<TextInput>, cx: &gpui::App| {
            let t = s.read(cx).text.trim().to_string();
            (!t.is_empty()).then_some(t)
        };
        let parse_opt_num = |s: &Entity<TextInput>, label: &str, cx: &gpui::App| -> Result<Option<i64>, String> {
            let raw = s.read(cx).text.trim();
            if raw.is_empty() {
                return Ok(None);
            }
            raw.parse::<i64>()
                .map(Some)
                .map_err(|_| format!("{label} must be a whole number."))
        };
        let (year, month, day) = match (
            parse_opt_num(&self.ov_year, "Year", cx),
            parse_opt_num(&self.ov_month, "Month", cx),
            parse_opt_num(&self.ov_day, "Day", cx),
        ) {
            (Ok(y), Ok(m), Ok(d)) => (y, m, d),
            (Err(e), _, _) | (_, Err(e), _) | (_, _, Err(e)) => {
                self.ov_note = Some((e.clone(), true));
                cx.notify();
                return Err(e);
            }
        };
        if let Err(e) = crate::local::validate_date(year, month, day) {
            self.ov_note = Some((e.clone(), true));
            cx.notify();
            return Err(e);
        }
        let info = crate::local::ComicInfo {
            title: opt_txt(&self.ov_title, cx).or_else(|| Some(self.title())),
            chapter_title: None,
            author: opt_txt(&self.ov_author, cx),
            artist: opt_txt(&self.ov_artist, cx),
            summary: opt_txt(&self.ov_desc, cx),
            genre: opt_txt(&self.ov_genre, cx),
            manga: None,
            status: self.ov_status,
            number: None,
            scanlator: None,
            year,
            month,
            day,
        };
        match crate::local::write_comic_info(&dir, &info) {
            Ok(p) => {
                self.ov_note = Some((format!("Saved {}", p.file_name().unwrap_or_default().to_string_lossy()), false));
                cx.notify();
                Ok(())
            }
            Err(e) => {
                let msg = format!("Couldn't save ComicInfo.xml: {e}");
                self.ov_note = Some((msg.clone(), true));
                cx.notify();
                Err(msg)
            }
        }
    }

    pub(super) fn save_override(&mut self, cx: &mut Context<Self>) {
        if self.folder.is_some()
            && self.save_local_comic_info(cx).is_err()
        {
            return;
        }
        let mut ov = self.store.read(cx).override_for(&self.source.id, self.url()).cloned().unwrap_or_default();
        if let (Some(dir), Some((bytes, ext, src_path))) =
            (self.folder.as_ref().map(|f| f.dir.clone()), self.ov_pending_cover.take())
        {
            match crate::local::save_custom_cover_bytes(&dir, &bytes, ext, Some(&src_path)) {
                Ok(dest) => {
                    if let Some(f) = &mut self.folder {
                        f.key = local_key(&dir);
                    }
                    let dest_str = dest.to_string_lossy().into_owned();
                    self.ov_cover.update(cx, |i, cx| i.set_text(dest_str, cx));
                }
                Err(e) => {
                    self.ov_pending_cover = Some((bytes, ext, src_path));
                    self.ov_note = Some((format!("Couldn't save local cover: {e}"), true));
                    return cx.notify();
                }
            }
        }
        ov.title = self.ov_title.read(cx).text.trim().to_string();
        ov.author = self.ov_author.read(cx).text.trim().to_string();
        ov.artist = self.ov_artist.read(cx).text.trim().to_string();
        ov.genre = self.ov_genre.read(cx).text.trim().to_string();
        ov.description = self.ov_desc.read(cx).text.trim().to_string();
        ov.cover_path = self.ov_cover.read(cx).text.trim().to_string();
        ov.status = self.ov_status;
        ov.notes = self.ov_notes.read(cx).text.trim().to_string();
        let (src, url) = (self.source.id.clone(), self.url().to_string());
        self.store.update(cx, |s, cx| s.set_override(&src, &url, ov, cx));
        self.cover_rev = self.cover_rev.wrapping_add(1);
        self.desc_open = false;
        self.desc_full.set(0.);
        self.edit_open = false;
        self.ov_note = None;
        self.ov_pending_cover = None;
        self.confirm_action = None;
        self.confirm_task = None;
        cx.notify();
    }


    pub(super) fn blurred_cover(&mut self, cover: Arc<gpui::RenderImage>, cx: &mut Context<Self>) -> Option<Arc<gpui::RenderImage>> {
        if !self.backdrop.as_ref().is_some_and(|(from, _)| Arc::ptr_eq(from, &cover)) {
            let blurred = crate::images::blurred(&cover)?;
            if let Some((_, old)) = self.backdrop.replace((cover, blurred)) {
                // Deferred so this window frees it too.
                cx.defer(|cx| crate::drop_images(cx, None, vec![old]));
            }
        }
        self.backdrop.as_ref().map(|(_, blurred)| blurred.clone())
    }

    pub(super) fn open_cover(&mut self, thumb: Arc<gpui::RenderImage>, cx: &mut Context<Self>) {
        self.zoom_gen = self.zoom_gen.wrapping_add(1);
        let zgen = self.zoom_gen;
        let custom_cover = self.store.read(cx).override_cover(&self.source.id, self.url());
        let url = self.manga["thumbnailUrl"].as_str().map(str::to_string);
        let source = self.source.installed.then(|| self.source.clone());
        cx.spawn(async move |this, cx| {
            let picture = match custom_cover {
                Some(path) => crate::covers::load_full_file(cx, path).await,
                None => match url {
                    Some(url) => crate::covers::load_full(source.as_ref(), cx, &url).await,
                    None => None,
                },
            };
            let _ = this.update(cx, |this, cx| {
                let large = picture.and_then(|p| p.first().cloned());
                let full = large.is_some();
                if this.zoom_gen != zgen {
                    if let Some(img) = large {
                        crate::drop_images(cx, None, vec![img]);
                    }
                    return;
                }
                if let Some(prev) = this.zoom.replace(Zoom { image: large.unwrap_or(thumb), full, closing: false })
                    && prev.full
                {
                    crate::drop_images(cx, None, vec![prev.image]);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn close_cover(&mut self, cx: &mut Context<Self>) {
        let Some(zoom) = self.zoom.as_mut().filter(|z| !z.closing) else { return };
        zoom.closing = true;
        self.zoom_gen = self.zoom_gen.wrapping_add(1);
        let zgen = self.zoom_gen;
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(ZOOM_OUT).await;
            let _ = this.update(cx, |this, cx| {
                if this.zoom_gen != zgen {
                    return;
                }
                if let Some(zoom) = this.zoom.take() {
                    if zoom.full {
                        crate::drop_images(cx, None, vec![zoom.image]);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The large cover, growing out of the small one.
    pub(super) fn cover_overlay(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let zoom = self.zoom.as_ref()?;
        let view = crate::titlebar::viewport(window);
        let (vw, vh) = (f32::from(view.width), f32::from(view.height));
        let size = zoom.image.size(0);
        let aspect = u32::from(size.width) as f32 / u32::from(size.height).max(1) as f32;
        let h = (vh * 0.86).min(vw * 0.9 / aspect);
        let w = h * aspect;
        let (image, closing, thumb) = (zoom.image.clone(), zoom.closing, self.thumb_at.clone());
        let (name, time) = if closing { ("cover-out", ZOOM_OUT) } else { ("cover-in", ZOOM_IN) };
        let overlay = div()
            .id("cover-zoom")
            .relative()
            .w(view.width)
            .h(view.height)
            .occlude()
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| this.close_cover(cx)))
            .with_animation(name, Animation::new(time), move |d, t| {
                // 0 is the small cover and 1 is fully open.
                let open = if closing { 1. - gpui::ease_in_out(t) } else { gpui::ease_in_out(t) };
                let from = thumb.get();
                let lerp = |a: f32, b: f32, p: f32| a + (b - a) * p;
                let cw = lerp(f32::from(from.size.width), w, open);
                let ch = lerp(f32::from(from.size.height), h, open);
                let x = lerp(f32::from(from.center().x), vw / 2., open) - cw / 2.;
                let y = lerp(f32::from(from.center().y), vh / 2., open) - ch / 2.;
                d.bg(gpui::rgba((open * 225.) as u32)).child(
                    div()
                        .absolute()
                        .left(px(x))
                        .top(px(y))
                        .w(px(cw))
                        .h(px(ch))
                        .child(img(image.clone()).size_full().rounded(px(lerp(4., 10., open) * crate::design::resolved().radius_scale)).object_fit(ObjectFit::Cover)),
                )
            });
        Some(gpui::deferred(gpui::anchored().position(point(px(0.), px(0.))).child(overlay)).with_priority(4).into_any_element())
    }

}

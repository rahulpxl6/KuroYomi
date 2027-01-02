use super::super::primitives::*;
use super::super::schema;
use super::super::*;

impl Settings {
    // -------------------------------------------------------------------------
    // Page 3: Reader
    // -------------------------------------------------------------------------
    pub(in crate::settings) fn page_reader(&mut self, _cx: &mut Context<Self>) -> Vec<gpui::Div> {
        let prefs = self.store.read(_cx).prefs().clone();
        let paged_mode = !prefs.vertical_reader;
        let double = prefs.double_page;
        let layout_auto = prefs.reader_page_layout == "auto";
        let current_mode = (prefs.vertical_reader, prefs.right_to_left && !prefs.vertical_reader);

        let reading = row(
            "Reading mode",
            if paged_mode {
                "Paged options appear across the sections below alongside shared settings. Press V in the reader to switch to Vertical."
            } else {
                "Vertical/webtoon options appear across the sections below alongside shared settings. Press V in the reader to switch to Paged."
            },
            choice_group(
                [("mode-ltr", "Left to right", (false, false)), ("mode-rtl", "Right to left", (false, true)), ("mode-vertical", "Vertical", (true, false))]
                    .into_iter()
                    .map(|(id, lbl, val)| {
                        let store = self.store.clone();
                        choice_item(id, lbl, current_mode == val)
                            .on_click(move |_, _, cx| {
                                store.update(cx, |s, cx| {
                                    s.edit_prefs(cx, |p| {
                                        p.vertical_reader = val.0;
                                        if !val.0 {
                                            p.right_to_left = val.1;
                                        }
                                    })
                                })
                            })
                            .into_any_element()
                    })
                    .collect(),
            ),
        );
        let auto_webtoon = self.toggle_row(
            "auto-webtoon-sw",
            "Auto webtoon mode",
            "Open long-strip and webtoon series vertically unless a custom layout is saved.",
            prefs.auto_webtoon,
            |p, v| p.auto_webtoon = v,
        );
        let page_layout = row(
            "Page layout",
            "Show one page, two side by side, or switch automatically on wide windows. Press D in the reader.",
            choice_group(
                [("layout-single", "Single", false, false), ("layout-double", "Double", false, true), ("layout-auto", "Auto", true, false)]
                    .into_iter()
                    .map(|(id, lbl, auto, val)| {
                        let active = if auto { layout_auto } else { !layout_auto && double == val };
                        let store = self.store.clone();
                        choice_item(id, lbl, active)
                            .on_click(move |_, _, cx| {
                                store.update(cx, |s, cx| s.edit_prefs(cx, |p| {
                                    if auto {
                                        p.reader_page_layout = "auto".into();
                                    } else {
                                        p.reader_page_layout.clear();
                                        p.double_page = val;
                                    }
                                }))
                            })
                            .into_any_element()
                    })
                    .collect(),
            ),
        );
        let page_offset = self.toggle_row(
            "offset-sw",
            "Page offset",
            "Show the first page alone in double mode so spreads pair cleanly. Press O in the reader.",
            prefs.shift_pages,
            |p, v| p.shift_pages = v,
        );
        let invert_double_row = self.toggle_row(
            "inv-dbl-sw",
            "Invert double-page order",
            "Swap left and right pages in side-by-side spread mode.",
            prefs.reader_invert_double,
            |p, v| p.reader_invert_double = v,
        );
        let center_margin_row = row(
            "Double-page center margin",
            "Gutter spacing between side-by-side pages in spread mode.",
            choice_group(
                [(0u32, "Auto"), (8, "8px"), (16, "16px"), (24, "24px"), (32, "32px")]
                    .into_iter()
                    .map(|(v, lbl)| {
                        let store = self.store.clone();
                        choice_item(("cmargin", v as usize), lbl, prefs.reader_center_margin == v)
                            .on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_center_margin = v)))
                            .into_any_element()
                    })
                    .collect(),
            ),
        );
        let pure_double = paged_mode && double && !layout_auto;
        let center_margin_active = paged_mode && (double || layout_auto) && prefs.reader_center_margin > 0;
        let tap_zones_off = if paged_mode {
            prefs.reader_tap_zones == "none"
        } else {
            prefs.reader_vertical_tap_zones.is_empty()
        };
        let rotate_disabled = prefs.reader_split_wide || pure_double;
        let show_force_hseek = !paged_mode
            || crate::design::resolved().families.reader_empty == crate::design::Variant::D;

        let page_spacing = row(
            "Page spacing",
            if center_margin_active {
                "Overridden by center margin while in spread mode. Set Center margin to Auto or press G in the reader."
            } else {
                "Space between pages in double or vertical mode. Press G in the reader to cycle."
            },
            choice_group(
                crate::reader::PAGE_GAPS
                    .into_iter()
                    .map(|(v, lbl)| {
                        let store = self.store.clone();
                        choice_item(("page-gap", v as usize), lbl, prefs.page_gap == v)
                            .when(center_margin_active, |b| b.opacity(0.45))
                            .on_click(move |_, _, cx| {
                                store.update(cx, |s, cx| {
                                    s.edit_prefs(cx, |p| {
                                        p.page_gap = v;
                                        if center_margin_active {
                                            p.reader_center_margin = 0;
                                        }
                                    })
                                })
                            })
                            .into_any_element()
                    })
                    .collect(),
            ),
        );
        let split_row = if pure_double {
            row(
                "Split wide spreads",
                "Disabled in fixed Double page layout. Switch to Single or Auto to split wide scans.",
                div().child(ui::toggle_switch("split-sw", prefs.reader_split_wide, None).opacity(0.5)),
            )
            .opacity(0.6)
        } else {
            self.toggle_row(
                "split-sw",
                "Split wide spreads",
                "Split landscape double-page scans into two halves, respecting RTL/LTR.",
                prefs.reader_split_wide,
                |p, v| p.reader_split_wide = v,
            )
        };
        let rotate_row = if rotate_disabled {
            row(
                "Rotate wide pages",
                if prefs.reader_split_wide {
                    "Disabled while Split wide spreads is enabled."
                } else {
                    "Disabled in fixed Double page layout. Switch to Single or Auto to rotate wide scans."
                },
                div().child(ui::toggle_switch("rot-wide-sw", prefs.reader_rotate_wide, None).opacity(0.5)),
            )
            .opacity(0.6)
        } else {
            self.toggle_row(
                "rot-wide-sw",
                "Rotate wide pages",
                "Rotate landscape spreads 90° clockwise to fill narrow or portrait windows.",
                prefs.reader_rotate_wide,
                |p, v| p.reader_rotate_wide = v,
            )
        };
        let crop_row = self.toggle_row(
            "crop-sw",
            "Crop white/black borders",
            "Automatically trim uniform outer margins around manga pages.",
            prefs.reader_crop_borders,
            |p, v| p.reader_crop_borders = v,
        );

        let reader_bg = row(
            "Background color",
            "Canvas color behind pages. Auto samples the edge color of each page.",
            choice_group(
                crate::reader::READER_BGS
                    .into_iter()
                    .enumerate()
                    .map(|(i, (val, lbl))| {
                        let store = self.store.clone();
                        choice_item(("reader-bg", i), lbl, prefs.reader_bg == val)
                            .on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_bg = val.to_string())))
                            .into_any_element()
                    })
                    .collect(),
            ),
        );
        let reader_scale = row(
            "Image scaling",
            if pure_double {
                "Double-page spreads always fit side-by-side. Applies to single pages and Auto mode."
            } else {
                "How pages fit inside the window in paged mode."
            },
            choice_group(
                crate::reader::READER_SCALES
                    .into_iter()
                    .enumerate()
                    .map(|(i, (val, lbl))| {
                        let store = self.store.clone();
                        choice_item(("reader-scale", i), lbl, prefs.reader_scale == val)
                            .when(pure_double, |b| b.opacity(0.45))
                            .on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_scale = val.to_string())))
                            .into_any_element()
                    })
                    .collect(),
            ),
        )
        .when(pure_double, |d| d.opacity(0.65));
        let column_width = row(
            "Webtoon width",
            "Maximum page width in vertical scroll mode.",
            choice_group(
                crate::reader::COLUMN_WIDTHS
                    .into_iter()
                    .enumerate()
                    .map(|(i, (val, lbl))| {
                        let store = self.store.clone();
                        choice_item(("reader-col", i), lbl, prefs.reader_column_w == val)
                            .on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_column_w = val)))
                            .into_any_element()
                    })
                    .collect(),
            ),
        );
        let smart_scale_row = self.toggle_row(
            "smart-scale-sw",
            "Smart scale on wide screens",
            "Keep vertical manhwa columns balanced on ultrawide desktop monitors.",
            prefs.reader_smart_scale,
            |p, v| p.reader_smart_scale = v,
        );
        let side_pad_row = row(
            "Webtoon side padding",
            "Horizontal margin added around pages in vertical scroll mode.",
            choice_group(
                [0u32, 5, 10, 15, 20]
                    .into_iter()
                    .map(|n| {
                        let store = self.store.clone();
                        choice_item(("spad", n as usize), format!("{n}%"), prefs.reader_side_padding == n)
                            .on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_side_padding = n)))
                            .into_any_element()
                    })
                    .collect(),
            ),
        );
        let split_tall = self.toggle_row(
            "split-tall-sw",
            "Split tall webtoon images",
            "Use smaller image tiles in vertical mode for smoother rendering.",
            prefs.split_tall,
            |p, v| p.split_tall = v,
        );
        let bright_pct = if prefs.reader_brightness == 0 { 100 } else { prefs.reader_brightness.clamp(45, 100) };
        let store_br = self.store.clone();
        let reader_brightness = row(
            "Brightness",
            "Dims bright pages while reading.",
            div()
                .flex()
                .items_center()
                .gap(u(10.))
                .child(ui::range_slider(
                    "reader-bright-slider",
                    bright_pct as f32,
                    45.,
                    100.,
                    5.,
                    180.,
                    move |next, _, cx| {
                        let pct = next.round().clamp(45., 100.) as u32;
                        let stored = if pct >= 100 { 0 } else { pct };
                        store_br.update(cx, |s, cx| {
                            if s.prefs().reader_brightness != stored {
                                s.edit_prefs(cx, |p| p.reader_brightness = stored);
                            }
                        });
                    },
                ))
                .child(
                    div()
                        .w(u(40.))
                        .font_family(fonts::mono())
                        .text_size(u(12.))
                        .text_color(rgb(theme::body()))
                        .child(format!("{bright_pct}%")),
                ),
        );
        let reader_tint = row(
            "Color filter",
            "Warm eye-comfort overlay, grayscale, or inverted pages.",
            choice_group(
                crate::reader::READER_TINTS
                    .into_iter()
                    .enumerate()
                    .map(|(i, (val, lbl))| {
                        let store = self.store.clone();
                        choice_item(("reader-tint", i), lbl, prefs.reader_tint == val)
                            .on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_tint = val.to_string())))
                            .into_any_element()
                    })
                    .collect(),
            ),
        );
        let warm_eff = if prefs.reader_warm_strength == 0 { 28 } else { prefs.reader_warm_strength.clamp(10, 60) };
        let warm_row = (prefs.reader_tint == "warm").then(|| {
            let store_wm = self.store.clone();
            row(
                "Warm tint strength",
                "Intensity of the warm eye-comfort overlay.",
                div()
                    .flex()
                    .items_center()
                    .gap(u(10.))
                    .child(ui::range_slider(
                        "reader-warm-slider",
                        warm_eff as f32,
                        10.,
                        60.,
                        2.,
                        180.,
                        move |next, _, cx| {
                            let val = next.round().clamp(10., 60.) as u32;
                            store_wm.update(cx, |s, cx| {
                                if s.prefs().reader_warm_strength != val {
                                    s.edit_prefs(cx, |p| p.reader_warm_strength = val);
                                }
                            });
                        },
                    ))
                    .child(
                        div()
                            .w(u(40.))
                            .font_family(fonts::mono())
                            .text_size(u(12.))
                            .text_color(rgb(theme::body()))
                            .child(format!("{warm_eff}%")),
                    ),
            )
        });

        let tap_zones = row(
            "Tap zones",
            "How clicks turn pages. Kindle puts Next on the larger lower area (mirrored in RTL); Off leaves only keys and scroll.",
            choice_group(
                crate::reader::TAP_ZONES
                    .into_iter()
                    .enumerate()
                    .map(|(i, (val, lbl))| {
                        let store = self.store.clone();
                        choice_item(("reader-zones", i), lbl, prefs.reader_tap_zones == val)
                            .on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_tap_zones = val.to_string())))
                            .into_any_element()
                    })
                    .collect(),
            ),
        );
        let v_tap_row = row(
            "Vertical tap zones",
            "Optional click zones for scrolling up/down in vertical mode.",
            choice_group(
                [("", "Off"), ("standard", "Standard"), ("kindle", "Kindle")]
                    .into_iter()
                    .map(|(val, lbl)| {
                        let store = self.store.clone();
                        choice_item(SharedString::from(format!("vtz-set-{lbl}")), lbl, prefs.reader_vertical_tap_zones == val)
                            .on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_vertical_tap_zones = val.to_string())))
                            .into_any_element()
                    })
                    .collect(),
            ),
        );
        let tap_inv_row = if tap_zones_off {
            row(
                "Invert tap zones",
                "Turn on tap zones above to invert click directions.",
                div().child(ui::toggle_switch("tinv-sw", prefs.reader_tap_invert, None).opacity(0.5)),
            )
            .opacity(0.6)
        } else {
            self.toggle_row("tinv-sw", "Invert tap zones", "Swap Prev and Next click directions in both modes.", prefs.reader_tap_invert, |p, v| p.reader_tap_invert = v)
        };
        let tap_sml_row = if tap_zones_off {
            row(
                "Smaller tap zones",
                "Turn on tap zones above to adjust zone sizes.",
                div().child(ui::toggle_switch("tsml-sw", prefs.reader_tap_smaller, None).opacity(0.5)),
            )
            .opacity(0.6)
        } else {
            self.toggle_row("tsml-sw", "Smaller tap zones", "Shrink outer turn/scroll edges and enlarge the center Menu area.", prefs.reader_tap_smaller, |p, v| p.reader_tap_smaller = v)
        };
        let tap_overlay_row = if tap_zones_off {
            row(
                "Show tap zones overlay",
                "Turn on tap zones above to preview click zones.",
                div().child(ui::toggle_switch("tover-sw", prefs.reader_show_tap_zones, None).opacity(0.5)),
            )
            .opacity(0.6)
        } else {
            self.toggle_row("tover-sw", "Show tap zones overlay", "Show subtle guides for active click zones in the reader.", prefs.reader_show_tap_zones, |p, v| p.reader_show_tap_zones = v)
        };
        let zoom_start = normalize_zoom_start(&prefs.reader_zoom_start);
        let zoom_start_row = row(
            "Zoom start position",
            "Where oversized paged scans align initially.",
            choice_group(
                [("", "Fit"), ("top", "Top"), ("center", "Center")]
                    .into_iter()
                    .map(|(val, lbl)| {
                        let store = self.store.clone();
                        choice_item(SharedString::from(format!("zs-{lbl}")), lbl, zoom_start == val)
                            .on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_zoom_start = val.to_string())))
                            .into_any_element()
                    })
                    .collect(),
            ),
        );
        let keep_zoom_row = self.toggle_row("kz-sw", "Keep zoom across pages", "Preserve your current zoom level when turning pages.", prefs.reader_keep_zoom, |p, v| p.reader_keep_zoom = v);
        let zoom_in_lock_row = self.toggle_row("zin-sw", "Disable zoom in", "Prevent zooming pages above 100%.", prefs.reader_disable_zoom_in, |p, v| p.reader_disable_zoom_in = v);
        let zoom_out_lock_row = self.toggle_row("zout-sw", "Disable zoom out", "Prevent shrinking pages below 100%.", prefs.reader_disable_zoom_out, |p, v| p.reader_disable_zoom_out = v);
        let auto_scroll = row(
            "Auto-scroll speed",
            "Press A in vertical mode to start or pause hands-free scrolling.",
            choice_group(
                crate::reader::AUTO_SCROLL_SPEEDS
                    .into_iter()
                    .enumerate()
                    .map(|(i, (val, lbl))| {
                        let store = self.store.clone();
                        choice_item(("reader-speed", i), lbl, prefs.auto_scroll_speed == val)
                            .on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.auto_scroll_speed = val)))
                            .into_any_element()
                    })
                    .collect(),
            ),
        );
        let vzoom_row = self.toggle_row("vz-sw", "Disable vertical zoom", "Ignore accidental zoom keys while scrolling vertically.", prefs.reader_disable_vertical_zoom, |p, v| p.reader_disable_vertical_zoom = v);

        let preload_eff = if prefs.reader_preload == 0 {
            if paged_mode && !double && !layout_auto { 3 } else { 5 }
        } else {
            prefs.reader_preload
        };
        let preload_row = row(
            "Preload pages ahead",
            "Number of upcoming pages fetched in the background while reading.",
            choice_group(
                [2u32, 3, 5, 8]
                    .into_iter()
                    .map(|n| {
                        let store = self.store.clone();
                        choice_item(("pl", n as usize), n.to_string(), preload_eff == n)
                            .on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_preload = n)))
                            .into_any_element()
                    })
                    .collect(),
            ),
        );
        let aggressive = div()
            .when(prefs.incognito, |d| d.opacity(0.6))
            .child(if prefs.incognito {
                row(
                    "Aggressively load pages",
                    "Paused in Incognito — won't write pages to disk while Incognito is on.",
                    div().child(ui::toggle_switch("agg-pages-sw", prefs.aggressive_pages, None).opacity(0.55)),
                )
            } else {
                self.toggle_row(
                    "agg-pages-sw",
                    "Aggressively load pages",
                    "Cache the rest of the chapter after nearby pages load.",
                    prefs.aggressive_pages,
                    |p, v| p.aggressive_pages = v,
                )
            });
        let mark_eff = if prefs.reader_mark_read_pct == 0 { 100 } else { prefs.reader_mark_read_pct };
        let mark_pct_row = row(
            "Mark chapter read at",
            "Automatically mark a chapter read once you reach this percentage.",
            choice_group(
                [75u32, 90, 100]
                    .into_iter()
                    .map(|n| {
                        let store = self.store.clone();
                        choice_item(("mpct", n as usize), format!("{n}%"), mark_eff == n)
                            .on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_mark_read_pct = if n == 100 { 0 } else { n })))
                            .into_any_element()
                    })
                    .collect(),
            ),
        );
        let skip_row = row(
            "Skip chapters",
            "Automatically jump over read or filtered chapters when advancing.",
            div()
                .flex()
                .flex_wrap()
                .gap(u(6.))
                .child(ui::filter_chip_compact("sk-read", "Skip read", prefs.reader_skip_read).on_click({
                    let store = self.store.clone();
                    move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_skip_read = !p.reader_skip_read))
                }))
                .child(ui::filter_chip_compact("sk-filt", "Skip filtered", prefs.reader_skip_filtered).on_click({
                    let store = self.store.clone();
                    move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_skip_filtered = !p.reader_skip_filtered))
                })),
        );
        let skip_dups = self.toggle_row("skip-dups-sw", "Skip duplicate chapters", "Follow one scanlator per chapter number when moving through the series.", prefs.reader_skip_duplicates, |p, v| p.reader_skip_duplicates = v);
        let preserve_pos = self.toggle_row("preserve-pos-sw", "Preserve position on read", "Keep saved page progress when reopening chapters already marked read.", prefs.preserve_position_on_read, |p, v| p.preserve_position_on_read = v);
        let always_tr_row = self.toggle_row("alw-tr-sw", "Always show chapter transition", "Show chapter transition cards with adjacent page previews.", prefs.reader_always_transition, |p, v| p.reader_always_transition = v);
        let force_hseek_row = self.toggle_row(
            "hseek-sw",
            "Force horizontal seekbar",
            "Active in Vertical mode or Reader style D. Keep the page scrubber horizontal along the bottom.",
            prefs.reader_force_horizontal_seekbar,
            |p, v| p.reader_force_horizontal_seekbar = v,
        );
        let hidden_btns = prefs.reader_hidden_buttons.clone();
        let bottom_btns_row = row(
            "Reader bottom buttons",
            "Toggle optional toolbar controls. Navigation, chapters, and layout stay pinned. Auto-scroll only appears in Vertical mode.",
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(u(6.))
                .children([("bookmark", "Bookmark"), ("auto_scroll", "Auto-scroll"), ("zoom", "Zoom"), ("ocr", "OCR")].into_iter().map(|(k, lbl)| {
                    let shown = !hidden_btns.iter().any(|b| b == k);
                    let dim_as = k == "auto_scroll" && paged_mode;
                    let store = self.store.clone();
                    ui::filter_chip_compact(SharedString::from(format!("rbtn-{k}")), lbl, shown)
                        .when(dim_as, |b| b.opacity(0.45))
                        .on_click(move |_, _, cx| {
                            store.update(cx, |s, cx| s.edit_prefs(cx, |p| {
                                if let Some(pos) = p.reader_hidden_buttons.iter().position(|b| b == k) {
                                    p.reader_hidden_buttons.remove(pos);
                                } else {
                                    p.reader_hidden_buttons.push(k.into());
                                }
                            }));
                        })
                }))
                .when(!hidden_btns.is_empty(), |d| {
                    let store = self.store.clone();
                    d.child(ui::action_button_compact("rbtn-reset", "Reset", ButtonTone::Ghost).on_click(move |_, _, cx| {
                        store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_hidden_buttons.clear()));
                    }))
                }),
        );
        let reader_hud = self.toggle_row("hud-sw", "Page indicator HUD", "Show a minimal page number and progress pill while reading. Press H to toggle.", prefs.reader_hud, |p, v| p.reader_hud = v);
        let fullscreen = self.toggle_row("full-sw", "Fullscreen reader", "Enter fullscreen when opening a chapter and exit when closing. Press F or F11 to toggle.", prefs.reader_fullscreen, |p, v| p.reader_fullscreen = v);
        let ocr_lang_row = row(
            "OCR language",
            "Language pack used when pressing T / OCR in the reader for Japanese, Korean, or Chinese raws.",
            choice_group(
                [("", "Auto"), ("ja", "Japanese"), ("ko", "Korean"), ("zh-Hans", "Chinese (S)"), ("zh-Hant", "Chinese (T)"), ("en-US", "English")]
                    .into_iter()
                    .map(|(k, lbl)| {
                        let store = self.store.clone();
                        choice_item(SharedString::from(format!("ocr-lang-{k}")), lbl, prefs.ocr_lang == k)
                            .on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.ocr_lang = k.into())))
                            .into_any_element()
                    })
                    .collect(),
            ),
        );

        let layout_rows: Vec<gpui::Div> = [
            Some(self.tracked_row(schema::ids::RDR_MODE, reading)),
            Some(self.tracked_row(schema::ids::RDR_AUTO_WEBTOON, auto_webtoon)),
            paged_mode.then_some(self.tracked_row(schema::ids::RDR_PAGE_LAYOUT, page_layout)),
            (paged_mode && (double || layout_auto)).then_some(self.tracked_row(schema::ids::RDR_PAGE_OFFSET, page_offset)),
            (paged_mode && (double || layout_auto)).then_some(self.tracked_row(schema::ids::RDR_INVERT_DOUBLE, invert_double_row)),
            (paged_mode && (double || layout_auto)).then_some(self.tracked_row(schema::ids::RDR_CENTER_MARGIN, center_margin_row)),
            (!paged_mode || double || layout_auto).then_some(self.tracked_row(schema::ids::RDR_PAGE_SPACING, page_spacing)),
            Some(self.tracked_row(schema::ids::RDR_SPLIT_WIDE, split_row)),
            Some(self.tracked_row(schema::ids::RDR_ROTATE_WIDE, rotate_row)),
            Some(self.tracked_row(schema::ids::RDR_CROP_BORDERS, crop_row)),
        ]
        .into_iter()
        .flatten()
        .collect();

        let display_rows: Vec<gpui::Div> = [
            Some(self.tracked_row(schema::ids::RDR_BG, reader_bg)),
            paged_mode.then_some(self.tracked_row(schema::ids::RDR_SCALE, reader_scale)),
            (!paged_mode).then_some(self.tracked_row(schema::ids::RDR_WEBTOON_WIDTH, column_width)),
            (!paged_mode).then_some(self.tracked_row(schema::ids::RDR_SMART_SCALE, smart_scale_row)),
            (!paged_mode).then_some(self.tracked_row(schema::ids::RDR_SIDE_PAD, side_pad_row)),
            (!paged_mode).then_some(self.tracked_row(schema::ids::RDR_SPLIT_TALL, split_tall)),
            Some(self.tracked_row(schema::ids::RDR_BRIGHTNESS, reader_brightness)),
            Some(self.tracked_row(schema::ids::RDR_TINT, reader_tint)),
            warm_row.map(|r| self.tracked_row(schema::ids::RDR_WARM_STRENGTH, r)),
        ]
        .into_iter()
        .flatten()
        .collect();

        let nav_rows: Vec<gpui::Div> = [
            paged_mode.then_some(self.tracked_row(schema::ids::RDR_TAP_ZONES, tap_zones)),
            (!paged_mode).then_some(self.tracked_row(schema::ids::RDR_VTAP_ZONES, v_tap_row)),
            Some(self.tracked_row(schema::ids::RDR_TAP_INVERT, tap_inv_row)),
            Some(self.tracked_row(schema::ids::RDR_TAP_SMALLER, tap_sml_row)),
            Some(self.tracked_row(schema::ids::RDR_TAP_OVERLAY, tap_overlay_row)),
            paged_mode.then_some(self.tracked_row(schema::ids::RDR_ZOOM_START, zoom_start_row)),
            Some(self.tracked_row(schema::ids::RDR_KEEP_ZOOM, keep_zoom_row)),
            Some(self.tracked_row(schema::ids::RDR_DIS_ZOOM_IN, zoom_in_lock_row)),
            Some(self.tracked_row(schema::ids::RDR_DIS_ZOOM_OUT, zoom_out_lock_row)),
            (!paged_mode).then_some(self.tracked_row(schema::ids::RDR_AUTO_SCROLL, auto_scroll)),
            (!paged_mode).then_some(self.tracked_row(schema::ids::RDR_DIS_VZOOM, vzoom_row)),
        ]
        .into_iter()
        .flatten()
        .collect();

        let behavior_rows: Vec<gpui::Div> = [
            Some(self.tracked_row(schema::ids::RDR_PRELOAD, preload_row)),
            Some(self.tracked_row(schema::ids::RDR_AGGRESSIVE, aggressive)),
            Some(self.tracked_row(schema::ids::RDR_MARK_READ_PCT, mark_pct_row)),
            Some(self.tracked_row(schema::ids::RDR_SKIP_CHAPTERS, skip_row)),
            Some(self.tracked_row(schema::ids::RDR_SKIP_DUPS, skip_dups)),
            Some(self.tracked_row(schema::ids::RDR_PRESERVE_POS, preserve_pos)),
            Some(self.tracked_row(schema::ids::RDR_ALWAYS_TRANS, always_tr_row)),
            show_force_hseek.then_some(self.tracked_row(schema::ids::RDR_FORCE_HSEEK, force_hseek_row)),
            Some(self.tracked_row(schema::ids::RDR_BOTTOM_BTNS, bottom_btns_row)),
            Some(self.tracked_row(schema::ids::RDR_HUD, reader_hud)),
            Some(self.tracked_row(schema::ids::RDR_FULLSCREEN, fullscreen)),
            Some(self.tracked_row(schema::ids::RDR_OCR_LANG, ocr_lang_row)),
        ]
        .into_iter()
        .flatten()
        .collect();

        vec![
            section("Reading mode & layout", "", many(layout_rows)),
            section("Display & color", "", many(display_rows)),
            section("Navigation & zoom", "", many(nav_rows)),
            section("Behavior, toolbar & OCR", "", many(behavior_rows)),
        ]
    }

}

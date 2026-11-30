// Best-effort filesystem/registration cleanup; failures are intentionally ignored.
#![allow(clippy::let_underscore_must_use, clippy::let_underscore_untyped)]
// Legacy paths assume invariants established by the caller; migration tracked separately.
#![allow(clippy::unwrap_used)]
// Legacy lint debt in this module; new code must satisfy the workspace lints.
#![allow(
    clippy::cloned_instead_of_copied,
    clippy::redundant_closure_for_method_calls
)]
use crate::ui::settings::*;

/// Backing buffer for Settings text inputs (header search, custom theme name, and masked
/// AI provider DPAPI secret fields). GPUI uses this to route typing, paste and IME input
/// to whichever `TextInput` currently holds focus.
impl EntityInputHandler for SettingsView {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let field = self.focused_text_field(window);
        let (buf, _) = self.text_field_ref(field);
        let len = buf.encode_utf16().count();
        let start = range.start.min(len);
        let end = range.end.clamp(start, len);
        if start != range.start || end != range.end {
            *adjusted_range = Some(start..end);
        }
        let from = Self::byte_index_for_utf16(buf, start);
        let to = Self::byte_index_for_utf16(buf, end);
        Some(buf[from..to].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let field = self.focused_text_field(window);
        let (_, range) = self.text_field_ref(field);
        Some(UTF16Selection {
            range,
            reversed: false,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        None
    }

    fn unmark_text(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {}

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let field = self.focused_text_field(window);
        let range = range.unwrap_or_else(|| self.text_field_ref(field).1);
        self.replace_text_field_range(field, range, text);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new_text: &str,
        _new_selected_range: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let field = self.focused_text_field(window);
        let range = range.unwrap_or_else(|| self.text_field_ref(field).1);
        self.replace_text_field_range(field, range, new_text);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _range_utf16: Range<usize>,
        _element_bounds: Bounds<gpui::Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<gpui::Pixels>> {
        None
    }

    fn character_index_for_point(
        &mut self,
        _point: gpui::Point<gpui::Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_dark = self.resolve_is_dark();
        self.sync_settings_glass(window);
        let t = UiTheme::for_settings_background(is_dark, self.settings.settings_background);
        // Outer chrome: 8 DIP rounded surface on Windows 11 (matching DWMWCP_ROUND and the
        // SpatialGlassHost clip), square on Windows 10. Exactly one crisp border: the glass
        // host's optical rim when it is active, otherwise a GPUI border on the root.
        let corner_radius = settings_corner_radius(window_chrome::is_windows_11());
        let glass_rim_active = self.spatial_glass.is_some() && {
            let cfg = SpatialGlassConfig::from_settings(
                &self.settings,
                self.settings.settings_background,
                self.settings.settings_opacity,
                is_dark,
                false,
            );
            cfg.enabled && cfg.edge_glow > 0.0
        };
        let root_border_width = if settings_root_draws_border(glass_rim_active) {
            Some(self.settings.settings_border_thickness.clamp(1.0, 8.0) as f32)
        } else {
            None
        };
        // The window border preference applies to the frame, not every control and divider.
        let root_border_color = self
            .settings
            .settings_border_color
            .as_deref()
            .and_then(parse_hex_color)
            .unwrap_or(t.border);
        let width = window.viewport_size().width;
        let narrow = width < px(SIDEBAR_BREAKPOINT);
        let inset = px(if narrow { 20.0 } else { 32.0 });
        let content_width = width - inset * 2.0 - px(if narrow { 0.0 } else { SIDEBAR_WIDTH });
        let make_nav = |p: SettingsPage, cx: &mut Context<Self>| -> AnyElement {
            sidebar_nav_item(
                SharedString::from(format!("nav-{}", p.title())),
                &t,
                p.glyph(),
                p.title(),
                None,
                self.page == p,
                cx.listener(move |this, _, window, cx| {
                    this.open_dropdown = None;
                    this.cancel_hotkey_recording(Self::window_hwnd(window) as isize, cx);
                    if this.page != p {
                        this.page = p;
                        this.highlight_row = None;
                        this.scroll_anchor = None;
                        this.scroll_handle.set_offset(gpui::point(px(0.0), px(0.0)));
                        cx.notify();
                    }
                }),
            )
            .when(narrow, |item| item.w(px(156.0)))
            .into_any_element()
        };
        let top_nav: Vec<AnyElement> = SettingsPage::TOP
            .into_iter()
            .map(|p| make_nav(p, cx))
            .collect();
        let bottom_nav: Vec<AnyElement> = SettingsPage::BOTTOM
            .into_iter()
            .map(|p| make_nav(p, cx))
            .collect();

        let search_query = self.search_text.trim().to_owned();
        let content_blocks = if !search_query.is_empty() {
            self.render_search_results(&search_query, &t, cx)
        } else {
            match self.page {
                SettingsPage::Dock => self.render_dock(&t, cx),
                SettingsPage::Animations => self.render_animations(&t, cx),
                SettingsPage::Widgets => {
                    let columns = if content_width < px(WIDGET_COLUMNS_BREAKPOINT) {
                        1
                    } else {
                        2
                    };
                    self.render_widgets(&t, is_dark, columns, window, cx)
                }
                SettingsPage::DynamicIsland => self.render_dynamic_island(&t, cx),
                SettingsPage::Themes => self.render_themes(&t, is_dark, window, cx),
                SettingsPage::Preferences => self.render_preferences(&t, cx),
                SettingsPage::About => self.render_about(&t),
            }
        };

        // The target row (if any) now carries a clone of this anchor. Schedule its deferred
        // scroll and consume the anchor so subsequent renders don't keep jumping back.
        // `open_search_result` forces the frame in which the callback runs.
        if let Some(anchor) = self.scroll_anchor.take() {
            let entity = cx.entity().downgrade();
            anchor.scroll_to(window, cx);
            window.on_next_frame(move |_, cx| {
                // Repaint with the offset the anchor just applied.
                let _ = entity.update(cx, |_, cx| cx.notify());
            });
        }

        let max_off: f32 = self.scroll_handle.max_offset().height.into();
        let cur_off: f32 = (-self.scroll_handle.offset().y).into();
        let viewport_h: f32 = self.scroll_handle.bounds().size.height.into();
        let scrollbar_el = if max_off > 2.0 && viewport_h > 40.0 {
            let total_h = viewport_h + max_off;
            let track_h = (viewport_h - 16.0).max(40.0);
            let thumb_h = ((viewport_h / total_h) * track_h).clamp(28.0, track_h);
            let ratio = (cur_off / max_off).clamp(0.0, 1.0);
            let thumb_top = 8.0 + ratio * (track_h - thumb_h);
            Some(
                div()
                    .absolute()
                    .top(px(thumb_top))
                    .right(px(5.0))
                    .w(px(5.0))
                    .h(px(thumb_h))
                    .rounded(px(3.0))
                    .bg(rgba(t.scrollbar_thumb)),
            )
        } else {
            None
        };

        let sidebar = div()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .justify_between()
            .gap(px(12.0))
            .p(px(14.0))
            .bg(rgba(t.sidebar_bg))
            .border_color(rgba(t.border))
            .when(narrow, |panel| panel.w_full().border_b_1())
            .when(!narrow, |panel| {
                panel
                    .w(px(SIDEBAR_WIDTH))
                    .h_full()
                    .border_r_1()
                    .rounded_bl(px(corner_radius))
            })
            .child(
                div()
                    .w_full()
                    .flex()
                    .gap(px(4.0))
                    .when(narrow, |nav| nav.flex_wrap())
                    .when(!narrow, |nav| nav.flex_col())
                    .children(top_nav),
            )
            .child(
                div()
                    .w_full()
                    .pt(px(10.0))
                    .border_t_1()
                    .border_color(rgba(t.separator))
                    .flex()
                    .gap(px(4.0))
                    .when(narrow, |nav| nav.flex_wrap())
                    .when(!narrow, |nav| nav.flex_col())
                    .children(bottom_nav),
            );

        let mut page_content = div().w_full().flex().flex_col().gap(px(20.0));
        page_content = page_content.children(content_blocks);

        let mut scroll_wrap = div().flex_1().min_h_0().w_full().relative().child(
            div()
                .id("settings-scroll")
                .w_full()
                .h_full()
                .overflow_y_scroll()
                .track_scroll(&self.scroll_handle)
                .on_scroll_wheel(cx.listener(|_, _, _, cx| {
                    cx.notify();
                }))
                .px(inset)
                .pt(px(20.0))
                .pb(px(40.0))
                .child(page_content),
        );

        if let Some(sb) = scrollbar_el {
            scroll_wrap = scroll_wrap.child(sb);
        }

        let header_title = if search_query.is_empty() {
            self.page.title()
        } else {
            loc::t("SettingsSearchResults")
        };
        let header_subtitle = if search_query.is_empty() {
            self.page.description()
        } else {
            search_query.clone()
        };

        let main = div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .id("settings-page-header-drag")
                    .w_full()
                    .flex_shrink_0()
                    .px(inset)
                    .py(px(if narrow { 12.0 } else { 18.0 }))
                    .border_b_1()
                    .border_color(rgba(t.border))
                    .flex()
                    .flex_col()
                    .gap(px(3.0))
                    .on_mouse_down(MouseButton::Left, |_, window, _| {
                        crate::platform::win32::start_native_window_drag(window);
                    })
                    .child(
                        div()
                            .text_size(px(fonts::scaled_size(22.0)))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(header_title),
                    )
                    .child(
                        div()
                            .text_size(px(fonts::scaled_size(12.0)))
                            .text_color(rgba(t.text_secondary))
                            .child(header_subtitle),
                    ),
            )
            .when_some(self.save_error.clone(), |panel, reason| {
                panel.child(
                    div()
                        .px(inset)
                        .py(px(8.0))
                        .bg(rgba(t.destructive_soft))
                        .text_color(rgba(t.destructive))
                        .text_size(px(fonts::scaled_size(13.0)))
                        .child(loc::t_fmt(
                            "SettingsSaveErrorWithReason",
                            &[&loc::t("SettingsSaveError"), &reason],
                        )),
                )
            })
            .child(scroll_wrap);

        // Header search: icon on the left, a native text input in the middle and a clear
        // button on the right. The input is outside the draggable titlebar region.
        let search_focused = self.search_focus.is_focused(window);
        let caret_byte = Self::byte_index_for_utf16(&self.search_text, self.search_selection.start);
        let (text_before, text_after) = self.search_text.split_at(caret_byte);
        let search_value = if self.search_text.is_empty() {
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(fonts::scaled_size(12.0)))
                .text_color(rgba(t.text_secondary))
                .child(loc::t("SettingsSearchPlaceholder"))
        } else {
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .overflow_hidden()
                .child(
                    div()
                        .text_size(px(fonts::scaled_size(12.0)))
                        .text_color(rgba(t.text_primary))
                        .child(text_before.to_owned()),
                )
                .when(search_focused, |line| {
                    line.child(
                        div()
                            .flex_shrink_0()
                            .w(px(1.0))
                            .h(px(13.0))
                            .bg(rgba(t.text_primary)),
                    )
                })
                .child(
                    div()
                        .text_size(px(fonts::scaled_size(12.0)))
                        .text_color(rgba(t.text_primary))
                        .child(text_after.to_owned()),
                )
        };

        let clear_hover = t.surface_hover;
        let mut search_inner = div()
            .id("settings-search-field")
            .track_focus(&self.search_focus)
            .tab_index(0)
            .w(px(230.0))
            .max_w(px(280.0))
            .h(px(26.0))
            .flex()
            .items_center()
            .gap(px(7.0))
            .px(px(9.0))
            .rounded(px(7.0))
            .bg(rgba(t.surface))
            .border_1()
            .border_color(rgba(if search_focused {
                t.line_strong
            } else {
                t.border
            }))
            .cursor_text()
            .focus({
                let ring = t.line_strong;
                move |style| style.border_color(rgba(ring))
            })
            .on_click(cx.listener(|this: &mut Self, _, window, cx| {
                this.search_focus.focus(window);
                cx.notify();
            }))
            .on_key_down(
                cx.listener(|this: &mut Self, event: &KeyDownEvent, window, cx| {
                    if !this.search_focus.is_focused(window) {
                        return;
                    }
                    if this.handle_text_field_key_down(ActiveTextField::Search, event, cx) {
                        cx.stop_propagation();
                        return;
                    }
                    match event.keystroke.key.as_str() {
                        "escape" => {
                            this.clear_search();
                            this.highlight_row = None;
                            this.scroll_anchor = None;
                            this.focus.focus(window);
                            cx.notify();
                            cx.stop_propagation();
                        }
                        "enter" => {
                            if let Some(entry) = settings_search::search(
                                &settings_search::catalog(),
                                this.search_text.trim(),
                            )
                            .first()
                            .cloned()
                            {
                                this.open_search_result((*entry).clone(), cx);
                            }
                            cx.stop_propagation();
                        }
                        _ => {}
                    }
                }),
            )
            .child(icon_glyph("\u{E721}", 13.0, t.text_secondary))
            .child(search_value);

        if !self.search_text.is_empty() {
            search_inner = search_inner.child(
                div()
                    .id("settings-search-clear")
                    .flex_shrink_0()
                    .w(px(17.0))
                    .h(px(17.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(4.0))
                    .cursor_pointer()
                    .hover(move |style| style.bg(rgba(clear_hover)))
                    .on_click(cx.listener(|this: &mut Self, _, window, cx| {
                        this.clear_search();
                        this.highlight_row = None;
                        this.scroll_anchor = None;
                        this.search_focus.focus(window);
                        cx.notify();
                    }))
                    .child(icon_glyph("\u{E711}", 10.0, t.text_secondary)),
            );
        }

        let search_field =
            TextInput::new(search_inner, self.search_focus.clone(), cx.entity()).into_any_element();

        let hover_cap = t.surface_hover;
        let close_hover = t.destructive;
        let titlebar = div()
            .w_full()
            .h(px(36.0))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
            // GPUI content masks are rectangular: round the corner-touching fills themselves.
            .rounded_t(px(corner_radius))
            .bg(rgba(t.sidebar_bg))
            .border_b_1()
            .border_color(rgba(t.border))
            .child(
                div()
                    .id("settings-titlebar-drag")
                    .flex_1()
                    .h_full()
                    .px(px(14.0))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .on_mouse_down(MouseButton::Left, |_, window, _| {
                        crate::platform::win32::start_native_window_drag(window);
                    })
                    .child(
                        div()
                            .text_size(px(fonts::scaled_size(12.0)))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgba(t.text_primary))
                            .child(loc::t("SettingsTitle")),
                    ),
            )
            .child(div().flex_shrink_0().mx(px(12.0)).child(search_field))
            .child(
                div()
                    .flex()
                    .items_center()
                    .h_full()
                    .child(
                        div()
                            .id("cap-min")
                            .w(px(44.0))
                            .h_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(move |s| s.bg(rgba(hover_cap)))
                            .on_click(|_, window, _| window.minimize_window())
                            .child(icon_glyph("\u{E921}", 10.0, t.text_primary)),
                    )
                    .child(
                        div()
                            .id("cap-max")
                            .w(px(44.0))
                            .h_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(move |s| s.bg(rgba(hover_cap)))
                            .on_click(|_, window, _| window.zoom_window())
                            .child(icon_glyph("\u{E922}", 10.0, t.text_primary)),
                    )
                    .child(
                        div()
                            .id("cap-close")
                            .w(px(46.0))
                            .h_full()
                            .rounded_tr(px(corner_radius))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(move |s| s.bg(rgba(close_hover)))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.cancel_hotkey_recording(
                                    Self::window_hwnd(window) as isize,
                                    cx,
                                );
                                this.flush_pending_save(cx);
                                window.remove_window();
                            }))
                            .child(icon_glyph("\u{E8BB}", 10.0, t.text_primary)),
                    ),
            );

        let panel_overlay = self.render_widget_panel_overlay(&t, cx);
        let brush_overlay = self.render_brush_picker_overlay(&t, cx);
        div()
            .id("settings")
            .track_focus(&self.focus)
            .tab_group()
            .on_action(|_: &TabNext, window, _| window.focus_next())
            .on_action(|_: &TabPrevious, window, _| window.focus_prev())
            .on_action(cx.listener(|this, _: &CloseWidgetPanel, window, cx| {
                this.open_dropdown = None;
                this.brush_picker_open = false;
                this.close_widget_panel(window);
                cx.notify();
            }))
            .on_mouse_move(cx.listener(|this, ev: &gpui::MouseMoveEvent, window, _| {
                if let Some(ref mut glass) = this.spatial_glass
                    && glass.is_enabled()
                {
                    let dpi = win32::dpi_scale(Self::window_hwnd(window));
                    let x_px = f32::from(ev.position.x) * dpi;
                    let y_px = f32::from(ev.position.y) * dpi;
                    glass.set_pointer(x_px, y_px);
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.open_dropdown.is_some() {
                        this.open_dropdown = None;
                        cx.notify();
                    }
                }),
            )
            .relative()
            .w_full()
            .h_full()
            .flex()
            .flex_col()
            .rounded(px(corner_radius))
            .overflow_hidden()
            .when_some(root_border_width, |root, width| {
                root.border(px(width)).border_color(rgba(root_border_color))
            })
            .bg(rgba(t.canvas_bg))
            .font_family(SharedString::from(
                if self.settings.ui_font_family.trim().is_empty() {
                    fonts::native_ui_face().to_owned()
                } else {
                    self.settings.ui_font_family.clone()
                },
            ))
            .text_size(px(fonts::scaled_size(14.0)))
            .text_color(rgba(t.text_primary))
            .child(titlebar)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .when(narrow, |root| root.flex_col())
                    .overflow_hidden()
                    .child(sidebar)
                    .child(main),
            )
            .when(panel_overlay.is_some(), |root| {
                root.child(panel_overlay.unwrap())
            })
            .when(brush_overlay.is_some(), |root| {
                root.child(brush_overlay.unwrap())
            })
    }
}

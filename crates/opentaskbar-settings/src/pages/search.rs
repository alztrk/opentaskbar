// Best-effort filesystem/registration cleanup; failures are intentionally ignored.
#![allow(clippy::let_underscore_must_use, clippy::let_underscore_untyped)]
#![allow(clippy::redundant_closure_for_method_calls)]
use crate::components::control_paint;
use crate::*;
use plainui::components::{Button, ButtonVariant as PlainButtonVariant, EmptyState, Typography};
use plainui::semantic::SemanticColor;
use plainui::style::Style;
use plainui::tokens::{TextSize, Weight};

thread_local! {
    /// Per-view highlight generations: reopening the same search row starts a new
    /// generation so the earlier delayed clear cannot shorten the newer highlight.
    static HIGHLIGHT_GENERATIONS:
        std::cell::RefCell<std::collections::HashMap<u64, u64>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

fn next_highlight_generation(entity: u64) -> u64 {
    HIGHLIGHT_GENERATIONS.with(|map| {
        let mut map = map.borrow_mut();
        let next = map
            .get(&entity)
            .copied()
            .unwrap_or(0)
            .wrapping_add(1)
            .max(1);
        map.insert(entity, next);
        next
    })
}

fn current_highlight_generation(entity: u64) -> u64 {
    HIGHLIGHT_GENERATIONS.with(|map| map.borrow().get(&entity).copied().unwrap_or(0))
}

impl SettingsView {
    /// Catalog built from the live settings so conditionally rendered rows
    /// are searchable only while their row is actually rendered.
    pub(crate) fn search_catalog(&self) -> Vec<SettingsSearchEntry> {
        let has_selected_display = crate::pages::displays::resolve_selected_display_index(
            self.selected_display.as_deref(),
            &self.display_monitors,
            &self.settings,
        )
        .is_some();
        settings_search::catalog(
            &self.settings,
            has_selected_display,
            &crate::search_widget_refs(),
            opentaskbar_platform::uri_protocol::is_supported(),
        )
    }

    pub(crate) fn open_search_result(
        &mut self,
        entry: SettingsSearchEntry,
        cx: &mut Context<Self>,
    ) {
        self.cancel_hotkey_recording(0, cx);
        self.search_return_focus = None;
        self.clear_search();
        self.open_dropdown = None;
        self.finish_stepper_edit(cx);
        self.page = entry.page;
        if self.page == SettingsPage::Displays {
            self.refresh_display_monitors(cx);
        }
        if self.page == SettingsPage::Widgets {
            self.widget_category = "All";
            let widget = entry.expand_widget.or_else(|| {
                let id = entry.row_id.strip_prefix("widget-")?;
                widgets::catalog_widgets()
                    .find(|w| w.id == id)
                    .map(|w| w.id.to_string())
            });
            self.open_widget_editor(
                widget.map_or(WidgetEditor::General, WidgetEditor::Widget),
                cx,
            );
        }
        if self.page == SettingsPage::Themes {
            self.theme_nav_filter = ThemeNavFilter::All;
            self.theme_surface_tab = match entry.row_id.as_str() {
                "SurfaceMenu"
                | "SurfaceOpacityLabel:Menu"
                | "SurfaceOpacityLabel:Surfaces"
                | "SurfaceBorderMenu" => ThemeSurfaceTab::Menu,
                "SurfaceWidget" | "SurfaceOpacityLabel:Widget" | "SurfaceBorderWidget" => {
                    ThemeSurfaceTab::Widget
                }
                "SurfaceSettings" | "SurfaceOpacityLabel:Settings" | "SurfaceBorderSettings" => {
                    ThemeSurfaceTab::Settings
                }
                _ => ThemeSurfaceTab::Dock,
            };
            if matches!(
                entry.row_id.as_str(),
                "ThemeStudio" | "ThemeTokens" | "ThemeBrushPicker"
            ) {
                // Same session start as the card buttons, so closing the studio
                // rolls back its token edits instead of leaving them live.
                self.open_theme_studio_without_focus();
            }
        }
        self.scroll_handle.set_offset(gpui::point(px(0.0), px(0.0)));
        // A fresh anchor is attached to the target row on the next render. Prepaint records
        // that row's origin; the scroll scheduled in `render` then aligns it with the top of
        // the viewport. This works for nested rows, unlike index-based scroll APIs.
        // The brush-picker entry and the token entry both land on the studio token grid.
        let anchor_row = if entry.row_id == "ThemeBrushPicker" {
            "ThemeTokens".to_owned()
        } else {
            entry.row_id.clone()
        };
        self.highlight_row = Some(anchor_row.clone());
        let handle = self
            .widget_panel
            .as_ref()
            .map_or(&self.scroll_handle, |panel| &panel.scroll);
        self.scroll_anchor = Some(ScrollAnchor::for_handle(handle.clone()));
        cx.notify();

        // Give GPUI a frame to lay out the new page/filter, force the frame that applies the
        // anchor offset, then let the highlight fade so it never sticks around forever.
        let target = anchor_row;
        let generation = next_highlight_generation(cx.entity_id().as_u64());
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(50))
                .await;
            // `spawn` hands us an app context; refresh_windows schedules the frame that
            // runs the anchor callback registered during render.
            cx.update(|app| app.refresh_windows());
            cx.background_executor()
                .timer(Duration::from_millis(1800))
                .await;
            let _ = this.update(cx, |view, cx| {
                if current_highlight_generation(cx.entity_id().as_u64()) == generation
                    && view.highlight_row.as_deref() == Some(target.as_str())
                {
                    view.highlight_row = None;
                    view.scroll_anchor = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn render_search_results(
        &mut self,
        query: &str,
        window: &mut Window,
        search_focused: bool,
        t: &UiTheme,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let catalog = self.search_catalog();
        let matches = settings_search::search(&catalog, query);
        let now = std::time::Instant::now();
        let reduced = self.settings_motion_reduced();
        if self.result_rows.update(query, matches.len(), now, reduced) {
            window.request_animation_frame();
        }
        if matches.is_empty() {
            return vec![
                EmptyState::new()
                    .description(loc::t(loc::Key::SettingsSearchEmpty))
                    .style(
                        Style::new()
                            .w_percent(1.0)
                            .rounded(12.0)
                            .border_width(t.border_width)
                            .border_semantic(SemanticColor::Border)
                            .bg_semantic(SemanticColor::Surface)
                            .px(18.0)
                            .py(22.0),
                    )
                    .into_any_element(),
            ];
        }

        let clamped_selected = self
            .search_selected_index
            .min(matches.len().saturating_sub(1));
        let mut blocks: Vec<AnyElement> = vec![
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(
                    Typography::new(loc::t(loc::Key::SettingsSearchResults))
                        .size(TextSize::Base)
                        .weight(Weight::SemiBold)
                        .color(SemanticColor::Foreground),
                )
                .child(badge(t, matches.len().to_string(), true))
                .into_any_element(),
        ];

        let hover_bg = t.surface_hover;
        let hover_border = t.line_strong;
        for (index, entry) in matches.into_iter().enumerate() {
            let opacity = self.result_rows.opacity(index, now);
            let is_selected = index == clamped_selected;
            let row_bg = if is_selected {
                t.accent_soft
            } else {
                t.surface
            };
            let row_border = if is_selected {
                if search_focused || t.focus_visible {
                    t.focus_indicator
                } else {
                    t.line_strong
                }
            } else {
                t.border
            };
            let target = entry.clone();
            let key_target = entry.clone();
            let title = entry.title.clone();
            let location = loc::t(
                loc::Key::SettingsSearchResultLocation.args(&[&entry.page.title(), &entry.section]),
            );
            // The tab stop is the catalog entry, not its rank in this result list.
            // An index id would keep focus on the same slot after the query changes
            // and Enter would open a different row. The handle is cached by that id.
            let result_id =
                SharedString::from(format!("search-result-{:?}-{}", entry.page, entry.row_id));
            let focus = self.switch_focus_handle(&gpui::ElementId::from(result_id.clone()), cx);
            let focus_key = focus.clone();
            blocks.push(
                Button::with_id(result_id, title.clone())
                    .variant(PlainButtonVariant::Secondary)
                    .focus_handle(focus)
                    .full_width(true)
                    .style(
                        Style::new()
                            .h_auto()
                            .px(14.0)
                            .py(11.0)
                            .rounded(10.0)
                            .bg(control_paint(row_bg))
                            .border_width(1.0)
                            .border_color(control_paint(row_border)),
                    )
                    .hover_style(
                        Style::new()
                            .bg(control_paint(hover_bg))
                            .border_color(control_paint(hover_border)),
                    )
                    .active_style(Style::new().bg(control_paint(hover_bg)))
                    .focus_style(Style::new().border_width(1.0).border_color(control_paint(
                        if t.focus_visible {
                            t.focus_indicator
                        } else {
                            row_border
                        },
                    )))
                    .customize(move |el| {
                        el.flex_col()
                            .items_stretch()
                            .min_w_0()
                            .opacity(opacity)
                            .top(px(6.0 * (1.0 - opacity)))
                    })
                    .on_click(
                        cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                            // Enter is handled below. GPUI also turns that key into a click on
                            // key-up; accepting both would open the result twice.
                            if matches!(event, gpui::ClickEvent::Keyboard(_)) {
                                return;
                            }
                            this.open_search_result(target.clone(), cx);
                            this.focus.focus(window, cx);
                        }),
                    )
                    .on_key_down(cx.listener(move |this, ev: &KeyDownEvent, window, cx| {
                        if !focus_key.is_focused(window) || this.search_focus.is_focused(window) {
                            return;
                        }
                        if this
                            .ime_marked
                            .as_ref()
                            .is_some_and(|(field, _)| matches!(field, ActiveTextField::Search))
                        {
                            return;
                        }
                        let stroke = &ev.keystroke;
                        if ev.is_held
                            || ev.prefer_character_input
                            || stroke.is_ime_in_progress()
                            || stroke.modifiers.modified()
                            || stroke.key.as_str() != "enter"
                        {
                            return;
                        }
                        this.open_search_result(key_target.clone(), cx);
                        this.focus.focus(window, cx);
                        cx.stop_propagation();
                    }))
                    .content(
                        div()
                            .flex()
                            .w_full()
                            .min_w_0()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(3.0))
                                    .child(
                                        Typography::new(title)
                                            .size(TextSize::Base)
                                            .weight(Weight::Medium)
                                            .color(SemanticColor::Foreground),
                                    )
                                    .child(Typography::caption(location)),
                            )
                            .child(icon_glyph(
                                "\u{E76B}",
                                12.0,
                                if is_selected {
                                    t.text_primary
                                } else {
                                    t.text_secondary
                                },
                            )),
                    )
                    .into_any_element(),
            );
        }
        blocks
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Entity, TestAppContext, VisualTestContext, px};
    use opentaskbar_core::settings::DockSettings;
    use opentaskbar_ui::settings_search::{SettingsPage, SettingsSearchEntry};

    fn open(cx: &mut TestAppContext) -> (Entity<SettingsView>, &mut VisualTestContext) {
        let (view, cx) = cx.add_window_view(|window, cx| {
            SettingsView::new_with_recovery(
                DockSettings::default(),
                None,
                gpui::size(px(1180.0), px(860.0)),
                window,
                cx,
            )
        });
        cx.run_until_parked();
        (view, cx)
    }

    fn entry() -> SettingsSearchEntry {
        SettingsSearchEntry {
            page: SettingsPage::Dock,
            title: loc::t(loc::Key::PreviewsEnabled).to_owned(),
            section: String::new(),
            keywords: String::new(),
            widget_filter: None,
            expand_widget: None,
            row_id: "PreviewsEnabled".to_owned(),
        }
    }

    #[test]
    fn reopening_same_search_result_does_not_let_older_clear_shorten_highlight() {
        let _window_guard = crate::window_chrome::settings_view_test_guard();
        let mut test = TestAppContext::single();
        let (view, cx) = open(&mut test);
        let open_result = |cx: &mut VisualTestContext| {
            cx.update(|_, app| {
                view.update(app, |this, cx| {
                    this.open_search_result(entry(), cx);
                });
            });
        };

        open_result(cx);
        assert_eq!(
            cx.update(|_, app| view.read(app).highlight_row.clone()),
            Some("PreviewsEnabled".to_owned())
        );
        // First jump's anchor phase finishes; second jump happens before the first
        // jump's 1.85 s clear deadline.
        cx.background_executor
            .advance_clock(Duration::from_millis(600));
        cx.run_until_parked();
        open_result(cx);

        // Advance past the first task's clear deadline but still inside the second
        // highlight's own 1.8 s window (second started at 600 ms; first clear due at 1850 ms).
        cx.background_executor
            .advance_clock(Duration::from_millis(1300));
        cx.run_until_parked();
        assert_eq!(
            cx.update(|_, app| view.read(app).highlight_row.clone()),
            Some("PreviewsEnabled".to_owned()),
            "older highlight clear must not shorten the newer highlight"
        );

        // After the second highlight's own window it clears normally.
        cx.background_executor
            .advance_clock(Duration::from_millis(600));
        cx.run_until_parked();
        assert_eq!(
            cx.update(|_, app| view.read(app).highlight_row.clone()),
            None
        );
        crate::window_chrome::reset_window_change_signal();
    }
}

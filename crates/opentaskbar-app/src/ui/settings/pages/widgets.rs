// Best-effort filesystem/registration cleanup; failures are intentionally ignored.
#![allow(clippy::let_underscore_must_use, clippy::let_underscore_untyped)]
// Legacy lint debt in this module; new code must satisfy the workspace lints.
#![allow(clippy::redundant_closure_for_method_calls)]
use crate::ui::settings::*;

impl SettingsView {
    pub(crate) fn render_widgets(
        &self,
        t: &UiTheme,
        is_dark: bool,
        columns: usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut out: Vec<AnyElement> = Vec::new();

        for &cat in widgets::WIDGET_CATEGORIES.iter() {
            if !matches!(self.widget_category, "All" | "Active") && self.widget_category != cat {
                continue;
            }
            let items: Vec<&'static widgets::WidgetDescriptor> = widgets::catalog_widgets()
                .filter(|w| w.category == cat)
                .filter(|w| {
                    self.widget_category != "Active" || self.settings.is_widget_enabled(w.id)
                })
                .collect();
            if items.is_empty() {
                continue;
            }
            out.push(
                div()
                    .w_full()
                    .pt(px(4.0))
                    .px(px(2.0))
                    .text_size(px(fonts::scaled_size(12.0)))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgba(t.text_secondary))
                    .child(category_label(cat))
                    .into_any_element(),
            );

            // Lay out cards in pairs, allowing any expanded card to span full width cleanly.
            let mut pending_row: Vec<&'static widgets::WidgetDescriptor> = Vec::new();
            let flush_row = |pending: &mut Vec<&'static widgets::WidgetDescriptor>,
                             out: &mut Vec<AnyElement>,
                             this: &Self,
                             cx: &mut Context<Self>| {
                if pending.is_empty() {
                    return;
                }
                let mut row = div().w_full().flex_shrink_0().flex().gap(px(12.0));
                for &w in pending.iter() {
                    row = row.child(this.render_widget_card(w, t, is_dark, window, cx));
                }
                if pending.len() < columns {
                    row = row.child(div().flex_1());
                }
                out.push(row.into_any_element());
                pending.clear();
            };

            for &w in &items {
                let is_expanded =
                    widget_has_card_drawer(w.id) && self.expanded_widget == Some(w.id);
                if is_expanded {
                    flush_row(&mut pending_row, &mut out, self, cx);
                    out.push(self.render_widget_card(w, t, is_dark, window, cx));
                } else {
                    pending_row.push(w);
                    if pending_row.len() >= columns {
                        flush_row(&mut pending_row, &mut out, self, cx);
                    }
                }
            }
            flush_row(&mut pending_row, &mut out, self, cx);
        }

        if self.widget_category != "All" {
            if out.is_empty() {
                out.push(
                    div()
                        .text_color(rgba(t.text_secondary))
                        .child(loc::t("SettingsSearchEmpty"))
                        .into_any_element(),
                );
            }
            return out;
        }

        let density_opts: Vec<DropdownOption> = [
            (WidgetDensityMode::Auto, loc::t("WidgetDensityAuto")),
            (WidgetDensityMode::Compact, loc::t("WidgetDensityCompact")),
            (WidgetDensityMode::Full, loc::t("WidgetDensityFull")),
        ]
        .into_iter()
        .map(|(mode, label)| {
            let entity = cx.entity().downgrade();
            DropdownOption {
                label: SharedString::from(label),
                flag_path: None,
                glyph: None,
                selected: self.settings.global_widget_density == mode,
                on_select: std::rc::Rc::new(move |_win, app| {
                    let _ = entity.update(app, |this, cx| {
                        this.open_dropdown = None;
                        this.settings.global_widget_density = mode;
                        this.auto_save(cx);
                    });
                }),
            }
        })
        .collect();

        let trigger_opts: Vec<DropdownOption> = [
            (
                opentaskbar_core::settings::WidgetFlyoutTrigger::Click,
                loc::t("WidgetFlyoutTriggerClick"),
            ),
            (
                opentaskbar_core::settings::WidgetFlyoutTrigger::Hover,
                loc::t("WidgetFlyoutTriggerHover"),
            ),
        ]
        .into_iter()
        .map(|(mode, label)| {
            let entity = cx.entity().downgrade();
            DropdownOption {
                label: SharedString::from(label),
                flag_path: None,
                glyph: None,
                selected: self.settings.widget_flyout_trigger == mode,
                on_select: std::rc::Rc::new(move |_win, app| {
                    let _ = entity.update(app, |this, cx| {
                        this.open_dropdown = None;
                        this.settings.widget_flyout_trigger = mode;
                        this.auto_save(cx);
                    });
                }),
            }
        })
        .collect();

        let shrink_priority = self.number_stepper(
            "shrink-priority",
            t,
            self.settings.shrink_priority_bias(),
            -10,
            10,
            |s| s.shrink_priority_bias(),
            |s, value| s.set_shrink_priority_bias(value),
            cx,
        );

        out.push(
            section_card(
                t,
                loc::t("WidgetDensity"),
                vec![
                    setting_row_desc(
                        t,
                        Some("\u{E8B0}"),
                        loc::t("WidgetFlyoutTrigger"),
                        loc::t("SettingDescWidgetFlyoutTrigger"),
                        self.make_dropdown("widget-flyout-trigger", t, trigger_opts, cx),
                    )
                    .into_any_element(),
                    self.target_row(
                        "WidgetDensityCompact",
                        t,
                        Some("\u{E80A}"),
                        loc::t("WidgetDensity"),
                        self.make_dropdown("widget-density", t, density_opts, cx),
                    ),
                    self.target_row_desc(
                        "ShrinkPriority",
                        t,
                        Some("\u{E80A}"),
                        loc::t("ShrinkPriority"),
                        loc::t("ShrinkPriorityDesc"),
                        shrink_priority,
                    ),
                ],
            )
            .into_any_element(),
        );
        out
    }
}

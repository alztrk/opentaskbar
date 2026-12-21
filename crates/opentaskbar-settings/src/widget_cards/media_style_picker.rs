//! Selectable real-preview style cards and title-width control for the Media widget modal.

use crate::components::DisabledReasons;
use crate::*;
use opentaskbar_core::settings::{MediaChipStyle, MediaTitleWidth};

impl SettingsView {
    /// Renders the Appearance section (2-column grid of real offscreen-rendered
    /// Media chip previews) plus the Title Width setting row.
    pub(crate) fn render_media_appearance_controls(
        &self,
        t: &UiTheme,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let selected_style = self.settings.media_chip_style();
        let is_dark = self.resolve_is_dark();

        let mut rows_grid = div().w_full().flex().flex_col().gap(px(10.0));
        for pair in MediaChipStyle::ALL.chunks(2) {
            let mut row = div().w_full().flex().items_stretch().gap(px(10.0));
            for &style in pair {
                row = row.child(self.render_media_style_card(
                    style,
                    style == selected_style,
                    t,
                    is_dark,
                    cx,
                ));
            }
            if pair.len() == 1 {
                row = row.child(div().flex_1().min_w_0());
            }
            rows_grid = rows_grid.child(row);
        }

        let section_head = div()
            .w_full()
            .flex()
            .items_center()
            .gap(px(10.0))
            .child(
                div()
                    .w(px(28.0))
                    .h(px(28.0))
                    .rounded(px(7.0))
                    .bg(rgba(t.accent_soft))
                    .flex()
                    .items_center()
                    .justify_center()
                    .flex_shrink_0()
                    .child(icon_glyph("\u{E790}", 14.0, t.accent)),
            )
            .child(
                div()
                    .text_size(px(fonts::scaled_size(13.5)))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgba(t.text_primary))
                    .child(loc::t("MediaAppearance")),
            );

        let appearance_block = div()
            .w_full()
            .py(px(12.0))
            .border_b_1()
            .border_color(rgba(t.border))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(section_head)
            .child(rows_grid)
            .into_any_element();

        let width_supported = !matches!(
            selected_style,
            MediaChipStyle::Original | MediaChipStyle::CompactControls
        );
        let current_width = self.settings.media_title_width();
        let width_options = MediaTitleWidth::ALL
            .into_iter()
            .map(|preset| {
                let entity = cx.entity().downgrade();
                DropdownOption {
                    label: SharedString::from(loc::t(preset.locale_key())),
                    flag_path: None,
                    glyph: None,
                    selected: preset == current_width,
                    on_select: std::rc::Rc::new(move |_win, app| {
                        let _ = entity.update(app, |this, cx| {
                            this.open_dropdown = None;
                            if this.settings.media_title_width() != preset {
                                this.settings.set_media_title_width(preset);
                                this.auto_save(cx);
                            }
                        });
                    }),
                }
            })
            .collect();

        let title_width_row = disabled_hint_with_state(
            SharedString::from("hint-media-title-width"),
            t,
            !width_supported,
            DisabledReasons::from_reasons(
                (!width_supported).then(|| loc::t("MediaTitleWidthDisabledReason")),
            ),
            |enabled, cx| {
                self.setting_row(
                    Some("MediaTitleWidth"),
                    t,
                    Some("\u{E8D2}"),
                    loc::t("MediaTitleWidth"),
                    Some(loc::t("MediaTitleWidthDescription").into()),
                    self.make_dropdown_labeled_with_state(
                        "dd-media-title-width".into(),
                        loc::t(current_width.locale_key()),
                        t,
                        enabled,
                        width_options,
                        cx,
                    ),
                    SettingRowLayout::Inline,
                )
            },
            self.disabled_hint_state(),
            cx,
        )
        .into_any_element();

        vec![appearance_block, title_width_row]
    }

    fn render_media_style_card(
        &self,
        style: MediaChipStyle,
        selected: bool,
        t: &UiTheme,
        is_dark: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let card_bg = if selected { t.accent_soft } else { t.surface };
        let border_col = if selected { t.accent } else { t.border };
        let inset_bg = if is_dark { 0x1415_18FF } else { 0xE7EA_F0FF };

        let radio_dot = div()
            .w(px(17.0))
            .h(px(17.0))
            .rounded_full()
            .border_1()
            .border_color(rgba(if selected { t.accent } else { t.border }))
            .when(selected, |d| {
                d.bg(rgba(t.accent))
                    .child(icon_glyph("\u{E73E}", 10.0, 0x0B11_18FF))
            })
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink_0();

        div()
            .id(SharedString::from(format!(
                "media-style-card-{}",
                style.as_str()
            )))
            .flex_1()
            .min_w_0()
            .p(px(9.0))
            .rounded(px(10.0))
            .border_1()
            .border_color(rgba(border_col))
            .bg(rgba(card_bg))
            .cursor_pointer()
            .hover(|s| {
                if selected {
                    s.border_color(rgba(t.accent))
                } else {
                    s.bg(rgba(t.surface_hover))
                }
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                if this.settings.media_chip_style() != style {
                    this.settings.set_media_chip_style(style);
                    this.auto_save(cx);
                }
            }))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .w_full()
                    .h(px(46.0))
                    .px(px(6.0))
                    .rounded(px(7.0))
                    .bg(rgba(inset_bg))
                    .border_1()
                    .border_color(rgba(t.border))
                    .overflow_hidden()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(self.render_media_style_preview(style)),
            )
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(1.0))
                            .child(
                                div()
                                    .text_size(px(fonts::scaled_size(12.5)))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(rgba(t.text_primary))
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(loc::t(style.title_locale_key())),
                            )
                            .child(
                                div()
                                    .text_size(px(fonts::scaled_size(11.0)))
                                    .text_color(rgba(t.text_secondary))
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(loc::t(style.description_locale_key())),
                            ),
                    )
                    .child(radio_dot),
            )
            .into_any_element()
    }
}

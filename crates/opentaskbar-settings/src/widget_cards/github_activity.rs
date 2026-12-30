use crate::*;

impl SettingsView {
    /// Modal "add one entry" button shared by the GitHub repository and extra
    /// username lists: prompt, normalize, duplicate/cap checks, then save.
    /// Each list owns its status field so validation never appears under the
    /// other list or gets cleared by an unrelated editor action.
    #[allow(clippy::too_many_arguments)]
    fn github_activity_add_button(
        &self,
        t: &UiTheme,
        cx: &mut Context<Self>,
        id: &'static str,
        label_key: &'static str,
        title_key: &'static str,
        hint_key: &'static str,
        normalize: fn(&str) -> Option<String>,
        invalid_key: &'static str,
        get: fn(&DockSettings) -> Vec<String>,
        set: fn(&mut DockSettings, Vec<String>),
        status: fn(&mut SettingsView) -> &mut Option<String>,
        at_cap: impl Fn(usize) -> bool + 'static,
    ) -> AnyElement {
        // The click listener is `Fn` (invoked per click) while the modal
        // callback is `FnOnce`, so the cap predicate travels by `Rc`.
        let at_cap = std::rc::Rc::new(at_cap);
        button_with_state(
            id,
            t,
            loc::t(label_key),
            ButtonVariant::Secondary,
            self.settings_unreadable.is_none(),
            cx.listener(move |this, _, window, cx| {
                let title = loc::t(title_key);
                let hint = loc::t(hint_key);
                let is_dark = this.is_dark();
                let owner = Self::window_hwnd(window);
                let at_cap = at_cap.clone();
                run_modal_then(
                    cx,
                    move || prompt::ask_name(owner, is_dark, title, hint, ""),
                    move |this, entered, cx| {
                        let Some(entered) = entered else { return };
                        let mut entries = get(&this.settings);
                        match add_github_activity_entry(
                            &entered,
                            normalize,
                            invalid_key,
                            &entries,
                            at_cap(entries.len()),
                            "GitHubActivityRepositoryDuplicate",
                            "GitHubActivityRepositoryLimit",
                        ) {
                            Ok(entry) => {
                                entries.push(entry);
                                set(&mut this.settings, entries);
                                *status(this) = None;
                                this.auto_save(cx);
                            }
                            Err(key) => {
                                *status(this) = Some(loc::t(key).to_owned());
                                cx.notify();
                            }
                        }
                    },
                );
            }),
        )
        .into_any_element()
    }

    /// Danger-subtle clear button removing one GitHub list entry (case-insensitive).
    #[allow(clippy::too_many_arguments)]
    fn github_activity_remove_button(
        &self,
        t: &UiTheme,
        cx: &mut Context<Self>,
        id: String,
        item: String,
        get: fn(&DockSettings) -> Vec<String>,
        set: fn(&mut DockSettings, Vec<String>),
        status: fn(&mut SettingsView) -> &mut Option<String>,
    ) -> AnyElement {
        button(
            SharedString::from(id),
            t,
            loc::t(loc::Key::ActionRemoveNamed.arg(&item)),
            ButtonVariant::DangerSubtle,
            cx.listener(move |this, _, _, cx| {
                let mut entries = get(&this.settings);
                entries.retain(|value| !value.eq_ignore_ascii_case(&item));
                set(&mut this.settings, entries);
                *status(this) = None;
                this.auto_save(cx);
            }),
        )
        .into_any_element()
    }

    pub(crate) fn render_github_activity_token_row(
        &self,
        t: &UiTheme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let secret_key = widgets::telemetry::GITHUB_ACTIVITY_TOKEN_SECRET;
        let credential_keys = [
            secret_key,
            widgets::telemetry::LEGACY_GITHUB_ACTIVITY_TOKEN_SECRET,
        ];
        let pending = self.settings.github_activity_credential_revision()
            != self.saved_settings.github_activity_credential_revision();
        let raw_buf = self.github_activity_secret_buffer.as_str();
        let has_input = !raw_buf.trim().is_empty();
        // A staged clear hides the stored token immediately without touching DPAPI.
        let is_saved = !self.isolated_preview
            && credential_keys
                .iter()
                .any(|key| widgets::telemetry::has_dpapi_secret(key))
            && (!pending || has_input);
        let settings_writable = self.settings_unreadable.is_none() && !self.isolated_preview;
        let focus_handle = self.github_activity_secret_focus.clone();
        let placeholder = if is_saved {
            loc::t(loc::Key::GitHubActivityTokenStored)
        } else {
            loc::t(loc::Key::GitHubActivityTokenPlaceholder)
        };
        let secret_input = self.render_secret_input(
            SharedString::from("github-activity-token-input"),
            212.0,
            140.0,
            260.0,
            focus_handle,
            ActiveTextField::GitHubActivitySecret,
            raw_buf,
            placeholder.to_owned(),
            None,
            t,
            window,
            cx,
        );
        let key_controls = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_end()
            .gap(px(6.0))
            .child(secret_input)
            .child(button_with_state(
                "github-activity-token-save",
                t,
                loc::t(loc::Key::GitHubActivityConnectButton),
                ButtonVariant::Primary,
                has_input && settings_writable,
                cx.listener(move |this, _, _, cx| {
                    if this.isolated_preview || this.settings_unreadable.is_some() {
                        return;
                    }
                    let secret = this.github_activity_secret_buffer.trim().to_owned();
                    if secret.is_empty() {
                        return;
                    }
                    if secret.len() > 4096 || secret.chars().any(char::is_control) {
                        this.github_activity_key_status =
                            Some(loc::t(loc::Key::GitHubActivityTokenTooLong).to_owned());
                        cx.notify();
                        return;
                    }
                    // Never replace a stored credential that cannot be read.
                    if widgets::telemetry::has_dpapi_secret(secret_key)
                        && widgets::telemetry::read_dpapi_secret(secret_key).is_none()
                    {
                        this.github_activity_key_status =
                            Some(loc::t(loc::Key::ErrorAiUsageApiKey).to_owned());
                        cx.notify();
                        return;
                    }
                    // Staged only: the DPAPI file is written by the footer Save.
                    this.settings.mark_github_activity_credentials_changed();
                    let len = this.github_activity_secret_buffer.encode_utf16().count();
                    this.github_activity_secret_selection = len..len;
                    this.github_activity_key_status =
                        Some(loc::t(loc::Key::SettingsUnsavedChanges).to_owned());
                    this.auto_save(cx);
                }),
            ))
            .child(button_with_state(
                "github-activity-token-clear",
                t,
                loc::t(loc::Key::AiUsageApiKeyClear),
                ButtonVariant::Secondary,
                (is_saved && settings_writable) || has_input,
                cx.listener(move |this, _, _, cx| {
                    if this.isolated_preview
                        || (this.settings_unreadable.is_some()
                            && credential_keys
                                .iter()
                                .any(|key| widgets::telemetry::has_dpapi_secret(key)))
                    {
                        return;
                    }
                    // Staged only: the DPAPI files are removed by the footer Save.
                    this.github_activity_secret_buffer.clear();
                    this.github_activity_secret_selection = 0..0;
                    this.settings.mark_github_activity_credentials_changed();
                    this.github_activity_key_status =
                        Some(loc::t(loc::Key::SettingsUnsavedChanges).to_owned());
                    this.auto_save(cx);
                }),
            ));
        let description = self
            .github_activity_key_status
            .clone()
            .unwrap_or_else(|| loc::t(loc::Key::GitHubActivityTokenDescription).to_owned());
        self.setting_row(
            None,
            t,
            Some("\u{E8D7}"),
            loc::t(loc::Key::GitHubActivityAccount),
            Some(description.into()),
            key_controls,
            SettingRowLayout::Stack,
        )
        .into_any_element()
    }

    pub(crate) fn render_github_activity_account_rows(
        &self,
        t: &UiTheme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let repositories = self.settings.github_activity_repositories();
        let mut rows = vec![self.render_github_activity_token_row(t, window, cx)];
        let add_button = self.github_activity_add_button(
            t,
            cx,
            "github-account-add-repository",
            "GitHubActivityChooseRepository",
            "GitHubActivityRepository",
            "GitHubActivityRepositoryDescription",
            settings::normalized_github_repository,
            "GitHubActivityInvalidRepository",
            DockSettings::github_activity_repositories,
            DockSettings::set_github_activity_repositories,
            |view| &mut view.github_activity_repository_status,
            |len| len >= settings::MAX_GITHUB_ACTIVITY_REPOSITORIES,
        );
        let description = self
            .github_activity_repository_status
            .clone()
            .unwrap_or_else(|| loc::t(loc::Key::GitHubActivityRepositoryDescription).to_owned());
        rows.extend(self.list_editor_rows(
            t,
            cx,
            None,
            Some("\u{E8B7}"),
            loc::t(loc::Key::GitHubActivityRepository).to_owned(),
            Some(description.into()),
            add_button,
            SettingRowLayout::Stack,
            &repositories,
            None,
            |repository, _| {
                (
                    loc::t(loc::Key::GitHubActivityRepository).to_owned(),
                    Some(repository.clone().into()),
                )
            },
            |cx, repository, _| {
                self.github_activity_remove_button(
                    t,
                    cx,
                    format!("github-account-remove-repository-{repository}"),
                    repository.clone(),
                    DockSettings::github_activity_repositories,
                    DockSettings::set_github_activity_repositories,
                    |view| &mut view.github_activity_repository_status,
                )
            },
        ));
        rows
    }

    pub(crate) fn render_github_activity_drawer(
        &self,
        t: &UiTheme,
        _window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let refresh_options = [5_u32, 15, 30, 60]
            .into_iter()
            .map(|minutes| {
                (
                    loc::t(loc::Key::MinutesShort.arg(&minutes.to_string())),
                    minutes,
                )
            })
            .collect();

        let mut rows = vec![
            self.account_link_row(
                "github",
                loc::t(loc::Key::GitHubActivityAccount).to_owned(),
                t,
                cx,
            ),
            self.setting_row(
                None,
                t,
                Some("\u{E895}"),
                loc::t(loc::Key::GitHubActivityRefresh),
                Some(loc::t(loc::Key::GitHubActivityRefreshDescription).into()),
                self.enum_dropdown(
                    "github-activity-refresh",
                    t,
                    refresh_options,
                    self.settings.github_activity_refresh_minutes(),
                    |this, minutes, cx| {
                        this.settings.set_github_activity_refresh_minutes(minutes);
                        this.auto_save(cx);
                    },
                    cx,
                ),
                SettingRowLayout::Inline,
            )
            .into_any_element(),
            self.setting_row(
                Some("GitHubActivityReviewAlerts"),
                t,
                Some("\u{E7F4}"),
                loc::t(loc::Key::GitHubActivityReviewAlerts),
                Some(loc::t(loc::Key::GitHubActivityReviewAlertsDescription).into()),
                self.bool_switch(
                    "github-activity-review-alerts",
                    t,
                    BoolSwitchBinding::Custom {
                        checked: self.settings.github_activity_review_alerts(),
                        on_toggle: std::rc::Rc::new(|this, _win, cx| {
                            let enabled = !this.settings.github_activity_review_alerts();
                            this.settings.set_github_activity_review_alerts(enabled);
                            this.auto_save(cx);
                        }),
                    },
                    cx,
                ),
                SettingRowLayout::Inline,
            ),
        ];

        // Additional usernames, each with its own dock chip (`githubactivity:<n>`).
        // The setter validates GitHub logins, dedupes and caps the total at 4.
        let usernames = self.settings.github_activity_extra_usernames();
        let add_username_button = self.github_activity_add_button(
            t,
            cx,
            "github-activity-add-username",
            "GitHubActivityAccount",
            "GitHubActivityAccount",
            "GitHubActivityExtraAccountDescription",
            settings::normalized_github_username,
            "GitHubActivityInvalidUsername",
            DockSettings::github_activity_extra_usernames,
            DockSettings::set_github_activity_extra_usernames,
            |view| &mut view.github_activity_username_status,
            |len| len + 1 >= settings::MAX_GITHUB_ACTIVITY_INSTANCES,
        );
        let username_description = self
            .github_activity_username_status
            .clone()
            .unwrap_or_else(|| loc::t(loc::Key::GitHubActivityExtraAccountDescription).to_owned());
        rows.extend(self.list_editor_rows(
            t,
            cx,
            None,
            Some("\u{E8D7}"),
            loc::t(loc::Key::GitHubActivityAccount).to_owned(),
            Some(username_description.into()),
            add_username_button,
            SettingRowLayout::Stack,
            &usernames,
            None,
            |username, _| {
                (
                    loc::t(loc::Key::GitHubActivityAccount).to_owned(),
                    Some(format!("@{username}").into()),
                )
            },
            |cx, username, _| {
                self.github_activity_remove_button(
                    t,
                    cx,
                    format!("github-activity-remove-username-{username}"),
                    username.clone(),
                    DockSettings::github_activity_extra_usernames,
                    DockSettings::set_github_activity_extra_usernames,
                    |view| &mut view.github_activity_username_status,
                )
            },
        ));
        rows
    }
}

/// Runs the shared add-button flow for one list against its own status slot.
/// Returns the normalized entry on success, or the localized error key for
/// invalid input, a duplicate, or the list cap.
#[allow(clippy::too_many_arguments)]
fn add_github_activity_entry(
    entered: &str,
    normalize: fn(&str) -> Option<String>,
    invalid_key: &'static str,
    existing: &[String],
    at_cap: bool,
    duplicate_key: &'static str,
    limit_key: &'static str,
) -> Result<String, &'static str> {
    let Some(entry) = normalize(entered) else {
        return Err(invalid_key);
    };
    if existing
        .iter()
        .any(|existing| existing.eq_ignore_ascii_case(&entry))
    {
        return Err(duplicate_key);
    }
    if at_cap {
        return Err(limit_key);
    }
    Ok(entry)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn repository_and_username_status_fields_are_independent(cx: &mut gpui::TestAppContext) {
        let _window_guard = crate::window_chrome::settings_view_test_guard();
        let (view, cx) = cx.add_window_view(|window, cx| {
            SettingsView::new_isolated_preview(
                DockSettings::default(),
                SettingsPage::Widgets,
                gpui::size(gpui::px(1180.0), gpui::px(860.0)),
                window,
                cx,
            )
        });
        cx.run_until_parked();
        view.update(cx, |view, _| {
            view.github_activity_repository_status = Some("repository error".to_owned());
            view.github_activity_username_status = Some("username error".to_owned());
            // Clearing one list's status leaves the other list's message intact.
            view.github_activity_repository_status = None;
            assert_eq!(
                view.github_activity_username_status.as_deref(),
                Some("username error")
            );
        });
    }

    #[test]
    fn add_entry_validation_reports_the_owning_list_error() {
        let existing = vec!["owner/repo".to_owned()];
        assert_eq!(
            add_github_activity_entry(
                "bad repo!",
                settings::normalized_github_repository,
                "GitHubActivityInvalidRepository",
                &existing,
                false,
                "GitHubActivityRepositoryDuplicate",
                "GitHubActivityRepositoryLimit",
            ),
            Err("GitHubActivityInvalidRepository")
        );
        assert_eq!(
            add_github_activity_entry(
                "OWNER/REPO",
                settings::normalized_github_repository,
                "GitHubActivityInvalidRepository",
                &existing,
                false,
                "GitHubActivityRepositoryDuplicate",
                "GitHubActivityRepositoryLimit",
            ),
            Err("GitHubActivityRepositoryDuplicate")
        );
        assert_eq!(
            add_github_activity_entry(
                "some-user",
                settings::normalized_github_username,
                "GitHubActivityInvalidUsername",
                &[],
                true,
                "GitHubActivityRepositoryDuplicate",
                "GitHubActivityRepositoryLimit",
            ),
            Err("GitHubActivityRepositoryLimit")
        );
        assert_eq!(
            add_github_activity_entry(
                "some-user",
                settings::normalized_github_username,
                "GitHubActivityInvalidUsername",
                &[],
                false,
                "GitHubActivityRepositoryDuplicate",
                "GitHubActivityRepositoryLimit",
            ),
            Ok("some-user".to_owned())
        );
    }
}

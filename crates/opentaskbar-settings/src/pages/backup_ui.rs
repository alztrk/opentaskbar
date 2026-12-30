#![allow(clippy::implicit_clone, clippy::map_unwrap_or)]
use crate::*;
use opentaskbar_design::tokens::TypeRole;

impl SettingsView {
    pub(crate) fn render_backup_ui(&self, t: &UiTheme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        // Every button here opens a blocking Win32 file picker. It must never run inside the
        // click listener, where `AppCell` is borrowed and the picker's own message pump would
        // dispatch pending tasks straight into a `RefCell already borrowed` panic.
        let action_bar = div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.0))
            .child(button(
                "btn-backup-export",
                t,
                loc::t(loc::Key::ThemePackExport),
                ButtonVariant::Secondary,
                cx.listener(|this, _, _, cx| {
                    if this.backup_busy {
                        return;
                    }
                    if this.isolated_preview {
                        loc::t(loc::Key::WidgetPreviewSampleData)
                            .clone_into(&mut this.backup_status);
                        cx.notify();
                        return;
                    }
                    let Some(generation) = this.begin_backup_work() else {
                        return;
                    };
                    let settings = this.settings_for_export();
                    cx.spawn(async move |this, cx| {
                        let result = cx
                            .background_executor()
                            .spawn(async move { try_build_backup(&settings) })
                            .await;
                        let _ = this.update(cx, move |view, cx| {
                            if view.backup_generation != generation {
                                return;
                            }
                            let data = match result {
                                Ok(data) => data,
                                Err(err) => {
                                    view.complete_backup_work(generation);
                                    view.backup_status =
                                        format!("{}: {err}", loc::t(loc::Key::BackupExportFailed));
                                    cx.notify();
                                    return;
                                }
                            };
                            let filter = loc::t(loc::Key::BackupArchiveName);
                            run_modal_then(
                                cx,
                                move || {
                                    prompt::save_file(
                                        loc::t(loc::Key::FullBackupExport),
                                        "opentaskbar-backup.otbackup",
                                        filter,
                                        "*.otbackup",
                                    )
                                },
                                move |view, path, cx| {
                                    if view.backup_generation != generation {
                                        return;
                                    }
                                    let Some(path) = path else {
                                        view.complete_backup_work(generation);
                                        cx.notify();
                                        return;
                                    };
                                    let path_label = path.to_string_lossy().into_owned();
                                    cx.spawn(async move |this, cx| {
                                        let result = cx
                                            .background_executor()
                                            .spawn(async move { std::fs::write(&path, data) })
                                            .await;
                                        let _ = this.update(cx, move |view, cx| {
                                            if !view.complete_backup_work(generation) {
                                                return;
                                            }
                                            view.backup_status = match result {
                                                Ok(()) => loc::t(
                                                    loc::Key::BackupExported.arg(&path_label),
                                                ),
                                                Err(err) => loc::t(
                                                    loc::Key::BackupErrorWithPath
                                                        .args(&[&path_label, &err.to_string()]),
                                                ),
                                            };
                                            cx.notify();
                                        });
                                    })
                                    .detach();
                                },
                            );
                        });
                    })
                    .detach();
                }),
            ))
            .child(button(
                "btn-backup-inspect",
                t,
                loc::t(loc::Key::FullBackupInspect),
                ButtonVariant::Secondary,
                cx.listener(|this, _, _, cx| {
                    if this.backup_busy {
                        return;
                    }
                    if this.isolated_preview {
                        loc::t(loc::Key::WidgetPreviewSampleData)
                            .clone_into(&mut this.backup_status);
                        cx.notify();
                        return;
                    }
                    let filter = loc::t(loc::Key::BackupArchiveName);
                    run_modal_then(
                        cx,
                        move || {
                            prompt::open_file(
                                loc::t(loc::Key::FullBackupInspect),
                                filter,
                                "*.otbackup",
                            )
                        },
                        move |this, path, cx| {
                            let Some(path) = path else {
                                return;
                            };
                            let Some(generation) = this.begin_backup_work() else {
                                return;
                            };
                            let path_label = path.to_string_lossy().into_owned();
                            cx.spawn(async move |this, cx| {
                                let result = cx
                                    .background_executor()
                                    .spawn(async move {
                                        read_backup_file(&path).map(|data| inspect_backup(&data))
                                    })
                                    .await;
                                let _ = this.update(cx, move |view, cx| {
                                    if !view.complete_backup_work(generation) {
                                        return;
                                    }
                                    match result {
                                        Ok(preview) => {
                                            view.backup_status = if preview.valid {
                                                loc::t(loc::Key::BackupValid.arg(&path_label))
                                            } else {
                                                loc::t(loc::Key::BackupErrorWithPath.args(&[
                                                    &path_label,
                                                    preview.error.as_deref().unwrap_or_default(),
                                                ]))
                                            };
                                            view.backup_preview = Some(preview);
                                        }
                                        Err(err) => {
                                            view.backup_status =
                                                loc::t(loc::Key::BackupReadFailed.arg(&err));
                                        }
                                    }
                                    cx.notify();
                                });
                            })
                            .detach();
                        },
                    );
                }),
            ))
            .child(button(
                "btn-backup-import",
                t,
                loc::t(loc::Key::ThemePackImport),
                ButtonVariant::Secondary,
                cx.listener(|this, _, _, cx| {
                    if this.backup_busy {
                        return;
                    }
                    if this.isolated_preview {
                        loc::t(loc::Key::WidgetPreviewSampleData)
                            .clone_into(&mut this.backup_status);
                        cx.notify();
                        return;
                    }
                    let filter = loc::t(loc::Key::BackupArchiveName);
                    run_modal_then(
                        cx,
                        move || {
                            prompt::open_file(
                                loc::t(loc::Key::FullBackupImport),
                                filter,
                                "*.otbackup",
                            )
                        },
                        move |this, path, cx| {
                            let Some(path) = path else {
                                return;
                            };
                            // Confirm before parsing: the import overwrites
                            // every setting (incl. pending edits). Archive and
                            // theme work starts after confirmation on a worker.
                            let has_pending = this.settings != this.saved_settings;
                            let title = loc::t(loc::Key::SettingImportConfirmTitle);
                            let message = loc::t(if has_pending {
                                "SettingImportConfirmPendingMessage"
                            } else {
                                "SettingImportConfirmMessage"
                            });
                            run_modal_then(
                                cx,
                                move || prompt::confirm_replace(title, message),
                                move |this, confirmed, cx| {
                                    if !confirmed {
                                        return;
                                    }
                                    this.import_backup_async(path, cx);
                                },
                            );
                        },
                    );
                }),
            ));

        let mut rows: Vec<AnyElement> = vec![
            // Three archive buttons: stacked below the label so they wrap inside the card
            // instead of overlapping the row title or the next row.
            self.setting_row(
                None,
                t,
                Some("\u{EDE1}"),
                loc::t(loc::Key::FullBackupArchive),
                Some(loc::t(loc::Key::SettingDescFullBackupArchive).into()),
                action_bar,
                SettingRowLayout::Stack,
            )
            .into_any_element(),
        ];
        if let Some(preview) = &self.backup_preview
            && preview.valid
        {
            rows.push(
                div()
                    .w_full()
                    .px(px(16.0))
                    .pb(px(8.0))
                    .text_size(px(fonts::scaled_role_size(TypeRole::Metadata)))
                    .text_color(rgba(t.text_primary))
                    .child(loc::t(
                        loc::Key::BackupSummary.args(&[
                            &preview.pinned_apps.to_string(),
                            &preview.theme_files.to_string(),
                            preview
                                .settings
                                .as_ref()
                                .map(|s| s.weather_city.as_str())
                                .unwrap_or("–"),
                        ]),
                    ))
                    .into_any_element(),
            );
        }
        rows
    }
}

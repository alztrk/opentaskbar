use std::path::PathBuf;

use opentaskbar_core::settings::{self, DockSettings};

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> std::io::Result<Self> {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos());
        let path = std::env::temp_dir().join(format!(
            "opentaskbar-settings-stamp-{}-{stamp}",
            std::process::id()
        ));
        std::fs::create_dir_all(&path)?;
        Ok(Self(path))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _cleanup_result = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn update_stamp_stops_matching_after_a_later_writer_commits() -> std::io::Result<()> {
    let dir = TempDir::new()?;
    let path = dir.0.join("settings.json");
    let second_path = path.clone();
    let mut first = DockSettings::default();
    first
        .extra
        .insert("StampProbe".to_owned(), serde_json::json!("first writer"));
    let mut second = DockSettings::default();
    second.extra.insert(
        "StampProbe".to_owned(),
        serde_json::json!("second writer with a different-length settings snapshot"),
    );
    let (started_tx, started_rx) = std::sync::mpsc::channel();
    let mut second_writer = None;
    let first_update = settings::update_settings_with_stamp(&path, |_| {
        second_writer = Some(std::thread::spawn(move || {
            started_tx.send(()).map_err(std::io::Error::other)?;
            settings::update_settings_with_stamp(&second_path, |_| {
                Ok::<_, std::io::Error>(Some(second))
            })
        }));
        started_rx.recv().map_err(std::io::Error::other)?;
        Ok::<_, std::io::Error>(Some(first))
    })?;
    let (_, first_stamp) =
        first_update.ok_or_else(|| std::io::Error::other("first update returned no snapshot"))?;
    let first_stamp =
        first_stamp.ok_or_else(|| std::io::Error::other("first update returned no file stamp"))?;
    let second_update = second_writer
        .ok_or_else(|| std::io::Error::other("second writer was not started"))?
        .join()
        .map_err(|_| std::io::Error::other("second writer thread panicked"))??;
    let (_, second_stamp) =
        second_update.ok_or_else(|| std::io::Error::other("second update returned no snapshot"))?;
    let second_stamp = second_stamp
        .ok_or_else(|| std::io::Error::other("second update returned no file stamp"))?;

    assert_ne!(first_stamp, second_stamp);
    assert!(!settings::settings_file_matches_stamp(&path, first_stamp));
    assert!(settings::settings_file_matches_stamp(&path, second_stamp));
    Ok(())
}

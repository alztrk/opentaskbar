use std::path::PathBuf;

use opentaskbar_core::settings::{self, DockSettings};

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos());
        let path = std::env::temp_dir().join(format!(
            "opentaskbar-settings-stamp-{}-{stamp}",
            std::process::id()
        ));
        std::fs::create_dir_all(&path).expect("create temp directory");
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn update_stamp_stops_matching_after_a_later_writer_commits() {
    let dir = TempDir::new();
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
    let (_, first_stamp) = settings::update_settings_with_stamp(&path, |_| {
        second_writer = Some(std::thread::spawn(move || {
            started_tx.send(()).expect("signal second writer start");
            settings::update_settings(&second_path, |_| Ok::<_, std::io::Error>(Some(second)))
        }));
        started_rx.recv().expect("second writer starts");
        Ok::<_, std::io::Error>(Some(first))
    })
    .expect("first update")
    .expect("first update snapshot");
    let first_stamp = first_stamp.expect("first file stamp");
    let second_update = second_writer
        .expect("second writer was started")
        .join()
        .expect("second writer thread exits")
        .expect("second update");
    let (_, second_stamp) = second_update.expect("second update snapshot");
    let second_stamp = second_stamp.expect("second file stamp");

    assert_ne!(first_stamp, second_stamp);
    assert!(!settings::settings_file_matches_stamp(&path, first_stamp));
    assert!(settings::settings_file_matches_stamp(&path, second_stamp));
}

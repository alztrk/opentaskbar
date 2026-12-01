use super::*;

#[test]
fn status_variants_are_comparable_and_distinct() {
    let all = [
        JumpListStatus::Ready,
        JumpListStatus::Empty,
        JumpListStatus::IdentityUnavailable,
        JumpListStatus::Unsupported,
        JumpListStatus::Unavailable,
    ];
    for (index, status) in all.iter().enumerate() {
        for (other_index, other) in all.iter().enumerate() {
            assert_eq!(status == other, index == other_index);
        }
    }
}

#[test]
fn entries_and_groups_preserve_titles_and_separators() {
    let entry = JumpListEntry {
        command_id: 7,
        title: "Private window".to_owned(),
        icon: None,
        is_separator: false,
    };
    let separator = JumpListEntry {
        command_id: 0,
        title: String::new(),
        icon: None,
        is_separator: true,
    };
    let group = JumpListGroup {
        kind: JumpListGroupKind::Tasks,
        title: "Tasks".to_owned(),
        entries: vec![entry.clone(), separator.clone()],
    };
    assert_eq!(group.entries.len(), 2);
    assert_eq!(group.entries[0].title, "Private window");
    assert_eq!(group.entries[0].command_id, 7);
    assert!(group.entries[1].is_separator);
    assert_eq!(group.entries[1].command_id, 0);
    assert_eq!(entry, group.entries[0].clone());
    assert_eq!(separator, group.entries[1].clone());
}

#[test]
fn wide_strings_round_trip_including_non_ascii() {
    let original = "Özel Görevler - özel pencere";
    let encoded = wide(original);
    assert_eq!(encoded.last(), Some(&0));
    assert_eq!(from_wide(encoded.as_ptr()), original);
    assert_eq!(from_wide_buffer(&encoded), original);
}

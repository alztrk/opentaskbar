use super::*;

fn element_text<'a>(doc: &'a roxmltree::Document<'_>, path: &[&str]) -> Option<&'a str> {
    let mut node = doc.root_element();
    for name in path {
        node = node.children().find(|child| child.has_tag_name(*name))?;
    }
    node.text()
}

#[test]
fn task_xml_starts_the_executable_at_this_users_logon_without_limits() {
    let xml = task_xml(
        r"C:\Users\A & B\Programs\OpenTaskbar\OpenTaskbar.exe",
        r"C:\Users\A & B\Programs\OpenTaskbar",
        r"PC\a<b>",
    );
    let doc = roxmltree::Document::parse(&xml).expect("task XML must be well formed");

    assert_eq!(
        element_text(&doc, &["Triggers", "LogonTrigger", "UserId"]),
        Some(r"PC\a<b>")
    );
    assert_eq!(
        element_text(&doc, &["Triggers", "LogonTrigger", "Delay"]),
        None,
        "the logon trigger must not add a delay"
    );
    assert_eq!(
        element_text(&doc, &["Principals", "Principal", "RunLevel"]),
        Some("LeastPrivilege")
    );
    assert_eq!(
        element_text(&doc, &["Principals", "Principal", "LogonType"]),
        Some("InteractiveToken")
    );
    assert_eq!(
        element_text(&doc, &["Actions", "Exec", "Command"]),
        Some(r#""C:\Users\A & B\Programs\OpenTaskbar\OpenTaskbar.exe""#)
    );
    assert_eq!(
        element_text(&doc, &["Actions", "Exec", "Arguments"]),
        Some(LOGON_ARG)
    );
    assert_eq!(
        element_text(&doc, &["Actions", "Exec", "WorkingDirectory"]),
        Some(r"C:\Users\A & B\Programs\OpenTaskbar")
    );
    assert_eq!(
        element_text(&doc, &["Settings", "ExecutionTimeLimit"]),
        Some("PT0S"),
        "the default 72 h limit would terminate the dock"
    );
    assert_eq!(element_text(&doc, &["Settings", "Priority"]), Some("4"));
    assert_eq!(
        element_text(&doc, &["Settings", "DisallowStartIfOnBatteries"]),
        Some("false")
    );
    assert_eq!(
        element_text(&doc, &["Settings", "StopIfGoingOnBatteries"]),
        Some("false")
    );
}

#[test]
fn per_user_task_names_separate_accounts_with_the_same_username() {
    let local = user_task_name_for_identity(
        "OpenTaskbar",
        Some("S-1-5-21-10-20-30-1001"),
        Some(r"PC\alex"),
    );
    let domain = user_task_name_for_identity(
        "OpenTaskbar",
        Some("S-1-5-21-10-20-30-2002"),
        Some(r"CONTOSO\alex"),
    );

    assert_eq!(local, "OpenTaskbar-S-1-5-21-10-20-30-1001");
    assert_eq!(domain, "OpenTaskbar-S-1-5-21-10-20-30-2002");
    assert_ne!(local, domain);
    assert_eq!(
        user_task_name_for_identity("OpenTaskbar", None, Some(r"CONTOSO\alex")),
        "OpenTaskbar-CONTOSO_alex"
    );
}

#[test]
fn legacy_task_cleanup_requires_an_exact_account_principal_match() {
    assert!(task_principal_matches(r"CONTOSO\alex", r"contoso\Alex"));
    assert!(!task_principal_matches(r"OTHER\alex", r"CONTOSO\alex"));
}

#[test]
fn wait_until_returns_immediately_when_already_ready() {
    let mut pauses = 0;
    assert!(wait_until(|| true, 5, || pauses += 1));
    assert_eq!(pauses, 0);
}

#[test]
fn wait_until_pauses_between_attempts_until_ready() {
    let mut checks = 0;
    let mut pauses = 0;
    let ready = wait_until(
        || {
            checks += 1;
            checks == 3
        },
        5,
        || pauses += 1,
    );
    assert!(ready);
    assert_eq!((checks, pauses), (3, 2));
}

#[test]
fn wait_until_gives_up_after_the_attempt_budget() {
    let mut checks = 0;
    let mut pauses = 0;
    let ready = wait_until(
        || {
            checks += 1;
            false
        },
        4,
        || pauses += 1,
    );
    assert!(!ready);
    assert_eq!((checks, pauses), (4, 3));
}

#[test]
fn wait_until_with_no_attempts_is_not_ready() {
    assert!(!wait_until(|| true, 0, || {}));
}

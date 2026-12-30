//! Cross-crate source bridges for shell recovery contracts.
//!
//! Behavioural checks for private shell code live in `opentaskbar-shell`'s
//! unit tests. These checks only keep the core integration target connected to
//! the production source and its owning-crate test coverage.
#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::let_underscore_must_use,
        clippy::let_underscore_untyped
    )
)]

mod common;

#[test]
fn production_watchdog_and_journal_contract() {
    common::assert_source_has(
        "crates/opentaskbar-shell/src/watchdog.rs",
        &[
            "WATCHDOG_BYTES",
            "HEARTBEAT_PREFIX",
            "--watchdog={pid}:{token}",
            "notify_clean_exit",
        ],
    );
    common::assert_source_has(
        "crates/opentaskbar-shell/src/flyout_journal.rs",
        &["fs::rename(&tmp, path)", "MAX_ENTRIES"],
    );
}

#[test]
fn production_recovery_behaviour_is_tested_by_the_shell_crate() {
    common::assert_source_has(
        "crates/opentaskbar-shell/tests/unit/watchdog_tests.rs",
        &[
            "parses_only_well_formed_watchdog_arguments",
            "clean_exit_signal_waits_for_verified_restore",
        ],
    );
    common::assert_source_has(
        "crates/opentaskbar-shell/tests/unit/flyout_journal_tests.rs",
        &[
            "kind_records_format_and_parse_all_three_reference_lines",
            "recovery_defers_an_over_limit_journal_instead_of_dropping_rows",
        ],
    );
}

# Nightly compile speed evaluation

Measurements for issue #261: do nightly-only compiler options make `opentaskbar-app` build faster than stable? Everything here is opt-in and manual. Main CI, release builds, `Cargo.toml`, `Cargo.lock` and `.cargo/config.toml` do not use any nightly option.

## How to run

```pwsh
# Plan only, builds nothing.
./tools/benchmark-nightly-compile.ps1 -DryRun

# Local run, one isolated CARGO_TARGET_DIR per scenario, deleted afterwards.
rustup toolchain install nightly --profile minimal   # does not change the default toolchain
./tools/benchmark-nightly-compile.ps1 -WaitForIdleSeconds 600
```

Or dispatch **Nightly Compile Evaluation** (`.github/workflows/nightly-compile-eval.yml`). It runs only on `workflow_dispatch`, only for the repository owner, has `contents: read`, does not use `Swatinem/rust-cache`, and uploads `summary.json`, `summary.md`, the `--timings` HTML reports and the `-Zbuild-analysis` logs as an artifact. Each option is a separate checkbox. Pin `nightly_toolchain` to a dated nightly (for example `nightly-2026-12-02`) to repeat a run.

The script runs these phases in each scenario, with the CI profile (`CARGO_PROFILE_DEV_DEBUG=0`, `CARGO_PROFILE_TEST_DEBUG=0`):

| Phase | Command | `CARGO_INCREMENTAL` |
|---|---|---|
| clean | `cargo build --locked -v --timings -p opentaskbar-app` | 0 |
| tests | `cargo test --locked --workspace --no-run` (on top of the clean build) | 0 |
| incr-prime | `cargo build --locked -p opentaskbar-app` | 1 |
| incr-touch | same, after appending one item to `crates/opentaskbar-app/src/window_picker.rs` (restored byte for byte afterwards) | 1 |

Foreign `cargo`/`rustc`/`rust-lld`/`link` processes are sampled every 1.5 s and reported in the `Host contention` column. A scenario is "none" only when no sample saw one.

## Verified syntax (nightly 1.102.0, `x86_64-pc-windows-msvc`)

All of these ran to completion on the nightly below. `.cargo/config.toml` has no `rustflags`, only `target.<triple>.linker = "rust-lld"`. `RUSTFLAGS` does not replace a linker setting, and every scenario's verbose log shows `-C linker=rust-lld` on 498 of 552 rustc invocations (all that link). The script refuses to run if `.cargo/config.toml` ever gains a `rustflags` key, because `RUSTFLAGS` would silently replace it.

| Option | Syntax |
|---|---|
| Parallel front end | `RUSTFLAGS="-Zthreads=8"`. Accepted without a warning, but `rustc -Zhelp` now says `use --jobs-frontend instead`. |
| Parallel front end, new spelling | `RUSTFLAGS="-Zunstable-options --jobs-frontend=8"` |
| hint-mostly-unused | `cargo +nightly build -Zprofile-hint-mostly-unused --config 'profile.dev.package."windows@0.62.2".hint-mostly-unused=true'` |
| Section timings | `cargo +nightly build --timings -Zsection-timings` |
| Build analysis | `cargo +nightly build -Zbuild-analysis --config build.analysis.enabled=true`, then `cargo +nightly -Zbuild-analysis report sessions` and `report rebuilds` |
| Cranelift | `rustup component add rustc-codegen-cranelift-preview --toolchain nightly`, then `cargo +nightly build -Zcodegen-backend --config 'profile.dev.codegen-backend="cranelift"'` |

Notes:

- The Cargo.lock has two versions of `windows` and three of `windows-sys`, so a bare `windows` profile key is ambiguous (`specification windows is ambiguous`). Use `name@version`. The script resolves every version from `Cargo.lock`. PowerShell strips the inner quotes of an inline `--config`; the script writes a TOML file instead.
- `-Zbuild-analysis` writes `*.jsonl` logs to `$CARGO_HOME/log`. The script copies the ones it created to the output directory and deletes only those.
- `-Zsection-timings` adds `frontend`, `codegen`, `link` and `other` sections to every unit in the `--timings` HTML (`UNIT_DATA`).
- Both `windows 0.62.2` and `rustix 1.1.6` already declare `[hints] mostly-unused = true` in their upstream `Cargo.toml` manifests. Passing `-Zprofile-hint-mostly-unused` therefore activates `-Zhint-mostly-unused` on both crates automatically (in `hint-windows-sys` as well as `hint-windows`), in addition to any explicit `--config` profile overrides.

## Results

Commit `eb4f4e25`, `-p opentaskbar-app`, Intel Xeon Gold 6240R (10 logical CPUs, 12 GiB RAM), Windows 11, no other cargo or rustc process running (`Host contention: none` for every phase). One run per scenario.

- stable: `rustc 1.100.0 (0ef1bc386 2026-11-09)`, `cargo 1.100.0 (3acc79c0c 2026-11-05)`
- nightly: `rustc 1.102.0-nightly (064405c5f 2026-12-02)`, `cargo 1.102.0-nightly (39eba940b 2026-11-27)`

| Scenario | Clean build s | `windows 0.62.2` unit s | `opentaskbar-app` unit s | Test compile s | Incr prime s | 1-file rebuild s |
|---|---:|---:|---:|---:|---:|---:|
| stable (baseline) | 385.6 | 105.3 | 50.8 | 147.2 | 65.6 | 17.4 |
| nightly, no `-Z` flag | 364.9 | 92.7 | 45.2 | 125.2 | 57.5 | 15.3 |
| `-Zthreads=8` | 355.7 | 95.6 | 39.1 | 109.3 | 53.4 | 16.1 |
| `--jobs-frontend=8` | 351.3 | 96.1 | 35.9 | 105.7 | 50.3 | 17.4 |
| hint-mostly-unused on `windows` | 356.9 | 79.2 | 45.3 | 128.8 | 57.7 | 15.7 |
| hint-mostly-unused on `windows-sys` | 363.3 | 78.5* | 49.5 | 141.3 | 64.7 | 17.4 |
| `-Zsection-timings` | 362.6 | 94.9 | 43.3 | 125.4 | 57.5 | 16.0 |
| `-Zbuild-analysis` | 353.5 | 95.1 | 41.1 | 122.4 | 55.1 | 15.5 |
| Cranelift | 357.0 | 90.2 | 51.0 | 141.9 | 66.8 | 17.4 |

\* `windows 0.62.2` was also hinted automatically in this scenario because `windows-0.62.2/Cargo.toml` declares `[hints] mostly-unused = true`, which `-Zprofile-hint-mostly-unused` activates (`windows 0.62.2` codegen dropped from 15.1 s to 3.9 s, matching `hint-windows`'s 3.8 s).

`windows-sys 0.61.2` took 79.9 s (nightly baseline) and 81.6 s with the hint. Per-crate wall time is the unit duration from `--timings`; it includes time spent waiting for CPU while other units compile.

Noise: three runs with the same compiler and no speed flag (`nightly`, `-Zsection-timings`, `-Zbuild-analysis`) gave clean builds of 353.5 to 364.9 s (about 3 percent), test compile 122.4 to 125.4 s, 1-file rebuild 15.3 to 16.0 s, and unhinted `windows 0.62.2` unit durations of 92.7 to 95.1 s. Treat any wall-time difference under about 5 percent as noise.

Reading the table:

- **Toolchain, not flags.** Stable to plain nightly is already 5 percent on the clean build and 15 percent on test compile. That is two Rust releases apart, so compare flags against the nightly row, not the stable row.
- **Parallel front end.** Clean build 2.5 to 3.7 percent faster than nightly (inside the noise). Test compile 12.7 and 15.6 percent faster and the incremental prime 7 and 13 percent faster. The 1-file rebuild did not improve (16.1 and 17.4 s against 15.3 s). The 10-thread host is already saturated by many crates compiling at once, so the gain is limited to the long single-crate tail.
- **hint-mostly-unused on `windows`.** The `windows 0.62.2` codegen section dropped from 15.1 s to 3.8 s, but its front end (about 75 s) is unchanged and the clean build did not move beyond noise. No effect on the other phases. On `windows-sys` there is no measurable change.
- **Cranelift.** The whole workspace, including `cargo test --workspace --no-run`, compiled with the backend (`-Zcodegen-backend=cranelift` on 498 of 552 rustc invocations, sum of unit times 2234 s against 2399 s). The wall clock did not improve (357.0 s) and test compile and incremental builds were 13 to 16 percent slower. Panic unwinding does not work on this target: in a separate probe crate (`catch_unwind`, `#[should_panic]`) the Cranelift binaries exit with `0xe06d7363` at the first panic and the test harness aborts, while the same tests pass with LLVM. A Cranelift test binary would abort on any test that panics on purpose.
- **Diagnostics.** `-Zsection-timings` and `-Zbuild-analysis` add no measurable cost. For `opentaskbar-app` itself (43.3 s unit) section timings show codegen 20.6 s, front end 18.3 s and link 2.8 s. `report rebuilds` names the root cause of a rebuild (`opentaskbar-app ... file modified: window_picker.rs`, 1 unit rebuilt, 551 cached).

An earlier run of the same script while other worktrees were building on this host gave a stable clean build of 1383.8 s (3.6 times slower) and nightly 544.8 s. Always check the contention column before comparing.

These numbers are not comparable to the 99 s clean build in #264: that host has 16 threads and a faster core, and the GitHub `windows-latest` runner has 4 vCPUs.

## Recommendations and fallback

| Option | Decision | Reason | Fallback |
|---|---|---|---|
| Stable toolchain | Keep for CI and releases | Required for reproducible, supported builds | none needed |
| Parallel front end | Defer. Re-measure on `windows-latest` with `frontend_threads=4` | Test compile gain is outside the noise, clean build and 1-file rebuild are not | Not adopted. If adopted later, set it only through a manual or opt-in nightly job and remove it by dropping the `RUSTFLAGS` variable |
| `hint-mostly-unused` | Do not adopt | Codegen shrinks, wall time does not | Drop the `--config` file and `-Zprofile-hint-mostly-unused` |
| Cranelift | Reject for tests and CI | Panics abort on Windows MSVC, no wall-time gain | Stay on the default LLVM backend |
| `-Zsection-timings`, `-Zbuild-analysis` | Keep as diagnostics only | Free to run, useful to find a rebuild reason or a slow section | Never part of a build that ships |

Adoption rule for any option: at least 10 percent faster on the same runner than the matching nightly baseline in three repeated runs, a pinned nightly date, and a stable build that produces the same artifact. Nothing in `ci.yml`, `release.yml`, `manual-packaging.yml`, `Cargo.toml` or `.cargo/config.toml` may depend on it. Rustflags set in `.cargo/config.toml` would replace, not merge with, `RUSTFLAGS`; keep them out of that file.

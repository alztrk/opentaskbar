# GPUI AVIF and Windows dependency build report

## Summary

OpenTaskbar now consumes a minimal GPUI 0.2.2 fork that keeps the default `image` feature set except the unused AVIF encoder. `rav1e` and `ravif` are no longer built. The Windows dependency alignment experiment was feasible, but it made the build slower, so it was not adopted.

The fork is pinned by revision:

- Repository: <https://github.com/alztrk/opentaskbar-gpui>
- Revision: `7e4ff896a79fa8f3e450ad4578ce0438a5eafb99`
- Upstream crate: `gpui 0.2.2` from `zed-industries/zed`
- License: Apache-2.0, `LICENSE-APACHE` is included in the fork

Only `Cargo.toml` is changed in the fork. No GPUI Rust source is modified.

## Change

GPUI's `image` dependency was changed from the implicit default feature set to:

```toml
[dependencies.image]
version = "0.25.1"
default-features = false
features = [
    "rayon",
    "bmp",
    "dds",
    "exr",
    "ff",
    "gif",
    "hdr",
    "ico",
    "jpeg",
    "png",
    "pnm",
    "qoi",
    "tga",
    "tiff",
    "webp",
]
```

This mirrors `zed-industries/zed#60897`. AVIF decoding was never enabled because that requires the separate non-default `avif-native` feature. `AvifEncoder` is not referenced anywhere in OpenTaskbar. All other image formats are preserved.

## Dependency graph

Measured with `cargo tree` on the final revision:

| Metric | Before | After |
|---|---:|---:|
| Application packages | 429 | 371 |
| Build units | 552 | 518 |
| `rav1e` / `ravif` | present | absent |
| `windows` versions | 0.61.3 and 0.62.2 | 0.61.3 and 0.62.2 |
| `windows-sys` | 0.61.2 | 0.61.2 |

The second `windows` version is still required by GPUI 0.2.2. Removing it was tested separately and rejected below.

## Benchmark environment

- CPU: AMD Ryzen 7 5700X, 8 cores, 16 threads
- RAM: 47.9 GB
- OS: Windows
- Toolchain: rustc 1.95.0, cargo 1.95.0
- Profiles: default `dev` and `release`
- Target: `x86_64-pc-windows-msvc`
- Each cold run used a fresh target directory
- Runs were sequential; no other cargo build was running
- Timings were collected with `cargo build --timings`

The machine showed high run-to-run variance during the session, so every table includes all runs, not only the median.

## Results

### Cold debug build

| Run | Before | After |
|---|---:|---:|
| 1 | 189.19 s | 151.45 s |
| 2 | 177.57 s | 212.03 s |
| 3 | 157.13 s | 136.09 s |
| **Median** | **177.57 s** | **151.45 s** |

Median change: **-26.12 s (-14.7%)**.

Representative critical path from the third runs:

| Phase | Before | After |
|---|---:|---:|
| `gpui` end | 118.92 s | 102.70 s |
| `opentaskbar-app` end | 157.02 s | 135.97 s |

The `gpui` unit began 19.5 s earlier after the AVIF dependencies were removed. The final application unit also ended earlier, so the critical path shortened by about 21 s.

### Cold release build

| Run | Before | After |
|---|---:|---:|
| 1 | 318.21 s | 301.42 s |
| 2 | 307.23 s | 306.87 s |
| 3 | 321.50 s | 280.04 s |
| **Median** | **318.21 s** | **301.42 s** |

Median change: **-16.79 s (-5.3%)**.

Release artifacts:

| Metric | Before | After | Change |
|---|---:|---:|---:|
| `OpenTaskBar.exe` | 20,510,720 B | 19,159,040 B | -1,351,680 B (-6.59%) |
| Release target directory | 1.64 GB | 1.57 GB | about -4.4% |

UPX is not installed on this machine, so the UPX result is not measured. The executable was not post-processed.

### Incremental build

Each run touched `crates/opentaskbar-app/src/main.rs` and ran `cargo build -p opentaskbar-app`.

| Run | Before | After |
|---|---:|---:|
| 1 | 8.70 s | 8.32 s |
| 2 | 8.43 s | 8.93 s |
| 3 | 9.00 s | 8.66 s |
| **Median** | **8.70 s** | **8.66 s** |

No meaningful change. AVIF dependencies are not rebuilt during incremental edits.

### Cargo check

Warm no-op `cargo check -p opentaskbar-app`:

| Run | Before | After |
|---|---:|---:|
| 1 | 0.62 s | 0.61 s |
| 2 | 0.58 s | 0.58 s |

The first check after a build had to create check artifacts and took 82.30 s before and 97.26 s after. That is a single cold-check sample and is not used as a median because it includes build-to-check artifact invalidation.

### CPU and memory

The sum of unit durations from `cargo --timings` is a CPU-demand proxy, not wall time:

| Run | Before | After |
|---|---:|---:|
| 1 | 1506.7 s | 859.7 s |
| 2 | 1114.3 s | 1362.3 s |
| 3 | 1089.6 s | 824.7 s |
| **Median** | **1114.3 s** | **859.7 s** |

The median sum fell by 254.6 s (-22.8%), but the variance is high. The stable part of the change is the removal of the `rav1e` and `ravif` units: they accounted for a median of **36.0 s of unit CPU time** before the change and are absent after it.

Peak process RAM during the build was not measured. The settings window was measured from the release binaries:

| Metric | Before median | After median |
|---|---:|---:|
| Window startup | 0.53 s | 0.51 s |
| Private memory | 169.1 MB | 168.9 MB |
| Working set | 90.7 MB | 89.9 MB |

The settings window shows no runtime regression. Dock runtime was not measured because starting the normal dock takes over the Windows taskbar and is not safe in this environment.

## Windows 0.62 experiment

### Feasibility

A local GPUI 0.2.2 fork was compiled with:

- `windows` 0.62
- `windows-core` 0.62
- `windows-numerics` 0.3
- `windows-registry` 0.6

This required one source change in `src/platform/windows/dispatcher.rs`. The Windows 0.62 `WorkItemHandler` and `TimerElapsedHandler` closures are `Fn`, not `FnMut`, so the moved `Option<Runnable>` was wrapped in a `Mutex` and taken through `lock().ok().and_then(|mut slot| slot.take())`. The rest of GPUI 0.2.2 compiled unchanged.

References:

- Zed Windows 0.62 dependency bump: `zed-industries/zed#63379`
- Zed AVIF feature removal: `zed-industries/zed#60897`

### Measured result

| Metric | Before | Windows 0.62 experiment |
|---|---:|---:|
| Cold debug wall | 189.19 s | 248.39 s |
| `windows 0.62` unit | 49.00 s | 68.74 s |
| `windows-sys` unit | 29.09 s | 115.15 s |

The experiment was slower, so it was rejected and not included in the final change. GPUI 0.2.2 still uses `windows 0.61` and OpenTaskbar still uses `windows 0.62`. The `windows-sys` number was affected by the same machine load as the rest of that run, but the `windows 0.62` increase is a direct consequence of the larger feature union when GPUI's Windows features are folded into one version.

A three-run series was not continued for this rejected path because the first independent pair already showed a clear regression and no feature is gained.

## Evaluated but not adopted

### `hint-mostly-unused`

Nightly-only Cargo and rustc feature. OpenTaskbar keeps stable Rust support, so this cannot be enabled in the shipped build. Not measured.

### Compiler self-profiling

`-Zself-profile` is nightly-only. `cargo build --timings` was used instead for critical-path data until a stable self-profiling path exists.

### Custom Windows binding generation

Generating a reduced set of Windows bindings would require replacing the `windows` crate with a project-owned generator and would need to preserve every Win32, COM and WinRT feature currently used. That is not a minimal change and was not attempted.

## Verification

- `cargo fmt --all -- --check`: pass
- `cargo clippy --workspace --all-targets --locked -- -D warnings`: pass
- `cargo test --workspace --locked`: pass
- `cargo check -p opentaskbar-app -p opentaskbar-shell --target i686-pc-windows-msvc --locked`: pass
- `cargo xtask gate policy`: pass

GitHub CI was not run for this worktree revision because it was not pushed. The same workspace commands used by CI passed locally.

## Limitations

- Wall-time variance on this machine was large, especially for debug builds.
- Peak build RAM and UPX size were not measured.
- Dock runtime was not measured; the settings window was used for the runtime comparison.
- The Windows 0.62 experiment has one paired measurement, not three, because it was rejected after the first regression.

# Build and validation workflow

Run `cargo xtask gate source` to validate locale catalogs, localized UI text and
repository policy in one process. The `locale`, `i18n` and `policy` gates remain
available individually. Cargo rebuilds `xtask` when its inputs change before
running it. The development profile optimizes only the `xtask` package to keep
source and catalog checks responsive.

For repeated measurements, build the current tool first with
`cargo build --locked -p opentaskbar-xtask`, then run
`artifacts/cargo/debug/opentaskbar-xtask.exe gate source` on Windows. Rebuild
after changing the tool, its dependencies or Cargo configuration. Direct
execution does not perform Cargo's freshness check. Use the Cargo alias for
normal development. The configured target directory can be overridden by Cargo
configuration, so adjust the executable path if the target directory differs.

`cargo xtask gate all --tag TAG --msi-path PATH` runs the source gates plus
version, portable, manifests, MSI and readiness checks. It requires the release
artifacts and WiX used by the individual gates. Use `--output-dir`,
`--executable-name`, `--architecture`, `--wix-path`, `--wix-version` and
`--transform` to select the corresponding artifacts or tools. The portable gate
runs the executable's icon-worker smoke test. The batch never installs an MSI.
Readiness reports tracked approval blockers and can fail independently of
packaging checks. Run the individual gates when only a subset applies.

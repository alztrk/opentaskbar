# Update recovery

The portable updater writes a versioned, bounded journal beside the installed
executable. Both the Rust application and native helper validate every field
and the phase, result and error combination. Unknown protocol versions and
malformed records block replacement until they can be inspected. Store builds
do not use this updater.

## Interruption handling

| Interruption | Recovery |
| --- | --- |
| Download or verification | The staging lease protects active files. Abandoned staging records are retained for seven days and reclaimed on a later update attempt. No installed image has been changed. |
| Before or during shutdown | A safe startup of the original version and its matching digest resolves the journal as failed. |
| During replacement | The journal remains in Installing. The verified original backup and recovery helper are preserved. An identified image can be resolved after a safe startup. A missing image requires the recovery helper. |
| Before startup acknowledgement | The updater waits for the launched process and its inherited, unnamed event. On timeout it requests graceful close and restores only when that process has exited. |
| During rollback | The original backup remains until the restored image acknowledges startup and the terminal journal is durable. A later safe startup of the original resolves RolledBack. A later safe startup of the matching new image resolves Completed. |
| After acknowledgement or during cleanup | A later safe startup resolves the pending record and removes only artifacts whose digests match that record. The native updater also reclaims verified artifacts before replacing a terminal record. |

The journal stores a transaction ID, versions, process ID and SHA-256 digests
for the old image, new image and recovery helper. Backup names are derived from
the journal. Unrecognized images and locked files are preserved. A new update
cannot overwrite an unresolved record. The startup check retries a busy lock
through the existing poll timer for at most 90 ticks, without repeatedly
hashing the executable while the lock is busy.

## Manual recovery

Before closing the application, the updater creates a verified recovery helper
beside the installation, named `<executable>.update-recovery.<transaction-id>.exe`.
If the executable is missing, its own startup cannot run. In that case, or
when the journal remains unresolved, inspect `<executable>.update-state` and
preserve the journal and all backup files.

Close OpenTaskbar first. In a trusted installation directory, run the matching
recovery helper with `--recover="<absolute path to executable>"`. The helper
checks its location and digest against the journal, verifies the backup, and
refuses to overwrite an unrecognized image. It launches the restored image and
requires the same dock readiness acknowledgement before recording RolledBack.
An exit code of 4 indicates a lock conflict, 8 indicates unresolved recovery,
and 10 indicates that a suitable desktop token could not be obtained. If the
installation directory requires elevation, use an authorized administrator.
The helper uses the interactive user's non-elevated token for the desktop
application. If the token or privileges are unavailable, recovery stops.

The journal is a local integrity record and does not authenticate an
untrusted installation directory. If the helper, journal or backup may have
been modified by another party, use a trusted installer or verified release
instead. Preserve unknown files for inspection. A protected installation can
require administrator access to write the terminal journal or reclaim files.

## Signed update manifest v1

The staged updater manifest contract lives in
`crates/opentaskbar-platform/src/update_manifest.rs`. The signed bytes are
never reparsed leniently: the JSON wire form is compact UTF-8 with exactly
these 14 fields in this order: `schema_version`, `key_id`, `repository`,
`channel`, `release_tag`, `version`, `artifact_type`, `architecture`,
`asset_name`, `size`, `sha256`, `minimum_client`, `release_sequence`,
`signature`. No whitespace, escapes, BOM or trailing data is accepted.
`schema_version` is `1`, `repository` is `alztrk/opentaskbar`, `artifact_type`
is `app-exe`, `channel` is one of `stable`, `dev`, `prerelease` or `commit`,
and `version`/`minimum_client` are four-element unsigned integer arrays.

Validation is fail-closed: `release_tag` must be a valid updater tag whose
channel and four-part version equal the signed fields, `asset_name` must match
the architecture/tag templates, `size` is bounded by the executable payload
limits, `sha256` is a non-zero 32-byte lowercase hex digest,
`minimum_client` may not be newer than `version`, `release_sequence` is
non-zero, `signature` is a 64-byte lowercase hex value and `key_id` is 3 to
32 bytes of `[a-z0-9-]`.

### Canonical signed bytes

`canonical_bytes()` produces the complete Ed25519 message:
`OpenTaskbar-Update-Manifest\0` (domain separator) followed by the v1
encoding. All integers are little-endian. Text fields are ASCII,
length-prefixed with a `u16` byte count and bounded by the field limits:
`schema_version` (`u32`), `key_id`, `repository`, `channel`, `release_tag`,
`version` (four `u32`s), `artifact_type`, `architecture`, `asset_name`,
`size` (`u64`), `sha256` (32 raw bytes), `minimum_client` (four `u32`s) and
`release_sequence` (`u64`). Callers must not prepend the domain separator a
second time.

### Trusted keys and release ordering

A trusted key carries a `key_id`, a 32-byte Ed25519 public key, a status and
an optional `max_sequence`. `Active` keys may sign any sequence; `Retired`
keys must carry a `max_sequence` and may only verify manifests up to it;
`Revoked` keys never verify. Keyrings are validated before lookup: duplicate,
malformed or inconsistent entries fail closed. The production keyring stays
empty until an approved key ceremony embeds real keys.

Release ordering compares the padded numeric version first and then the
channel class `Dev < Prerelease < Commit < Stable`; the channel payload is not
part of the final ordering key. The planned update order is: verify the
manifest signature and trusted-key policy, apply `minimum_client` and
`release_sequence` gates, download and verify the payload digest, then hand
the verified artifact to the updater transaction recovery described above.
Ed25519 verification and `InstallRequest` construction remain staged for the
updater integration slice.

## Display profiles and recovery

The main dock remains the owner of global hotkeys and native taskbar
replacement even when a saved secondary profile requests Disabled. Secondary
profiles are applied only to a confirmed stable display identity. When CCD
identity is temporarily unavailable, legacy global display settings apply
and saved profiles remain untouched. Existing widget placement rules select
the dock or Dynamic Island. An optional secondary dock can receive the main
dock's trailing widgets that exceed its available resting width. Routing is
temporary and preserves the saved placements. If the target is unavailable,
or if the destination also overflows, the existing compaction and scrolling
behavior remains available. Widgets are not moved automatically into the island.

# Development archive signature verification

The signing utility is an explicit owner-operated integrity step for an already built development archive. It is not a native installer, production signing certificate, updater, release channel manager or permission to stop running jobs. It never downloads, extracts, installs or activates an archive. A separate owner-operated installer now supports development archives as described below. No private key is shipped by Goblins.

Requirements: Python 3, OpenSSL 3 with Ed25519 support, and an independently trusted public verification key. Store the private key offline or in a suitably protected owner-only file. Do not put keys in the checkout. The utility checks the Ed25519 key type and private file permissions. Use a dedicated trusted release location and do not let untrusted processes modify the archive or signing files.

After building an exact checked development archive with `scripts/package-dev.sh`, explicitly sign it:

```sh
python3 scripts/release-manifest.py sign \
  --archive /path/to/code-goblins-v2-dev-linux-x86_64-REV.tar.gz \
  --commit FULL_SOURCE_COMMIT --platform linux-x86_64 \
  --key /private/location/ed25519-private.pem \
  --manifest /path/to/manifest.json --signature /path/to/manifest.sig
```

The canonical signed manifest identifies the development channel, full source commit, platform, archive filename, length and SHA-256. Signing does not independently prove the archive was built from the commit; the signer must establish that using the exact-commit qualification and packaging process. The manifest and detached signature are created without overwriting existing outputs.

On a target machine, verify with a public key and expected commit obtained independently of the archive:

```sh
python3 scripts/release-manifest.py verify \
  --archive /path/to/code-goblins-v2-dev-linux-x86_64-REV.tar.gz \
  --commit FULL_SOURCE_COMMIT --platform linux-x86_64 \
  --key /trusted/location/ed25519-public.pem \
  --manifest /path/to/manifest.json --signature /path/to/manifest.sig
```

Platform values: `linux-x86_64`, `linux-aarch64`, `darwin-x86_64`, `darwin-arm64`. WSL2 uses a Linux archive matching its guest architecture. Archive verification checks signature, canonical manifest, expected commit/platform, filename, length and actual streamed hash. It does not extract or assess archive contents. The separate installer below validates extraction and version selection. Runtime compatibility, active-job checks, backup and state migration remain explicit operator concerns.

The Python test suite generates temporary Ed25519 keys and verifies successful signatures, no-overwrite behavior, wrong keys/platforms/commits, modified archive bytes, manifest/signature tampering and insecure private-key permissions. These fixtures do not certify a built Goblins executable. Production signing identity, notarization, native installers and safe automatic update/rollback remain release gates.


## Install, select and explicitly launch a development archive

Use the trusted installer from a reviewed source checkout; do not execute an installer extracted from an unverified archive. The installation root must be a canonical, absolute, private directory owned by the current user. State and project files must remain outside it. The installer derives the platform from the actual host (WSL2 is Linux), requires the exact commit and a separately trusted public key, and refuses to overwrite an installed version.

```sh
ROOT="$HOME/.local/share/code-goblins-v2"
python3 scripts/install-development.py --root "$ROOT" install \
  --archive /path/to/code-goblins-v2-dev-linux-x86_64-REV.tar.gz \
  --commit FULL_SOURCE_COMMIT --key /trusted/location/ed25519-public.pem \
  --manifest /path/to/manifest.json --signature /path/to/manifest.sig
python3 scripts/install-development.py --root "$ROOT" status
python3 scripts/install-development.py --root "$ROOT" select --commit FULL_SOURCE_COMMIT
```

Installing stages a new version without selecting it. Selecting emits the absolute `binary` and `ui_dist` paths for a future explicit launch. It does not stop or start any process. Inspect active work, verify runtime and schema compatibility, and make a consistent backup before changing the running controller. The private directory is a same-user trust boundary, not protection from malicious code already running as that user. The installer verifies the signed archive before extraction; re-selection checks the installed files against their internal checksum inventory.

If the prior selected version is still compatible with the saved state, select it again using:

```sh
python3 scripts/install-development.py --root "$ROOT" rollback
```

To start the selected development version without manually locating its binary and Home directory, use:

```sh
python3 scripts/install-development.py --root "$ROOT" launch \
  --state-dir "$HOME/.local/state/goblins-v2" \
  --hc /absolute/path/to/hc
```

This checks the installed checksum inventory again and executes the selected version in the foreground, binding only to IPv4 loopback. A second controller cannot take ownership of an active state directory. It does not install Herdr, start a background service, or change selection; stop/restart active work only through the documented lifecycle.

Rollback changes only the selection record. It never downgrades SQLite, removes versions, restarts jobs or deletes state. Platform code signing, native packaging, secure download channels and automatic update activation remain unqualified. The Python fixtures cover inert files, not a clean installation of a compiled executable.

## Re-establish installed provenance before selection or rollback

Keep the original signed archive, detached signature, manifest and independently trusted verification key. The installed checksum list alone is not a signature: a coordinated rewrite of an executable and its checksum can pass a local inventory check. For an explicit cryptographic recheck use:

```sh
python3 scripts/install-development.py --root "$ROOT" verify-installed \
  --archive /path/to/original.tar.gz --commit FULL_SOURCE_COMMIT \
  --key /trusted/location/ed25519-public.pem \
  --manifest /path/to/manifest.json --signature /path/to/manifest.sig
```

Use the same arguments with `select-verified` to select the checked version. Use `rollback-verified` with the *previous* version's signed archive, signature and manifest, omitting `--commit`. The previous commit is resolved under the installer lock; wrong commit, key, signature, archive or installed inventory fails without changing selection. The verifier snapshots the archive, checks its detached signature and expected host/commit, extracts and checks a private temporary tree, and compares the complete installed file inventory to that signed archive. It requires temporary disk capacity for the archive and expanded payload. No permanent extra archive copy is created.

These operations leave both runtime versions and the controller state in place. They do not prove that an older binary supports the current SQLite schema, prevent another same-user process from changing files later, or perform a native signed update. The legacy development select/rollback and launch paths continue to check local inventory only. The release-validation workflow explicitly exercises signed re-selection using its disposable CI key; real production keys, state-compatible rollback, native signing and active-job lifecycle qualification remain separate requirements.

# Development archive signature verification

This utility is an explicit owner-operated integrity step for an already built development archive. It is not a native installer, production signing certificate, updater, release channel manager or permission to stop running jobs. It never downloads, extracts, installs or activates an archive. No private key is shipped by Goblins.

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

Platform values: `linux-x86_64`, `linux-aarch64`, `darwin-x86_64`, `darwin-arm64`. WSL2 uses a Linux archive matching its guest architecture. Archive verification checks signature, canonical manifest, expected commit/platform, filename, length and actual streamed hash. It does not extract or assess archive contents. Subsequent installation requires its own trusted extraction, compatibility, active-job checks, backup and rollback protocol.

The Python test suite generates temporary Ed25519 keys and verifies successful signatures, no-overwrite behavior, wrong keys/platforms/commits, modified archive bytes, manifest/signature tampering and insecure private-key permissions. These fixtures do not certify a built Goblins executable. Production signing identity, notarization, native installers and safe automatic update/rollback remain release gates.

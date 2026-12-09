# Production signing and SIQstack download cutover

Status: release engineering preparation; no production installer or release authorized. Keep the existing V1 distribution working until V2 passes its full acceptance contract.

## Reuse the established Windows publisher

V1 [v0.5.22](https://github.com/fpresta0607/code-goblins/releases/tag/v0.5.22) reports Authenticode signing by SIQstack LLC. Its [release workflow](https://github.com/fpresta0607/code-goblins/blob/v0.5.22/.github/workflows/release.yml) separates unprivileged build from signing, uses Azure Artifact Signing with GitHub OIDC, verifies publisher and timestamps with Authenticode and signtool, scans the final bytes with Defender, publishes hashes, and leaves a human-reviewed draft.

For V2 use the same established Azure signing account/profile if the owner confirms authorization and current validity. The V1 workflow's configuration names are AZURE_CLIENT_ID, AZURE_TENANT_ID, AZURE_SUBSCRIPTION_ID (environment secrets), and SIGNING_ENDPOINT, SIGNING_ACCOUNT, SIGNING_PROFILE, SIGNING_PUBLISHER (environment variables). These are names only. Do not copy secret values to source, logs, agent context, or chat. Configure a V2-specific federated identity subject scoped to the protected release environment; V1 repository trust does not automatically authorize V2. Require owner approval and restrict deployment refs. Reject missing or partial signing configuration; V2 production has no unsigned fallback.

The Windows shell is a native program that starts the Linux engine inside WSL2; it does not run the engine itself.
The release workflow builds that program unsigned, signs it, and bundles it into a standard MSI, not an NSIS installer.
The MSI carries the engine archive, its signed manifest and signature, the release public key and the pinned Herdr Core.
`check-windows-installer-content.yml` compares every MSI table, file and stream with `apps/desktop/src-tauri/windows-installer-content.txt`, both before signing and again on the signed file.
Each signing job (`sign-windows-file.yml`) takes no checkout, downloads one artifact, requires its SHA-256 to match the previous job's, and installs only a signing client pinned by version and SHA-512.
A final job requires a valid timestamped signature by the configured publisher.
No signed installer has been qualified on real Windows with WSL2, so none is advertised or published.
Do not reuse V1's binaries as a V2 installer or overwrite V1's release assets. Preserve V1 until migration and rollback are rehearsed.

## Other platforms

- macOS: Apple Developer ID identity, hardened runtime, correct entitlements, signing of the bundled Rust engine and app, notarization and stapling, Gatekeeper verification and real clean-machine install. Azure Windows signing is not an Apple identity.
  Every pre-release carries the Mac installer.
  A stable release carries it only when the Developer ID certificate names the same organisation as `SIGNING_PUBLISHER`; otherwise it ships for Windows and Linux alone, signs nothing with that certificate, and lists no Mac file in `SHA256SUMS` or the update manifest.
  Once a published stable release carries the Mac app, a stable release without it is refused, because installed Mac apps would stop receiving updates.
  A stable release needs the full set of Apple credentials even when it leaves the Mac out, by design, because the identity check that decides reads the certificate.
  A stable draft that carries the Mac counts for that refusal only once it is published, so no second stable tag is started while a stable draft waits.
  The app is signed with exactly the entitlements the signing step of `release.yml` writes itself, never with a file from the build, and the engine with none.
  Changing that set on purpose means changing `apps/desktop/src-tauri/Entitlements.plist`, that inline copy and its read-back, and `PINNED_MAC_ENTITLEMENTS` in `scripts/test_repo_rules.py` together.
- Linux: exact-revision native packages and runtime archives, independently trusted release-manifest signing key, checksum/signature verification and clean installation. A disposable CI Ed25519 key is not production provenance.
- All: use pinned build inputs, third-party notices, exact platform/architecture, source revision, post-signing artifact hashes, actual installer and recovery evidence, and independent security review. Do not expose signing credentials to build jobs or execute arbitrary repository/package code in a signing-only job.

## Gate and publish in order

Run `python3 scripts/production-preflight.py` for the current gate inventory. Use `--require-complete` for a fail-closed checklist check. The expected v2.0 gate IDs are frozen explicitly: deleting or duplicating a gate does not pass. A checked box alone is not evidence, and the script never authorizes signing or publication. The manual read-only workflow runs the strict check on main and is expected to fail while requirements remain open.

Complete H12's pre-publication preparation and owner decision before closing that gate: stage a qualified draft, verify final assets and evidence, and use the owner's explicit release approval. Do not mark H12 complete before publication; the strict all-gates report is a final completeness audit, not a circular prerequisite to staging a draft. All other required gates must be supported by exact-revision evidence before creating a production tag or signing release artifacts. Actual production signing and publication require their own protected environment and reviewed workflow, not this preflight.

## SIQstack website

The existing [Goblins product page](https://goblins.siqstack.com) uses the SIQstack-Website repository's src/data/goblins.ts as its central release data, SystemChoice for platform selection, DesktopDownload for the Windows installer CTA, and InstallTabs/CommandLineInstall for installation instructions. Keep that working page and its V1 links untouched for now.

After the qualified V2 release is public, prepare a separate website PR: switch hero and install actions to exact published V2 assets by platform/architecture, update the setup guide and repository links, remove V1-only CFO claims, and sync actual V2 application screenshots from the final revision. Preserve a clearly labeled V1 legacy download and migration guidance. No development artifact, draft URL, invented filename, unsupported platform download or private signing key should appear on the public page. Prefer explicit versioned asset URLs and matching signed manifests over ambiguous latest URLs. Test link availability, package hash, platform selection, keyboard/mobile behavior and existing V1 fallback before merging the site PR. Do not auto-deploy as part of an installer build.

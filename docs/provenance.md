# Source provenance

## Code Goblins

Repository: https://github.com/fpresta0607/code-goblins

The standalone workspace was extracted from the locally developed Rust foundation on branch `v2/rust-linux`, based on upstream commit `c6c3449e321b7509906d52c9c83b48bb6b7c21e8`.
The legacy checkout and its history were preserved separately.
Selected React Home layout and control components were copied with their MIT license.
The SQLite writer actor and workspace fingerprint primitives were adapted into the new core crate.
The old Go runtime, experimental native runner, and Zeroshot adapter are not runtime dependencies of this repository.

## Herdr Core

Repository: https://github.com/herdrdev/herdr-core

License: Apache-2.0.
Pinned source commit: `23bae62a2c6e7d8f8580b56f5f8cbe0b882e5c46`.
Pinned runtime version: `0.1.23`.
Protocol generation: `1`.

The adapter follows the pinned `api/types.rs`, terminal records, and `schema/README.md`.
Herdr's runtime source is not vendored into Goblins.
The `hc` executable is supplied independently.

## Other dependencies

Rust dependencies are pinned by `Cargo.lock`.
React build dependencies are pinned by `apps/web/package-lock.json`.
Resource collection uses `sysinfo` rather than custom OS metric parsers.
Systemd supplies supported Linux enforcement.
SQLite supplies durable local storage.
Git supplies repository inspection.

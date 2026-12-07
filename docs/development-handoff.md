# Development handoff

This checkpoint extends `23bdedd` on `development/v2-rust`. It preserves the standalone repository, the original main branch and the legacy-independent architecture. It is not a V2.0 release.

## Changes in this checkpoint

- Owner-controlled, bounded SQLite FTS5 retrieval of committed source, exposed through authenticated HTTP, CLI, Context UI and a read-only project-scoped MCP tool.
- Index metadata identifies the committed HEAD; no search results are returned when HEAD changed. Only explicitly refreshed registered Git roots are indexed. No untracked files, symlinks, submodule content, large/binary files or common credential paths are indexed. The allowlist is not a secret scanner.
- Project indexes can be cleared; managed worktree removal also clears its active index. Logical deletion does not guarantee forensic erasure from backups or the SQLite WAL.
- Core integration and daemon HTTP tests cover repository index lifecycle, freshness, project scope, exclusions and protected mutation routes.
- GitHub Actions source-check workflow and an exact-commit development packaging script, which builds in an isolated checkout and excludes provider credentials and runtime state.

## Current validation

The editing environment has Git, Python, Chromium and Node 22, but no cargo/rustc/rustfmt, no installed web dependencies and no DNS access to package registries or GitHub. Five dependency-free web unit tests passed. The full frontend suite could not load `flexlayout-react`. TypeScript syntax-only transpilation of the changed modules, CSS and CI YAML parsing, Git tree parsing, SQLite FTS query/delete smoke checks and shell syntax checks passed. These are not Rust compile results, frontend typechecking, a browser fixture run, a release build, or live integration evidence. The new Rust tests are authored but not run here. The historical validation record remains unchanged.

On a connected machine with Rust 1.95+, Node 24, Git and Python 3:

```sh
cargo fmt --all
npm --prefix apps/web ci --include=dev
sh scripts/check.sh
cd apps/web && npx --no-install playwright install chromium && npm run test:browser
```

Review any formatting changes before committing. With a clean committed checkout, `sh scripts/package-dev.sh /absolute/output/directory` makes a development runtime archive. The GitHub Actions workflow runs locked checks, browser fixtures and a release-mode build; it does not publish or authorize spending.

## Open release gates

The [completion roadmap](release-roadmap.md) still governs. Persistent CEO binding and owner questions exist, but autonomous cross-project delegation, recurring work, cross-project policy, exact task resumption, and full attention cards are incomplete. ACP discovery and initialization exist, not a qualified generic ACP task driver. Authenticated provider qualification, account quota/failover, isolated native browser, editable IDE/LSP, Tauri lifecycle, remote worker fencing/dispatch, cloud budget enforcement, Redis distributed retrieval, secure phone pairing and push, signed multi-platform installers/updates, V1 migration and sustained benchmarks remain open. A source package must not be represented as a complete V2 release.

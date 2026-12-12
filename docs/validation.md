# Validation record

Date: 2026-12-06.

This record covers the standalone Rust application and its React Home workspace. It separates actual local execution from protocol fixtures and from integrations that still require the operator's installed software and accounts.

## Environment

| Tool or platform | Version used |
| --- | --- |
| Execution environment | Linux x86_64, kernel 6.18.64 |
| Rust | 1.100.1 |
| Node.js | 24.22.3 |
| npm | 11.19.1 |
| Git | 2.56.1 |
| Python | 3.12.16 |
| Bubblewrap | 0.12.0 |
| Build-host glibc | 2.41 |

Rust 1.95 is the declared minimum; that older toolchain was not exercised. The optimized binary is Linux x86_64 GNU, reports `goblinsd 0.1.0`, and is 21,394,120 bytes. Its versioned libc symbols require glibc 2.39 or newer; it also links the system `libgcc_s` and `libm`. macOS, ARM Linux, and older Linux systems should build from source. Binary size is not a runtime-memory measurement.

## Rust checks

These checks passed on the completed implementation:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --release --locked --jobs 2
./target/release/goblinsd --version
./target/release/goblinsd --help
```

The Rust suites passed **171 tests**, with zero failures or ignored tests:

| Suite | Tests | Evidence |
| --- | ---: | --- |
| Sandbox unit checks | 1 | Broad home/state mounts are rejected |
| Native harnesses | 18 | All three provider protocols, exact resume identity, bounded malformed output, private environment, restricted reviews, real Bubblewrap, takeover/recovery |
| Herdr adapter | 14 | Pinned version/schema, exact argv, immutable core/terminal identity, uncertain replies, partial records, reconnect snapshots |
| Integration catalog and routing | 17 | Revision conflicts, auth/env/project scope, capability registration, explicit selection, exact MCP allowlists, secret references |
| Delivery operations | 6 | Actual Git push to a local bare remote, exact SHA and merge arguments, uncertain-effect replay refusal, changed-head observation |
| Projects, context and MCP | 8 | Real SDK stdio, approvals and deduplication, uncertain effects, scoped token rotation, context CAS/FTS, capability-safe files, real Git worktrees |
| Resource admission | 19 | Reservations and measured headroom, unknown/stale data, required enforcement, unique scope identity, bounded cleanup |
| Session recovery | 19 | One controller, durable queue/dispatch, exact child binding, no replay of uncertain effects, retained reservations, restart |
| State isolation | 5 | Database identity, private ownership, migration boundaries, replay bounds |
| Autonomous task graph | 15 | Full plan/implement/check/review composition, bounded repairs, review freshness, independent scope, task takeover/resume, approval and uncertainty stops |
| Framed terminal | 8 | Attach identity, observation mode, partial reads/writes, credits, bounded frames, detach without kill |
| Generic workflow graph | 15 | Graph validation, dependencies, explicit approvals, cancellation, exact child ownership and recovery |
| Workspace fingerprint | 8 | Real unstaged/untracked/deleted contents, symlinks/modes, detached HEAD, external-input limits |
| CLI | 7 | Full command structure, exact requests, multiline input, revision handling, non-overwriting export |
| Compiled daemon composition | 1 | Actual HTTP, native wrappers, real fixture PTY, scoped MCP bridge and controller restart |
| HTTP application API | 10 | Authentication/origin, all provider resolution, scoped tools, real commit and stale receipt refusal, gate cancellation, preview policy |

Tests use isolated immutable subprocess fixtures. A fixture writer cannot race a concurrent executable spawn. Provider fixture output is explicitly synthetic, and no successful fixture result is represented as a live provider authentication check.

## Compiled daemon, chat and terminal composition

The composition test launches the actual compiled `goblinsd` executable on a real loopback TCP listener and invokes its real HTTP endpoints, hidden native wrapper, hidden interactive wrapper, and official-SDK stdio MCP bridge.

Its Herdr fixture supplies a real PTY and maintains persistent session identity across controller restarts. The provider remains a local protocol fixture. The check establishes that:

- A structured turn and its bridge remain alive while the controller restarts; the bridge reads its rotated scoped capability.
- Retrying the accepted turn ID does not launch another provider.
- Interactive takeover resumes the recorded provider thread, accepts terminal input, and handles actual foreground PTY Ctrl-C without destroying its receipt or piped MCP bridge.
- A second controller restart during takeover preserves that invocation, and retrying the takeover ID does not duplicate it.
- Structured chat is blocked while takeover is active; explicit continuation resumes the original provider thread afterward.
- Exactly three provider invocations occur: initial turn, interactive takeover, and explicit structured continuation.

This tests composition and recovery. It does not establish live Herdr binary behavior, model access, subscription entitlement, or a real provider's remote service availability.

## Real local filesystem and process checks

The Linux test run exercised installed Bubblewrap, including a private HOME, hidden outside files, a writable worker project, and a read-only reviewer project. The native-wrapper tests also verify that a request cannot name a mount and that required isolation fails closed.

Project tests use actual Git repositories and detached worktrees. Dirty worktree cleanup is refused. A real commit invalidates a verification receipt for the old HEAD. Text-file reads use `cap-std` directory capabilities and reject parent traversal, outside symlinks, trailing-slash directory escapes, and nonregular files without waiting on a FIFO.

Systemd enforcement commands and cleanup responses are tested through fixtures. The user-service template passed `systemd-analyze --user --man=no verify` with its installation executable replaced by the local compiled binary in a temporary copy. No service was installed or restarted. Herdr's independent core/holder unit ownership was checked against the pinned source and is documented in operations; a real installed systemd/Herdr session remains a platform integration check.

## Delivery checks without external writes

Six isolated delivery cases use real Git repositories and a temporary bare remote. Each runs in a separate subprocess with its own environment; the immutable GitHub CLI fixture records exact arguments and responses. Git accepts only the local file transport. The checks cover verified-SHA push refspecs, literal PR titles and multiline body files, private file permissions and cleanup, one draft PR with existing-PR reuse, exact-head ready/merge, and completed-operation deduplication.

A stale PR head and persistent `auto:true` are rejected before merge effects. Lost create/merge replies remain uncertain across reopening and are never automatically repeated. A queued/requested merge with a subsequently changed head becomes `head_changed`. These checks exercise the actual delivery service; they do not authenticate to GitHub or validate a real repository's hosted protections.

The checkout of a Critical task, or of a task with no recorded tier, merges only after the owner records a decision for that task, its gate and its exact head through `POST /v2/projects/{id}/rules/decisions`, and a new commit needs a new decision.
Until the owner session lands, any holder of the instance token passes as the owner on that route, so these checks prove the stop and its exact-head binding, not who approved.

## Frontend checks

These checks passed:

```sh
npm --prefix apps/web test
npm --prefix apps/web run build
npm --prefix apps/web run test:browser
```

There are **8 passing web unit tests**, with no failures or skipped tests. The final lock has **144 registry dependency records**, zero local/path/link resolutions, and no dependency-directory symlink to the legacy project. TypeScript and the production Vite build passed, transforming 195 modules. The final Goblins visual pass added no npm dependency. Vite reports its ordinary main-chunk size warning; it is not a build failure.

| Output | Minified size | Gzip |
| --- | ---: | ---: |
| Main JavaScript | 639.33 kB | 182.62 kB |
| Lazy terminal JavaScript | 335.69 kB | 84.97 kB |
| Main CSS | 66.44 kB | 13.13 kB |
| Terminal CSS | 3.93 kB | 1.01 kB |

The Chromium contract check covers the composer tool menu without losing a chat/draft, new conversations on mobile, native chat and takeover/cancellation, authenticated terminal attachment and render credits, tab/split resizing and independent layouts, bounded task resume, context editing, verification and commit/PR/merge controls, durable MCP approval history, mobile focused panes, and closing views without cancelling work. Delivery controls retain operation IDs across a reload and do not automatically replay mutations.

Browser API responses are deliberate fixtures. UI screenshots show fixture projects and conversations, not completed real customer tasks. Desktop, empty-chat, mobile, task, and connection captures were inspected. The original Goblins artwork/font files match their recorded source baseline, with MIT/OFL notices copied into the built assets. The mobile check verifies responsive browser behavior, not a packaged native phone application.

## Release and repository checks

The source is a separate Git repository with no Go build/runtime dependency and no required legacy checkout. The old checkout is preserved. Examples are syntactically valid JSON and were checked against current request types; disabled catalog fragments must be merged into a fresh export, not imported as a replacement document.

The delivery package records its source commit and checksums. Source and history archives exclude runtime credentials, databases, dependency installations, and build intermediates. The runtime package includes the built Home assets, operating documentation, a service template, and third-party license notices. It does not bundle Herdr or install provider logins.

## Limits and practical meaning

A gate that passed in the sandbox proves only what the project's own check scripts say: the sandbox protects the host and does not stop an agent from editing what the gate runs, so a project that wants a trustworthy gate lists its check scripts under a `fixed_files` rule.
The sandbox shares the network, so loopback services and abstract sockets stay reachable from it; on macOS, Goblins 2.0.0-3 launches an agent only outside the sandbox under the owner's recorded grant, because the sandbox for macOS is not built yet, which `test_macos_without_a_sandbox_refuses_every_launch` checks on Linux through the platform answer for the target name `macos`; and nested user namespaces, a home shared by all chats of one agent and the missing disk quota remain open.

A successful process exit, a fresh deterministic gate, an accepted independent review, a PR, and an observed merge remain distinct states. The application implements all of those stages; the strength of a project's verification command and an independent review still determines the strength of its result.

No real Claude Code, Codex, or Pi model request, live GitHub delivery, or installed Herdr daemon was used in this environment. Native macOS and Windows/WSL2 installations were not exercised here. Linux fixture success does not certify them. The supported local platform paths and unimplemented remote/ACP/native-wrapper features are listed in [capabilities](capabilities.md).

The macOS launch check in `native-desktop.yml` starts the app from its development dmg on a `macos-15` runner without Herdr, and proves only that its window shows the title for missing Herdr, that a picture of that window is not one flat colour, and that the app ends on TERM without writing `connection.json`.
It does not prove that Home draws in WKWebView, that a notarised app launches, how system prompts behave, that the menus work, or anything about an Intel Mac.

There are no throughput, idle-memory, or comparative Rust-versus-Go benchmark claims. Resource reservations are admission estimates, and only an actual supported enforced job may claim hard limits.

## V2 Rust development checkpoint

The development branch based on `943581a` adds durable owner questions, target-aware admission, ACP discovery and initialization, and a mobile offline shell. The release remains open.

| Check | Observed outcome |
|---|---|
| Rust 1.95 formatting, Clippy and locked workspace tests | Formatting and Clippy passed. 175 tests passed. |
| Web build and unit tests | TypeScript and Vite passed. All nine web unit tests passed. |
| Question decisions | Concurrent answers produced one recorded outcome. Repeating the same decision succeeded. Reusing a request ID with different content was rejected. A real controller process restart preserved the answer. |
| Target routing | Explicit Remote and Cloud requests did not fall back to the local terminal. No remote or billed sandbox was provisioned. |
| ACP discovery | The CLI fetched 46 public registry entries. Discovery returned metadata without installing a distribution. |
| Real ACP initialization | Claude Agent ACP 0.115.0 and Codex ACP 2.13.0 negotiated protocol v1. Codex used a separate writable test profile. No authenticated model turn was submitted. |
| Live Linux terminal | Verified the official Herdr Core 0.1.23 Linux x86_64 archive against its release manifest. Its core logged an OS permission error on this host. A submitted shell job stayed queued; live process survival and host resource enforcement remain unverified. |
| Platform releases | macOS, Windows/WSL2, secure remote pairing, provider-hosted cloud jobs, code signing and updates require live qualification. |

To reproduce the web checks, build the web application, then run `npm test` and `npm run test:browser` from `apps/web`. The latter also tests manifest icon sizes, offline navigation, failure of offline API reads and reconnect. When using a separately installed Chromium, point `GOBLINS_TEST_CHROMIUM` at the executable. Browser contract tests use fixture API and terminal responses.

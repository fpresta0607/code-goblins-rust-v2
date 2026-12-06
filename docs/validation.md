# Validation record

Date: 2026-12-06.

This record describes the standalone workspace. It distinguishes checks against the compiled application from checks using simulated Herdr responses.

## Environment

| Tool or platform | Version used |
| --- | --- |
| Execution environment | Linux x86_64, kernel 6.18.64 |
| Rust | 1.100.1 |
| Node.js | 24.22.3 |
| npm | 11.19.1 |
| Git | 2.56.1 |
| Python | 3.12.16 |

Rust 1.95 is the declared minimum; that older toolchain was not exercised in this environment.

## Rust checks

The following commands passed:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --release --locked --jobs 2
./target/release/goblinsd --version
./target/release/goblinsd --help
```

The workspace contains **86 passing Rust tests**, with no failed or ignored tests in the validation run:

| Suite | Tests | Main behavior covered |
| --- | ---: | --- |
| Herdr adapter | 14 | Version/schema checks, exact arguments, immutable terminal identity, partial records, errors, fresh event snapshots, isolated concurrent peers |
| Resource admission | 19 | Headroom and reservations, unknown/stale measurements, queue reasons, required enforcement, exact scope arguments, bounded cleanup failures |
| Session recovery | 19 | Durable dispatch, lost replies, capacity reservations, operation deduplication, explicit acknowledgements, cancellation, controller recovery |
| State isolation | 5 | Private controller ownership, database identity, migration and schema boundaries |
| Workflow graph | 15 | Graph validation, dependencies, approvals, failure propagation, cancellation, restart, exact child-session ownership |
| Workspace freshness | 8 | Content changes, untracked/deleted files, permissions, symlinks, detached HEAD and receipt identity |
| CLI parsing | 1 | The state directory works before or after nested commands |
| HTTP session API | 5 | Authentication and origin boundaries, request errors, operations and workflow controls |

Herdr and systemd protocol tests use isolated subprocess fixtures. Their immutable executables are initialized before concurrent spawns, so a test writer cannot race a fork and leave an inherited writable executable descriptor.

## Frontend and repository isolation

The web dependency lock was regenerated in an independent temporary directory with no installed dependencies, donor lockfile, or accessible legacy sibling checkout.
The clean installation, TypeScript check, production build, four client tests, and Chromium interaction check all passed there.

The final lock has 60 package records, no local path resolutions or linked donor packages, and includes optional native packages for supported platforms.
The following checks also passed in the final repository using that lock:

```sh
npm --prefix apps/web ci --include=dev --offline --no-audit --no-fund
npm --prefix apps/web test
npm --prefix apps/web run build
npm --prefix apps/web run test:browser
```

The offline installation used the populated npm cache. An ordinary fresh installation can use the README's online `npm ci` command.
Installed dependency symlinks did not escape the independent dependency directory.

The browser check exercises queue submission, separate session drafts, closing a view without cancelling its session, exact input routing, uncertain-action warnings, explicit acknowledgement without replay, five retained views, workflow approval, and a 390-pixel mobile layout.
Browser HTTP responses are explicit fixtures; this check does not run coding agents.

## Compiled daemon and CLI check

A separate check launched the optimized `goblinsd` binary on a real loopback TCP port, served the production Home assets, and controlled it through the compiled CLI.
It used temporary private state and the persistent simulated Herdr peer from the session recovery tests.

The check passed for:

- Health endpoint, same-origin Home bootstrap, and rejection of unauthenticated protected API requests.
- CLI enqueue, scheduler admission, output reads, and resource inspection.
- Repeating a completed input operation ID without issuing a second input RPC.
- Workflow submission and an explicit approval step.
- Graceful controller shutdown and restart, preserving the existing session and completed workflow without a second launch RPC.
- Removal of the obsolete connection file during shutdown.

The peer simulates a persistent terminal registry. It does not execute the submitted program or launch a real coding provider.

## Limits of this evidence

No real Herdr Core daemon, Claude Code, Codex, or Pi session was launched during these checks.
No actual systemd resource scope or Bubblewrap sandbox was exercised.
The Mac and WSL2 installations still need live platform validation; Linux fixture tests do not certify those environments.

There are no throughput, latency, memory-usage, or comparative Go-versus-Rust benchmark claims in this validation.
A successful command or workflow remains `verification: not_run`; this build does not supply an integrated verify/review/ship policy.

See [capabilities](capabilities.md) for the current product boundaries and [architecture](architecture.md) for ownership and recovery behavior.

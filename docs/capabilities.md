# Capability boundaries

## Included in this build

- A standalone Rust workspace and independent React application.
- Durable local sessions and a resource-aware queue.
- Validated, durable development graphs with dependencies, cancellation, explicit approval steps, and child-session ownership checks.
- Configurable memory, CPU-slot, concurrency, disk, and measurement-freshness admission rules.
- Herdr 0.1.23 protocol validation, immutable terminal identities, text reads, controls, and fresh event subscriptions.
- Crash reconciliation without automatically repeating uncertain launches or input.
- Required Linux systemd resource limits when the execution environment supports them.
- Resource snapshots that distinguish measurements from reservations and enforcement.
- Workspace content fingerprint and receipt primitives, including detached HEAD support.
- Loopback HTTP API and CLI using one underlying service.

## Deliberate boundaries

The session text view reads terminal snapshots; it is not a structured provider chat transcript or a raw interactive terminal attachment.
Herdr owns the terminal renderer and bytes, and a future attachment client must use its actual framed protocol.
No screen-scraping heuristic drives task success.

This build does not automatically create Git worktrees, mount projects into a Linux VM, install provider credentials, or configure a systemd user manager.
It runs jobs in explicitly selected local project directories.
Resource limits do not provide filesystem or network sandboxing.

Cross-machine dispatch is not enabled through the local resource ledger.
Each execution host needs its own measured capacity and ownership boundary before remote admission can be correct.

No PR is created, pushed, merged, or deployed automatically by this build.
A completed command retains `verification: not_run` unless an explicit verification policy later establishes stronger evidence.

## Platform status

| Environment | Intended behavior | Hard per-job limits |
| --- | --- | --- |
| Native Linux | Local Herdr sessions, measurements, queue, Home | Available when required systemd and delegated controllers are present |
| Native macOS | Local Herdr sessions, measurements, queue, Home | Admission-only in this implementation |
| Windows with WSL2 | Linux execution and Home in the Windows browser | Subject to the Linux environment's systemd/controller capabilities |
| Native Windows | Not the controller target for this version | Use WSL2 |

Automated protocol tests do not certify a platform on which the actual binaries have not been run.

# Capability boundaries

This describes the implemented standalone workspace, not every possible feature in the earlier architecture discussion.

## Included

- Optional owner-configured pre-dispatch routing lanes, optional closed-set JEV/chat classification, ordered same-model account profiles, explicit model/effort options, imported quota observations, role-specific agent selection and project-scoped task skills with frozen fingerprints. See [dispatch policy](dispatch-policy.md). Provider/account behavior still requires live qualification; consult the exact-commit CI record for source tests.
- CEO-authored graph proposals, portfolio dependency diagram and freshness labels for local resource measurements and imported account observations; none implies live distributed worker or direct provider quota monitoring.

- A Rust core/daemon/CLI, independent React build, one Home workspace, and saved project layouts.
- Structured Claude Code, Codex, and Pi conversations with exact request identities, ordered bounded events, provider session IDs, cancellation, restart reconciliation, and interactive takeover through Herdr.
- A durable autonomous task coordinator with isolated worktrees, frozen base commits, separate plan/worker/reviewer conversations, deterministic gates, bounded repairs, strict review verdicts, approval stops, and explicit resumption.
- Project registration, safe relative text-file views, changes, managed worktree lifecycle, context notes, and SQLite FTS5 search.
- Temporal task/session/turn/takeover observations with transactional SQLite history and authenticated cursor replay. Optional Redis 8 uses persistent native async connections for revision-checked snapshots and scoped HNSW repository search. See [temporal coordination](temporal-coordination.md).
- Opt-in ACP v1 conversations and explicitly configured task lanes, with adapter capability, plan, context and model/effort observations. Connections Doctor evaluates configuration without invoking a model. Contained writable turns can surface single-use permission requests in the authenticated Command Center; unrestricted, read-only and unsupported requests cancel. Live account and callback qualification, mobile ACP permissions and generic ACP live steering remain open.
- Completed A2UI v0.9/v0.9.1 JSONL fences can render a bounded basic catalog in chat. Layout, text and local input state use the official renderer. Decision cards allow display components and whole-surface annotations. Agent functions, external media and actions remain outside this surface.
- A versioned integration catalog with capability routing, declared login readiness, explicit credential references, environment handling, MCP allowlists, and browser profiles.
- The official MCP Rust SDK for stdio and streamable HTTP clients and for a per-chat stdio bridge. Bridge tokens grant one project and its assigned tools, not the controller API.
- Live xterm terminal views over Herdr's framed attach protocol, bounded flow control, observation mode, resize, and view-only detach.
- Resource measurements, admission reservations, priority and queue reasons, plus required Linux systemd scopes where supported.
- Bubblewrap for every agent on Linux by default, mounts taken only from the engine's own records, and a home per agent; full access only with the owner's grant for a chat.
- Content-bound gate receipts, explicit Git commit, draft PR creation, and exact-HEAD merge requests through established Git/`gh` commands.
- Owner-authorized portfolio task graphs with dependency ordering, deadlines, bounded recurrence and durable dispatch claims.
- An optional separate loopback phone gateway behind operator-managed HTTPS, with project-scoped pairing, revocation, task summaries and owner questions. A separate portfolio grant enables the assigned CEO thread and its shared message queue.
- Durable mutation outcomes, operation history, and refusal to replay uncertain effects.
- Run requests: the CEO or a goblin asks through the bridge tool `goblins_run_request` for one command to be run as the owner, as an argument list in a registered project or one of its worktrees, with why and what it changes.
  The engine refuses a request whose arguments, folder or texts hold control, hidden or direction characters, keeps it durably and lists it on `GET /v2/cards`.
  Nothing runs until the owner presses Run on that exact request: the press carries the request's digest, a changed request is refused, two presses start one run, and no goblin, no CEO and no Away decision can press or decline it.
  A command that needs no typing runs with no terminal and no input under a ten minute and one megabyte bound, and its last lines reach the card as it goes; a command that needs typing runs in a Herdr terminal that the Home app opens beside the conversation and closes on a clean end.
  A start the engine cannot confirm, or a run the engine lost in a restart, is shown as uncertain and never repeated.
  Each end, and each decline with the owner's note, wakes the CEO once with how it ended and the cleaned, clipped last lines as engine information; a goblin that asked reads the same end from the tool, because a task stage's conversation takes no turn its task did not start.
- Sign-in cards: an installed agent whose version is not signed in, or whose session was refused for want of sign-in, is listed on `GET /v2/cards` as one sign-in card for that agent and its one account, with the reason the agent gave, cleaned and clipped.
  One press starts the method the agent advertises over ACP through `POST /v2/agents/{id}/sign-in`; a link the agent hands out is shown for the owner's own device to open while the sign-in runs, a terminal method opens its login terminal beside the conversation, and the card closes itself once a probe finds the agent signed in.
  The engine has no field for a code an agent asks for: a code is typed in the agent's own login terminal.
  A sign-in that stops being accepted marks the account signed out and raises the same card with the cause `expired` and the reason the agent gave, cleaned of hidden and direction characters and clipped to one line.
- Key cards: the CEO or a goblin asks through the bridge tool `goblins_ask_for_key` for a provider key from the provider catalog or a project secret by its variable name, with why; a goblin asks only for its own project.
  The card on `GET /v2/cards` names what needs the key and why, and its masked field sends the value straight to `POST /v2/keys/{provider}` or `POST /v2/projects/{id}/environment/{name}` as a secret.
  The value never enters a card, a tool reply, a chat or a log; the card closes once the engine finds the key saved, and the tool then answers saved.
  No bridge tool reads or answers a key request.

## Execution ownership

Herdr owns terminals. Goblins does not implement another PTY daemon or infer task success by scraping a terminal. Native harness wrappers parse provider events and record private receipts; they are children of Herdr-owned jobs.

Resource reservations describe admission estimates. They do not become hard limits merely because a number appears in a card. Required systemd limits are applied to the job command; admission-only mode does not guarantee detached-child cleanup. MCP servers and independently opened browsers are not separately metered job reservations, though their consumption affects measured host headroom.

## Authentication and tool boundaries

A provider login remains in the provider's own storage unless a configured secret reference supplies an environment value. `declared_ready` is an operator declaration. No account authentication or subscription entitlement is inferred from an executable existing.

The managed MCP broker enforces its own exact allowlists, project scopes, and approvals. Native harness tools or separately configured plugins are governed by the harness. Restricted reviewers constrain known provider configuration/tool surfaces, and Linux filesystem isolation adds a separate boundary; shared networking is not an outbound-service firewall.

A reviewer sandbox has a private HOME.
No request can add a credential or runtime mount to it.
Mounting a project does not grant the whole user's home, the whole Goblins state directory, or Windows drives.

Browser preview URLs are registered origins with sandboxed frames or external links. Some sites refuse embedding. Controlled browser actions require a configured MCP provider, such as Playwright MCP. A URL registration alone is not browser control. Changing preview origins requires reloading Home's origin policy.

## What the sandbox does not buy

The sandbox protects the host from an agent; it does not make a gate's pass trustworthy.
A gate runs the project's own commands, and an agent that can edit the worktree can edit the scripts and configuration the gate runs, so a pass proves only what those files say.
A project that wants a trustworthy gate lists its check scripts under a `fixed_files` rule, so they cannot change without the owner's decision.
The network is shared: a sandboxed agent reaches loopback services, the engine's port included, every host abstract socket, the local network and cloud metadata addresses.
On macOS, Goblins 2.0.0-1 launches an agent only under the owner's recorded full-access grant, because the sandbox for macOS is not built yet: the sandbox status there is unavailable with that reason, and every probe, sign-in, install, gate, takeover and sandboxed chat is refused.
Still open, all low: agents can create nested user namespaces because the profile has no general seccomp filter, one agent's home is shared by all its chats so a configuration it writes in one project is read in the next, and agent homes have no disk quota.

## Verification boundaries

The fingerprint covers tracked and nonignored untracked content, deletions, executable modes, and symlink targets. It does not stage files. Ignored build inputs and external service/toolchain state require a meaningful `environment_digest` and a suitable repository check command. Matching scans detect ordinary concurrent edits; they are not an immutable filesystem snapshot against an adversarial writer.

A task's Ready state means its recorded checks and independent review passed for the observed contents. It is not a proof of absence of bugs. Provider reasoning, dependency completeness, and the strength of the selected tests remain external inputs.

Git commits, pushes, PRs, ready transitions, and merge requests are explicit user actions. A commit invalidates a receipt for the old HEAD. GitHub owns repository rules and any required merge queue. Persistent auto-merge for future commits is rejected. A requested/queued merge is not shown as a completed merge.

## Platform status

| Environment | Implemented path | Validation boundary |
| --- | --- | --- |
| Native Linux | Controller, Home, Herdr adapter, native drivers, explicit sandbox and conditional limits | Linux automated tests; see validation for real versus simulated dependencies |
| Native macOS | Unix controller, local Herdr, measurements/admission, browser UI | No live macOS installation run in this environment; no Linux sandbox/cgroup claim |
| Windows + WSL2 | Linux controller and projects; browser in Windows | Requires suitable Linux user manager/controllers for hard limits; no live WSL2 certification here |
| Native Windows | No native controller backend | Use WSL2 |
| Mobile browser | Responsive focused view and optional paired PWA | Historical UI width tests; paired gateway still requires live HTTPS and real phone tests |

Keep WSL projects, worktrees, and state on the Linux filesystem. A VM's resource report is for that guest, not the full outer machine.

## Explicitly outside this build

- Remote execution-node dispatch, distributed resource leases, automatic SSH/Tailscale setup, and a hosted multi-user service.
- Automatic provider installation or account login, a custom model engine, or a Claude Code fork.
- VM provisioning, mandatory containers, automatic dependency-tree copying/reflinks, and a custom AST test sharder.
- A native desktop/mobile application wrapper, universal browser embedding, or an unauthenticated LAN listener.
- Throughput, idle-memory, or Rust-versus-Go performance claims without measurements.

Those boundaries remain explicit in routing/diagnostics and do not silently downgrade required isolation or execute unsupported profiles.

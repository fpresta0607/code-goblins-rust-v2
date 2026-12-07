# Code Goblins V2 completion roadmap

Starting point: standalone commit `943581a`. One persistent CEO coordinates the owner's projects. Rust owns authority, scheduling and verification. A single machine supports the complete local workflow. Additional workers and mobile clients connect to that controller. The original Goblins repository remains separate.

The [Rust ACP orchestration implementation plan](acp-orchestration-plan.md) defines the current execution order, native-driver migration, continuous CEO/Goblin coordination, and remaining release qualification. The [production acceptance plan](production-acceptance.md) remains the release contract.

## First delivery

Give the CEO three registered projects, a deadline and capacity for one builder. Inspect its proposed order, project-specific policies and dependency graph. Block the first task on an owner question. The CEO should release idle capacity, start eligible work on another project and show the original question card with a recommended answer. Close the interface, restart the controller, reopen the card and answer it from two clients. The controller must record one decision against the correct revision, resume the right task once and show delivery confirmation. Repeat with Skip and confirm the underlying permission remains pending. This exercise covers the first milestone. Live provider qualification is a separate gate.

## Execution order and release evidence

| Order | Deliverable | Evidence required |
|---|---|---|
| 1 | Persistent CEO identity, conversation, cross-project policies, recurring work, task graphs, prioritization, delegation and health monitoring. Port the original question, review, credential, MCP, command, blocked, resource and delivery cards, including choices, custom answers, attachments, keyboard and touch. | Pass the three-project exercise above. Preserve card history, command output, notification counts and decisions through reconnect. Reject answers to obsolete requests. |
| 2 | One ACP client in the Rust harness layer, distribution discovery, version negotiation, streamed messages and tools, scoped callbacks and durable permissions. | Run the qualification matrix below with real authenticated agents. Exercise a live prompt that waits for owner approval while the interface is closed. |
| 3 | Accounts and Connections with provider login, isolated profiles, secure credential references, refresh, account policies, available quota signals, explicit failover and usage/performance history. Guided MCP installation, OAuth, tool search, health and scoped grants. | Use two accounts with different project rights. Exhaust or revoke one. Confirm the observed routing decision, reason and usage attribution. Treat unavailable quota as unknown. |
| 4 | Global Home and independent project layouts. Blank tiles, independent chat/terminal sessions, splits, tabs, resizing, pop-outs, search, Markdown, file attachments and history. Original 2D Goblin art, event-driven character states, optional sound, themes and reduced motion. | Restore two projects and independent drafts after restart. Exercise the picker, shortcuts and mobile focus. Check visual regressions and reduced motion with real task events. |
| 5 | Tauri shell around the React workspace. Local daemon startup, reconnect, native menus, tray, notifications, folder picker, credential store and window restoration. | Close all windows during a job, reopen and reconnect. Exercise restart-interface, restart-engine and safe shutdown independently. |
| 6 | Isolated interactive browser with project profiles, tabs, downloads, screenshots and shared authorized MCP session. Monaco or equivalent editor, LSP, Git diffs and review, worktrees, commits, PRs and Herdr takeover. | Human and agent see the same authorized tab. Verify project profile isolation, exact-revision edits, diagnostics, verification invalidation and terminal handback. |
| 7 | Trusted worker pairing, per-host resource discovery and reservations, fenced leases, Git project transfer, scoped credentials and event synchronization. Local repository indexing, SQLite FTS5, freshness and retrieval budgets. Optional Redis-backed distributed retrieval. | Disconnect a worker during a write and reconnect it. Prove one active owner and no repeated operation. Run the same project on one Mac without a second host or Redis. |
| 8 | Paired installable mobile web app for CEO chat, cards, projects, tiles, terminals, browser viewing, code review, push, offline states and revocation. | Open a notification, inspect a diff, answer once and reconnect after losing connectivity. Verify revoked devices lose access. |
| 9 | Linux and macOS installers, Windows with WSL2, dependency checks, first account/project wizard, resource setup, tour, troubleshooting, signed updates, release channels, backup, rollback and data-preserving uninstall. | Test fresh install, update during work, rollback and recovery on each supported platform. Record versions, signing results and known constraints. |
| 10 | V1 parity inventory and migration for projects, settings, account references, compatible histories, skills and workflows. Attribution, standalone repository, CI, installation docs and release packaging. | Rehearse migration on a copy. Run live Herdr, provider, browser, MCP, GitHub delivery, resource enforcement, restart and fault tests. Measure startup, CPU, RAM and disk in a long multi-project run. Publish from the exact verified commit. |

## Harness migration

| Harness | Default when qualified | During migration |
|---|---|---|
| Claude Code | ACP | Keep the existing native driver available for its existing sessions. |
| Codex | ACP | Qualify separately from Claude and keep its native driver available during rollout. |
| Pi | Native until qualification, then ACP | Evaluate the registered adapter and openma-ai/pi-acp with real MCP grants, terminal delegation and session recovery. |
| Additional coding agents | ACP | Discover through the registry and qualify the capabilities each workload needs. |
| Arbitrary CLI | Herdr terminal | Expose terminal attachment and exit state. Structured conversation features require a compatible agent. |

Use stable ACP v1 and the official Rust SDK. Registry initialization supplies candidates. At connection time negotiate actual client and agent capabilities and intersect them with project policy, account scope and the tested adapter profile. List, load, fork and resume are distinct operations. Show each control only where supported. Pin existing conversations to their driver, account, host and session identity. Apply default changes to new sessions. Retire a native driver only after existing sessions have a tested migration or have finished.

## Hybrid execution

Choose the harness protocol, account and execution target independently. A Podman container can run on the Alienware or a trusted Linux worker. Use SSH for a private server, and evaluate Sprites, Daytona and E2B for provisioned cloud workspaces. A provider-managed Claude or Codex task requires its own supported cloud API. Track those capabilities independently of a locally installed ACP adapter.

In Auto mode, apply project and organization restrictions first. Among eligible hosts, consider capacity, expected duration, cost and continuity. Reserve estimated spend transactionally before provisioning and enforce a maximum lifetime, idle shutdown and a project spending cap. Scope credential grants to the project, target and lease. Persist provider workspace and operation IDs before retrying any ambiguous request. Recover filesystem state, agent session history and the running process separately.

Acceptance example: submit ten independent tests from the Mac with a fixed aggregate budget. Close it during dispatch. The always-on controller must track outstanding reservations, place or queue the jobs within budget, and show progress on a paired phone. Hibernate a worker and verify that reconnect detects whether the original process survived. A sensitive repository stays on its approved private hosts. Keep single-machine mode available without the always-on controller.

### Subscription-backed execution

Prefer the owner’s supported Claude Code or Codex sign-in and included plan allowance for eligible provider-hosted jobs. Discover cloud session capabilities through the provider’s supported interface separately from ACP. Confirm workspace access, remaining allowance and any enabled overage settings before dispatch. On quota exhaustion, queue the work or surface an account-limit card. Starting an independently billed sandbox requires its own explicit spending policy.

Anthropic allows individuals to sign into the unmodified Claude Code binary. Use the provider-hosted sign-in flow and keep its credentials out of Goblins. For third-party SDK integrations, follow the provider’s supported API or cloud authentication. See [Claude Code credential use](https://code.claude.com/docs/en/legal-and-compliance), [Claude cloud sessions](https://code.claude.com/docs/en/claude-code-on-the-web) and [Codex plan access](https://help.openai.com/en/articles/11369540-using-codex-with-your-chatgpt-plan).

## Long-running jobs and qualification

The execution host should own the ACP child and its bidirectional stdio pipes independently of the UI. Reserve stdout for framed protocol messages. Keep diagnostics on stderr. Herdr continues to own supported terminal sessions. Record project, account reference, task, adapter version, provider session ID, operation ID and writer lease before dispatch. A saved session ID can identify a conversation after restart. Recovering an interrupted turn also requires evidence about the process and its last accepted operation.

For each pinned adapter and account type, capture authenticated evidence for a real multi-stage job, streamed tools and output, cancellation, scoped MCP and filesystem access, terminal delegation when required, approval/denial, and verification. Close the UI during work, interrupt the controller and transport separately, then exercise timeout, quota exhaustion and lost acknowledgment. Record observed outcomes and duration. If the last command may already have run, reconcile its state or surface an uncertain-operation card. Automatic fallback is allowed only before dispatch under the owner's routing policy. A driver switch or provider login must never silently replay a pending change.

Example: Codex has started editing a worktree when the laptop sleeps. On wake, Goblins checks ownership and the operation journal. A surviving host session can reconnect and emit missed events. If the host lost its pipes and the adapter can only load chat history, show the last known work and ask for reconciliation before issuing another edit.

## Baseline evidence and upstream references

The prior compiled release was reported to pass 171 Rust tests and eight web unit tests. Preserve that record against its original revision. New UI changes, real account sign-in, sustained agent operation, desktop packaging and distributed recovery require fresh results. Record the commit, platform, adapter build, test method and observed outcome for each release gate.

- [ACP Registry](https://github.com/agentclientprotocol/registry)
- [Official ACP Rust SDK](https://github.com/agentclientprotocol/rust-sdk)
- [ACP v1 transports](https://agentclientprotocol.com/protocol/v1/transports)
- [Alternative Pi adapter](https://github.com/openma-ai/pi-acp)

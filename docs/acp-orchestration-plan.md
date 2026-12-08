# Rust ACP orchestration implementation plan

**Baseline:** Code Goblins V2 Rust `e048de3` and the [v2.0 production gates](production-acceptance.md). This plan defines delivery order and test evidence. Its milestones open or close no formal gate by themselves.

## Target behavior

The CEO and Goblins are roles in the Rust controller. Any qualified ACP adapter can fill either role, and work can move between providers through a recorded handoff. The CEO stays reachable while workers run, sees their authorized progress, answers or escalates blockers, delegates within owner policy, and starts eligible work when capacity opens. A worker can receive an instruction while running when its adapter confirms active-turn steering. Otherwise the instruction goes into the same durable message queue used by desktop and phone.

Continuous communication means that the controller continuously records and routes useful events. The CEO model wakes on actionable changes such as a new owner message, a resolved decision, a root blocker, an eligible task, or a deadline. Related events can be coalesced. Routine terminal output and repeated state updates are available on demand and do not each consume a model turn. Background coordination continues with the UI closed and without Redis.

```mermaid
flowchart TD
  Owner["Desktop and phone"] -->|Instructions and decisions| Rust["Rust controller"]
  Rust <-->|ACP turns and updates| CEO["CEO role"]
  Rust <-->|ACP turns and updates| Workers["Goblins and reviewers"]
  Rust <-->|Commit and replay| SQLite["SQLite WAL"]
```

The controller supplies scoped Goblins tools through MCP. The [ACP v1 subagent events](https://agentclientprotocol.com/protocol/v1/subagents) can describe children an adapter creates internally. A Goblins-managed child receives its own task, worktree or read-only scope, owner policy, resource reservation, and durable parent link. The controller maps each signal to the right owner before showing or acting on it.

## Current native dependencies

| Session or feature | At the baseline | ACP path to qualify |
| --- | --- | --- |
| Existing Claude Code, Codex, and Pi chats, including a CEO already using one | Resume and interactive takeover depend on the recorded native provider session. The durable CEO assignment is a project/chat binding. An explicitly configured ACP chat can be selected as CEO, with the current ACP chat limits. | Separate the durable CEO role and instructions from its replaceable conversation binding. Preserve provider session identity when the exact adapter can load it. Otherwise start an explicitly handed-off session with a scoped transcript summary and unfinished work references. |
| Autonomous planner and independent reviewer | `tasks.rs` applies Claude Plan, Codex read-only, or restricted-review settings. The ACP wrapper rejects restricted review. That makes an ACP-only end-to-end pipeline impossible today, even where an implementation turn can run. | Enforce stage permissions and containment in Rust. Negotiate provider modes as an additional signal. Qualify read-only ACP plan/review and scoped write implementation/repair separately. |
| Model, reasoning effort, and permission mode | Native options are hard-coded into command construction and validation. ACP chat currently uses the selected adapter profile without those overrides. | Intersect configured choices with discovered session config options and local policy. Surface unsupported choices and retain the exact resolved profile on receipts. |
| Live **Send now** | Goblins currently exposes it through opt-in Pi RPC, tested with a provider fixture. Native Claude and Codex structured chat do not expose it in this build. **Send next** uses the shared queue. | Add capability-driven active-turn steering and keep all durable queue ordering in Rust. Test the exact adapter versions and report acceptance, delivery, and uncertainty separately. |
| Takeover, authentication, and quota | Native takeover uses Herdr and the original provider session. Native launch and review use provider-owned configuration. Imported quota observations and operator-declared readiness have limited authority. | Qualify session resume, documented authentication and quota signals per account, bounded terminal delegation, and operator takeover where the adapter supports it. Keep a legacy path for native conversations with no safe migration. |

Source paths: [task stage routing](../crates/goblins-core/src/tasks.rs), [turn and takeover service](../crates/goblins-core/src/harness/service.rs), [ACP client](../crates/goblins-core/src/harness/acp.rs), [driver validation](../crates/goblins-core/src/harness/wrapper.rs), [harness behavior](harness-protocols.md).

## P0. Shared authority and capability model

- Separate role, assigned task, account profile, transport, provider model, execution target, worktree, and session binding. Preserve existing IDs, JSON fields, provider session references, and previously recorded chats through additive migration. Keep capabilities bound to the adapter build, protocol version, account and current session.
- Resolve effective permissions from stage needs, project policy, owner grants, account scope, host isolation, and negotiated adapter capabilities. Planner and reviewer start read-only. Implementation and repair receive scoped write access. Owner-only actions such as expanding scope and final publication use the existing explicit approval paths. A provider's Plan or full-access label cannot expand Rust authority.
- Define one normalized turn and tool-event contract for ACP and native drivers. Keep the existing SQLite store, receipts, job admission, worktree ownership, Herdr, and MCP broker. Separate durable dispatch intent, process start, provider acceptance, completion, and verification. Allow a qualified alternate profile only before a potentially effective launch.
- **Accept when** existing native records load unchanged, wrong-account/project grants are rejected, and an ACP planner, builder and reviewer pass the synthetic pipeline through the normal task entry point with observable policy enforcement. The reviewer must be independently scoped, even if the model used is the same.

## P1. ACP session lifecycle, permissions, and provider qualification

- Extend the official Rust SDK ACP v1 client already pinned in the workspace. Put the bidirectional connection and child lifetime under the long-lived execution host. Keep the ACP stream independent of desktop and mobile views. Reuse Herdr where it owns the execution lifetime and terminal services. Drain bounded diagnostics separately from protocol output. Track launch and session generations to reject late events from stale connections.
- Support initialize, documented account authentication, new/load, streaming, cancellation and supported config changes. Use `loadSession` or another advertised recovery method only as documented by the adapter. Conversation history and an in-flight prompt have separate recovery proofs. A live connection surviving controller restart may replay ordered observations. A dead connection after possible acceptance holds the worktree until observed effects and the pending operation can be reconciled. Never replay a possibly accepted write or steer automatically.
- Register an ACP permission request in SQLite against an exact project, session generation, turn, operation, tool call, and available actions. Show it in the existing Command Center and carry the chosen outcome back while the connection is live. Apply expiry, cancellation, rejection, stale-answer handling, and revocation. Across disconnect, keep the audit record and confirm the adapter is still awaiting the same request before answering it. A repeated callback or a second owner device cannot authorize a second action.
- Implement opted-in filesystem and terminal callbacks through existing scoped services. Enforce canonical worktree identity and containment during access, block symlink escapes and cross-project handles, and keep reads, writes, output and runtime budgets bounded. Bind every terminal handle to the requesting session. Qualify Plan, standard, and explicitly authorized full-access modes with host containment and scoped MCP permissions.
- Qualify pinned Claude and Codex ACP adapters and a pinned Pi candidate on real supported accounts. Start with guided account setup, session identity, scoped MCP and files, tool updates, approval with the UI closed, mode changes, usage if available, cancellation and reconnect. Preserve native Pi RPC until its standby ACP path matches steering and recovery. Roll new ACP profiles out per role and project before changing defaults. Keep legacy conversations on their recorded driver until they finish naturally or pass an explicit migration.
- **Accept when** each supported adapter/account pair passes the same scenario through fixture and real-provider runs. Record exact commit, adapter and harness versions, platform, outcome, and limits. Missing quota signals stay unknown. Use provider-supported account flows and do not assume API credits or paid sandbox spend.

## P2. Always-on CEO and Goblin communication

- Give the CEO a persistent role ID, versioned instructions and portfolio policy. Bind that role to a selected session independently of worker profiles. Restore the mapping, authorized cursor and pending alerts after restart. Separate startup of the coordinator from sending the first model prompt so reopening Home cannot wake it twice.
- Reuse the transactional observations and replay cursor. Add durable, scoped instructions and acknowledgments alongside state observations. A transaction binds a command ID and expected revision to one target task/session. Record who requested it, the policy checked, payload references, required reply, current delivery state, and terminal outcome. Use scoped MCP tools to read status, send parent/child messages, report progress or blockers, and propose or dispatch work under established grants. Keep large output in its project-scoped journal.
- Build an event-driven Rust scheduler on the current portfolio and admission services. Wake on backlog changes, eligible dependency transitions, resource release, due deadlines, owner decisions, and material exceptions. Use committed-cursor replay with a bounded internal wakeup mechanism and periodic reconciliation. Coalesce repeated events by cause and task. Apply an explicit per-policy wake budget, concurrency limit and priorities. Let deterministic transitions proceed without a model when fully decided by policy.
- Track explicit `waiting for owner`, `waiting for dependency`, `capacity queued`, `provider limited`, `progressing`, and `uncertain` states. Release unused compute capacity on safe waits while retaining any required worktree write ownership. A waiter on project A leaves capacity for project B without losing project A's question. Broker a dependency only after its required commit or integration receipt exists. An implementation marked Ready alone cannot satisfy a downstream code dependency.
- Persist parent-child identity, scope, task quota, racing cancellation, depth and fan-out bounds. A child can report a blocker to the parent and ask the owner through the correct scoped policy. Detect root blockers from shared failed prerequisites and equivalent failure signatures, group descendants under the root issue, and escalate with evidence. Pause/resume/switch acts on the task and its confirmed safe boundary. A switch carries a handoff snapshot with authorized files, diff/base identity, unfinished work and next checks.
- Carry V1 AFK authority rules, escalation, scheduled asks and missed-run handling into Rust. Record what advanced, what stayed blocked, and decisions pending so reopening Home can show a return report. AFK preserves all owner-only grants. Keep local CI, review, and merge authority in their existing services.
- **Accept when** a mixed-provider CEO, planner, builder and reviewer coordinate across three projects with one builder slot. Block one task on an owner decision, demonstrate progress on another, close the UI, restart the controller, then answer from two clients. A single decision reaches the correct worker once. Add child caps, reprioritization, changed dependency commit, repeated root failure, scheduler downtime, AFK return, and lost acknowledgment. Measure quiet idle behavior and useful-event-to-delivery latency on the same run.

## P3. Steering, common queues, and user-facing state

- Keep **Send next** as durable queue reprioritization. Implement **Send now** against a confirmed active turn and negotiated capability. Bind the submission to one operation ID, task generation and active turn. For upstream extensions that can start a fresh turn when the original has ended, require a pinned version supporting host-owned fallback or leave live steering unavailable. On a confirmed idle result, retain the original message for ordinary queued admission. On a lost reply, preserve uncertainty and hold a possibly duplicate action. Never inject typed text into the terminal to imitate steering.
- Map ACP text, tool progress, permissions, plans and semantic usage fields to Goblins' canonical records and AG-UI through stable IDs and replay cursors. Add bounded card history and a dedicated decision timeline. Keep A2UI's declared UI actions behind the same Rust policy and exact approvals. Use the same delivery and permission semantics in desktop and paired mobile.
- Complete attachments and supported content negotiation, file mentions, skills/slash commands, conversation search and local dictation. Apply capability checks and content scope before dispatch. Expose which role is working, blocked, awaiting an owner or healthy in the shared Home view. Agent-generated UI and animation consume committed status instead of inferring work from aesthetics.
- **Accept when** the cross-client queue survives reconnect and simultaneous edits with a single authoritative message revision. Pass active-turn-end races, queue fallback, stale session callbacks, limited capability profiles, duplicate or delayed events, and partial streams in browser, fixture and live-agent coverage as applicable.

## P4. Shared intelligence, parity, and developer tools

| Track | Work remaining | Acceptance evidence |
| --- | --- | --- |
| Memory and shared context | Keep SQLite authoritative. Add optional Redis Streams projection or wakeups with cursor recovery. Qualify Redis HNSW recall and latency with an approved local embedding corpus. Finish hybrid retrieval, provenance, context budgets, compaction, retention, V1 rulings and temporal recovery. | Scoped corpus benchmark, replay with Redis offline, sustained load, eviction and crash recovery, plus a copied V1 home migration with preserved rulings. |
| V1 workflow, routing and verified delivery | Port remaining reviewed skills and policy, JEV and smart routing parity, local affected-project selection and heavy-test admission, review/repair parity, merge trains, shared services and caches, approved Crawlee workflow and safe cleanup. | Two constrained accounts, a quota-limited stage, a sensitive change requiring stronger review, two projects competing for CI, exact-source receipts, an explicit merge authorization and recovery of dirty/unmerged work. |
| Desktop and visual system | Ship Tauri and tray, lifecycle controls and dependency wizard, editor/LSP, editable revision-bound diffs, native annotations, and authorized shared browser sessions. Expand the Goblins-owned design primitives, theme tokens, original artwork and reduced-motion states. Finish A2UI coverage and interaction, settings and help. | Closing windows preserves work. Keyboard/touch, layout restoration, screen-reader and reduced-motion checks. Compare real application captures. Qualify browser profile isolation and artifact evidence, plus stale-diff rejection. |
| Phone experience | Finish decision cards, terminal/file/browser views and authorized actions, offline/reconnect behavior, private Tailscale setup and push with scoped notifications. | Paired physical iPhone on Safari, Wi-Fi and cellular; reconnection, revoked-device refusal, duplicate decisions, push and controller outage. |

## P5. Single-machine release qualification

- Stage installations and updates on clean Linux, macOS and Windows/WSL2 systems. Confirm actual supported routes in the setup wizard. Test real accounts and Herdr versions, recovery after crash, live work during UI restart, durable queue updates, migration, backup/recovery, safe uninstall, update signatures and rollback with compatible state. Measure startup, idle CPU/RAM, dispatch latency, and sustained multi-project load. Record thresholds and measurements against the actual hardware and runtime versions.
- Keep versioned release receipts against exact source and the production gate IDs. Replace fixture screenshots with genuine final application captures and disclose the setup. The Linux development archive uses a test signing key. Production artifacts require the approved production signing identity. Close gates individually only after the evidence matches their criteria.

## P6. Distributed execution and publication

- Add authenticated machine pairing and revocation, monitored host resources, fenced dispatch, and exact worktree identity and dirty-state transfer. Auto placement uses the same policy, workload constraints and cost authorization as local execution. Qualify cloud handoff only when account access and a spending policy are present.
- Exercise network partition, controller failure, worker crash, expired lease with an uncertain write, credential revocation, out-of-order completion and reconnect. An isolated or stale worker cannot effect a second write. Retain local-only operation as a supported path.
- Freeze the exact qualified `main` revision. Recheck all [v2.0 acceptance gates](production-acceptance.md), verify signing and rollback artifacts, capture final README screenshots and publish `v2.0.0` after all gate evidence is recorded.

## Sequence and first PR

Start with P0. Add the shared stage-policy and adapter eligibility checks and prove one ACP fixture can plan, implement and review through the existing task coordinator. The next PR adds scoped ACP permissions and restart-safe session handling. Provider qualification and the event-driven CEO path can proceed from that shared contract. Keep later UI, Redis, and platform work moving where it does not depend on unproven capabilities. Distributed execution remains the final implementation phase.

| Work | Existing acceptance categories |
| --- | --- |
| P0–P1 | A01 and A07, B01–B10, G04 |
| P2 | A01–A08, G02 and G05 |
| P3 | C01–C10, H01–H04 |
| P4 | D01–D09, E01–E11, G01–G09, H01–H04 and H06 |
| P5–P6 | F01–F10, H05–H12, full regression qualification |

## Upstream references checked

- [ACP Rust SDK](https://github.com/agentclientprotocol/rust-sdk) and [ACP v1 transport](https://agentclientprotocol.com/protocol/v1/transports)
- [ACP v1 session setup](https://agentclientprotocol.com/protocol/v1/session-setup), [configuration options](https://agentclientprotocol.com/protocol/v1/session-config-options), and [authentication](https://agentclientprotocol.com/protocol/v1/authentication)
- [ACP v1 tool calls and permissions](https://agentclientprotocol.com/protocol/v1/tool-calls), [filesystem](https://agentclientprotocol.com/protocol/v1/file-system), and [terminals](https://agentclientprotocol.com/protocol/v1/terminals)
- [Claude ACP adapter](https://github.com/agentclientprotocol/claude-agent-acp), [Codex ACP steering behavior](https://github.com/agentclientprotocol/codex-acp/blob/main/docs/steering.md), and [Pi RPC commands](https://docs.pi.dev/latest/rpc-commands)

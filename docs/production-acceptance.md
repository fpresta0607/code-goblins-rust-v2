# V2.0 production acceptance plan

Status: **development; production release blocked**. This is the tracked acceptance contract, not a statement that every feature is implemented. The owner approved the scope on December 6, 2026 (US Central). The standalone Rust repository remains independent of the Go V1 checkout. Do not modify V1 as part of this release.

## Baselines and evidence

- V1 reference: [c6c3449e321b7509906d52c9c83b48bb6b7c21e8](https://github.com/fpresta0607/code-goblins/tree/c6c3449e321b7509906d52c9c83b48bb6b7c21e8). Read its [operator contract](https://github.com/fpresta0607/code-goblins/blob/c6c3449e321b7509906d52c9c83b48bb6b7c21e8/AGENTS.md), [native board](https://github.com/fpresta0607/code-goblins/blob/c6c3449e321b7509906d52c9c83b48bb6b7c21e8/docs/native-board.md), [skills inventory](https://github.com/fpresta0607/code-goblins/blob/c6c3449e321b7509906d52c9c83b48bb6b7c21e8/.agents/skills/README.md), and all relevant command and contract references before a parity change.
- V2 source qualification: [main 5bfcafd6e0466bca9243eb63b1ef73430cf83dd9](https://github.com/fpresta0607/code-goblins-rust-v2/actions/runs/47750507189) passed pinned formatting, strict Clippy, workspace tests, Python tests, web unit tests, production web build, browser fixtures and optimized binary smoke checks. The preceding qualification revision passed 203 Rust and 23 Python tests. These runs do not certify live agents or a production install.
- Genuine browser screenshots are in docs/screenshots, from deterministic fixtures rather than live authenticated accounts.
- [Visual chat candidate aea47d27055aef8e2e9c694cef90885317b3906b](https://github.com/fpresta0607/code-goblins-rust-v2/actions/runs/47750864489) passed the full source and fixture qualification. Its seven bounded widget types are a preliminary renderer, not AG-UI/A2UI compliance.
- Existing ACP qualification command, signed development staging, local project FTS and the fenced worker ledger are foundations, not complete production features.
- See [release roadmap](release-roadmap.md) and [capability boundaries](capabilities.md) for more specific constraints. Where documentation conflicts with actual observed test results, preserve the dated evidence and fix the stale text.

### December 7 checkpoint evidence

| Change | Qualified evidence | Production work still open |
|---|---|---|
| Desktop message queue | [PR #8](https://github.com/fpresta0607/code-goblins-rust-v2/pull/8), pinned Rust, Chromium fixture and optimized Linux build | Provider-supported live steering and cross-device qualification |
| AG-UI observation and paired CEO conversation | [PR #9](https://github.com/fpresta0607/code-goblins-rust-v2/pull/9), Linux source and candidate archive checks | Protocol interoperability, mobile tools, and physical iPhone qualification |
| Candidate installation | [PR #10](https://github.com/fpresta0607/code-goblins-rust-v2/pull/10), Linux archive installation with a disposable Ed25519 key | Production signing, native installers and platform recovery |
| Native Redis transport | [PR #11](https://github.com/fpresta0607/code-goblins-rust-v2/pull/11), Redis 8.12.0 HNSW and project-scope validation on Linux | Semantic model quality, load, sustained outages, and Streams coordination |
| AG-UI text runs and shared CEO queue | [PR #12](https://github.com/fpresta0607/code-goblins-rust-v2/pull/12), Rust API and browser fixtures for run admission, streaming, and paired queue mutations | Full protocol interoperability and physical iPhone qualification |
| Opt-in ACP v1 chats | [PR #13](https://github.com/fpresta0607/code-goblins-rust-v2/pull/13), pinned SDK with subprocess fixtures for resume, cancellation, permission denial, and ambiguous replies | Live providers, interactive permission decisions and scoped callbacks |
| Pi RPC live steering | [PR #14](https://github.com/fpresta0607/code-goblins-rust-v2/pull/14), subprocess and paired mobile browser fixtures for acceptance and lost acknowledgments | Authenticated Pi and other provider-specific steering |
| A2UI bounded surfaces | [PR #15](https://github.com/fpresta0607/code-goblins-rust-v2/pull/15), pinned React renderer and Chromium fixtures | Full catalog, interactive actions and live interoperability |
| Actual Herdr terminal and restart | [PR #17](https://github.com/fpresta0607/code-goblins-rust-v2/pull/17), installed candidate on GitHub Linux with pinned Herdr Core 0.1.23, one launch and retained output | Native desktop, cross-platform recovery and live providers |

### Integrated candidate checkpoint

The ACP and workshop work is being consolidated in [PR #23](https://github.com/fpresta0607/code-goblins-rust-v2/pull/23). The earlier individual heads of [PR #28](https://github.com/fpresta0607/code-goblins-rust-v2/pull/28), [PR #29](https://github.com/fpresta0607/code-goblins-rust-v2/pull/29) and [PR #30](https://github.com/fpresta0607/code-goblins-rust-v2/pull/30) passed locked source and browser fixture steps before the combined candidate was assembled. This does not establish combined-revision qualification, independent security approval, live authentication, complete cancellation/restart race coverage, or physical device support. The exact integrated revision requires a fresh run of both qualification workflows. No production checkbox is closed by this checkpoint. The source workflow captures real compiled UI screenshots with commit identity and fixture labels, rather than replacing README screenshots with mockups.

The local Redis 8.12.0 qualification now also expires a derived snapshot,
disconnects its specific cache socket, and verifies that the native client
recovers while the controller continues to return the SQLite-owned snapshot.
The tests use an isolated Redis instance. This evidence covers socket recovery
and cache expiry. Sustained outage and load qualification remain open.


## Architecture decisions

Use Rust for durable authority, policy, resource admission, routing, job identity and orchestration. Reuse Herdr for persistent terminal sessions; use official ACP v1 SDK for universal agent communication, native drivers for existing sessions until migration is verified, AG-UI for the UI event projection, and a bounded A2UI catalog for declarative surfaces. Do not build another terminal mux, protocol, browser engine, or model engine. Use official MCP SDK and existing compatible connectors, FlexLayout, xterm.js, Playwright, Tauri, a suitable editor/LSP, native Command Center annotations and the Crawlee integration, and the local dictation engine where supported. Consult Context7 for pinned library APIs and Mobbin for specific design screens; use the existing V1 design-method procedure rather than copying another product.

Owner decision (December 6, 2026, US Central): approved the hybrid data layer; no separate Scrawl integration is required. SQLite WAL remains the authoritative durable state store. Git owns source identities and worktrees. Redis 8 is an optional, independently deployed shared orchestration projection, cache and vector search service, not the authority for task leases or permissions. Owner clarification (December 7, 2026): use SQLite and Redis together; do not add Neo4j or a separate Graphiti runtime. Apply Graphiti-inspired temporal concepts using immutable observations with source and observation times, committed sequence order, project and session relationships, and explicit supersession. Use authenticated project scopes; the assigned CEO may see portfolio metadata. Maintain one durable writer authority and fence remote workers; a disconnect is uncertainty, not permission to retry an effect. It offers an AGPLv3 licensing option; do not vendor Redis into the MIT application without license review. Store only derived project-scoped retrieval data. Bind every cache hit to source identity, revision and embedding model, enforce expiry and resource limits, and fall back to local FTS when unavailable. Never send project data to a remote embedding provider without explicit project policy. No independent cloud spend, credentials or subscription entitlements are inferred from this plan.

A checked item requires implemented behavior **and** a recorded acceptance result on a known revision, platform and configuration. Fixture evidence must be labeled as such. Do not close a gate based only on a prototype, a passing unrelated test, a declared capability, or a rendered placeholder. Checkpoint merges may occur before production release if their own tests pass and capability documentation remains honest.

## A. CEO and autonomous orchestration

- [ ] A01 Persistent CEO identity and shared instructions across harnesses.
- [ ] A02 Automatic backlog supervision and idle-capacity dispatch.
- [ ] A03 Parent-child agent delegation with resource limits.
- [ ] A04 Task dependency graphs with actual code integration between stages.
- [ ] A05 AFK toggle, authority boundaries and return reports.
- [ ] A06 Scheduled asks, missed-run recovery and recurring work.
- [ ] A07 Pause, resume, switch, steer and recover agents without losing work.
- [ ] A08 Root-issue detection, escalation and progress monitoring.

Acceptance: three registered projects, one builder slot, a blocked owner question and another eligible task; preserve task identities, card history and exact once-only owner decisions across controller restart and two clients. Exercise child cap, independent routing, cancellation, priority and resource starvation. Verify AFK cannot grant owner-only authority, and wake reports do not imply a user instruction. Preserve V1 directives, delivery posture and nondestructive cleanup.

## B. Universal harness and intelligent routing

- [ ] B01 Production ACP driver using the official Rust SDK.
- [ ] B02 Claude Code, Codex, Pi and additional ACP agents.
- [ ] B03 Native fallback for existing provider sessions.
- [ ] B04 Isolated subscription accounts and guided login.
- [ ] B05 Real quota monitoring and account allowance floors.
- [ ] B06 Complete V1 smart-routing classifications.
- [ ] B07 JEV classification, triage, evaluation and bounded spending.
- [ ] B08 Model and reasoning-effort selection.
- [ ] B09 Persistent permission requests, approval and cancellation.
- [ ] B10 Plan, standard and explicitly authorized full-access modes.

Acceptance: negotiate capabilities for each pinned adapter, account and version. Exercise streaming, tool calls, filesystem/terminal callbacks under explicit policy, approvals while UI is closed, session reconnect, cancellation, invalid/ambiguous effects, account revocation and quota exhaustion. Preserve native session identity. Do not silently fall back after dispatch. No undocumented provider quota scraping or token copying; unknown quota stays unknown. Cost-bound decision calls, calibrated confidence, deterministic fallback and issue triage are separate tests.

## C. Chat and generative UI

- [ ] C01 AG-UI streaming protocol and durable event reconciliation.
- [x] C02 A2UI component catalog using Goblins styling.
- [ ] C03 Interactive charts, architecture diagrams and drawings.
- [ ] C04 Tool-call cards, loading states and streaming animations.
- [ ] C05 Folder and file uploads, drag-and-drop and image attachments.
- [ ] C06 File mentions, slash commands and skill commands.
- [ ] C07 Durable cross-client message queues, edit/cancel, prioritized Send next, and live Send now/steer where the provider explicitly supports it. Queue acknowledgement is not provider acceptance. Preserve message IDs, revisions and ordering over reconnects; admit exactly one turn at a confirmed safe boundary. An uncertain invocation blocks dispatch. A failed or cancelled invocation requires a fresh owner resume decision. Never simulate live steer by injecting arbitrary text into a terminal. Desktop, mobile and ACP capability negotiation must share this contract.
- [ ] C08 Bash, shell and PowerShell execution with explicit authorization.
- [ ] C09 Persistent drafts and conversation search.
- [ ] C10 Local speech-to-text and speech history.

Acceptance: run real native and ACP turns, verify ordered events with stable identities and reconnect deduplication, validate A2UI schemas and inert partial/invalid output; verify native annotation targets, atomically recorded decisions and delivery to the originating scoped agent; bind user choices to explicit drafts or exact permission decisions. Upload with project isolation, quotas, content identity, traversal/link protections and supported harness-specific image transport. Preserve composer state on refresh, mode switching and two clients; conflicts must not lose text or auto-send. Dictation is local by default, cancel and clear cannot restore late words, phone tap and desktop push-to-talk work. Execute shell only from explicit controls under scoped resources and permissions.

- Evidence C02 | PASS | bdf1b8c3241f675b979afd1bf664718dfa6eeb6f | Windows 11 x86_64 | Node 24.13.0, Playwright 1.63.0, Chromium 153.0.8010.12 and official A2UI 0.17.0 | Build Home, render the basic and Goblins catalogs, verify the QuestPanel font and foreground and capture it in view, then reject untrusted operations and invalid stream frames | Scripted controller and provider messages, bounded catalog rendering | <https://github.com/fpresta0607/code-goblins-rust-v2/pull/38>

## D. Memory and shared context

- [ ] D01 Import V1 rulings, memory files and startup catalog.
- [ ] D02 Warm/cold retrieval with exact source provenance.
- [x] D03 Redis 8 HNSW vector index and shared cache.
- [x] D04 Local embedding provider with configurable model.
- [ ] D05 Project, revision and embedding-model isolation.
- [x] D06 Hybrid keyword and semantic retrieval.
- [ ] D07 Context budgets, stow and compaction recovery.
- [x] D08 Cache expiration, eviction and SQLite fallback.
- [ ] D09 Memory health, hit rates and latency diagnostics.

Acceptance: migrate a copied V1 home losslessly; preserve original ruling bytes, project boundaries, retention/expiry and pinned authority. Verify semantic recall and latency against a labeled corpus, with no external calls by default. Test cache miss, stale revision, changed embedding dimension, eviction, Redis down, poisoning and cross-project isolation. Test temporal state rollback, baseline and replay, same-project and portfolio observation boundaries, archive invalidation, and source-revision validation. Require live Redis 8 and multi-client latency/throughput qualification separately from inert cache fixtures. Return only current authorized durable records; no cache-controlled approvals or writer leases. Test single-machine operation without Redis.

- Evidence D03 | PASS | 288e1646db8dcb399c740fa36a7682b84d074836 | Ubuntu 24.04 x86_64 | Redis 8.12.0, Rust 1.95.0, two independent loopback clients | Scoped HNSW ranking across 40 searches in concurrent pairs with measured latency and throughput, plus shared SQLite-backed snapshot reads | Deterministic vectors and a small corpus, with sustained production load and model recall still requiring separate evidence | <https://github.com/fpresta0607/code-goblins-rust-v2/actions/runs/47935929792/job/147036593070>
- Evidence D04 | PASS | 84b11c1540c7bc9a932a72dd85af6be0b2288504 | Ubuntu 24.04 x86_64 | Ollama 0.32.1 with cloud disabled, all-minilm:22m pinned to SHA-256 1b226e2802dbb772b5fc32a58f103ca1804ef7501331012de126ab22f67475ef, Redis 8.12.0 | Build a Git-snapshot semantic index through the configured loopback model and verify its reported model identity, digest and vector dimension | One pinned local embedding model and a synthetic repository | <https://github.com/fpresta0607/code-goblins-rust-v2/actions/runs/47939695351/job/147049797149>
- Evidence D06 | PASS | 84b11c1540c7bc9a932a72dd85af6be0b2288504 | Ubuntu 24.04 x86_64 | Ollama 0.32.1, pinned all-minilm:22m, Redis 8.12.0 HNSW and SQLite FTS5 | Run keyword and hybrid searches against the same committed corpus and verify that a full keyword page retains its leading exact match and adds a relevant semantic-only document | Focused retrieval corpus and one pinned model, with broader recall and sustained-load qualification separate | <https://github.com/fpresta0607/code-goblins-rust-v2/actions/runs/47939695351/job/147049797149>
- Evidence D08 | PASS | 288e1646db8dcb399c740fa36a7682b84d074836 | Ubuntu 24.04 x86_64 | Redis 8.12.0, Rust 1.95.0, isolated local cache | Redis expiration, memory-pressure eviction, socket loss and a three-second pause preserve SQLite authority and the cache serves the latest revision after recovery | Single controller and an isolated Redis instance | <https://github.com/fpresta0607/code-goblins-rust-v2/actions/runs/47935929792/job/147036593070>

## E. Desktop UI and development tools

- [ ] E01 Tauri native shell and system tray.
- [x] E02 Independent draggable, resizable and maximizable tiles.
- [ ] E03 Mobbin-informed component and layout review.
- [ ] E04 Code editor, syntax highlighting and LSP diagnostics.
- [ ] E05 Editable Git diffs and inline review.
- [ ] E06 Shared agent/human browser profiles.
- [ ] E07 Browser tabs, screenshots, downloads and test evidence.
- [ ] E08 Native Command Center component annotations and agent feedback (replaces separate Scrawl integration by owner decision).
- [ ] E09 Image display, editing and generated artifacts.
- [ ] E10 Original Goblin art, themes and reduced-motion support.
- [ ] E11 Onboarding, alerts, settings and What's New modals. Owner clarification: provide a central settings/control panel with all supported configuration routes, system diagnostics and contextual help. First launch offers guided agent/account/project setup and explicit CEO creation; subsequent launches reopen the durable assigned CEO without duplicating turns. Distinguish supported in-app controls from host-managed settings, and require clean-install and restart qualification.

Acceptance: reopen desktop after closing every window while work continues; distinguish UI restart, controller restart and engine stop. Independent project layouts and draft restoration; test keyboard, touch, focus, overflow, loading/error/stale states, contrast and reduced motion. Human and agent use the same authorized browser profile; test profile isolation, take-control/hand-back, console/network evidence, artifact rendering and annotations against immutable content hashes. Edits must be revision-bound, invalidate verification and respect project permissions. Use genuine captured application screens, not generated mockups. Controls for unavailable backends must be disabled or explain the boundary.

- Evidence E02 | PASS | 6e9de5a0b1f308717ab102c3f08319db9e768434 | Ubuntu 24.04 x86_64 | Built React Home, FlexLayout 0.11.2, pinned Playwright Chromium | Drag an independent tile into another tabset, resize a splitter, maximize and restore the tabset, and verify the draft across project switches and the tile count after a reload | Browser fixture with a simulated controller | <https://github.com/fpresta0607/code-goblins-rust-v2/actions/runs/47938651915/job/147046118866>

## F. Distributed execution and storage

- [x] F01 Trusted machine pairing and host identity verification.
- [x] F02 Remote host capacity and resource monitoring.
- [ ] F03 Authenticated worker dispatch with fenced leases.
- [ ] F04 Git worktree transfer and exact revision synchronization.
- [x] F05 Preservation of dirty and unmerged work.
- [ ] F06 Shared package caches with isolated dependency environments.
- [ ] F07 Credential grants scoped to project and machine.
- [ ] F08 Cloud handoff and return through GitHub.
- [ ] F09 Subscription-backed cloud execution where supported.
- [ ] F10 Disconnect recovery without duplicate writers or operations.

Acceptance: private pairing with pinned host identity, signed/authenticated messages, revocation and scoped grants; remote and local writers share one ownership contract. Disconnect a worker during a write, verify uncertain ownership remains held, reconcile or resume exactly once. Recover dirty work without overwriting user changes. Verify exact source and gate receipts at every handoff. Preserve V1 shared-cache and per-worktree environment rules; no implicit production env copy. For cloud paths, obtain separate approval for independent spend and enforce lifetime, capacity and cost caps. Use supported subscription interfaces only.

- Evidence F01 | PASS | 6b3fee922467f0f66ceaa537e5ba9c7d6285175e | Ubuntu 24.04.4 WSL2 controller and separate IONOS Linux x86_64 worker | Rust 1.95.0 and private Tailscale HTTPS with an unprivileged worker identity | Reject a wrong signing key, redeem once with the pinned Ed25519 key, refuse replay and an ungranted project, and refuse a signed heartbeat after revocation | Isolated project grants and one worker, with remote process dispatch covered separately | <https://github.com/fpresta0607/code-goblins-rust-v2/pull/39>
- Evidence F02 | PASS | 6b3fee922467f0f66ceaa537e5ba9c7d6285175e | Ubuntu 24.04.4 WSL2 controller and separate IONOS Linux x86_64 worker | Rust 1.95.0, Herdr Core 0.1.23 and live worker measurements over private HTTPS | Sign and persist measured memory, disk and CPU capacity, reject oversized demand and stale telemetry, then admit a fresh reservation and test local writer exclusion | The probe reserved a worker lease through the Rust ledger, and the local process ran through Herdr | <https://github.com/fpresta0607/code-goblins-rust-v2/pull/39>
- Evidence F05 | PASS | a2baa64aeb051095e373de7d1a7461829f7716e7 | Ubuntu 24.04.4 WSL2 and separate IONOS Linux x86_64 worker | Rust 1.95.0, Herdr Core 0.1.23 and real Git with the owner CLI | Reject cleanup of dirty bytes and a clean detached unmerged commit, verify the source remains unchanged, then remove the integrated worktree and retry safely | Disposable repositories on both machines, with remote transfer and disconnect recovery separate | <https://github.com/fpresta0607/code-goblins-rust-v2/pull/40>

## G. CI, review and delivery

- [ ] G01 V1 no-mistakes delivery policy.
- [x] G02 Local heavy-test admission queue.
- [ ] G03 Affected-project check selection and local CI runner.
- [ ] G04 Independent review and bounded repair.
- [x] G05 Evidence-based test and gate receipts.
- [ ] G06 Merge trains and explicit delivery authority.
- [ ] G07 Shared local project services with resource accounting.
- [ ] G08 Crawler and website reconstruction workflow.
- [ ] G09 Safe cleanup, disk management and retained unlanded work.

Acceptance: exercise V1 delivery modes with sensitive changes forcing stronger review, gate queues across projects, blocked verification, repairs, merge hold, merge train and exact-head merge authorization. Prove a queued gate is progress, not a stalled task. Preserve independent test execution, environment digests, and evidence that checks apply to the delivered content. Reuse V1 Crawlee with pinned sources, permission and rate controls; use the native annotated Command Center for visual feedback. Refuse destructive cleanup of unlanded work.

- Evidence G02 | PASS | 620102de8e682ee442b528a274fbbb8d159409f0 | Ubuntu 24.04 x86_64 | Rust 1.95.0, pinned Herdr Core 0.1.23, two isolated Git projects and one controller concurrency slot | Start a real verification command, wait for the scheduler to report zero slots for a second project and verify that the queued command starts only after capacity is released | Local equipment with slot-based admission and bounded test commands | <https://github.com/fpresta0607/code-goblins-rust-v2/actions/runs/47941593353/job/147056374620>
- Evidence G05 | PASS | f85c511412866b1068c11bf0b91ef8c0555f5a5a | Ubuntu 24.04 x86_64 | Rust 1.95.0, pinned Herdr Core 0.1.23 executable and an isolated Git repository | Execute real verification commands and confirm the passing receipt binds the command, Git HEAD, worktree fingerprint and supplied environment digest, then verify that an edit during a successful command prevents a passing receipt | Local controller and Git operations with synthetic inputs | <https://github.com/fpresta0607/code-goblins-rust-v2/actions/runs/47940578515/job/147052724605>

## H. Mobile, installation and release

- [ ] H01 Full mobile chat, terminal and browser interaction.
- [ ] H02 Mobile code review and Command Center decisions.
- [ ] H03 Private Tailscale access and device revocation.
- [ ] H04 Push notifications and reconnect behavior.
- [ ] H05 Linux, macOS and Windows/WSL2 installers.
- [ ] H06 Dependency and harness setup wizard.
- [ ] H07 Signed update packages and verified rollback.
- [ ] H08 State backup, recovery and safe uninstall.
- [ ] H09 Complete V1 migration rehearsal.
- [ ] H10 Live multi-machine, multi-provider and performance tests.
- [ ] H11 Updated README with actual final application screenshots.
- [ ] H12 Publish verified V2.0 release from main.

Acceptance: install on a clean supported platform; connect a real account and project; update during active work; crash/recover, verify old version and compatible state rollback; uninstall while preserving explicitly retained data and unlanded work. Real phone pairing over trusted HTTPS, notifications, revoked-device refusal and reconnect without duplicated decisions. Measure actual idle/startup/RAM/CPU/disk and sustained multi-project load. No unsupported native Windows or platform claim. Require platform-specific signing and release checks for every distributed artifact.

## V1 owned skills to preserve

18 repository-owned skills: ceo-afk, ceo-authentication, ceo-decisions, ceo-delivery, ceo-dispatch, ceo-home, ceo-root-issues, ceo-services, ceo-supervision, ceo-worktrees, smart-routing, stow, project-check, self-review, design-method, reverse-engineer-site, lavish, step-card. Adapt the procedures to supported V2 operations; preserve their original attribution. Reuse one reviewed version with project and stage scope, frozen hashes and no implicit grants. Inspect [V1 load map](https://github.com/fpresta0607/code-goblins/blob/c6c3449e321b7509906d52c9c83b48bb6b7c21e8/docs/load-map.md), avoid duplicating native instructions, and test discovery across all qualified harnesses.

## Execution and publication order

1. Preserve V1 behavior and migrate skills, policy, state and memory.
2. Complete execution paths, ACP and owner authorization.
3. Complete AG-UI/A2UI, composer, native desktop, editor, review and diagnostics.
4. Complete Redis retrieval, trusted worker transport and worktree recovery.
5. Package and verify supported platforms, real accounts, machines, mobile and update/recovery.
6. Freeze the exact final source revision; rerun the full matrix and publish final application captures, signed packages and v2.0.0 from qualified main.

For every checked item, record an evidence link with the exact source commit, test method, platform, result, limitations, and, when required, actual adapter/host/provider versions. A documented, owner-accepted scope change must explicitly update this checklist; do not redefine missing work as done. Source qualification is necessary but never sufficient for the release tag. Do not ship a production tag while required gates are open.

Record each passing result on one Markdown list line using `- Evidence GATE_ID | PASS | FULL_COMMIT_SHA | PLATFORM | CONFIGURATION | TEST_METHOD | LIMITATIONS | <HTTPS_EVIDENCE_URL>`.
Include the applicable adapter, host, and provider versions in the configuration field.
If a gate needs multiple results, add a separate line for each result using the same gate ID.
The preflight checks that each checked gate has a passing evidence record with the required fields.
Review the linked results against the full gate before checking its box.


### Release sequencing clarification (December 7, 2026)
Prioritize Redis 8 semantic retrieval, full ACP and AG-UI/A2UI integration, guided CEO startup, settings/help, and platform installers/publication. Authenticated multi-machine execution is the final phase. Do not present that deferred capability as supported. Preserve all other applicable acceptance gates and publish only from a qualified revision.

### Game-first UI and native continuity checkpoint

Owner clarification: the final signed native installer must include the game-first Goblins workshop (fighting-game-inspired character roster, original art, quest dialogue, tactile controls, distinct artifact composition and deliberate motion), not a generic AI card theme. See the [canonical Workshop design contract](design-system/README.md). Functional and visual qualification are both required. No gate is closed merely because the component is implemented.

Native continuity PR [#33](https://github.com/fpresta0607/code-goblins-rust-v2/pull/33), head `41852de24468603a0946922055e6d2d891c82618`, reported successful [source](https://github.com/fpresta0607/code-goblins-rust-v2/actions/runs/47908631884), [release](https://github.com/fpresta0607/code-goblins-rust-v2/actions/runs/47908631957) and [native desktop](https://github.com/fpresta0607/code-goblins-rust-v2/actions/runs/47908631912) qualification. Merged into the development integration branch at `a430edd5a2aafe6127547c0c39e47d6c358e9db6`, not main or a production release. The checks do not establish full snapshot restore/uninstall, real provider or physical-device qualification, production signing or complete 79-item acceptance. Re-run the integrated source, package and native matrix after merging the visual changes.

### Publisher checkpoint

The [production publisher and SIQstack download cutover](production-publisher.md) records the existing V1 Windows signing identity, separate platform trust requirements, and exact website migration route. The read-only checklist preflight detects missing, duplicate and open gate IDs; it is not signing authority. No acceptance gate is closed by this change.

### Quick Connect and assisted setup candidate

Branch: `feature/quick-connect-execution-contract`, based on the Arcade component candidate `88093d472797308952900d46378df459881bbae7`. Implementation receipts: SSH core `bfd0cf08cad61886c294bb68303c7cdb98034019`; owner API and worker ledger `aa6bae13bd2a453e8b44b885e81270c821e66cc5`; typed client `839b307a613963086138e391ab80eec2be2f0f73`; Quick Connect tiles `5beb7eb65ed33ccc2bf96e7061f4a52963cbb3bd`; platform help and CEO guide request `f58cd21bd046195b5651ad1b44997d6b480b5530`; browser fixture `ba243d82eacb81a7da7a1b1f664b405f30f63091`. These are implementation receipts, not passing test results. The fixture exercises the real React entry point with mocked API responses; it does not establish an SSH handshake, process restart or second host. Independent live tests, exact-commit CI, unified local/remote writer admission and authenticated worker transport remain required. E11/H06 are advanced by guided setup but not closed. No release signing or publication is authorized by this checkpoint.

# Code Goblins V2 Rust

[![Source qualification](https://github.com/fpresta0607/code-goblins-rust-v2/actions/workflows/check.yml/badge.svg)](https://github.com/fpresta0607/code-goblins-rust-v2/actions/workflows/check.yml)

Standalone repository: [fpresta0607/code-goblins-rust-v2](https://github.com/fpresta0607/code-goblins-rust-v2). This is a development build. The full 2.0 release is gated on the [79-item production acceptance plan](docs/production-acceptance.md) and [release roadmap](docs/release-roadmap.md).

A local-first agentic development workshop for Claude Code, Codex and Pi. A persistent Goblin CEO coordinates your projects; the Command Center asks for human decisions only when needed. Home combines conversations, tasks, terminals, files, visual review, browser tools, verification, context, and resources.

Goblins owns project coordination and policy. Herdr Core owns persistent terminals. Each coding harness keeps its own model, login, conversation, and coding tools. The legacy Go application is not a build or runtime dependency.

## Application screenshots

These are actual Chromium captures of the compiled V2 Home interface at source commit `ccfb199`, using the repository's deterministic browser fixture. They show the real UI with sample projects, chat responses and terminal output; they do not claim a live authenticated provider or live Herdr run.

### Workspace

![Code Goblins V2 Home with chat, project navigation, task board and terminal](docs/screenshots/goblins-home-desktop.png)

### Welcome screen

![Code Goblins V2 Home welcome screen](docs/screenshots/goblins-home-start.png)

Reproduce locally after building the web app: `GOBLINS_CAPTURE_ONLY=1 GOBLINS_SCREENSHOT_DIR=/absolute/output node apps/web/tests/home.browser.mjs`.

## Latest development checkpoint

See [release-checkpoint](docs/release-checkpoint.md) for historical evidence and [production acceptance](docs/production-acceptance.md) for the remaining gates. The merged source includes the native annotated decision inbox ([PR #5](https://github.com/fpresta0607/code-goblins-rust-v2/pull/5)), temporal SQLite/Redis orchestration ([PR #6](https://github.com/fpresta0607/code-goblins-rust-v2/pull/6)), and opt-in Redis HNSW retrieval, unified settings and guided CEO setup ([PR #7](https://github.com/fpresta0607/code-goblins-rust-v2/pull/7)). These passed Linux source and browser-fixture qualification; live providers, live semantic recall, native desktop and installed mobile behavior require separate evidence. Pending work is tracked in [pull requests](https://github.com/fpresta0607/code-goblins-rust-v2/pulls).

## What is implemented

| Area | Behavior |
| --- | --- |
| Home | React workspace with draggable tabs, split panes, resizing, per-project saved layouts, independent chat drafts, and a focused mobile view |
| Visual chat & review | Bounded metrics, charts, diagrams, drawings, tables, diff excerpts, project-scoped raster images, draft-only choices and native component annotations; [visual schema](docs/visual-chat.md). Not full AG-UI/A2UI compliance. |
| Native conversations | Structured Claude Code, Codex, and Pi turns; ordered events; explicit provider-session resume; cancellation; durable request IDs |
| Interactive work | Real Herdr framed terminal attachment with xterm, flow control, resize, observation mode, and explicit same-session chat takeover |
| Autonomous tasks | Isolated worktree → plan → implement → deterministic checks → bounded repair → independent review → ready for delivery |
| Portfolio CEO | Guided creation, durable binding and one-time startup, existing conversation restoration, graph proposals, owner-authorized cross-project graphs and decision-only inbox |
| Settings & help | Central configuration hub, CEO startup preference, project/agent connections, recovery guidance and Redis cache diagnostics |
| Phone gateway | Optional separately scoped HTTPS-proxied PWA for task summaries and owner decisions, with one-time pairing and revocation |
| Task control | Cancellation, approval stops, explicit resume after human work, recorded repair-budget renewal, and nondestructive worktree cleanup |
| Routing | Capability and account scope plus optional JEV/chat decisions, ordered subscription-account pools, model/effort lanes, stage roles, observed quota reserves and fallbacks |
| Universal task skills | Project-scoped skill selection, three built-in stage instructions, frozen instruction hashes and provider-neutral prompts |
| Connections | Versioned MCP, harness, auth, environment, and browser registry; credentials remain references to private files or environment variables |
| MCP | Official Rust SDK client for stdio/streamable HTTP, per-project tool allowlists, approval requests, result history, and a scoped provider bridge |
| Browser | Registered preview/link tiles and controlled browser actions through an explicitly configured MCP provider |
| Context | Project notes, compare-and-swap edits, SQLite FTS5 and opt-in local embedding/Redis HNSW retrieval through project-scoped MCP |
| Shared orchestration | Transactional SQLite observations, revision-checked optional Redis read cache, scoped current/history endpoints and durable replay cursors |
| Verification and delivery | Content-bound check receipts, explicit Git commit, draft PR creation, and exact-HEAD merge requests through `gh` |
| Resources and recovery | Durable queue, measured headroom, reservations, priority, conditional Linux systemd limits, restart reconciliation and measurement freshness labels |
| Linux isolation | Explicit Bubblewrap profiles for project access, private HOME, credential/runtime mounts, and network policy |

Home uses the original Goblins mascot, uncrowned role portraits, a subdued workshop welcome screen, and Pixelify branding. The conversation layout and composer were refined using inspected Mobbin Claude and Bolt references; normal interface and code text stay readable. All artwork and fonts are local assets with their notices retained.

The application does not treat a terminal exit, an agent's message, a passing test, a reviewed task, and a merged PR as the same result. Each has its own recorded state.

## Portfolio CEO

Open **CEO** in the sidebar or tile picker. Choose a project and configured agent profile to create and explicitly initialize the coordinator, or assign an existing coding conversation. Settings controls whether Home restores the assigned conversation at startup; reopening it does not send another prompt. Every project can reopen that same thread. The controller preserves its harness, project scope and conversation history, and rejects an attempt to assign a different thread once selected. The panel also shows each project’s task and attention counts, scheduled runs and a read-only dependency diagram linking to dispatched tasks. The assigned CEO can call `goblins_propose_graph` to persist a proposed task DAG. Home lists these proposals; the owner reviews the exact task templates and explicitly authorizes execution. The agent cannot authorize its own graph. Dependencies are scheduling dependencies on a locally Ready task, not automatic integration of code across worktrees. Autonomous decomposition and parallel integration without owner authorization remain outside this release.

## Command Center decisions

An agent with a writable project bridge can call `goblins_ask_owner` with a stable request ID, question and choices. The owner answers in Command Center. The agent retrieves the answer with `goblins_owner_decision` using its original request ID. Two chats can use the same request ID without reading each other’s answers. The Command Center also supports component-level feedback. An annotated answer contains `kind: "annotated"`, the underlying `decision` (`choice`, `custom`, or `skip`), and bounded `annotations` with `target`, `label`, and `note`. It is recorded atomically against the same immutable question. Annotation is feedback, not authorization; an annotated Skip is still Skip.

Create a question against a registered project, then open Command Center on Home. A question keeps its project and request ID across restarts. The first decision wins. Repeating the same submission returns its prior outcome. Skip records the owner’s choice to pass and grants no tool permissions.

For example, save the following as `question.json`, replacing `atlas` with your registered project ID.

```json
{"id":"release-order","project_id":"atlas","prompt":"Which task should run first?","choices":["Run the checks","Review the changes"],"recommended":0}
```

```sh
goblinsd --state-dir "$HOME/.local/state/goblins-v2" question ask --file question.json
goblinsd --state-dir "$HOME/.local/state/goblins-v2" question list
```

## Mobile web shell

The built Home app includes install metadata, original Goblin icons and an offline reconnect screen. When the controller is unreachable, the app caches no chat, task or approval data and queues no decisions. An optional separate phone gateway implements project-scoped pairing, revocation, task summaries and owner decisions. It requires an operator-managed HTTPS proxy; real phone qualification, push and broader mobile tools remain open. The owner controller uses loopback. See [portfolio and mobile setup](docs/portfolio-and-mobile.md).

## Agent protocols and execution targets

Open **Connections → Agents → ACP agent directory** or run `goblinsd acp-registry` to browse available distributions. Discovery is read-only. For a local adapter, run `goblinsd acp-probe -- /path/to/adapter` to negotiate ACP v1 over stdio. The response reports capabilities advertised by the adapter. This diagnostic sends only the initialization request. Native Claude Code, Codex and Pi still drive the task engine. Authenticated ACP task execution and recovery are release work.

New chats accept an `execution_target` of `auto`, `local`, `remote` or `cloud`. Workers and reviewers may specify their own preference. Existing requests default to Auto. Local Herdr is the available dispatcher. The planner rejects explicit remote or cloud placement when it has no eligible dispatcher. Remote and Cloud remain disabled in the composer until dispatch is available.

The full [release roadmap](docs/release-roadmap.md) covers the global CEO, provider migration, cloud spending limits, distributed recovery, native desktop, mobile pairing and platform releases.

## Build and launch

Prerequisites are Rust 1.95 or newer, Git, Herdr Core **0.1.23**, and the coding harnesses you intend to use. Node.js 24 and npm are used to build Home. A harness or MCP server can have its own runtime requirements.

```sh
cargo build --locked --release
npm --prefix apps/web ci --include=dev
npm --prefix apps/web run build

./target/release/goblinsd \
  --state-dir "$HOME/.local/state/goblins-v2" \
  serve \
  --hc /absolute/path/to/hc \
  --ui-dist apps/web/dist
```

Open the loopback URL printed by the daemon. The Rust process serves both Home and the API. A Node web server, Redis, PostgreSQL, Docker, and the Go application are not needed to serve this build.

The in-app Help & setup guide is available before project registration. Native install, onboarding, restart/quit and signed updates are specified in [desktop lifecycle](docs/desktop-lifecycle.md); the current browser build does not yet perform those native lifecycle actions.

Use the [official Herdr installation instructions](https://github.com/herdrdev/herdr-core#install), selecting version `0.1.23`. Goblins validates protocol generation `1` and the pinned runtime version before dispatch. It does not replace a globally installed Herdr binary. The audited Herdr source is commit `23bae62a2c6e7d8f8580b56f5f8cbe0b882e5c46`.

For a development runtime archive built from a clean exact commit, run `sh scripts/package-dev.sh /absolute/output/directory`. An optional [Ed25519 manifest tool](docs/development-signatures.md) signs and verifies exact archive bytes against an independently trusted key, commit and platform. It is not a native installer or automatic updater. See the [development handoff](docs/development-handoff.md) for current verification limits.

Keep Goblins state outside project checkouts, on local storage. An existing state directory must already be private to your account. Keep the executable at a stable path while jobs run: its private harness wrappers and MCP bridges invoke that path.

## Local repository retrieval

In the Context tile, open **Repository search (local)**. Review the tracked repository for sensitive material before enabling it. Refresh builds a bounded SQLite FTS5 snapshot of committed source and documentation. Search returns up to 20 short excerpts with the exact commit identity. A changed HEAD suppresses hits until an owner refreshes. Uncommitted files and edits are not included. Clear removes the active index. A scoped agent may search its own project with `goblins_repository_search` but cannot refresh or clear it.

The same owner operations are available through the CLI:

```sh
goblinsd project index app refresh
goblinsd project index app search "resource admission"
goblinsd project index app clear
```

The authoritative snapshot and source excerpts live in the private controller database. Optional Redis 8 stores expiring vectors and opaque scoped identities, not authoritative source excerpts or permissions. File types and size limits intentionally exclude many files. This is a bounded source index, not a security scanner or complete inventory; committed secrets in otherwise eligible source can still be indexed. Logical deletion is not guaranteed forensic erasure from database/WAL or backups.

## Optional Redis 8 semantic retrieval and shared state

Goblins uses SQLite WAL as its durable authority. Redis is optional and separately installed. The daemon connects directly over an asynchronous loopback connection. Redis accelerates current-state retrieval and semantic search; neither Redis nor a cache hit grants execution authority. Graphiti-inspired temporal observations retain committed ordering and history without requiring Neo4j or another database.

Configure the controller host before launching it. Use an explicitly installed local Redis 8 service with Search enabled, and an explicitly installed local Ollama embedding model. Pin the actual installed model name and SHA-256 digest from the local `/api/tags` response. Do not copy a digest from an example.

```sh
export GOBLINS_REDIS_PORT=6379
# Optional restricted ACL identity and owner-only password file:
# export GOBLINS_REDIS_USER=goblins
# export GOBLINS_REDIS_PASSWORD_FILE=/private/path/redis-password
export GOBLINS_EMBED_PORT=11434
# Set GOBLINS_EMBED_MODEL and GOBLINS_EMBED_DIGEST to installed model values.
```

Restart the controller after changing host configuration, refresh the committed-source index in Context, then choose **Build Redis semantic index**. The controller validates scope, snapshot, model identity and dimension and falls back to FTS when semantic retrieval is unavailable. Keep Redis and the embedding service private; no remote embedding calls or automatic downloads occur. The current Redis adapter uses bounded `redis-cli` invocations, not a persistent connection pool. Settings reports cache counters. See [temporal coordination](docs/temporal-coordination.md).

## First project

1. Add an existing project folder from the sidebar. Registration uses that folder; it does not upload it or copy it into a container.
2. Open **Connections**. Install and sign into the provider in the execution environment, then mark its auth profile `declared_ready`. This is your readiness declaration, not an automatic login test.
3. Open **CEO** to create or assign your persistent coordinator, or open a normal chat and choose a provider. The task form and API also support automatic routing. Missing executables, unprepared logins, and unsupported capabilities remain visible as blockers.
4. Add the tool tiles you need. Closing a view only closes the view. Cancelling a job is a separate action.

The CLI uses the same controller and state:

```sh
./target/release/goblinsd --state-dir "$HOME/.local/state/goblins-v2" \
  project add --id app --name "My application" --cwd /absolute/path/to/app

./target/release/goblinsd --state-dir "$HOME/.local/state/goblins-v2" doctor
```

`doctor` reports routing and resource capabilities without sending a paid model request.

## An autonomous development task

The board's task form takes a project, an instruction, a worker, an independent reviewer, and an exact verification command. For example, a Rust project can use `cargo test --locked`; a repository can instead provide `just verify`, `lefthook run verify`, or another established command.

The coordinator freezes the base commit and creates a managed Git worktree. It uses separate conversations for planning, implementation, repair, and review. A review does not resume the worker's conversation. The default budget is three repairs per failure signature and three in total. A human can explicitly begin a new recorded budget epoch; the lifetime history remains available.

Passing deterministic checks is required before independent review. Review must return the expected verdict schema. A later file change invalidates the receipt and requires verification again. Uncertain execution or external tool effects stop advancement.

**Ready** means the task has fresh checks and an accepted independent review. It does not mean it has been published. Open its worktree project to inspect files and changes. Explicit delivery controls can commit to a task branch, run checks again for the new HEAD, create a draft PR, and request a merge.

Codex review uses its native read-only mode and restricted configuration. Claude/Pi reviewers require a supported Bubblewrap filesystem boundary. A sandbox's private HOME does not inherit your host login automatically: configure explicit credential/runtime mounts as described in [operations](docs/operations.md). The UI exposes those settings for reviewers.

## Smart routing and universal skills

The optional private `dispatch-policy.json` adds task classification and per-stage routing on top of the integration catalog. Copy `examples/dispatch-policy.json` to the daemon state directory with mode `0600` on Unix, replacing all placeholder models and project IDs. Configure the actual harness profiles and supported account/model combinations before use. A missing policy retains catalog-based routing. An invalid policy stops new task admission. Explicit worker/reviewer selections remain explicit.

The policy routes plan, implementation, repair and independent read-only review; deterministic verification still runs the selected repository command, not a model. Ordered `alternate_profiles` allow the same vendor/model lane to select another eligible account before changing models. Low fresh imported account/model-specific allowance can move a task to a declared fallback; stale or missing observations are recorded as unknown, not live quota. `require_fresh_quota` can hold new automatic starts when observations are absent or expired. Connections shows observation age and reserve status, and `record-quota` imports actual provider-exported measurements. No provider-specific quota polling is implied. Deep tasks do not use unrelated lightweight lanes. The task UI records selected lanes, model, effort, reasons and skill hashes. Model and effort availability must be qualified against the actual installed harnesses; Pi reasoning-effort flags are not qualified here.

An optional `decide` block supports the original Goblins TypeSafe JEV System One choice protocol (for example, `typesafe/jev-1.14`) or a JSON-schema chat model. It is disabled by default, uses the owner's environment key and explicitly listed projects, and reserves a bounded rolling call allowance before contacting OpenRouter. Rules remain the fallback; a model cannot downgrade locally detected high-risk work. This source implementation has not been authenticated or compiled in the current environment. The request-count ceiling is not a monetary cap. No keys or paid calls are included in the examples.

Three built-in task skills apply across native harnesses. Import an existing V1 routing table or a reviewed portable `SKILL.md` using `scripts/dispatch-policy.py`; alternatively add optional skills with explicit project scope, applicable stages and body text to the private policy. Then select them in the task form. The controller freezes selected instructions at admission. Skills cannot grant tools or supersede controller restrictions. The complete V1 skill library, interactive-chat skill discovery, direct live provider quota adapters, post-admission runtime model rerouting, and full role parity are not yet ported. See [dispatch policy](docs/dispatch-policy.md) for the configuration and limits.

## Verification and shipping rules

A receipt records the actual worktree fingerprint, the command, declared external environment identity, and the observed commit. A commit SHA and a content fingerprint are different values; they are compared to their own recorded counterparts.

A commit action requires the expected current fingerprint. It stages the chosen worktree's current content onto an explicit task branch and records an operation ID before effects. A new HEAD requires verification again. PR creation requires clean committed content, a fresh receipt, no active project writer, and current delivery ownership. Git pushes the recorded commit SHA, and `gh` must report that same PR HEAD.

Merge requests use `gh pr merge --match-head-commit`, preserve GitHub's repository rules, and never request an administrator bypass. Goblins does not arm persistent auto-merge for future unverified commits. GitHub can own a required merge queue; a queued/requested result is distinct from an observed merge. Changes made outside Goblins can invalidate earlier evidence.

A lost mutation response is **uncertain**. Repeating its operation ID reads the recorded outcome and does not silently repeat the effect. Git refuses cleanup of dirty managed worktrees. Cleanup warnings do not convert completed work into an active coding run.

## Resource and sandbox policy

The queue considers current memory/disk headroom, reservation budgets, CPU slots, concurrent jobs, and measurement freshness. Reservations are estimates; actual usage is measured separately. The default per-job reservation is 2 GiB of memory, one CPU slot, and 256 MiB of future disk use.

An `enforcement` setting of `required` uses supported Linux systemd user scopes for the actual Herdr job. Missing controllers or user-manager support blocks that request. Admission-only jobs do not claim hard caps or guaranteed cleanup of deliberately detached descendants.

Bubblewrap controls filesystem and optional network access independently of resource limits. A required sandbox has no uncontained fallback. The model provider and local MCP bridge generally need networking, so disabling the network can conflict with those capabilities. A shared network does not imply outbound service restrictions.

VM and WSL measurements describe the guest. They do not measure every process on the outer Mac or Windows host.

## Platform and scope

| Environment | Controller and Home | Job isolation |
| --- | --- | --- |
| Linux | Native Rust controller and browser UI | Conditional systemd limits; explicit Bubblewrap profiles |
| Windows with WSL2 | Controller, repositories, and state inside Linux; Home in Windows browser | Subject to that distribution's Linux capabilities |
| Standalone Mac | Native controller and browser UI; no Windows computer required | Admission and native harness policies; no claimed Linux cgroups/Bubblewrap |
| Mobile browser | Responsive focused-pane UI | Requires access to a running controller; the phone does not execute Linux jobs |

This build binds to loopback. It does not provision a VM, configure a phone/LAN gateway, or dispatch to another host's resource ledger. A remote browser alone cannot expose its local filesystem to the controller. Native Windows execution and a generic ACP driver are not implemented; the three native structured drivers are implemented.

See [capabilities](docs/capabilities.md) for exact boundaries and [validation](docs/validation.md) for what was exercised.

## Organization

| Path | Responsibility |
| --- | --- |
| `crates/goblins-core` | State, sessions, resources, harnesses, tasks, projects, MCP, context, gates, and Herdr adapter |
| `crates/goblinsd` | Composition, authenticated HTTP API, CLI, and web delivery |
| `apps/web` | React Home and reusable docked panels |
| `docs` | Architecture, operations, validation, and provenance |
| `examples` | Resource, chat, task, MCP/browser, and workflow configuration examples |
| `deploy/systemd` | User-service template for a suitable Linux host |

Detailed setup and CLI examples are in [operations](docs/operations.md). Ownership and recovery rules are in [architecture](docs/architecture.md).

## Development checks

```sh
./scripts/check.sh
npm --prefix apps/web run test:browser
```

Rust subprocess tests use Python 3 fixtures at `/usr/bin/python3`. The browser suite uses Playwright Chromium and explicit fixture data. Native sandbox tests exercise Bubblewrap when available. These are distinct from a live provider account, real Herdr daemon, real systemd scope, or live GitHub delivery test.

## Release qualification and downloadable development artifacts

[Source qualification](https://github.com/fpresta0607/code-goblins-rust-v2/actions/workflows/check.yml) checks the pinned Rust and web source, Chromium fixture and optimized binary. [Release validation](https://github.com/fpresta0607/code-goblins-rust-v2/actions/workflows/release-validation.yml) adds a real Redis 8 HNSW smoke test and builds a Linux development archive, stages it through the existing signed-archive installer using a temporary CI-only key, and executes the installed binary. Successful main-branch runs expose downloadable Actions artifacts; these are **development candidates**, not a production release or a trusted signing identity. CI signing keys are discarded and must not be used for production trust. Native macOS, Windows/WSL2, live provider and phone acceptance remain tracked separately.

## Standalone repository handoff

The full history is retained in the Git bundle. A source-only ZIP does not include that history. On a connected, authenticated development machine, clone the current bundle and set the standalone remote. Do not push these changes into the original Go repository.

```sh
git clone -b development/v2-rust /absolute/path/to/code-goblins-rust-v2-candidate.bundle code-goblins-rust-v2
cd code-goblins-rust-v2
git remote set-url origin https://github.com/fpresta0607/code-goblins-rust-v2.git
cargo fmt --all
# Review and commit any formatting changes before qualification.
sh scripts/publish-development.sh --check-only
```

After reviewing the candidate and explicitly authorizing development publication, `sh scripts/publish-development.sh --publish` reruns all source and browser fixture checks and the release build, atomically pushes the exact checked commit to `main` and `development/v2-rust` without force, and compares both remote refs. It refuses a different origin, a dirty source tree, a failed check or an unexpected remote revision. Source qualification is not production certification; the [live release roadmap](docs/release-roadmap.md) still applies. No signed release or paid provisioning is performed by the script.

## License

MIT. Selected Code Goblins source retains its original license. Herdr remains an independently supplied Apache-2.0 dependency. React, FlexLayout, xterm, the official MCP Rust SDK, SQLite, Git, and repository-native verification tools provide existing infrastructure; see [provenance](docs/provenance.md).

# V2.0 production acceptance

Status: **development; production release blocked**.
This is the acceptance contract for the v2.0 release, not a statement that every feature is implemented.
The owner set this scope on December 8, 2026 (US Central), replacing the December 6 scope.
On December 9 he narrowed two requirements for the 2.0 release: which agents must pass a live qualification, under B02, and when the macOS installer joins the stable release, under H05.
The same day he moved the Redis context layer (D02 to D06, D08 and D09), mobile (H01 to H04) and the browser profile that keeps his sign-ins (E06) into 2.0, and named distributed execution for 2.1.
The December 6 list had 79 gates; 65 of them are required for v2.0 and 14 are deferred until after the release.
Two gates were added on December 9 for a goblin's own screen (E12 and E13), which makes 67 for v2.0.
A third was added the same day for a network of its own for each sandbox (B11), which makes 68.
On December 10 he trimmed the list to 44 gates, as recorded under V2.0 gates.
Checkpoint narratives from December 6 and 7 are in this file's history (last present at `26d04ab`).

The standalone Rust repository remains independent of the Go V1 checkout.
Do not modify V1 as part of this release.

V1 reference: [c6c3449e321b7509906d52c9c83b48bb6b7c21e8](https://github.com/fpresta0607/code-goblins/tree/c6c3449e321b7509906d52c9c83b48bb6b7c21e8).
Read its [operator contract](https://github.com/fpresta0607/code-goblins/blob/c6c3449e321b7509906d52c9c83b48bb6b7c21e8/AGENTS.md), [native board](https://github.com/fpresta0607/code-goblins/blob/c6c3449e321b7509906d52c9c83b48bb6b7c21e8/docs/native-board.md) and [skills inventory](https://github.com/fpresta0607/code-goblins/blob/c6c3449e321b7509906d52c9c83b48bb6b7c21e8/.agents/skills/README.md) before a parity change.

## How a gate closes

A checked item requires implemented behavior and a recorded acceptance result on a known revision, platform and configuration.
The evidence commit must be reachable from `main`.
A result recorded on a commit that is not in the release line does not close a gate.
Fixture evidence must be labeled as such.
Do not close a gate based only on a prototype, a passing unrelated test, a declared capability, or a rendered placeholder.
Source qualification is necessary but never sufficient for the release tag.
Do not ship a production tag while a v2.0 gate is open.

Record each passing result on one Markdown list line using `- Evidence GATE_ID | PASS | FULL_COMMIT_SHA | PLATFORM | CONFIGURATION | TEST_METHOD | LIMITATIONS | <HTTPS_EVIDENCE_URL>`.
Include the applicable adapter, host, and provider versions in the configuration field.
If a gate needs multiple results, add a separate line for each result using the same gate ID.
Review the linked results against the full gate before checking its box.

`scripts/production-preflight.py` reads this file.
A checkbox line is a v2.0 gate; the script fails on a missing, duplicate or unlisted gate ID, and on a checked gate without a passing evidence line.
Deferred work is listed without checkboxes so it cannot be mistaken for a release requirement.
A scope change must update this file and the script's expected set together.

## Architecture decisions

Rust owns durable authority, policy, resource admission, routing, job identity and orchestration.
SQLite WAL is the authoritative durable state store, and Git owns source identities and worktrees.
Herdr Core owns persistent terminals and process lifecycle.
Linux is the core platform.
Windows runs the Linux build through WSL2.
macOS is a supported platform.
ACP is the way every agent is driven, Claude Code and Codex included, through the official SDK and the adapters in the agent registry.
One protocol then carries everything the stream shows: message and thought chunks, tool calls with their content and diffs, terminal output, plans, helper sessions, slash commands, modes and models, usage and cost, compaction, and permission requests.
The MCP servers in the Goblins catalog are handed to each agent when its session is created, so a connector set up once works for every agent.
ACP is the only driver: there is no second path an agent can run on, and an agent whose adapter fails qualification is shown as not ready with the reason.
The older per-agent drivers are removed from the engine once Claude Code and Codex pass the qualification run over ACP.
Nothing provider-specific is added to the engine where the protocol already has a field for it.
An agent is data, never code: its registry manifest says how to get and start it, and what it reports when a session starts says what it can do.
The engine reads each agent's models, modes, effort levels, slash commands, sign-in methods, and image and resume support from the protocol, keeps them per installed agent and account, and routes from that record.
No engine code branches on which agent is running; a test fails the build when such a branch is added, and the branches left in the older drivers go when those drivers are removed.
An agent published after this release therefore works without an engine change.
Every integration point is an open standard pinned to a version, and Goblins owns only what the standard leaves to the host.

| Concern | Open standard | Goblins owns |
|---|---|---|
| Driving any coding agent | Agent Client Protocol, official Rust SDK | Sandbox, permission record, qualification run |
| Finding, installing and updating agents | ACP agent registry manifest | Versioned install folder and rollback |
| Agent sign-in | ACP authentication methods | Keychain storage and the terminal tile a login runs in |
| Models, modes and effort | ACP session config options, with models.dev for price and context size | Routing among what the agent offers |
| Connectors and tools | Model Context Protocol with the official Rust SDK, and the MCP registry's `server.json` format | Allowlist, OAuth callback and token storage |
| Browser use | Playwright MCP by default, Chrome DevTools MCP as an option | Browser install, profile policy and the Browser tile |
| Streaming to the UI | AG-UI events | The mapping from ACP updates to AG-UI events, and replay |
| Generated UI | A2UI | The allowlisted Goblins catalog |
| Turn records | OpenTelemetry generative AI names | The local turn record and stall detection |
| Computer use | Model Context Protocol tools through the engine's bridge, mobile-mcp for emulators | The goblin screen, the record of every action and the stop |
| Terminals and processes | Herdr Core | Nothing |

A pinned version moves only together with a passing qualification run, so an upstream change cannot break a working install.
The web UI renders every agent with one stream renderer fed by AG-UI events, using the official AG-UI client and event types.
The engine emits those events itself, because AG-UI has no Rust server library, and one module holds the mapping from ACP session updates to AG-UI events.
Until the server emits tool, permission and sub-agent events over AG-UI, the turn observation journal feeds the same renderer through an adapter.
A2UI describes the components the CEO generates, within an allowlisted Goblins catalog.
In 2.0 each machine runs its own controller with its own state.
Git and the project's host are the only layer an owner's machines share: branches, pull requests and issues.
Running a task on a paired worker, and keeping two controllers in step, are for 2.1.
A paired phone is a client of the owner's controller after 2.0, under gates H01 to H04.
Everything runs on the owner's machine, and Goblins starts no cloud machine.
On Windows the engine and every agent run inside WSL2, the one virtual machine involved, which Windows provides and the app prepares on its first launch.
Reviewers, and agents run through ACP, run inside a file sandbox that is read-only or limited to the project: Bubblewrap on Linux, and Apple's built-in sandbox with the same two modes on macOS.
After 2.0, under gate B11, on Linux and in WSL2 each sandbox also has a network of its own with a controlled way out, so a goblin reaches the internet as before but not the services on the machine's own loopback, the owner's display or session bus, or another goblin's listeners.
Until then a goblin shares the machine's network.
That network is carried by one small helper, `pasta` from the `passt` package, which the setup step installs like the other tools, and a sandbox whose helper is missing has no network and is never given a shared one.
On Windows the engine uses the owner's existing Ubuntu distribution in WSL2, and the app's first launch sets one up when none exists.
Browser control in 2.0 is a connector like any other, Playwright MCP by default, driving a Chromium that Goblins installs itself, pinned and the same on every platform, with Chrome DevTools MCP offered for performance work and its usage statistics turned off.
The goblin's live browser shown in the Browser tile, with take control, is after 2.0, under the E07 remainder.
After 2.0, under gate E06, each project has its own browser profile, which keeps the owner's sign-ins between sessions, is never his own browser's profile and is never shared between projects.
A goblin acts on a site in that browser only after the owner has allowed that site for that project, sign-in pages and password fields are the owner's to fill, and no goblin is ever handed a cookie, a stored sign-in or the profile's files.
Neither needs a browser extension, and neither is treated as a security boundary.
A goblin's own screen is after 2.0, under gates E12 and E13: an application a goblin starts runs on a display of its own and never on the owner's.
Control of the owner's own applications, with his permission for each application, is the first item for 2.1.
Goblins never bills: each agent is charged by its provider under the account it is signed in with.
A per-use key such as OpenRouter is used through an agent that accepts any provider, and is never forced into an agent that runs on a subscription.
A per-use key never runs a model above the owner's price ceiling unless he chose that model himself.
The decision model is the one call the engine makes to a provider itself: one closed question at a time, with no tools, through the address the catalog records for a provider whose key the owner saved.
With no saved choice, Goblins picks a low-cost open-weight model under the ceiling, such as the GLM or Qwen families, from the price catalog and never from a model name written into the engine.
Settings shows the ceiling, the chosen model and each model's price, and qualification and test runs through a per-use key use the cheapest model that supports tools.
After 2.0, under the A04 remainder, a stage that loops until its checks pass is run by the engine, never by the agent: a frozen goal and check commands, a fresh session for each pass, the engine runs the checks and decides when to stop, and every loop has a pass, token and time limit.
Every turn leaves one record on the machine: agent, model, first and last event, tokens by kind, cost from a dated price list, tool calls and errors, why it stopped and what the checks said.
A turn with no event past its limit is marked stalled, and nothing is exported from the machine unless the owner turns export on.
The agent registry is the one list from which every agent is installed and updated, Claude Code and Codex included.
Installers and update manifests are published as GitHub Releases and linked from the SIQstack page.
The owner holds the update signing key, and it is exposed only to a protected release step.
Windows builds are signed with V1's signing setup under a V2 identity, and Mac builds are signed and notarised under SIQstack's Apple Developer account.
The owner places signing and notarisation credentials in the protected release environment himself; no agent reads or handles them.
`DESIGN.md` is the single design authority.
Local embeddings and local full-text search are the context layer of 2.0.
Redis (gates D03 and D08) and hybrid retrieval (gate D06) are after 2.0; when Redis is present it is used and it is never required.
Delivery inside Goblins goes only through its own gate, which follows V1's no-mistakes delivery policy.
Goblins does not install, call or hand a goblin the no-mistakes program or skill, so a second gate cannot act on the same work.
Do not build another terminal multiplexer, protocol, browser engine, or model engine.
No independent cloud spend, credentials or subscription entitlements are inferred from this plan.

## V2.0 gates

On December 10 the owner trimmed this list from 68 to 44 gates, saying that the core engine and the whole app are critical and to "trim the fat".
The 24 gates he moved, and the parts of four narrowed gates he dropped, are listed under After 2.0.
Code already merged for a moved gate stays in the tree, and its tests still have to pass; the gate only stops blocking the release.

### A. CEO and autonomous orchestration

- [ ] A01 Persistent CEO identity and shared instructions across harnesses.
- [ ] A02 Automatic backlog supervision and idle-capacity dispatch.
- [ ] A04 Task dependency graphs with actual code integration between stages, where a dependent stage starts from its predecessors' verified head.
  A playbook is a saved graph for one kind of work: its stages, the role of each, and the skills, connectors and routing lane each stage carries.
  The CEO picks a playbook that fits the request, fills it in and proposes it as one card; it writes a new graph only when no playbook fits.
  Ship playbooks for design work, a bug fix, a new feature and a security review.
  A playbook can carry rules that lead every stage's instruction, so each fresh session works under them.
  The design playbook leads with the project's DESIGN.md and the plain-interface rules, then runs research on the live sites of real products, the build from tokens, a critique on a different model against the rules in both themes, and a browser test.
  Paid reference connectors such as Mobbin and 21st are optional: when one is missing the stage uses the free sources and tells the owner in one line what the connector would add.
- [ ] A05 AFK toggle, authority boundaries and return reports.
- [ ] A07 Pause, resume and recover a task without losing work, and move a stalled task to another agent in the same worktree.

Acceptance: three registered projects, one builder slot, a blocked owner question and another eligible task.
Preserve task identities, card history and exact once-only owner decisions across controller restart and two clients.
The CEO starts a task, is woken exactly once when it finishes or asks a question, and can message the worker.
A follow-up to work a goblin already holds goes to that goblin's session, not a new one.
The CEO starts a new session only for a new piece of work, another project, or a session whose context is nearly full.
Related requests for one project are grouped into one plan, and what a session learned is written to the project's notes so the next session starts from it.
Each stage of a plan names what it will touch, as folders or as features where the project has a feature map, and two quests whose claims overlap do not run side by side: the second waits with a reason or joins the first plan.
When two running goblins in one project edit overlapping lines of a file, or make changes that a test merge shows in conflict, the engine wakes the CEO once with both quests named, and the CEO decides which continues; two goblins working in separate sections of one file both continue.
The engine knows this from the edits each agent reports and from its own diff of each worktree against the base, never from the agents telling each other.
A new session starts with one line for each open quest in its project, naming the files and lines that quest has changed where they fall inside what the new session will touch.
A goblin can ask the engine who else has pending changes in a file, and where, before it edits it.
When several quests finish together the CEO's report to the owner is one message that groups them by project, and the Quests tile lists quests and rules under the name of their project.
The engine keeps one record of what is running, where it runs, what it touches, down to the lines changed against the base, and when it started, and assignment is made from it.
For each new piece of work the CEO chooses one of three: add it to the session that already holds the overlapping work, queue it behind that quest, or start a new session; the quest's card says which was chosen and why.
Work added to a running session waits for that session's next safe boundary and is never typed into a turn in progress.
These choices rest only on the engine's records and on what each agent reports through the protocol, so they are the same for every agent.
Under load nothing stalls and nothing floods: sessions beyond what the machine can run wait in a visible queue with a reason, wakes that arrive together reach the CEO as one message, and the controller's work per tick does not grow with the number of waiting tasks.
Exercise it with fifty requests across three projects against stand-in agents: a bounded number of sessions run, every task finishes or waits with a reason, follow-ups land in their existing sessions, and never more than one wake is pending.
Verify AFK cannot grant owner-only authority, and wake reports do not imply a user instruction.
Away is V1's AFK mode carried forward, taken from V1's own contract and tests and not redesigned.
Only the owner switches it, from the app or his own terminal; the CEO can switch it only when it quotes the owner's own words asking for it, and never on its own judgment.
The engine holds the CEO to that: it turns Away on only by quoting the whole of the owner's newest message in their conversation, and only when that message names the mode with the word away or afk; it turns Away off by quoting his newest message; and each message switches once.
While Away the CEO answers every question a goblin or it would have asked and decides everything that has choices, including landing verified work, and records each decision with what it decided, the evidence and the options it weighed.
What stays the owner's is only what a tool refuses or needs his own sign-in: credentials, sign-ins, spend his account refuses and updating Goblins itself; anything that deletes data runs only after a backup that can be restored.
Nothing is asked of the owner and nothing is announced to him while Away; items already waiting are held, not expired.
Turning Away off saves the return report before the switch flips: what finished, what was decided for him and for the goblins, what was spent, what still needs him and what is still under way, each decision listed with a way to change it that reaches the CEO or goblin once.
A change arrives at the CEO as a request through the owner's API, which it confirms with the owner in their conversation before acting, and the report also lists everything done through the owner's API while Away was on.
A switch state that cannot be read is an error, never off: nothing is decided or landed until the owner resets it.
Preserve V1 directives, delivery posture and nondestructive cleanup.
Each goblin gets a stable generated name, shown with its quest, its repository and its harness.
The CEO and the Usage tile read stalls, slow turns, tool error rates and cost from the turn record, never from the screen.

### B. Universal harness

- [ ] B01 Production ACP driver using the official Rust SDK.
- [ ] B02 Claude Code, Codex and Pi qualified live.
- [ ] B03 Existing provider sessions continue over ACP, with no second driver.
- [ ] B04 Isolated subscription accounts and guided login.
- [ ] B05 Real quota monitoring and account allowance floors.
- [ ] B08 Model and reasoning-effort selection.
- [ ] B09 Persistent permission requests, approval and cancellation.
- [ ] B10 Plan, standard and explicitly authorized full-access modes.

Acceptance: for each harness in B02, negotiate capabilities for the pinned adapter and version.
For 2.0 the live qualification covers Claude Code, Codex and Pi.
OpenCode and Gemini CLI stay in the starter set and install from the registry, and each is shown as not yet qualified until it passes the same qualification run on that machine, which is the only way any agent is given work.
Qualifying them is after 2.0, under the B02 remainder, and the result is recorded here when it passes.
No README, website page or release note says an agent works that has no recorded passing run.
Exercise streaming, tool calls, a second turn on the same session, cancellation, a permission request answered while the UI is closed, and an invalid or ambiguous effect.
Preserve each provider's own session identity through ACP session load.
Do not silently fall back after dispatch.
Show that a task stalled on one harness resumes on another in the same worktree.
No undocumented provider quota scraping or token copying.
Settings shows each agent's installed version, whether its work is charged to a plan or per use, and one action: install, update or sign in.
Installing or updating an agent from the registry is one press, and a newly installed agent is probed before its first quest.
The CEO warns before a quest would spend per-use credit, and says so when a plan has hit its limit and when it resets.
The ACP client handles every session update the pinned protocol version defines; none is dropped silently, and a kind the renderer cannot draw is shown as a plain line.
Add an agent from the registry that is not in the starter set and give it a quest with no engine change.
The qualification run is the same for every agent: start, a streamed reply, a tool call with a permission answered once, cancel, a second turn on a loaded session where the agent supports one, and a call to a Goblins connector.
An agent's version is given work only after it passes, and an update that fails returns to the version that passed.
Settings lists, per agent and account, the models, modes and effort levels the agent itself reported; routing never names a model the agent did not offer, and price and context size come from the cached public catalog with its date shown.
Sign-in uses the methods the agent advertises: the engine calls the agent's own sign-in or opens its login command in a terminal tile, and an account is marked signed out when a session is refused for want of sign-in.
The engine never opens a browser: a sign-in link is handed to the screen the owner is looking at, and that device's default browser opens it.
On Windows the Windows app opens the link and the local callback is forwarded into WSL; on macOS and a Linux desktop the same machine opens the link and receives the callback.
On a server with no screen the owner signs in with a key saved in Settings or with the agent's link and code opened on his own device, and an agent that supports only a local callback is shown as needing a forwarded connection.
A connector is added from the MCP registry format through an allowlist; a remote connector signs in on its own OAuth page, and its token is kept in the system keychain.
The owner's rules and skills are kept once and shared by every agent: a project's `AGENTS.md` and skills folder travel with its repository, and his own global rules and skills live in one Goblins folder that is linked into the place each agent reads, with that place recorded as data per agent.
A goblin's role and the owner's global rules reach an agent through the protocol's system prompt where the agent accepts one, and nothing agent-specific is written for it.
Sessions start lean: a goblin's agent loads only the rules, skills and connectors Goblins hands it, never the owner's personal hooks and connectors, and a skill or a CEO procedure costs one line until it is used.
Every agent compacts its own context; Goblins tells each agent it understands compaction, shows how full a session is and when it compacted in the same way for every agent, and offers "Compact now" only through a command the agent itself advertises.
When work moves to another agent it carries a short handoff and the project's notes, so nothing depends on one agent's private memory.
On a new machine a project's rules and skills arrive with its repository, and the owner's global ones with his Goblins folder.
More than one account of the same provider can be signed in on one machine, each with its own isolated sign-in, and routing moves to the next account when one reaches its limit.
Settings groups accounts under their provider and shows for each the email or key name it reports, its plan or per-use billing, what it has used against its limit and when that resets.
A Usage tile shows this month's spend and use in one place: each plan against its limit, each per-use key in money with its cap, and GitHub Actions minutes and cost by repository, as V1 did.
Each goblin shows how full its context is, what fills it (messages, tools, system, skills, memory) and when it will compact.
Figures come only from what a provider or host reports through a documented interface; where none exists the tile says so and shows no estimate.
The owner sees two modes, Ask first and Away, switched with Shift Tab and shown by the outline of the composer.
The CEO's harness and model are chosen at setup and changed in Settings; goblins are routed; the composer asks for neither a model nor a project.
Routing is on after the V1 import without hand-editing a file: every task is classed, and its card shows the lane, the model, the effort, the fallback and the reason.
A stage's card shows what the stage needs against the model it was routed to.

### C. Chat and generative UI

- [ ] C01 AG-UI streaming protocol and durable event reconciliation.
- [x] C02 A2UI component catalog using Goblins styling.
- [ ] C04 Tool-call lines, loading states and streaming animations.
- [ ] C05 Folder and file uploads, drag-and-drop and image attachments.
- [ ] C07 Durable cross-client message queues, edit/cancel, prioritized Send next, and live Send now/steer where the provider explicitly supports it.
  Queue acknowledgement is not provider acceptance.
  Preserve message IDs, revisions and ordering over reconnects; admit exactly one turn at a confirmed safe boundary.
  An uncertain invocation blocks dispatch.
  A failed or cancelled invocation requires a fresh owner resume decision.
  Never simulate live steer by injecting arbitrary text into a terminal.
  Send now is offered only for an agent that advertises input during a turn over ACP; for any other agent the message queues and the composer says so.
- [ ] C08 Bash, shell and PowerShell execution with explicit authorization.

Acceptance: run real ACP turns, and verify ordered events with stable identities and reconnect deduplication.
Verify atomically recorded decisions and delivery to the originating scoped agent.
Bind user choices to explicit drafts or exact permission decisions.
Upload with project isolation, quotas, content identity, traversal and link protections, and supported harness-specific image transport.
Preserve composer state on refresh and across two clients; conflicts must not lose text or auto-send.
Execute shell only from explicit controls under scoped resources and permissions.
AG-UI carries text, tool calls, sub-agent activity, state and permission interrupts with stable identities, and a reconnect replays nothing twice.
Validate A2UI schemas and keep partial or invalid output inert.
V1 composer parity: a slash-command and skill list, `@` file mentions with search, `!` shell mode, attachments by paste, drop and picker with a long paste kept as a file, drafts that survive a reload, Up and Down history recall, Escape to stop, and an interrupt key.
V1 chat parity: tool calls as rows with the tool's logo and edit diffs, thinking folded to one line, a plan card, a picture viewer, copy and a timestamp on each message, and text zoom.

- Evidence C02 | PASS | b22bc6685bfd73fbb644a651f10d9eee85f26218 | Ubuntu 24.04 x86_64 | Node 24, Playwright 1.63.0, Chromium 153.0.8010.12 and official A2UI 0.17.0 | Build the web app and run `tests/artifacts.browser.mjs` against the fixture controller: two components render through the Goblins catalog in the stream's text and again in a Command Center card, in both themes at desktop and phone width, and a partial or remote component, an HTML body, an SVG and an invalid widget are each refused as a plain line with nothing fetched from another site and nothing run | Fixture controller and Chromium only, with no live agent producing the components | <https://github.com/fpresta0607/code-goblins-rust-v2/actions/runs/48358389298/job/148497818033>

### D. Memory and shared context

- [x] D02 Retrieval with exact source provenance: every hit carries its project, path, commit and line range, and a query returns the same hits from Redis and from SQLite.
- [ ] D04 Local embedding provider with configurable model.
- [x] D05 Project, revision and embedding-model isolation.
- [ ] D07 Context budgets, stow and compaction recovery.

Return only current authorized durable records.
Project notes can be kept in an opt-in folder of the repository, so they travel between machines with Git.
A note an agent wrote is marked as such, the number of notes per project is capped, and the owner is told when the prompt budget dropped any.
Verify semantic recall and latency against a labeled corpus committed with the tests, with no external calls by default: the recall at ten and the slowest tenth of response times are recorded with the corpus at its first measured run, and a later run fails when recall falls below that record or latency rises above it.
Test cache miss, stale revision, changed embedding dimension, eviction, Redis down, poisoning and cross-project isolation.
Test temporal state rollback, baseline and replay, same-project and portfolio observation boundaries, archive invalidation, and source-revision validation.
No approval and no writer lease is ever decided from the cache.
Test single-machine operation without Redis.

- Evidence D02 | PASS | 65ed1f952d52da8574337b3f5f9c7e6b5920c282 | GitHub-hosted ubuntu-24.04 (image 20261129.29.1), job linux-candidate | Rust 1.95.0, Redis 8.12.0 pinned by image digest and SQLite FTS5, V2 release validation with qualification local-embeddings on main | Live test `live_redis_and_sqlite_return_identical_ranked_hits_with_provenance` on the committed 21-document corpus: the same query ranked through a Redis 8 vector index and through SQLite returns the same 20 hits in the same order, and every hit carries its project, path, commit and line range; passed with none ignored | Deterministic term-count vectors stand in for an embedding model in the Redis ranking, on one synthetic corpus | <https://github.com/fpresta0607/code-goblins-rust-v2/actions/runs/48956209823/job/150574708884>
- Evidence D04 | PASS | 84b11c1540c7bc9a932a72dd85af6be0b2288504 | Ubuntu 24.04 x86_64 | Ollama 0.32.1 with cloud disabled, all-minilm:22m pinned to SHA-256 1b226e2802dbb772b5fc32a58f103ca1804ef7501331012de126ab22f67475ef, Redis 8.12.0 | Build a Git-snapshot semantic index through the configured loopback model and verify its reported model identity, digest and vector dimension | One pinned local embedding model and a synthetic repository | <https://github.com/fpresta0607/code-goblins-rust-v2/actions/runs/47939695351/job/147049797149>
- Evidence D05 | PASS | 65ed1f952d52da8574337b3f5f9c7e6b5920c282 | GitHub-hosted ubuntu-24.04 (image 20261129.29.1), job linux-candidate | Rust 1.95.0, Ollama 0.32.1 with cloud disabled, all-minilm:22m pinned to SHA-256 1b226e2802dbb772b5fc32a58f103ca1804ef7501331012de126ab22f67475ef, Redis 8.12.0 HNSW pinned by image digest, V2 release validation with qualification local-embeddings on main | Live tests `live_two_projects_never_share_semantic_hits` (project), `live_a_moved_revision_never_reads_the_old_semantic_index` (revision: after a commit the old index answers IndexStale until it is refreshed, then every hit belongs to the new commit), `live_changed_model_or_dimension_never_reads_the_old_index` (embedding model and dimension) and `live_expired_vectors_fall_back_with_the_reason`; all passed with none ignored | One pinned local embedding model and synthetic repositories | <https://github.com/fpresta0607/code-goblins-rust-v2/actions/runs/48956209823/job/150574708884>

### E. Desktop UI and development tools

- [ ] E01 Tauri native shell and system tray.
- [ ] E02 Tiles that split, resize, maximize and swap by dragging.
  One Crew tile shows every goblin as a square, so twenty at once can be watched together, and a square opens that goblin's tile.
- [ ] E03 A recorded review of every tile and card kind against the reference screens `DESIGN.md` names, each finding fixed or waived by the owner.
- [ ] E05 Git diffs with inline review, meaning reading a diff and commenting on it.
- [ ] E07 Browser tile as a live preview of a local site.
  A local site of the project updates in the tile as a goblin's edits land, so the owner can ask for a change in the chat and watch it arrive beside it.
  With no page open the tile shows a card for each running local site, with its name, its project, the goblins working on it and a picture of its first screen.
- [ ] E09 Image display and generated artifacts.
  Pictures, charts, tables and files a goblin produces open in their own tile, in both themes; drawing them in the stream is C03.
  Image editing stays after 2.0.
- [ ] E10 Original Goblin art, light and dark themes, and reduced-motion support.
- [ ] E11 Onboarding, alerts, settings and What's New.
  Provide one settings surface with all supported configuration routes, system diagnostics and contextual help.
  First launch is led by the CEO in three cards: agents, projects, and who runs the CEO.
  Each supported agent is shown as found, signed in or not installed, and signing in or installing is one press that opens a step card.
  A new owner reaches a working CEO without opening a terminal or editing a file.
  Accounts and provider keys are listed in Settings with their logos and what each is used for; a key is entered once, stored in the operating system's keychain, never shown again and never passed to an agent as text.
  The CEO asks for a key with a step card only when a quest needs one, for example image generation on a plan that cannot make images.
  A provider key saved in Settings signs in every agent that reads that provider's standard variable, with no separate login inside that agent: an OpenRouter key alone is enough for Pi.
  The variable name for each provider comes from the public model catalog and never from code that names an agent, the key's row shows which agents it signs in, and each of them is probed with the key before it is shown as ready.
  A locked or missing system keyring never fails a quest silently: the engine checks before it starts an agent and raises one card to unlock or sign in.
  On Windows the engine keeps keys in its own owner-only encrypted file inside WSL and never uses the Linux keyring, so nothing is asked at each start; wherever this document says keychain, on Windows it means that file.
  Where no keyring is available, keys are kept in the same owner-only encrypted file.
  Environment variables are edited in Settings for all projects or for one project, where a project's own value wins; a plain value is shown and editable, and a secret is shown only as a mask with the time it last changed.
  A name that looks sensitive can only be saved as a secret, and no endpoint, log, chat or journal ever returns a secret value.
  A variable reaches an agent only through the environment of its session when the session starts, limited to the agents the owner named for it, and never through a prompt or a file in the repository.
  A project's local environment file is kept outside the repository and linked into each of its worktrees, so it is entered once and is never committed.
  When a quest needs a variable that is missing, the CEO raises one step card and the owner types the value into a masked field the CEO cannot read.
  Sign-in state is checked, not declared: a login is shown as ready only after the engine has seen it work, and when a provider reports an expired or missing login the engine marks it not ready and raises a sign-in step card.
  Later launches reopen the durable assigned CEO without duplicating turns.
  Distinguish supported in-app controls from host-managed settings, and require clean-install and restart qualification.

Acceptance: reopen the desktop after closing every window while work continues.
Distinguish UI restart, controller restart and engine stop.
Restore drafts.
Test keyboard, touch, focus, overflow, loading, error and stale states, contrast and reduced motion.
The UI passes the design checks defined in `DESIGN.md`, in both themes.
Use genuine captured application screens, not generated mockups.
The Crew tile shows every goblin from one poll and passes the design checks by keyboard, at phone width and with reduced motion.
Controls for unavailable backends must be disabled or explain the boundary.
V1 Command Center parity: one card at a time with a count on its button and on the window title, a pager, number keys, and advance after each answer.
It carries V1's card types: question, review, run request, credential, browser sign-in, update, shipped and CEO stopped.
A review opens as a card inside the Command Center, a written answer accepts dictation and attachments, and an answer can be changed from history.
New items raise a desktop notification.
V1 changes parity: files listed with status letters and added and removed counts; unified, split and whole-file views; line and range comments sent to the CEO; commit history; open in the editor or the file manager; pull request, check and deploy links.
Alerts use the dialogue frame, and What's New shows a release's changes one card at a time.

### F. Worktree safety

- [x] F05 Preservation of dirty and unmerged work.

Acceptance: recover dirty work without overwriting user changes, and refuse cleanup of unlanded work.
Settings shows what Goblins holds on disk by kind: worktrees, build caches, package stores, agents, logs and archived history.
Regenerable data is kept under a limit the owner can change and is cleared oldest first when the limit is reached, before the disk is full; work that has not landed is never cleared this way.

On December 10 a hole was found in F05: with `status.showUntrackedFiles=no` set, removing a worktree deleted work that was never committed, and the result below did not cover that setting.
Asked "Should I reopen the "protects unsaved work" gate (F05) until the fix reaches `main`?", the owner answered "yes".
It closes again with a result recorded on `main` that covers untracked work hidden by that setting.

- Evidence F05 | PASS | a2baa64aeb051095e373de7d1a7461829f7716e7 | Ubuntu 24.04.4 WSL2 and separate IONOS Linux x86_64 worker | Rust 1.95.0, Herdr Core 0.1.23 and real Git with the owner CLI | Reject cleanup of dirty bytes and a clean detached unmerged commit, verify the source remains unchanged, then remove the integrated worktree and retry safely | Disposable repositories on both machines, with remote transfer and disconnect recovery separate | <https://github.com/fpresta0607/code-goblins-rust-v2/pull/40>
- Evidence F05 | PASS | 5a8ec4fc900474442f6b9d5ba12b77ecd34a4ddb | GitHub-hosted ubuntu-24.04 (image 20261129.29.1), job linux | Rust 1.95.0 and real Git 2.56.1, V2 source qualification on main | Cargo integration tests cleanup_keeps_untracked_work_in_a_repository_that_hides_it_from_status, managed_worktrees_support_detached_heads_and_never_force_remove_dirty_work, cleanup_preserves_clean_detached_commits_until_the_source_contains_them, cancelling_a_queued_gate_prevents_later_dispatch_and_dirty_cleanup_never_forces_removal and test_resume_is_refused_unless_the_worktree_holds_exactly_its_commit, all passed with none ignored | Fixture repositories in temporary directories; status.showUntrackedFiles=no set in the repository config only, with the global setting covered by the command-line override on every Git call | <https://github.com/fpresta0607/code-goblins-rust-v2/actions/runs/48603921642>
- Evidence F05 | PASS | 5a8ec4fc900474442f6b9d5ba12b77ecd34a4ddb | GitHub-hosted ubuntu-24.04 (image 20261129.29.1), job linux-candidate | Rust 1.95.0 and real Git 2.56.1, V2 release validation on main | The same five cargo integration tests, all passed with none ignored | Fixture repositories in temporary directories, with the same limitations as the source qualification line | <https://github.com/fpresta0607/code-goblins-rust-v2/actions/runs/48603922093>

### G. Verification and delivery

- [ ] G01 V1 no-mistakes delivery policy.
- [x] G02 Local heavy-test admission queue.
- [ ] G04 Independent review and bounded repair.
- [x] G05 Evidence-based test and gate receipts.
- [ ] G06 Merge trains and explicit delivery authority.
- [ ] G09 Safe cleanup and disk limits: the limit on regenerable data and the storage view described under F, with unlanded work left to F05.

Acceptance: exercise V1 delivery modes with sensitive changes forcing stronger review, gate queues across projects, blocked verification, repairs, merge hold, merge train and exact-head merge authorization.
Prove a queued gate is progress, not a stalled task.
Preserve independent test execution, environment digests, and evidence that checks apply to the delivered content.
The reviewer runs on a different harness or model than the author, and the author never certifies its own work.
Checking is sized to the change in four tiers, and the tier is chosen once, when the task is created, and frozen in its receipt.
Risk paths (sign-in, payments, migrations, secrets, deletions, publication, production) are matched by path and size, never decided by the worker, and they override a lower class.
The classifier, JEV or the built-in rules, can raise a tier and can never lower one; every override is recorded.

| Tier | Trigger | Stages | Repairs | Owner |
|---|---|---|---|---|
| Mechanical | Docs, config or an exact transformation, 50 lines or fewer, no risk path | Project checks | 1 | Reads the recap |
| Standard | An ordinary feature or fix, no risk path | Three to five acceptance checks written first, project checks, review on a different model | 2 | Reads the recap |
| Deep | A large diff, a public interface, work across modules, or a user-facing flow | A full acceptance contract written first, review on a different model, a tester that uses the running product without reading the code and attaches pictures or terminal output, merge train | 3 | Reads the evidence if they wish |
| Critical | Any risk path | Everything in Deep, plus a security review and an adversarial test on the strongest model | 3, then stop | Approves in the Command Center before merge |

Reviewers and testers report and never repair; the author repairs inside the budget and a spent budget stops the task at the Command Center.
A skipped or neutral check counts as not run, and every pass names the evidence it rests on.
A check is data: the engine runs it and keeps its receipt, so a check is the same for every agent, and no agent's word stands in for one.
The engine has built-in rule kinds that need no tool: text that may not appear, a count that may only go down, and a list of files that may not change without a decision.
A project's rules are kept in its repository, so they travel with Git to every machine and every agent, and a playbook's rules can be checks and not only instructions.
Any quest may lower a rule's count; only the owner raises a count, removes a rule or adds an exception, and every such change is recorded.
The Quests tile shows each quest as its stage map with one block per check, lists a stage's checks with who ran each and on which commit, opens a check to its evidence, and lists the project's rules with their count now and before.
The CEO reads check results and rule counts from the same records the owner sees, never from the screen.
Nothing for verification is installed with Goblins: a verifier a project needs belongs to that project.
A playbook carries the graph, the roles, the skills, the connectors and the contract template for each tier; policy carries the tier rules, risk paths, size limits, repair budgets and the model for each role.
Classification applies to every task a goblin runs, including helper goblins and repairs, not only to what the CEO dispatches.
Two tasks ride one merge train, one is made to fail, the train splits, the passing task lands and the failing task returns to its worker.
A high-risk task stops at the Command Center; an ordinary verified task lands without owner action and appears in the CEO's recap.
Refuse destructive cleanup of unlanded work.
Two machines on one repository stay safe through Git alone: before a task branches, the controller fetches and refuses a base that is behind its remote unless the owner chose it.
A task branch carries the installation's short name, a rejected push says the branch exists on the remote and which installation made it, and the guard against pushing to the default branch uses the repository's real default branch.
A worktree whose change landed by squash is recognised as landed and cleaned up.
Every task, branch and receipt records the installation that made it.

- Evidence G02 | PASS | 620102de8e682ee442b528a274fbbb8d159409f0 | Ubuntu 24.04 x86_64 | Rust 1.95.0, pinned Herdr Core 0.1.23, two isolated Git projects and one controller concurrency slot | Start a real verification command, wait for the scheduler to report zero slots for a second project and verify that the queued command starts only after capacity is released | Local equipment with slot-based admission and bounded test commands | <https://github.com/fpresta0607/code-goblins-rust-v2/actions/runs/47941593353/job/147056374620>
- Evidence G05 | PASS | f85c511412866b1068c11bf0b91ef8c0555f5a5a | Ubuntu 24.04 x86_64 | Rust 1.95.0, pinned Herdr Core 0.1.23 executable and an isolated Git repository | Execute real verification commands and confirm the passing receipt binds the command, Git HEAD, worktree fingerprint and supplied environment digest, then verify that an edit during a successful command prevents a passing receipt | Local controller and Git operations with synthetic inputs | <https://github.com/fpresta0607/code-goblins-rust-v2/actions/runs/47940578515/job/147052724605>

### H. Mobile, installation and release

- [ ] H05 Linux and Windows/WSL2 installers in the stable release, with the macOS installer built and signed as a pre-release.
- [ ] H06 Dependency and harness setup wizard.
- [ ] H07 Signed update packages and verified rollback.
- [ ] H08 State backup, recovery and safe uninstall.
- [ ] H11 Updated README with actual final application screenshots.
- [ ] H12 Publish the verified v2.0 release from main as the main installer on the SIQstack website.

Acceptance: install on a clean machine for each platform the release is published for, then connect a real account and project.
Crash and recover.
Uninstall while preserving explicitly retained data and unlanded work.
A snapshot holds the whole state tree and restores on the same machine in a tested step; moving to another machine is a clone that gives the copy a new installation identity, new cache namespaces and new tokens.
Every table has a version and ordered migrations, and an older build refuses a newer state.
Finished tasks, sessions, journals and turn folders are archived on a schedule, so the controller's work per tick does not grow with history.
The database file is owner-only wherever the controller is started.
No unsupported native Windows or platform claim.
Require platform-specific signing and release checks for every distributed artifact.
Every installer carries the company's name and never a person's: a stable release never carries a Mac installer whose signing identity does not name the same organisation as the Windows publisher, and once a stable release has carried the Mac installer a later one is refused rather than published without it.
The 2.0 release is published for Windows through WSL2 and for Linux.
The macOS installer is built, signed and notarised in every pre-release, and joins the stable release once Apple has moved the membership to the company and a certificate in the company's name is in place.
Until then a stable release carries no Mac installer and no Mac update, and the README and the website say that the Mac version follows.
The clean-machine install on macOS is recorded with the release that first carries the Mac installer.
Publication needs the owner's explicit approval at that time.
The app checks for a signed update, and Settings offers it as one press: it waits for running quests or carries them across, keeps the previous version, and rolls back if the new one does not start.
The installer and updater also check Herdr Core and Chrome, and offer the same one press when either is out of date.
One checker watches everything Goblins installed: the app, each agent, each connector, Herdr Core and the browser.
When it detects a newer version the owner gets one notice that names what changed, and Settings lists every pending update with one press to apply each or all.
An update never interrupts a running turn: it installs beside the current version, passes its check, switches at a quiet moment, and the previous version stays until the new one has worked.
A failed update rolls back by itself and says why.
Agent and connector updates can be set to apply by themselves when idle; an update to the app always asks.
An agent can have three things to update: the adapter the registry lists, the program that adapter drives when it is installed separately, and that program's own packages and model lists.
The checker shows each with its installed and offered version, and never reports an agent as current because only its adapter is.
Goblins installs a starter agent's program into its own versioned folder beside the adapter, so either can be updated, probed and rolled back alone; a program the owner installed himself is shown with its version and updated through that program's own update command, recorded as data per agent.
After any of the three changes the same probe runs, and a session that the agent refuses for want of sign-in is reported as needing sign-in, not as a failed update.
When the newer version asks for a fresh sign-in while the running version works, the running version keeps working, the owner gets a sign-in step card for the newer one, and the switch happens only once that sign-in has succeeded.
Shared skills keep working across an agent update without being copied or reinstalled.

## After 2.0

These items are not release requirements.
Each one moves into the list above only by an owner scope change.

CEO and autonomous orchestration:
- A03 Parent-child agent delegation with resource limits.
  Exercise child cap, independent routing, cancellation, priority and resource starvation.
- A04 (remainder) Owner editing and saving of a playbook, the stop for a direction the owner approves as pictures, and loop stages.
  The owner can edit a proposed graph and save it as a playbook.
  The design playbook stops after its research for a direction the owner approves as pictures, before the build.
  A stage marked to loop repeats in a fresh session until the engine's own run of the checks passes, and stops at its pass, token or time limit, after three failed passes in a row, or on a pass that changed nothing; its card says "checks passed", never "verified".
- A06 Scheduled asks, missed-run recovery and recurring work.
- A08 Root-issue detection, escalation and progress monitoring.
  A root issue is a failure that recurs in two quests of one project: it is filed once as an issue on the project's host under a stable fingerprint, so a second machine finds the existing issue and adds to it instead of filing another.

Harness and routing:
- B02 (remainder) OpenCode and Gemini CLI installable and qualified.
  Each is shown as not yet qualified until it passes the same qualification run on that machine, when its account allows a run.
- B06 V1's eleven task classes in routing: scout, mechanical, implementation, architecture, review, verification, debug, migration, deployment, security and rescue.
- B07 JEV classification, triage, evaluation and bounded spending.
  The V1 importer carries the JEV decide block; JEV stays optional, is bounded by a daily call cap, and a task routes by the built-in rules when JEV is off or over its cap.
  The decision model is switched on and off in Settings with one press, and by the CEO only on the owner's quoted word; Settings shows its provider and model with their price, its daily cap and today's calls, the projects whose briefs may be sent, and the last decisions with their reasons.
  Only the owner changes the model, the cap, the ceiling and which projects' briefs may be sent, and no project's brief is sent until he grants it.
- B11 A network of its own for each sandbox: no goblin reaches the machine's loopback, the owner's display or another goblin's listeners.
  Every sandbox has a network namespace of its own, and the start check proves it on a real sandbox: the engine holds one socket on the machine's loopback and one abstract socket, and refuses to start agents unless neither can be reached from inside.
  A goblin reaches the internet, package registries and git as before and resolves names; it reaches no loopback port of the machine but one the owner listed, no abstract socket of the machine and no other goblin's listener, and two goblins listen on the same port without a clash.
  The engine's tools are reached over a socket file and work in a sandbox that has no network at all.
  The engine reaches a goblin's own server only through that goblin's sandbox, and a port is opened on the machine only for the redirect of a sign-in, for the life of that sign-in, or on the owner's press.
  A missing helper is named once with the one step that installs it, nothing falls back to a shared network, and an ordinary Linux desktop on X11 or Wayland starts agents.
- Rules inside each sandbox's network that drop the local network and the cloud metadata addresses, which a goblin still reaches in 2.0.

Generative UI:
- C03 Interactive charts, architecture diagrams and drawings.
  Charts, graphs of stages, architecture diagrams and drawings render in the stream and in Command Center cards, follow the theme, and take notes on any part.
  Pieces of goblin work reach the CEO's chat as shows, between its messages and as they happen: a picture, a before and after, a diagram, a chart, a change, a route, an explanation of how something works or why it was done that way, or a progress update, each with the CEO's line, the goblin's name and a way to open the goblin or the file.
  The owner asked for this on December 8: the CEO's chat is a live conversation that brings him only what matters to someone overseeing the work (visuals, major architectural decisions, teaching explanations and what the CEO chooses to present), the same for every agent because it rides on ACP and the engine's own tools; routine progress stays on the Crew tile.
  With twenty stand-in goblins, two clients show the same shows in the same order, a reload repeats none, no show starts a CEO turn or reads as an owner message, at most eight reach the chat in ten minutes, and none appears while Away.
  In a show, HTML, SVG, a remote address, an oversize picture and an invalid widget are refused or drawn inert.
- C06 File mentions, slash commands and skill commands.
- C09 Persistent drafts and conversation search.
- C10 Local speech-to-text and speech history.

Memory and shared context:
- D01 Import V1 rulings, memory files and startup catalog.
  Acceptance: migrate a copied V1 home losslessly.
  Preserve original ruling bytes, project boundaries, retention and expiry, and pinned authority.
- D03 Redis 8 HNSW vector index and shared cache.
  Require live Redis 8 and multi-client latency and throughput qualification separately from inert cache fixtures.
- D06 Hybrid keyword and semantic retrieval.
- D08 Cache expiration, eviction and SQLite fallback.
- D09 Memory health, hit rates and latency diagnostics.

Development tools:
- E04 Code editor, syntax highlighting and LSP diagnostics.
- E05 (remainder) Editing inside a diff.
  Edits must be revision-bound, invalidate verification and respect project permissions.
- E06 A browser profile per project that keeps the owner's sign-ins and is shared by him and the goblins he allows.
  Human and agent use the same authorized browser profile: a sign-in made by the owner is still there after the browser and the engine restart, a second project's browser does not have it, a goblin's call to a site the owner has not allowed raises one card and is refused until he answers, and the tools that would write cookies or stored sign-ins to a file are never offered to a goblin.
- E07 (remainder) The slim browser with tabs and an address line, and the goblin's live browser with take control.
  The tile has back, forward, reload and the address in one line at its top.
- E08 Native Command Center component annotations and agent feedback.
  A plan review card takes notes on a phrase, a part of a diagram and a point on a picture, typed or dictated, and returns them to the goblin that asked.
- E09 Image editing.
- E12 A goblin screen: an application a goblin starts runs on a display of its own, shown live in a tile with take control, and never on the owner's screen.
  A goblin starts its own build there, takes a picture, clicks and types, and the tile shows each action as it lands.
  No goblin reaches another quest's screen or the owner's display, and a sandboxed goblin cannot start a Windows program.
- E13 Computer use tools: a picture reaches the agent as an image, every action leaves a record with its picture under retention, and no uncertain action is repeated.
  The qualification run records whether an agent takes a tool picture as an image, and an agent that does not gets no computer tools.
  A sixth action in one second is refused, and pictures are deleted when their retention ends.

Worktree safety:
- F06 Shared package caches with isolated dependency environments.
  Nothing is stored twice that can be stored once: every worktree of a project shares one build cache and one package store per tool, an agent is installed once per version for every project, and the browser a connector drives is installed once.
  A new worktree links its dependencies from the shared store where the tool supports it, and its own dependency folder stays private to it.

Distributed execution, named for 2.1:
- F01 Trusted machine pairing and host identity verification.
  On December 12 the owner chose the way a second build machine was added that day as the design for pairing.
  The app shows a card with one command that the owner runs once, with administrator rights, on the other machine.
  That command creates an unprivileged user for Goblins, authorizes one key made for that machine alone, and installs only what the machine lacks for the work it will take; it changes no other setting and opens no port.
  The engine then reaches the machine over SSH as that user, records its host key at pairing and refuses a different one afterwards, and reads its cores, memory, disk and installed tools before it shows the machine as a worker.
  No credential is ever stored on a paired machine; what a task needs is granted for that task under F07.
  The same day the owner asked that the machines screen take its layout from T3 Code's Environments map and its look from the Goblins style in `DESIGN.md`.
  This device sits in the middle, each paired machine is joined to it by a line that names how it connects, and each shows whether it is in use, on standby or offline.
  A list view sits beside the map, with a way to add a machine and the load balancing setting below.
- F02 Remote host capacity and resource monitoring.
- F03 Authenticated worker dispatch with fenced leases.
  Work goes to a paired machine as an exact revision of the project, which the machine builds and tests in its own checkout under the same sandbox rules as the controller, one build at a time within the memory it reported at pairing.
  The results come back to the controller, which alone records them, and the paired machine never pushes to the project's host.
- F04 Git worktree transfer and exact revision synchronization.
- F07 Credential grants scoped to project and machine.
- F08 Cloud handoff and return through GitHub.
- F09 Subscription-backed cloud execution where supported.
- F10 Disconnect recovery without duplicate writers or operations.

Delivery:
- G03 Affected-project check selection and local CI runner.
- G07 Shared local project services with resource accounting.
- G08 Crawler and website reconstruction workflow.
- G10 Verifier tools such as a model checker, installed for a project on demand through the registry.
- G11 Structural lint rules through an embedded rule engine.
- G12 A project's feature map and a driver for it, built by a playbook.
- G13 State charts of a project's own product, with a failing path shown.
- G14 Rules proposed by the CEO from review findings.

Computer use, the first item for 2.1:
- Control of the owner's own applications on Windows, one card per application and project, with look, click and full tiers, a mark while a goblin acts and a stop at his first pointer move or key.

Mobile and V1 migration:
- H01 Full mobile chat, terminal and browser interaction.
  Pair a real phone over trusted HTTPS, raise a notification on it, refuse a revoked device, and reconnect without a decision recorded twice.
- H02 Mobile code review and Command Center decisions.
- H03 Private Tailscale access and device revocation.
- H04 Push notifications and reconnect behavior.
- H09 Complete V1 migration rehearsal.

Installation:
- The macOS installer in the stable release, signed under the company's name, with its clean-machine install.
- On Windows, the key of the encrypted key file held under the owner's Windows sign-in, so the file is protected while the machine is off.

Live tests:
- H10 Live multi-machine, multi-provider and performance tests.

### Results already recorded for deferred items

These results are on commits in the release line and are kept for when the items are taken up.

- Evidence D06 | PASS | 84b11c1540c7bc9a932a72dd85af6be0b2288504 | Ubuntu 24.04 x86_64 | Ollama 0.32.1, pinned all-minilm:22m, Redis 8.12.0 HNSW and SQLite FTS5 | Run keyword and hybrid searches against the same committed corpus and verify that a full keyword page retains its leading exact match and adds a relevant semantic-only document | Focused retrieval corpus and one pinned model, with broader recall and sustained-load qualification separate | <https://github.com/fpresta0607/code-goblins-rust-v2/actions/runs/47939695351/job/147049797149>
- Earlier result F01 and F02 | `6b3fee922467f0f66ceaa537e5ba9c7d6285175e` | Worker pairing and capacity admission, in the release line since the production candidate merge | <https://github.com/fpresta0607/code-goblins-rust-v2/pull/39>

### Earlier results on commits outside the release line

These results were recorded on commits that are not ancestors of the integration branch, so they close no gate.
Each must be repeated on a commit in the release line.

- Earlier result D03 and D08 | `288e1646db8dcb399c740fa36a7682b84d074836` | Redis 8.12.0 HNSW ranking, expiry, eviction and SQLite fallback | <https://github.com/fpresta0607/code-goblins-rust-v2/actions/runs/47935929792/job/147036593070>
- Earlier result E02 | `6e9de5a0b1f308717ab102c3f08319db9e768434` | FlexLayout drag, resize and maximize in a browser fixture; the tile system is being replaced | <https://github.com/fpresta0607/code-goblins-rust-v2/actions/runs/47938651915/job/147046118866>

## V1 owned skills to preserve

18 repository-owned skills: ceo-afk, ceo-authentication, ceo-decisions, ceo-delivery, ceo-dispatch, ceo-home, ceo-root-issues, ceo-services, ceo-supervision, ceo-worktrees, smart-routing, stow, project-check, self-review, design-method, reverse-engineer-site, lavish, step-card.
Adapt the procedures to supported V2 operations and preserve their original attribution.
Reuse one reviewed version with project and stage scope, frozen hashes and no implicit grants.
Inspect the [V1 load map](https://github.com/fpresta0607/code-goblins/blob/c6c3449e321b7509906d52c9c83b48bb6b7c21e8/docs/load-map.md), avoid duplicating native instructions, and test discovery across all qualified harnesses.

## Order of work

1. Stabilize: one integration branch, this checklist, a green build.
2. Design system: `DESIGN.md`, tokens, art, primitives, gallery and design checks.
3. New shell: crew sidebar, CEO chat, tiles and one stream renderer.
4. CEO loop: approve and decline, wake, worker messages.
5. Harnesses: Claude Code, Codex and Pi qualified over ACP, with OpenCode and Gemini CLI following when their accounts allow a run.
6. Verified delivery: review, acceptance evidence, merge trains and risk-based escalation.
7. Remaining v2.0 gates, then installers and publication from a frozen, qualified `main`.

# Current handoff: December 8, 2026

This section is the place to start for anyone, human or agent, who picks this work up.
The sections below it are older checkpoints and are kept for history.

## Where things are

The work lives on branch `feat/v2-integration`, pushed, with draft pull request 43 against `main`.
Read `AGENTS.md`, `DESIGN.md` and `docs/production-acceptance.md` before changing anything; the acceptance document is the contract, with 53 gates for v2.0 and the architecture decisions the owner approved.
The owner's goal is a polished public v2.0: installers on the SIQstack website for Windows through WSL2, macOS and Linux, a README with real screenshots and an update note, with V1 replaced.
V1 was stopped and uninstalled on December 8 at the owner's request; its source, branches, stashes, records and unlanded work are in Ubuntu WSL under `~/code/<project>` and `~/goblins-v1-archive`, and in `C:\Users\fpres\Code Goblins kept`.

## Merged and verified on the integration branch

- Two-machine delivery safety, playbooks with rules that lead every stage, and the checking tier library (not yet wired into task creation).
- The ACP client journals every session update as a typed event, keeps usage per chat, and seeds agents from registry data; a ratchet test blocks new branches on a specific agent.
- The CEO loop: approve or decline a proposal, one coalesced wake for the assigned CEO, and the older workflow scheduler stopped.
- The application shell on live data as the default page, with the old workspace at `#legacy`.
- Settings, Usage and Help as components with a typed contract in `apps/web/src/settings-api.ts`; most of its routes are proposed and not served yet.
- The Windows desktop shell: compiles on Windows, sets up and starts the engine inside WSL2 and was proven on the owner's machine in scratch folders.
- A lean development build profile, and a test that catches lock file entries dropped by npm on Windows.
- The working goblin drawn as stepped frames with a loop for each activity. The live stream does not pass the activity to it yet; that is two call sites, the `working` item in `apps/web/src/stream-items.ts` and `WorkingLine` in `apps/web/src/shell/stream-block-view.tsx`, both using `goblinActivity` from `apps/web/src/ui/working-phase.ts`.

## Work in flight when this was written

Each of these is a local branch in its own worktree under the main checkout's `.claude/worktrees/`, unmerged, and backed up to GitHub under the `wip/` name shown.
To finish one: read its last commits, merge it into `feat/v2-integration` with `--no-ff`, run the checks below on the merged result, then push.
The three workers below were stopped by the owner mid-run on December 8.
The last commit on each branch holds the unfinished edits saved at that moment and may not compile or pass, so read it before building on it.

- `worktree-agent-aab51f2e4aa64f90d` (`wip/agent-install`): agent install from the registry into versioned folders, probe, protocol sign-in, plain failure reasons, routing for installed agents, setup status, update with rollback.
- `worktree-agent-a41ba0ecaed7733f0` (`wip/ceo-under-load`): the CEO under load: follow-ups into existing sessions, grouping, caps that count open work, tick cost, and a fifty request load test.
- `worktree-agent-adfe8aa662ce6be06` (`wip/shell-wiring`): shell wiring: new event kinds in the stream, plan approve and decline, Settings and Usage as tiles, first run, slash menu.
- The SIQstack website page for V2 is branch `feat/goblins-v2` in the worktree `C:\dev\.siqstack-goblins-v2` of the separate `SIQstack-Website` repository; the branch is pushed as a backup on the owner's instruction, and it must not be merged or deployed without his go-ahead.

## Remaining work, in order

1. Merge the work in flight.
2. Away mode in the engine, ported from V1's AFK contract (rules are in the acceptance document, section A).
3. Remove the older per-agent drivers so ACP is the only driver, then qualify each starter agent live.
4. Wire the web contract to real routes: accounts, keys and environment in the keychain, usage and spend, updates, storage.
5. Shared rules and skills, lean sessions and the compaction capability (acceptance document, section B).
6. Checking tiers wired into tasks, the loop stage, and connectors as native tools through the broker.
7. macOS: the built-in sandbox mirroring Bubblewrap, a launch service and a real run in CI.
8. Release: stable channel, signed and notarised installers on GitHub Releases, one-press updates, the installer for Ubuntu's missing tools.
9. README with final screenshots, the update note, the website page, then publication on the owner's explicit approval.

## How to work here without losing time

- The engine builds and runs only on Linux. On the owner's Windows machine run cargo inside WSL against the worktree path under `/mnt/c`, with `RUSTUP_TOOLCHAIN=1.95.0`, a named `CARGO_TARGET_DIR` on the Linux disk and `CARGO_BUILD_JOBS=6`, and run git from Windows.
- Checks before any merge is pushed: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked`, and in `apps/web` `npx tsc --noEmit`, `npm test`, `npm run build`, `npm run test:browser`.
- A worker's own green run does not prove the merge: fetch the merged commit into the Linux clone `~/goblins-v2` and run the checks there.
- A new worktree starts from `main`, far behind this branch; fast-forward it to the integration tip first.
- Run at most two engine build workers at once; disk is short and each build folder costs several gigabytes.
- Never add a web dependency from Windows without checking `npm ci` on Linux; `apps/web/src/lockfile.test.ts` names what went missing.
- Pushing cancels the long desktop build in CI, so batch pushes.
- Agents in WSL: Claude Code is signed in and passed a live run over ACP through `~/.local/share/goblins-v2/agents/claude-acp/0.115.1`; Codex is signed in but its plan limit lasts until December 11.
- Start any agent in WSL from the Linux home, never from a `/mnt/c` folder.
- Work in `C:\dev\code-goblins-v2`.
  The primary checkout that the worktrees hang off sits on `feature/production-publisher-preflight` with 22 modified files from before this work.
  They are the old web shell, already preserved on the pushed branch `feat/web-shell-snapshot`; leave them alone.
- After any push, confirm it landed with `git ls-remote origin refs/heads/feat/v2-integration`.
  On December 8 a push that named several branches at once printed success for this branch while GitHub kept the old tip, because a backup job pushed one of the other branches at the same moment.
- CI on `4b0ffb8` passed every job that finished, including the first Windows desktop build; the macOS desktop job was still running when this was written.
- Pi over ACP connects through `~/.local/share/goblins-v2/agents/pi-acp/0.0.35` but has not passed a live turn: its only provider has no balance.
- Any run through a per-use key uses a low-cost open-weight model, on the owner's instruction of December 8. On OpenRouter that day `z-ai/glm-5.3-flash` and `qwen/qwen3.8-flash` cost about 0.10 dollars per million tokens in and 0.35 out, and `z-ai/glm-5.4` and `qwen/qwen4-max` about 1.40 in and 4.40 out. Look the price up before a run and never pick a premium model.
- The no-mistakes program, skill and daemon are removed from the Linux side, and Goblins never uses them; deliver through the checks above.

## Waiting on the owner

- Signing and notarisation credentials go into the protected release environment by his hand, at release time.
- An OpenRouter key with credit, saved by his hand, before Pi can pass a live turn.
- Whether to restart the three stopped workers.
  Do not restart them unasked.
- His word to delete what is left of no-mistakes on Windows.
  It is stopped, its scheduled tasks are gone, and the rule that named it is out of his global rules.
  Its 38 gate repositories, settings and state are saved in `C:\Users\fpres\Code Goblins kept\no-mistakes-windows`.
  Still on disk: `D:\CodeGoblins\no-mistakes`, `C:\Users\fpres\.no-mistakes`, `C:\Users\fpres\AppData\Local\no-mistakes`, and the skill folder `C:\Users\fpres\.agents\skills\no-mistakes` with a junction to it at `C:\Users\fpres\.claude\skills\no-mistakes`.
  Remove the junction itself, never through it.
- His yes to point links opened in a WSL terminal at his Windows browser.
  A Linux Chrome opens them today and is slow to draw; the change is `install_windows_browser.sh` in the session scripts folder named below.
- The `cg-ci-runner` Windows service from V1 is still installed; removing it needs administrator rights.
- A 127 GB Unreal Engine folder in the Linux home and the 200 GB Dev Drive file are the large disk users; both are his to keep or remove.
- Raising the WSL memory limit from 12 GB was proposed and not approved.

## Proposed and not yet in the contract

The owner asked how sign-in stays maintainable on Windows, macOS, a Linux desktop and a Linux server.
This is the answer he was given; he has not yet approved it into `docs/production-acceptance.md`, so ask before writing it there.

- The engine never opens a browser.
  It hands the sign-in link to the screen the owner is looking at, and that device's default browser opens it.
- Windows: the Windows app opens the link, and Windows forwards the local callback into WSL.
- macOS and a Linux desktop: the same machine opens the link and receives the callback.
- A Linux server with no screen: a key saved in Settings, or the agent's link and code sign-in opened on the owner's own device.
  An agent that only supports a local callback needs a forwarded connection, and Goblins must say so plainly.
- Each agent runs its own sign-in.
  Goblins reads the methods the agent advertises over ACP and carries only the link or the key.

## Notes and scripts outside the repository

- The last session's notes, with the owner's decisions in his own words and this machine's gotchas, are plain files in `C:\Users\fpres\.claude\projects\C--Users-fpres-Documents-Codex-2026-12-07-execution-architecture-the-existing-rust-engine-work-code-goblins-rust-v2\memory`.
  Read `MEMORY.md` there first.
- Helper scripts from the last session are in `C:\Users\fpres\Code Goblins kept\v2-session-scripts`: the live ACP qualification run, the engine chat check, the WSL browser change and the V1 AFK contract extract.
- The check runner used for every merge is `~/rust_checks.sh` in WSL, run inside the clone `~/goblins-v2`.
- V1's AFK contract, the source for Away mode, is `~/goblins-v1-archive/state/ops/build-clone/docs/contract/afk.md` in WSL.

# Current source checkpoint: release primitives

Extends `078e111` with ACP v1 single-session qualification, signed development archive installation and rollback selection, automatic private quota snapshot ingestion, six portable V2 skills and remote writer fencing primitives. See [release-checkpoint](release-checkpoint.md). 23 Python and eight dependency-free web tests passed. New Rust tests are authored, not compiled here. All production release gates and exact-history publication remain open.

# Development handoff

## Decision models, accounts, delegation and archive integrity checkpoint

Extends `3d84468` with an optional JEV System One/chat classifier, a durable no-replay rolling request allowance, same-model account pools and explicit current-observation routing, atomic quota ingestion and freshness reporting, assigned-CEO graph proposals, an owner review UI, and development archive signature verification. The decision-model policy is off by default; no actual OpenRouter or subscription call was made. The graph proposes independent worktree tasks; it does not perform cross-worktree code integration. A signed development archive is not a production installer. Thirteen Python tests (including actual Ed25519 sign/verify and tamper rejection) and eight dependency-free frontend tests passed in this environment; 31 TS/TSX modules transpiled without syntax diagnostics. Rust tests covering the new policy, decision reservations, proposal immutability and bridge scope are authored but not executed. Full Rust and dependency-backed frontend checks, provider qualification, real browser tests, remote workers/cloud execution, native desktop/IDE/browser, original V1 skill parity, provider quota adapters, production code signing/installers and updates remain open. See the release roadmap. No paid resources or GitHub publication are claimed.

## V1 import and standalone publication checkpoint

Adds an owner-only V1 lane/role policy importer and portable `SKILL.md` import, atomic private policy writes, dependency-free importer tests, and a qualification-gated exact-SHA development publication script. This preserves the previous routing, graph, and mobile changes. Import is deliberately limited: no active paid last-resort routing, arbitrary skill dependencies, live quota discovery, or account migration is implied. Six Python importer tests and eight dependency-free web tests passed in this environment. The 31 TypeScript/TSX modules transpiled without syntax errors, and the two new pure modules passed strict typechecking. Added native provider argv and full task-stage skill/model integration tests are authored but were not run. Full dependency-backed frontend tests, Rust compilation, clippy, real browser fixtures, live providers and platform qualification remain blocked. The public V2 repository was confirmed to have no branches; no source push or release is claimed.

## Routing, skills and graph checkpoint

This checkpoint extends `9609694` with optional private dispatch policy, model and effort selection for native Codex/Claude, role-specific agent templates, model-scoped imported quota observations, independent automatic review selection, a project-scoped skill inventory and picker, frozen skills and fingerprints, a read-only portfolio dependency diagram, and explicit resource measurement freshness. See [dispatch policy](dispatch-policy.md). This is source implementation, not a live account or V1 parity claim. Authored Rust tests still require the Rust toolchain. Full release qualification and GitHub publication remain open. The original standalone Git history is retained in the exported bundle.

## Portfolio and mobile checkpoint

This checkpoint extends `cd186a1` with a durable cross-project scheduler and a separately scoped mobile gateway. It adds owner CLI/API/UI controls, an example task graph, bounded recurrence, restart reconciliation, project-scoped pairing, revocation, static-only mobile caching, and authored tests. See [portfolio and mobile setup](portfolio-and-mobile.md). The browser fixture was attempted but Chromium blocked loopback navigation by administrator policy. Rust compilation, formatting, clippy, full frontend dependency-backed checks, live provider and HTTPS/phone qualification remain unverified. No provider dispatch, paid provisioning, remote publication or production release is claimed.

## Earlier repository retrieval checkpoint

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

The [completion roadmap](release-roadmap.md) still governs. Persistent CEO binding and owner questions exist, but owner-authorized graph scheduling and bounded recurring work now have source implementations; autonomous CEO delegation, cross-project policy, exact question-to-task resumption and full attention cards remain incomplete. ACP discovery and initialization exist, not a qualified generic ACP task driver. Authenticated provider qualification, account quota/failover, isolated native browser, editable IDE/LSP, Tauri lifecycle, remote worker fencing/dispatch, cloud budget enforcement, Redis distributed retrieval, full mobile features, live phone pairing qualification and push, signed multi-platform installers/updates, V1 migration and sustained benchmarks remain open. A source package must not be represented as a complete V2 release.

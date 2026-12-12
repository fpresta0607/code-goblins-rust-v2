# Current handoff: December 12, 2026, frozen

This section is the place to start for anyone, human or agent, who picks this work up.
The sections below it are older checkpoints and are kept for history; where they disagree with this section, this section is right.

## Frozen on December 12

On December 12 the owner froze Code Goblins.
Their words: "honestly we shouldnt even build code goblins we should literally just attemp to buidl orchestartion adn heircahy on top of T3".
Asked what to do with the work in flight, they chose "Freeze now", chose "Not yet" for archiving this repository, and chose an in-app decisions list in T3 Code as the first piece of the new work.
Every worker was stopped and the queued CI runs were cancelled; nothing here is being worked on.
Ask the owner before restarting anything in this repository.

### Where things stand

- `main` is at `6c6d6630`, tagged `v2.0.0-3` and published as a pre-release for Linux and Windows with WSL2, with signed installers.
- `feat/v2-integration` is at `6ae27a66`.
- Merged into `feat/v2-integration` on December 12 besides the cloud session's work below: pull requests 127 to 130, 132 to 137, 139, 141 and 143 to 148.
- Pull request 140 took 124 to 139 to `main`, and pull request 142 prepared the 2.0.0-3 pre-release there.
- No gate box in `docs/production-acceptance.md` is ticked: the gate evidence collector (pull request 145) has not yet run on `main`.

### The unfinished merge train

- Branch `chore/integration-train-1` at `1c4b27f0` is `6ae27a66` with pull requests 156 (usage and models), 138 (connector sign-in), 152 (design review), 155 (gate evidence token) and 167 (Windows engine upgrade) merged cleanly in that order; each passed CI on its own.
- Its CI failed on one conflict between them: `apps/web/src/design-review.ts` maps every decision kind and owner card kind, usage adds the `spend` kind, and `DECISIONS` and `OWNER_FEATURES` have no `spend` entry.
- To finish it, add those two entries on that branch, run the source, native desktop, WebKit and release-validation workflows on it, and fast-forward `feat/v2-integration` to that exact commit, which closes the five pull requests as merged.
- Reviewed and ready for the train after it: 151 (acceptance checks, already holding usage) and 158 (context boundaries); 150 (forwarded sign-in) still needs usage merged in, with conflicts in `owner-cards-api.ts`, `launch_api.rs` and `phone_api.rs`.
- Pull request 154, the next batch for `main`, waits for the train and for pull request 180.

### Open pull requests and what each still needs

- 153 (E07, a landed edit in the open preview): the fix for reading the tab before it is attached was committed in its worktree and not pushed.
- 157 (B10, macOS sandbox): waits for 175; a tested combination with 175 exists only locally.
- 159, 168, 171, 179, 184, 189 and 193 (harness items 1 to 6, stacked): 159's desktop failure is the Restart UI race that 194 fixes.
- 160 (A02), 176 (A07, with the SQLite integer fix) and 182 (A05, on 176).
- 161 (G06, installation names): 10 of 11 checks passed, macOS desktop pending.
- 162, 174, 177, 181, 183 and 188 (H07): 162 carries the proxy test fix `aeaef548`; 174 still has a clippy finding to fix.
- 163 (D04, strict baseline).
- 164 (C05, folders in a chat): its security re-review passed; still open are a Windows test of the final-path check, a real Linux drag test, final paths of the parent folders, mapped network drives, one bad earlier attachment blocking a chat, a drop ignored without notice, and linked files through paste and drop.
- 165 (H08, whole state): archiving one task now costs more as more is archived; fix the query or index, not the test.
- 166 and 169 (live run kit): ready for the owner's live session once the harness items land.
- 170, 185, 186, 187 and 190 (A04, stacked), with four more slices only local.
- 172 (H08, uninstall): its security re-review passed; still open are a clear refusal when a failed run's receipt exists, the admission guard on commit, merge, ship, file save and key operations, the confirmation bound to a digest of the reviewed plan, and a test of the lock-contention refusal.
- 173 (Windows shell polish) and 178 (G06 train screens): UI, paused.
- 175 (permission modes): round 9 fixes were in progress (a product-only chat accepted folder commands; the WebKit fixture's question had no sandboxed asker); its final security review has not run.
- 180 (clean Linux install): its security review failed.
  The unconfined AppArmor profile on `goblinsd` lets everything the engine starts, agent commands included, create user namespaces.
  The rework is a bwrap shipped in the package with its own profile that stacks an unprivileged profile on its children, never a profile on `/usr/bin/bwrap`.
- 194 (desktop Restart UI): its regression test fails on the old dispatch and passes with the fix; CI had not finished.
- 125 is superseded by this section; 55 and 56 are old work in progress that no longer merges.

### Defects found and not fixed on `feat/v2-integration`

- The CEO's startup instruction (`CEO_STARTUP_PROMPT` in `crates/goblinsd/src/api.rs`) is sent as a user turn, so the CEO chat opens with it shown as the owner's message, and the stream shows every owner message a second time as a "User" row.
- First run asks for a "CEO's project", which DESIGN.md rules out ("Nothing else is asked"), because the engine binds the CEO to one owner project.
- On the installed Windows app: classic scrollbars, the native title bar and menu strip, tiles that overflow sideways, the sidebar's "No goblins at work" line, terminal links that cannot be clicked, a terminal line stuck at "Opening terminal", and Claude Code stuck at "signing in" in Settings.
- The tray's Restart UI can leave the old page inert (pull request 194).
- `browser::proxy::tests::a_new_listener_cannot_inherit_a_live_grant` is flaky because the test drops the replacement server's output pipe (commit `aeaef548`).

### Owner only

- A live session for the B gates and the live qualification: agents signed in, a second Claude account, Codex, Pi with a capped key, an OAuth connector and a Windows machine with WSL2.
- The company Apple certificate for the macOS installer.
- Stable publication and the website.

## Pickup from the cloud session of December 12

On December 12 the owner asked the cloud session to close gates after full verification, not only to implement them, to work on items side by side, and said "Yes you test and I approve": the cloud session merges into `feat/v2-integration` once every check passes, and brings the owner one list of what would go to `main`, with evidence, before anything merges there.
The desktop session merged `feat/v2-integration` at `9cb45014` into `main` through pull request 107. Every check passed on pull request 123, the first run on pull requests 108 to 122 together, and the desktop session merged it into `main` at 08:45 UTC, so `main` is at `65ed1f95`; the owner answered "Merge" to the cloud session's list at 13:38 UTC.

Merged into `feat/v2-integration` on December 12, each with every CI job passing on its head:

- Pull request 108 (H08): the three leftovers of pull request 104.
- Pull request 110 (G06, engine): `projects.rs` reads the real default branch with `git ls-remote --symref`, recognises a squash the host reports merged at that head, and keeps `main` and `master` only as the fallback when the origin cannot be reached.
- Pull request 111 (H11): the README's Planned list corrected.
- Pull request 112 (G09): a cleanup pass starts early, at most once in ten minutes, when the disk falls short between scheduled passes.
- Pull request 113: the composer browser check sorts dropped-folder uploads by name, because they upload side by side.
- Pull request 114 (H08): Settings, Storage lists archived chats, CEO turns and quests by month, opens one, and deletes a month and everything older after a confirmation.
- Pull request 116 (H08): an opened archived chat shows each reply, read from the archived events with limits per turn and per read.
- Pull request 117 (H08): Settings, Storage takes a backup into a named folder outside the engine's data, shows the restore command, and shows what `goblinsd uninstall` would keep and remove (`GET /v2/storage/uninstall-plan`), with unlanded work listed as kept. This is the uninstall step in the app that the earlier design suggested; no package script runs it.
- Pull request 118 (H06): one press on the "This computer" card installs or updates the pinned Herdr Core 0.1.23 (Linux x86_64) into the app's per-user folder, checks its SHA-256 before unpacking, keeps the previous copy until the new one reports the pinned version, and runs the machine check again. No browser has a pinned download with a published checksum, so the card says so and fetches nothing; macOS keeps the step by hand.
- Pull request 126, from the desktop session, closed a race in that install: the program that runs is now a copy written by a separate process, so no engine thread holds it open for writing.
- Pull request 119 (H07): the signed desktop self-update with rollback, in the plain-Rust crate `apps/desktop/update` and the thin `app_update.rs`, with a placeholder public key that the release `gate` job refuses to ship.
- Pull request 122 (H07): `goblinsd stop --when-quiet` and `POST /v2/engine/stop-when-quiet`, the shell's update record reported to `POST /v2/updates/app/report`, and the download and signature steps in `specs/tla/AppUpdate.tla`.

Pull requests 115, 120 and 121 merged into `feat/v2-integration` in the same window from another session.

What is left, for whichever session picks it up:

- Owner only: the updater key pair (private key and password as repository secrets, the public key as `TAURI_UPDATER_PUBLIC_KEY` and in `tauri.conf.json`), then one signed update that switches and one that returns; signing certificates and a signed release run (H05); clean-machine runs for H05, H06 and H08; the merge into `main`; publication (H12).
- Code, cloud lane: a pinned browser download with a published checksum for H06, and a pinned Herdr Core for macOS; Windows does not stop the old engine when quiet or report its update; the first update away from an engine older than pull request 122 still needs that engine stopped another way; starter programs in versioned folders and an owner's own update command (H07).
- Desktop lane: G06's installation short name in branches, receipts and rejected pushes needs `tasks/landing.rs`, which the desktop session holds.
- H11: the final screenshots from the release build.

## Pickup from the cloud session of December 11

A cloud session worked beside the desktop session on December 11, on the owner's word to close the gates outside the desktop session's lanes, verify each piece and merge it into `feat/v2-integration`.
It kept away from the permission modes (B09, B10, C08), the Git tile (pull request 86, E05, G06), the owner step cards and the decision queue, and from `harness/service.rs`, the ACP fixture, `tasks/landing.rs` and `tile-layout.ts`.
Each piece is one branch from the integration tip and one pull request into `feat/v2-integration`, reviewed by an independent reviewer with its findings fixed.
No gate box is ticked: the contract wants evidence on a commit reachable from `main`, and each piece still leaves live or platform proof open.

The owner returned to the desktop session at 16:27 UTC on December 11 and asked the cloud session to take the checklist from the bottom.
The line between the two sessions is written in issue 98: the desktop session holds A to E plus G01, the tester-sandbox and spent-budget parts of G04 and G06's screens; the cloud session holds the rest of F to H, including all of H07 with the signed desktop updater and rollback, and G06's engine remainder once pull request 86 merges.
At 19:59 UTC the owner asked both sessions to stop and push, and at 20:03 UTC asked the cloud session to carry on while it had usage and to leave this handoff.

Merged into `feat/v2-integration`, each checked together with the integration tip before it merged:

- Pull request 88, `feat/settings-composer-keys`: T3's send key, follow-up behaviour and text size in Settings, General.
- Pull request 89, `feat/g04-independent-repair` (G04 in part). Still open: the tester's sandbox without source, and the spent-budget card (desktop session).
- Pull request 90, `feat/a04-stage-heads` (A04 in part): stage heads from verified snapshots, joined with `merge-tree`.
- Pull request 91, `test/e02-e10-design-proof` (E02, E10 in part): the Crew tile at 20 and 5 goblins, a touch walk and a light-theme contrast walk.
- Pull request 92, `feat/h06-setup-in-first-run` (H06): the first run's "This computer" card. Still open: a one-press Herdr Core or Chrome update and clean-machine runs.
- Pull request 93, `feat/b08-account-models` (B08 in part): per-account models with prices and context size. The rest of B08 is the desktop session's.
- Pull request 94, `feat/h07-updates-route` (H07, engine): `/v2/updates` with per-agent and apply-all presses.
- Pull request 96, `docs/h11-readme-current` (H11 in part). Still open: the final screenshots.
- Pull request 97, `feat/e11-keys-and-diagnostics` (E11 in part): key rows show no characters of a key; a Diagnostics section in Settings, This computer.

Merged after the owner's word to carry on, each checked together with the integration tip, which by then held pull request 86:

- Pull request 101, `feat/h08-restore-clone-archive` (H08): archive months checked as the engine's own plain files at every open, a backup with a newer or foreign archive month refused whole, a clone forgets the phone address, and a test that the tick archives a settled quest. Still open: no installer runs `goblinsd uninstall`, no screen offers backup, and no clean-machine run.
- Pull request 104, `feat/h08-archive-chats` (H08), merged on December 12 after the owner chose to archive both: a chat with no quest leaves the live record after 14 days idle, and the bound CEO chat's turns older than 14 days go to the archive while the newest 100 stay live.
  It adds the archive kinds `chat` and `turns`, the retention kinds `chats` and `ceo_turns`, a fourth archive migration that rebuilds `archive_index_v1` with `chat_id` and `turn_ids`, and `GET /v2/storage/archive/{kind}?before=`, which the phone cannot reach.
  Left from its review: a turn recorded in `archive_kept_turns_v1` as uncopiable stays live for good; archiving a quest leaves its rows in `chat_attachment_uses_v1`; the web has no view of archived chats, so an archived chat can be read only through that route and cannot be reopened or continued.
- Pull request 99, `feat/h05-deb-herdr-core` (H05): the Linux job packages the pinned Herdr Core, checks the package (Tauri writes its paths without a leading `./`) and requires a first launch on the packaged Herdr Core; every job passed on b2e9506f, the first run of that smoke. Still open for H05: a signed release run and clean installs.
- Pull request 100, `feat/h07-agent-programs` (H07, engine): each agent's program as its own update row in the state `elsewhere`, and the setting that applies adapter updates by themselves when idle on the six-hourly check, re-asked before each agent. Its `linux` jobs had failed because the test fixture made the agent's folder with the default mode and the install refuses a folder that is not 0700; 5b3daafc creates it private, and every job passed there.

Pull request 95, this section, merged on December 11. H07's signed updater was not started that day; the December 12 section above records it.
Pull requests from both sessions add rows to `OWNER_ROUTES` in `phone.rs`; whichever merges later takes a one-line merge there.
The cloud container has no Chromium, Bubblewrap or WebKit, so about 154 goblinsd tests that start the sandbox or reach a blocked host fail there and pass in CI; compare failures with the integration tip, not with zero.

## Remaining to complete, for whichever session picks it up

The owner asked on December 11 at 20:03 UTC for this list, so that any session can carry on without reading the rest of the day.
Follow the line in issue 98 while both sessions run; once one stops, the other may take its items, after checking the open pull requests of the other session for the same files.
Every gate box stays unticked until its evidence sits on a commit reachable from `main`, and nothing merges into `main` or is published without the owner's word.

Cloud lane (rest of F to H):

This list is as it stood on December 11; the December 12 section above says what has since merged and what is left.

1. All of the cloud session's pull requests are merged into `feat/v2-integration`. The `settings.browser.mjs` failure at "Your phone connects here: it fills its panel" comes and goes (it failed on 96 and 8ba8d3fc, passed on b2e9506f); whoever fixes it first, the fix is to wait for the panel's height to settle after `setViewportSize`.
2. H07, the signed desktop updater and rollback (design in "Design for the app update and its rollback"). Blocked on the owner: an updater key pair, with the private key and its password stored as repository secrets and the public key written into the Tauri config. With the key in place: the Tauri updater plugin, a signed `latest.json` from the release job, a rollback that keeps the previous build and returns to it when the first launch fails its checks, and a test of both paths.
3. H08 leftovers: a view of archived chats on the web, and the three review leftovers of pull request 104; have each installer run `goblinsd uninstall`; a backup and restore entry in Settings; a clean-machine run.
   The installer step needs a design decision first: the MSI and the Debian package remove as administrator or root, but `goblinsd uninstall` works on one user's state and asks where to put the backup, so a package script cannot run it for every user.
   The suggestion is an uninstall step in the app, which the user runs before removing the package, with the package's removal notes pointing to it.
4. H06 leftovers: one press to install or update Herdr Core and Chrome from the "This computer" card; clean-machine runs on Ubuntu and on Windows with WSL2.
5. H05: a signed release run of the Linux and Windows installers and clean installs from them; the macOS installer built and signed as a pre-release. Needs the owner's signing certificates.
6. G06 engine remainder after pull request 86's screens: the hold, the train and exact-head merge authority as the engine's own records (design in "Design for the Critical stop, tier stages, landing and the merge train").
7. G04 engine remainder outside the desktop lane, and G09's evidence: compare each gate's acceptance text in `docs/production-acceptance.md` with what is merged and record what is still missing.
8. H11: the final screenshots, taken from the release build once the screens stop changing.
9. H12: publication from `main` on the SIQstack website, only on the owner's explicit approval.

Desktop lane (A to E, plus G01, G04's tester sandbox and spent-budget card, and G06's screens), as issue 98 lists them: A01, A02, A04's rest, A05, A07, B01 to B05, B08's rest, B09, B10, C01, C04, C05, C07, C08, D02, D04, D05, D07, E01 to E03, E05, E07, E09 to E11, and G01.

Owner-only steps, none of which a session can do: the updater key pair and signing certificates (H05, H07); live sign-ins for each agent's account (B02, B04, B05); clean machines for the install runs (H05, H06, H08); the timing of the merge of `feat/v2-integration` into `main`; publication (H12).

Things to know before starting:

- The cloud container has no Chromium, Bubblewrap or WebKit; about 154 goblinsd tests fail there and pass in CI, so compare with the integration tip, not with zero.
- `CARGO_TARGET_DIR` is shared between worktrees, so touch the changed `.rs` files before a build.
- `scripts/test_repo_rules.py` only lets comment lines, timers, process starts and engine sleeps go down per file, forbids the em dash, and rejects a pipe into `grep -q` under `pipefail`.
- `OWNER_ROUTES` in `phone.rs` must classify every owner route; both lanes add rows there, so expect a one-line merge.

## Gate evidence on December 12: what is merged against each open 2.0 gate

Made on December 12, 2026 from the code on `feat/v2-integration` at commit `9cb45014`, by reading each open gate in `docs/production-acceptance.md` and searching the tree with `rg`, then reading enough of each file and test named here to see that it does what the gate asks.
Nothing was run for this section, and no live agent, clean machine, signing key or phone was used.
It covers gate G09's evidence and G04's remainder, as item 7 of "Remaining to complete" above asks.

No gate passes because of this section.
A box stays unticked until a passing result is recorded on a commit reachable from `main`. `main` was at `5a8ec4f` when this section was written; on December 12 it is at `65ed1f95`, which holds `888a55f1` and pull requests 108 to 122.

"Met in code" below means every requirement in the gate's text has code and a fixture test on this branch, and what is left is a recorded run, a live or platform run, or an owner step.
"Partly" means some code or test work is still left.
"Not started" means nothing substantial is merged for it.

### Summary

40 of the 44 gates are open; C02, F05, G02 and G05 are ticked.
The handoff's figure of 41 open dates from when F05 was reopened; its box is ticked again, with evidence on `5a8ec4f`.

| Standing | Count | Gates |
|---|---|---|
| Met in code | 6 | A02, A04, C05, D04, E02, G09 |
| Partly | 32 | A01, A05, A07, B01, B02, B03, B04, B05, B08, B09, B10, C01, C04, C07, C08, D02, D05, D07, E01, E05, E07, E09, E10, E11, G01, G04, G06, H05, H06, H07, H08, H11 |
| Not started | 2 | E03, H12 |

Lanes follow issue 98: the desktop session holds A to E, G01, G04's tester sandbox and spent-budget card, and G06's screens; the cloud session holds the rest of F to H.

### A. CEO and autonomous orchestration

#### A01 Persistent CEO identity and shared instructions across harnesses

- Requires: one CEO identity that survives restarts and hand-overs, and the owner's rules and skills shared by every agent.
- Merged: the CEO role passes to a successor that keeps the earlier conversation (`crates/goblinsd/tests/ceo_loop.rs`, `the_owner_hands_the_ceo_role_to_a_successor_and_keeps_the_earlier_conversation`), and wakes reach a successor (`crates/goblins-core/tests/ceo_wake.rs`, `a_successor_receives_the_wake_that_the_full_conversation_refused`).
- Missing: no owner rules or skills folder is linked into any agent's session; no search found one. Code and test work, desktop lane.

#### A02 Automatic backlog supervision and idle-capacity dispatch

- Requires: the three-project, one-slot scenario with an open question, once-only decisions across restart and two clients, a wake grouped by project, and fifty requests that stay bounded.
- Merged: `a_restart_and_two_clients_leave_one_decision_and_one_wake_for_the_question_and_each_finish` in `crates/goblins-core/tests/ceo_wake.rs`; `fifty_requests_across_three_projects_stay_bounded_and_land_follow_ups_in_place` in `crates/goblinsd/tests/ceo_under_load.rs`; the wake groups tasks with `by_project` in `crates/goblins-core/src/ceo_wake.rs`.
- Missing: a recorded run, and a run with a live CEO agent. Owner timing for the live account.

#### A04 Task dependency graphs with code integration between stages

- Requires: a dependent stage starts from its predecessors' verified heads, and four shipped playbooks whose rules lead every stage, with optional paid connectors.
- Merged: stage heads joined from verified snapshots (`crates/goblins-core/src/tasks/stages.rs`, tests in `crates/goblins-core/tests/task_workflow.rs` and `portfolio_queue.rs`, pull request 90); `design-work`, `bug-fix`, `new-feature` and `security-review` in `crates/goblins-core/playbooks/`; the Mobbin fallback line in `design-work.json`; the CEO proposes a playbook through owner review (`crates/goblinsd/tests/session_api.rs`).
- Missing: a recorded run. Owner editing, the picture stop and loop stages moved after 2.0.

#### A05 AFK toggle, authority boundaries and return reports

- Requires: Away switched only from the owner's own words, the CEO deciding while Away, and a return report that includes spend.
- Merged: `crates/goblins-core/src/away.rs` and `away/`, with about thirty tests in `crates/goblins-core/tests/away_mode.rs` and the bounded model in `away_switch_model.rs`.
- Missing: the report says Goblins has no spend figure (`SPENT_NOT_REPORTED` in `away/report.rs`) because the per-turn cost record is not built; a step that deletes data waits for the owner instead of running after a restorable backup. Code work, desktop lane.

#### A07 Pause, resume and recover a task, and move a stalled task to another agent

- Requires: pause and resume without losing work, and moving a stalled task to another agent in the same worktree.
- Merged: resume from an exact committed head (`resume_is_refused_unless_the_worktree_holds_exactly_its_commit` in `crates/goblins-core/tests/landing.rs`) and takeover intent across restart (`harness_turns.rs`).
- Missing: no way to move a task to another agent; the README lists it as planned. Code work, desktop lane.

### B. Universal harness

#### B01 Production ACP driver using the official Rust SDK

- Requires: one ACP driver on the official SDK, connectors from the MCP registry format with OAuth and keychain tokens.
- Merged: `agent-client-protocol = "=5.6.1"` in `crates/goblins-core/Cargo.toml`, driven from `crates/goblins-core/src/harness/acp.rs`; the branch ratchet `crates/goblins-core/tests/agent_branch_ratchet.rs`.
- Missing: initialize sends no client capabilities; no reader for the registry's `server.json`, OAuth callback or keychain token store was found; the older drivers (`wrapper.rs`, `pi_rpc.rs`, `steering.rs`) are still called from `harness/service.rs`. Code work, desktop lane.

#### B02 Claude Code, Codex and Pi qualified live

- Requires: the same six-step qualification for every agent, and work only for a version that passed it.
- Merged: the qualification run in `crates/goblinsd/src/acp_qualification.rs` with tests in `crates/goblinsd/tests/acp_qualification.rs` (prompt, picture tool, permission cancelled).
- Missing: no qualified state; routing gives work after a probe (`crates/goblins-core/src/integrations/route.rs`); no second-turn or connector step was found. Code work, desktop lane; the live runs need the owner's sign-ins.

#### B03 Existing provider sessions continue over ACP, with no second driver

- Requires: provider sessions continue through ACP session load and no other driver is left.
- Merged: `LoadSessionRequest` in `harness/acp.rs`.
- Missing: the older drivers above are still live. Code work, desktop lane.

#### B04 Isolated subscription accounts and guided login

- Requires: several isolated accounts per provider, sign-in by the agent's own methods, and a callback forwarded into WSL.
- Merged: `/v2/accounts` in `crates/goblinsd/src/usage_api.rs` with `accounts_list_each_account_signed_in_and_only_what_it_reported`; sign-in routes `/v2/agents/{id}/sign-in` and `/sign-in-link`; `crates/goblins-core/src/agents/accounts.rs`.
- Missing: forwarding a local callback from Windows into WSL (listed as planned in the README). Code work, desktop lane; live sign-ins are the owner's.

#### B05 Real quota monitoring and account allowance floors

- Requires: real usage per plan and key, routing to the next account at a limit, and GitHub Actions minutes and cost.
- Merged: `/v2/usage` with `usage_shows_a_plan_at_its_stated_limit_and_no_figure_nobody_reported`; `same_model_rotates_across_explicit_account_pool_before_other_models` in `crates/goblins-core/tests/delivery_policy.rs`.
- Missing: no GitHub Actions minutes or cost in usage was found. Code work, desktop lane; real figures need live accounts.

#### B08 Model and reasoning-effort selection

- Requires: per agent and account, only the models, modes and efforts the agent reported, with price and context size from the dated catalog.
- Merged: `/v2/agents/{id}/models` and per-account models with prices (pull request 93); lanes passed over when the agent did not offer the model (`delivery_policy.rs` tests).
- Missing: the rest of B08 is the desktop session's, per the handoff.

#### B09 Persistent permission requests, approval and cancellation

- Requires: a request that stays open with no client connected and across a restart.
- Merged: held requests that never expire while Away (`harness/permission.rs`); an AG-UI reconnect that waits for the answer (`session_api.rs`).
- Missing: outside Away a request still expires after 300 seconds (`WAIT_MS`); no test answers one after a restart. Code work, desktop lane.

#### B10 Plan, standard and explicitly authorized full-access modes

- Requires: the three modes, Supervised, Auto-accept edits and Full access, with the sandbox on by default.
- Merged: a `FullAccess` grant in `harness/types.rs` and the Bubblewrap sandbox in `harness/sandbox.rs`.
- Missing: the three per-chat modes are not built; the macOS sandbox returns unavailable. Code work, desktop lane; macOS runs need a Mac.

### C. Chat and generative UI

#### C01 AG-UI streaming protocol and durable event reconciliation

- Requires: text, tool calls, sub-agent activity, state and permission interrupts as AG-UI events, with replay-free reconnects, on real ACP turns.
- Merged: `crates/goblinsd/src/agui.rs` emits standard text, tool, run and state events; `agui_reconnect_resumes_after_last_event_id_and_replays_no_row` in `session_api.rs`; the official `@ag-ui/client` in `apps/web/src/agui-observation.ts`.
- Missing: no sub-agent events in `agui.rs`; no run on real ACP turns. Code work, desktop lane.

#### C04 Tool-call lines, loading states and streaming animations

- Requires: tool rows with logos and diffs, folded thinking, a plan card, and the V1 chat parity list.
- Merged: `apps/web/src/ui/stream/` (action rows, diff blocks, fold line, plan card, working goblin).
- Missing: the ACP client sets no terminal callbacks, so a tool row cannot show terminal output. Code work, desktop lane.

#### C05 Folder and file uploads, drag-and-drop and image attachments

- Requires: uploads with project isolation, quotas, content identity and traversal protection, and image transport the agent supports.
- Merged: upload tests in `crates/goblinsd/tests/ceo_loop.rs` (`test_upload_stores_by_digest`, `test_upload_refuses_over_project_quota`, `test_upload_name_never_becomes_a_path`); folders, drop and long paste in `apps/web/src/chat-attachments.ts`; images sent only when the agent advertises them (`harness/acp.rs`).
- Missing: a recorded run, and a live image turn.

#### C07 Durable cross-client message queues

- Requires: queued messages with edit and cancel, Send next, revisions across reconnects, and the composer saying a message is queued.
- Merged: `harness/message_queue.rs` with revisions; `a_queued_message_never_passes_an_uncertain_turn_even_when_sent_next` and related tests in `harness_turns.rs`.
- Missing: no queued-message line or edit was found in `apps/web/src/ui/composer.tsx`. Code work, desktop lane.

#### C08 Bash, shell and PowerShell execution with explicit authorization

- Requires: the owner's `!` command run under the chat's sandbox and recorded.
- Merged: `!` in the composer starts a terminal through `apps/web/src/shell-command.ts`.
- Missing: the command does not run under the chat's sandbox and is not recorded as the gate asks; the README lists it as planned. Code work, desktop lane.

### D. Memory and shared context

#### D02 Retrieval with exact source provenance

- Requires: each hit carries project, path, commit and line range, with recall and latency held to a labeled corpus.
- Merged: hits with `commit` and `start_line` in `crates/goblins-core/src/repository_index.rs`; `every_code_item_reproduces_from_git_show` and `retrieval_is_keyword_only_and_errorless_without_redis` in `tests/context_layer/retrieval.rs`.
- Missing: no labeled-corpus recall and latency test was found; the Redis clause conflicts with the deferral (see the end of this file). Code and test work, desktop lane.

#### D04 Local embedding provider with configurable model

- Requires: a local embedding model the owner can configure.
- Merged: `crates/goblins-core/src/semantic_index.rs` records the model, digest and dimension.
- Missing: its evidence line is on `84b11c1`, which is on this branch but not reachable from `main`; repeat it there.

#### D05 Project, revision and embedding-model isolation

- Requires: isolation by project, revision and embedding model, tested against a stale revision, a changed dimension and poisoning.
- Merged: `committed_snapshot_is_opt_in_scoped_stale_aware_and_removable` in `tests/repository_index.rs`; an unsupported dimension is refused in `semantic_index.rs`; `tests/context_cache_boundary.rs` keeps the cache away from authority.
- Missing: no test named for a changed dimension or poisoning was found. Test work, desktop lane.

#### D07 Context budgets, stow and compaction recovery

- Requires: prompt budgets that say what they dropped, stowed items, and recovery after compaction.
- Merged: packs and stowing in `crates/goblins-core/src/context.rs`; `the_quest_says_which_notes_were_dropped` in `tests/context_layer/pack.rs`; compaction records in `harness_turns.rs`.
- Missing: no test of recovery after an agent compacts mid-task was found. Test work, desktop lane.

### E. Desktop UI and development tools

#### E01 Tauri native shell and system tray

- Requires: a tray that keeps the app running after its last window closes, and distinct UI restart, controller restart and engine stop.
- Merged: the Windows shell in `apps/desktop/src-tauri/src/` that sets up and starts the engine in WSL2.
- Missing: no tray code was found; installed runs on Windows and macOS. Code work, desktop lane; platform runs need the owner's machines.

#### E02 Tiles that split, resize, maximize and swap by dragging

- Requires: tile drag, resize, maximize and swap, and a Crew tile for twenty goblins from one poll.
- Merged: `apps/web/tests/tiles.browser.mjs` and `apps/web/tests/crew.browser.mjs` (poll count, reduced motion, phone width), pull request 91.
- Missing: a recorded run on a commit reachable from `main`.

#### E03 A recorded review of every tile and card kind against the reference screens

- Requires: a committed review of every tile and card kind, each finding fixed or waived by the owner.
- Merged: the tooling only, `apps/web/tests/inspect-ui.mjs` and the feature driver.
- Missing: the review itself; waivers are the owner's. Desktop lane.

#### E05 Git diffs with inline review

- Requires (narrowed): reading a diff and commenting on it; the section text also asks for split and whole-file views and range comments sent to the CEO.
- Merged: the Git tile of pull request 86 (`apps/web/src/ui/git/`); line notes in `diff-lines.tsx` stored through `/v2/projects/{id}/notes`; `test_note_reaches_ceo_once` in `ceo_loop.rs`.
- Missing: unified view only, single-line notes, no range comments. Code work, desktop lane.

#### E07 Browser tile as a live preview of a local site

- Requires: a local site that updates in the tile as edits land, and a card for each running site with its goblins and a picture.
- Merged: `/v2/browsers/sites` and site pictures (`crates/goblinsd/src/sites_api.rs`); `apps/web/src/browser-sites.ts`; `apps/web/tests/browser-sites.browser.mjs`.
- Missing: no test that a goblin's edit appears in the open tile was found. Code and test work, desktop lane.

#### E09 Image display and generated artifacts

- Requires: pictures, charts, tables and files a goblin makes open in their own tile in both themes.
- Merged: "Open picture" and artifacts states in `apps/web/src/feature-map.ts`.
- Missing: an open action and tile for charts and tables was not found. Code work, desktop lane.

#### E10 Original Goblin art, light and dark themes, and reduced motion

- Requires: the art, both themes and reduced motion passing the design checks.
- Merged: `GoblinArt.tsx`, `apps/web/tests/wall-contrast.mjs`, the touch and light-theme walks of pull request 91.
- Missing: the handoff records this gate as in part; finish it with E03's review. Desktop lane.

#### E11 Onboarding, alerts, settings and What's New

- Requires: a CEO-led first run, one Settings surface, keys in the keychain, step cards for a missing key, locked keyring or expired sign-in, a project environment file outside the repository, and clean-install qualification.
- Merged: first-run cards, Settings sections, diagnostics (pull request 97), sign-in, elicitation and key cards (`crates/goblins-core/src/owner_cards.rs`), `apps/web/tests/whats-new.browser.mjs`.
- Missing: no card to unlock a keyring and no project environment file linked into worktrees were found; clean-install and restart runs. Code work, desktop lane; clean machines are the owner's.

### G. Verification and delivery

#### G01 V1 no-mistakes delivery policy

- Requires: tier rules, risk paths, size limits, repair budgets and the model for each role as policy, with a contract template per tier.
- Merged: risk paths in `crates/goblins-core/src/delivery_policy.rs`; tiers, stages and budgets in `crates/goblins-core/src/checking.rs`.
- Missing: size limits and repair budgets are constants in `checking.rs`, not policy; no contract template per tier was found. Code work, desktop lane.

#### G04 Independent review and bounded repair

- Requires: a reviewer on another harness or model, reviewers that never repair, repairs inside the tier's budget, a spent budget that stops at the Command Center, and a tester that uses the built product without the source.
- Merged: a reviewer on the implementer's model is refused at creation, as is a checker on the repairer's agent or an adversary on the reviewer's (`crates/goblins-core/tests/task_workflow.rs`, pull request 89); review cannot inherit mutation tools (`stage_bridges_are_rebound_and_review_cannot_inherit_worker_mutation_tools`); budgets per tier (`checking.rs`, `repair_budget_is_durable_and_caps_three_code_changes_across_repeated_failures`).
- Missing, desktop lane: the product tester runs in the worktree that holds the source and is only told not to read it, its attachments are text only, and a spent budget sets `last_error` without a Command Center card.
- Missing, cloud lane: no further engine piece was found; only a recorded run.

#### G06 Merge trains and explicit delivery authority

- Requires: a train that splits on a failure, a hold, exact-head authority, a Critical stop, Standard work landing on its own, and two machines kept safe through Git with installation names on branches and receipts.
- Merged: `crates/goblins-core/src/tasks/landing.rs` with `two_tasks_ride_one_train_and_the_failing_one_returns_to_its_worker`, `hold_stops_merges_and_release_resumes_in_order`, `a_critical_head_waits_for_the_owner_and_a_train_update_asks_again` and `ceo_lands_a_standard_task_without_owner_action` in `crates/goblins-core/tests/landing.rs`; a base behind its remote is refused (`task_creation_refuses_a_default_base_that_is_behind_its_remote`); routes `/v2/merge-train` and hold and release in `crates/goblinsd/src/api.rs`.
- Added on December 12 (pull request 110): `projects.rs` reads the real default branch from the origin and recognises a squash the host reports merged at that head.
- Missing, code: task branches are `goblins/{task_id}` with no installation name; tasks, branches and receipts do not record the installation; a rejected push does not name an installation. These need `tasks/landing.rs`, so they sit with the desktop session.
- Missing, desktop lane: the screens, including a hold control in the web.

#### G09 Safe cleanup and disk limits

- Requires: Settings shows what Goblins holds by kind, and rebuildable data stays under a limit the owner can change, cleared oldest first before the disk is full, never touching unlanded work.
- Merged: `crates/goblins-core/src/storage.rs` (kinds worktrees, build caches, package stores, agents, logs, history), `retention.rs` (the limit, at least one gigabyte), `housekeeping.rs` run on every controller tick (`crates/goblinsd/src/application.rs`); tests `over_the_limit_the_oldest_rebuildable_units_go_first_until_under_and_protected_ones_never` and `the_disk_falls_short_only_below_the_level_at_which_goblins_warns` in `housekeeping.rs`, and `over_the_owners_limit_the_oldest_leftovers_go_first_until_under_and_unlanded_work_stays` and `unlanded_work_far_over_the_limit_clears_nothing_while_rebuildable_data_is_under_it` in `crates/goblinsd/tests/storage_api.rs`; the Storage section in `apps/web/src/ui/settings/storage-section.tsx`, checked in `apps/web/tests/settings.browser.mjs`.
- Added on December 12 (pull request 112): a pass starts early, at most once in ten minutes, when the disk falls short between passes (`when_the_disk_runs_low_between_passes_a_pass_begins_long_before_it_is_due` in `storage_api.rs`).
- Missing: a recorded run on a commit reachable from `main`. No code work is left.

### H. Installation and release

#### H05 Linux and Windows/WSL2 installers in the stable release, macOS signed as a pre-release

- Requires: signed installers from a release run, clean installs, and a Mac installer only under the company's name in a stable release.
- Merged: `.github/workflows/release.yml` (tag on `main`, every gate closed for a stable tag, Windows signing and content checks, Mac identity decision, draft release only); `scripts/check-linux-package.py`; the packaged Herdr Core smoke of pull request 99.
- Missing: a signed release run and clean installs on each platform. Owner: signing certificates and clean machines.

#### H06 Dependency and harness setup wizard

- Requires: setup that installs what is missing, and one press to update Herdr Core and Chrome.
- Merged: `crates/goblinsd/src/setup.rs` with `the_owners_press_installs_the_missing_packages_through_pkexec_and_looks_again` and the Homebrew case in `crates/goblinsd/tests/setup_machine.rs`; the "This computer" first-run card (pull request 92).
- Added on December 12 (pull request 118): `crates/goblinsd/src/setup_parts.rs` and `POST /v2/setup/parts` install or update the pinned Herdr Core with one press, checked against its SHA-256, with rollback (`setup_machine.rs`, and `an_out_of_date_herdr_core_is_one_press_that_installs_the_pinned_one_and_then_asks_to_open_again` in `setup_api.rs`).
- Missing, code: no browser has a pinned download with a published checksum, and macOS has no pinned Herdr Core, so both stay steps by hand.
- Missing, owner: clean-machine runs on Ubuntu and on Windows with WSL2.

#### H07 Signed update packages and verified rollback

- Requires: a signed app update offered as one press that keeps the previous version and rolls back if the new one does not start, and one checker for every installed part.
- Merged: `/v2/updates` with per-agent and apply-all presses and agent programs as rows (`crates/goblinsd/src/updates_api.rs`, `crates/goblins-core/src/updates.rs`, pull requests 94 and 100); the release job signs update bundles with minisign and writes the manifest (`scripts/update-manifest.py`, `scripts/test_update_manifest.py`); an engine rollback in WSL (`apps/desktop/src-tauri/src/wsl-host.sh`, `engine_windows.rs`).
- Added on December 12 by pull request 119 (`feat/h07-updater-rollback`): the plain-Rust crate `apps/desktop/update` (transition, signature check against the configured key, kept previous build, first launch and return, the update record), the Tauri updater plugin behind the Workshop and tray item "Update Code Goblins" (`apps/desktop/src-tauri/src/app_update.rs`), the Unix engine started from the kept build after a failed first launch (`engine_unix.rs`), an automatic agent-update refusal shown on its row in `/v2/updates`, and a release gate step (`update-manifest.py key`) that refuses a placeholder or mismatched update key. Its tests sign with a throwaway key made at run time.
- Added on December 12 by pull request 122 (`feat/h07-update-followups`): `goblinsd stop --when-quiet` and its owner-only route `POST /v2/engine/stop-when-quiet` (`crates/goblins-core/src/engine_stop.rs`, `crates/goblinsd/src/engine_stop_api.rs`), which refuses nothing and stops the engine through its graceful shutdown once no turn, landing, agent operation or install is in flight, checked under the operations lock on each tick; the new Unix shell asks the previous engine to stop this way on its first launch and refreshes when it has gone; `POST /v2/updates/app/report` (owner-only, unknown fields 422, a report about another engine 409), which the Unix shell sends each time it reaches or starts the engine (`apps/desktop/update/src/report.rs`; the engine keeps it in memory only) and which puts the last app update's outcome on the app row of `/v2/updates`; `specs/tla/AppUpdate.tla` models the download, the signature check and its refusal.
- Missing, cloud lane, code: Windows records only a landed package and an answering engine and does not report its update record; the first update away from an engine without the new route cannot stop it or report to it; starter programs are not in versioned folders; an owner's own update command is not run.
- Missing, owner: the updater key pair (the private key and its password as repository secrets, the public key as `TAURI_UPDATER_PUBLIC_KEY` and in `tauri.conf.json` in place of the placeholder), then a signed run of both paths.

#### H08 State backup, recovery and safe uninstall

- Requires: a whole-state snapshot with a tested restore, a clone with a new identity, versioned migrations, scheduled archiving, and an uninstall that keeps unlanded work.
- Merged: `crates/goblins-core/src/backup.rs`, `backup/restore.rs`, `archive.rs`, `uninstall.rs`; `crates/goblins-core/tests/state_backup.rs`, `safe_uninstall.rs`; `goblinsd backup`, `restore` and `uninstall` in `crates/goblinsd/src/main.rs`; chat and CEO-turn archiving (pull request 104).
- Added on December 12: the leftovers of pull request 104 (108); archived chats, turns and quests in Settings with their replies and a confirmed delete by month (114, 116); backup, the restore command and the uninstall plan in Settings (117).
- Missing, code: none known. The uninstall is an app step the owner runs before removing the package; no package script runs it.
- Missing, owner: a clean-machine restore and uninstall.

#### H11 Updated README with actual final application screenshots

- Requires: a README with screenshots of the final application.
- Merged: four screenshots in `docs/screenshots/` and the current README (pull request 96).
- Missing, cloud lane: final screenshots from the release build. The Planned list was corrected in pull request 111.

#### H12 Publish the verified v2.0 release from main on the SIQstack website

- Requires: publication of the verified release from `main` as the website's main installer.
- Merged: nothing for publication; the release workflow stops at a draft.
- Missing: every other gate, then the owner's explicit approval to publish.

### Cloud-lane gaps a session could do without the owner

As of December 12, after pull requests 110 to 122:

- H06: a pinned browser download with a published checksum, and a pinned Herdr Core for macOS.
- H07: the stop and report steps on Windows; versioned folders for starter programs; running an owner's update command.
- H11: the final screenshots once the screens stop changing.

### Acceptance text the merged code contradicts

- Section B says an agent is given work only after it passes the qualification run; `crates/goblins-core/src/integrations/route.rs` gives work after a probe passes, and the README says so.
- D02 asks for the same hits from Redis and from SQLite, but Redis and hybrid retrieval are after 2.0; without Redis the code answers keyword-only (`retrieval_is_keyword_only_and_errorless_without_redis`), so the hits differ.
- Section G asks for task branches that carry the installation's short name; the code names them `goblins/{task_id}`.
- Section G asks for the repository's real default branch; `is_default_branch` treats `main` and `master` as default whatever the repository says.
- Section H asks the installer and updater to offer one press for an out-of-date Herdr Core; the setup route deliberately offers none and tells the owner to update Code Goblins.
- Section A says anything that deletes data runs only after a restorable backup; while Away the code holds such a step for the owner instead, which is stricter.
- B09 calls requests persistent; outside Away they expire after 300 seconds.

## Where things are

The work lives on branch `feat/v2-integration`, pushed; its tip is the commit that carries this text.
`main` is at `5a8ec4f`, the merge of pull request 65, and carries the tag `v2.0.0-2`.
Code Goblins 2.0.0-2 is published on GitHub as a pre-release with installers for Windows, macOS and Linux; the Windows installer is signed by the company, and the release notes say who signed the Mac app.
2.0.0-2 has not yet been installed on a clean computer or run with live agent accounts.
The product page at goblins.siqstack.com installs 2.0.0-2 on all three systems and describes V2 with V2 screenshots, from website pull requests 93 and 94, merged and live; its caption says it is an early pre-release.
Pull requests 51 (backup and uninstall, carrying the retention work of 58), 54 (composer and chat parity) and 62 (the grouped wake) are merged into the integration branch.
Pull requests 55 (root issues) and 56 (scheduled asks) stay open and unreviewed, because their gates moved after 2.0.
Pull request 64 (`wip/owner-cards`) failed its third security review and will not merge; "Decisions of December 10" says why.
Read `AGENTS.md`, `DESIGN.md` and `docs/production-acceptance.md` before changing anything; the acceptance document is the contract.
The contract has 44 gates for 2.0: C02, G02 and G05 are closed and 41 are open, and `scripts/production-preflight.py` expects the same 44.
The 24 gates that moved after 2.0 are A03, A06, A08, B06, B07, B11, C03, C06, C09, D01, D03, D06, D08, D09, E06, E08, E12, E13, F06, H01, H02, H03, H04 and H09.
Four gates stayed and were narrowed: A04, B02 (now Claude Code, Codex and Pi), E05 and E07.
Code already merged for a moved gate stays in the tree and its tests still have to pass; the gate only stops blocking the release.
The gate audit and the remaining-work list further down were written before the trim, so skip their entries for those 24 gates.
The owner's goal is a polished public v2.0: installers on the SIQstack website for Windows through WSL2, macOS and Linux, a README with real screenshots and an update note, with V1 replaced.
The owner's bar for the product: tell the CEO what is wanted, it gets built, and the owner is asked only when needed, always in the chat.
V1 was stopped and uninstalled on December 8 at the owner's request; its source, branches, stashes, records and unlanded work are in Ubuntu WSL in the project folders and the V1 archive, and in a folder named `Code Goblins kept` in the owner's Windows user folder.

## Decisions of December 10

The owner tried 2.0.0-2 and called its first run and Settings a mess.
The owner then said "You should literally just adopt from t3 code", and "It may need to be rebuilt into Rust, but at least the concept and designs and layouts of how things are presented and flows."
So V2 keeps its Rust engine and React app and takes each screen's flow and layout from T3 Code, which is MIT licensed, in the Goblins look; `DESIGN.md` records the changed bullets.
The owner also asked for the main agents first with real logos and the rest behind "More agents", for the app to find or create the projects folder and offer a folder browser instead of a typed path, and for an empty panel to be a centred goblin, one large line and one button.
Asked "should V2 ask before running a command the way T3 does, instead of our own card that keeps failing its security review?", the owner answered "yes".
So the run card of pull request 64 is dropped: an agent asks through its own permission request, the owner picks Allow once, Allow in this chat or Decline, and each chat has one mode, Supervised, Auto-accept edits or Full access.
The sandbox stays on by default, and working outside it is a choice made for one chat.
On T3's settings the owner said "there's a lot of good stuff": every setting gets one plain line, a default for all projects and an override for one, and Settings shows a setting only when the engine or the app acts on it.
The first settings to bring over, after the new Settings page: default agent and model, the permission mode, goblins running at once and memory kept free, Enter or Ctrl+Enter to send, queue or interrupt, text size and chat width, confirmations, and the shortcuts list.
Shown T3's pull requests page on a phone, the owner said "Pull requests and issues page is awesome", then "Use it for the git prs merge trains and issues tile" and "All grouped into git".
So the Git tile becomes four sections under its title menu, Pull requests across all projects, Merge train, Issues and Changes, laid out after T3's page; pull request 73 records it in `DESIGN.md`.

## Work in progress, not yet pushed

Three workers build the owner's December 10 changes, each in its own worktree on a local branch from the integration tip:

- `feat/first-run-setup`: the agents card, with the main agents first, a real logo for every agent and More agents, and the projects card, with new owner-only engine routes that find the projects folder, browse folders, create Projects and start a project; a Windows drive path is accepted under WSL.
- `feat/settings-sections`: Settings in grouped sections with a search field and one section at a time, the setting row with its line and reset, and one shared empty state for every empty panel; web only, and it already carries the logo commit of the branch above.
- `feat/owner-step-cards`: the sign-in, renewed sign-in, elicitation, key and unreadable cards of pull request 64, without the run card; its first commit records the command decision in `DESIGN.md`.

The three were started on one Claude account, stopped when it reached its weekly limit, and were restarted on the second account from their unsaved work.
`docs/settings-rows` holds two `DESIGN.md` commits that the first two branches already carry, so it needs no pull request of its own.
A read-only scoping of the permission modes is done, and settled three points by following T3 and the contract as written.
Plan stays a separate read-only chat mode, as in T3, which keeps B10; a request waits as long as its turn runs instead of 300 seconds, which keeps B09; and the sandbox setting stays separate from the asking mode, with the internal `FullAccess` sandbox value renamed so Full access means only "never asks".
C08 also needs the composer's `!` shell mode, the owner's own command run under the chat's sandbox and recorded, which is not the dropped run card.
The modes start after `feat/owner-step-cards` merges, because they share its decision queue, attention model, Command Center, harness service, application routes, fixture controller and ACP fixture.

## What to do next, in order

1. When each worker reports, check its screenshots against `DESIGN.md` and the owner's notes, scan, push, open its pull request into `feat/v2-integration` and merge it when green.
   Merge `feat/first-run-setup` first, because the settings branch carries its logo commit.
   Then close pull request 64 with a note naming the branch that replaced it.
2. Build the permission modes from the scoping report: three modes per chat, a request from outside the sandbox shown instead of refused, Allow once, Allow in this chat and Decline, and answers that survive a restart; this is where B09, B10 and C08 close.
3. Build the Git tile of pull request 73 after `feat/settings-sections` merges, because that branch changes `git-tile.tsx` and `git-browser.tsx`; it can run beside the permission modes, which touch other files.
4. Bring the first group of T3 settings into the new Settings page, each only once the engine or the app acts on it.
5. Show the owner pictures of the new first run and Settings, then build 2.0.0-3 the way 2.0.0-2 was built; the version lives in `Cargo.toml`, `Cargo.lock`, `apps/desktop/src-tauri/Cargo.toml`, `apps/desktop/src-tauri/Cargo.lock`, `apps/desktop/src-tauri/tauri.conf.json`, `apps/web/package.json`, `apps/web/package-lock.json` and `apps/web/src/ui/help/help-content.ts`.
   Tell the owner exactly what becomes public, and publish only after the owner's yes.
6. Then close the open gates in the order of the audit, skipping the 24 that moved.
7. The stable 2.0 and the installer on the website (H12) need all 44 gates closed; before anything becomes public, tell the owner exactly what it is.

## Waiting on the owner

Seven cloud task cards were offered and never started (A07, B09, C09, A01, B02, B01 and C01); C09 has since moved after 2.0, and B09 is now part of the permission modes.
Three questions were asked and not answered, and are not to be asked again unless the owner raises them: the 35 contract rewordings, the fine or coarse grid for the light wall, and three ideas taken from another open-source control plane.
Two V1 leftovers were kept because they are the only copies of work: the commit bundles in `Code Goblins kept` and the local `no-mistakes` checkout, which has branches on no remote; the owner was told and has not said to delete them.

## How to work here

The owner has two Claude plans; the first reached its weekly limit on December 10 and resets on December 15 at 15:00 UTC, and the work continues on the second.
When one account is out, start new workers on the other; a running worker does not move by itself.
Cloud sessions draw on the same allowances, send no note when they end, and cannot be listed or stopped from a local session.
Give every worker and reviewer an explicit cheaper model; one that inherits the orchestrator's model costs several times more.
Start small workers with tight briefs instead of resuming a worker that carries a large context.
Each engine pull request adds a store module and routes to the same files, so merge related branches as one combined train, not one at a time.
The linux check job takes about 47 minutes on a combined train, and its limit is 60.
Before every push run the range scan, read its count, and push in a separate command.
Every Ubuntu build folder was removed in the cleanup of December 9 and 10, so each worker makes a fresh one.
Ubuntu has about 11 GB of memory: one Rust build or browser suite at a time per worker, and no more than three building workers at once.
The repository's main checkout is on an older branch with uncommitted changes that are not part of this work; leave it alone and work in the worktrees.

## Merged and verified on the integration branch

- Two-machine delivery safety, playbooks with rules that lead every stage, and the checking tier library (not yet wired into task creation).
- The ACP client journals every session update as a typed event, keeps usage per chat, and seeds agents from registry data; a ratchet test blocks new branches on a specific agent.
- The CEO loop: approve or decline a proposal, one coalesced wake for the assigned CEO, and the older workflow scheduler stopped.
- The application shell on live data as the default page, with the old workspace at `#legacy`.
- Settings, Usage and Help as components with a typed contract in `apps/web/src/settings-api.ts`; most of its routes are proposed and not served yet.
- The Windows desktop shell: compiles on Windows, sets up and starts the engine inside WSL2 and was proven on the owner's machine in scratch folders.
- A lean development build profile, and a test that catches lock file entries dropped by npm on Windows.
- The working goblin drawn as stepped frames with a loop for each activity, and the live stream passes the turn's activity to it.
- Shell wiring, merged as `af7604c`: new event kinds in the stream, plan approve and decline, Settings, Usage and Help as tiles, the first run walk in three cards, and the slash menu in the CEO's composer.
  The web checks pass on the merged result; where the engine does not serve a route the tile says "not reported yet" and offers no control.
- Agent install, merged as `39b85bb` with open review findings listed under work in flight.
- The repository rules, merged as `558ca03`: `scripts/test_repo_rules.py` with its records in `scripts/repo-rules.json`, six checks that `scripts/check.sh` runs.
  They are: no em dash, no unrecorded markdown file, and counts that may only go down for process creation, engine sleeps, web timers and comment lines in code.
  A branch that adds to a count fails at merge and must remove what it added; a count that fell lowers its record; only the owner raises one.
  Nine tests in other `scripts/test_*.py` modules error on Windows because they need POSIX calls; the suite passes on Linux, where the checks run.

## Work in flight

CI on the pushed tip `58a33d5` passed the source qualification, with the isolated keyring test running on the runner, and the model checks.
The release validation job failed there because it runs every source check through `scripts/package-dev.sh` on a runner without the keyring test's packages.
`41bb14e` installs them in that job and in the release workflow's engine job, and a repository rule now fails any workflow job that runs the source checks without them.
GitHub's secret scanner still reports a made-up JSON Web Token that an earlier commit carried in a test in `integrations/validate.rs`.
The scanner checks every commit of the pull request, so the made-up token stays flagged in history after the fix until the owner marks that incident as a test value in his GitGuardian dashboard.
The rule that follows: no credential-shaped literal in the source; tests build such values at run time.
The scan before a push and the push are separate commands, so the count is read first; on December 8 a push went out in the same command as a scan that reported six lines, all of them test values.
On December 8 the owner said "Implement all the remaining changes before production release", after being asked whether overlap detection between running goblins belongs in 2.0; it is in section A of the acceptance document.

State for whoever resumes, written on December 9 near 07:00 Central by a session on another account; it is newer than the block below it and supersedes it where they differ.
On December 9 the owner wrote: "continue and compelte all goblin v2 production work from latest ahndoff untill fully released adn running all 2.0 work in the impelmentaiton plan should be done verified and tested", and then "complete all".
That names the release as the goal; it names no merge to `main`, no tag and no deployment approval, so each of those is still asked for at the time, and the tag and the release approvals stay his by hand.
The owner session's steps 3 and 4 are merged, so the list "What to start next" below begins at the shows engine.
CI on `9b36768` was red in three jobs for two causes.
Both desktop jobs failed one test: `record.rs` compiles only on Unix and kept its own copy of the launch fragment after `connection::launched` gained the shell mark; the fix compares against that function and passed in WSL with 76 desktop tests and a clean lint.
The desktop crate is outside the workspace and its Unix-only modules never compile on Windows, so a change under `apps/desktop/src-tauri` is checked in WSL before a push with `wsl_desktop_tests.sh` in the orchestrator's local folder, which prepares the ignored `runtime`, `icons` and offline files the way the desktop workflow does.
The job `linux` passed all 24 suites in Chromium and then failed the copy suite in WebKit: Copy on a finished message put the words on the clipboard and the note "Copied" never showed; Firefox runs after WebKit and was not reached.
The release environment holds every name the release workflow reads, checked by name on December 9: eleven secrets and three settings in `release`, and three settings on the repository.
Four workers run, each on a local branch in its own worktree, none pushed.
`worktree-agent-affd5d90d3f9b7916`, web: the WebKit copy fault, the `/undefined` request in the shell suite, then every browser suite on Linux in Chromium, WebKit and Firefox.
`worktree-agent-aea4928a3bf07c61a`, desktop: links that leave the app through one https-only opener, an Edit menu on macOS, and the microphone on all three platforms.
`worktree-agent-ae3ad3ba36f60323b`, engine: the shows engine, continued from `wip/shows-engine` and building in a local build folder.
`worktree-agent-a82390b218d49167d`, engine: the tier stages that run, then landing and the merge train, continued from `wip/tier-stages` and building in a local build folder.
The worktree `agent-aea95a29ead6f8fe5` is locked by a worker that no longer runs; it holds an uncommitted attempt at the `/undefined` request in two browser suites, which the web worker was told to judge.
Later on December 9 the owner decided four things.
He asked for the command to save his OpenRouter key and was given `wsl -d Ubuntu --cd ~ -e secret-tool store --label=goblins-openrouter service goblins-v2 provider openrouter`, which reads the key at a prompt; `secrets/mod.rs` reads a provider key under exactly those two attributes.
Whether he has saved it is not known: the Linux keyring was locked after that morning's WSL start, and a lookup on a locked keyring raises an unlock window on his screen and waits, so wait for his word before looking.
Nothing in the shell unlocks the Linux keyring, and after the decision below the contract no longer asks that of the Windows launcher.
He wrote "Notifications on by default".
On whether card titles may leave Ubuntu for the Windows shell he wrote "You tell me what the best approach is. I'll go with your recommendation."; the recommendation given to him was to allow it within the design's limits, one engine-written line of at most 120 characters, a tool request shown only as "Asks to run a tool" and nothing while Away, and that is what gets built.
Asked "Shall I write both stable-release changes into the contract: Codex, Gemini CLI and OpenCode marked "not yet qualified", and the Mac installer added after Apple's change?", he answered "Yes...we can qualify open code I think tho".
The contract now says so: B02 qualifies Claude Code, OpenCode and Pi live and shows Codex and Gemini CLI as not yet qualified, and the stable release is published for Windows and Linux with the Mac installer following Apple's change.
What that leaves to build: `release.yml` refuses a stable tag whose Mac identity is not the publisher, so a stable release with no Mac installer and no Mac entry in the update manifest needs a change there and a review; the README and the website must say the Mac version follows; and `catalog/agent-variables.json` has no entry for OpenCode, so a saved provider key signs in Pi only until one is added.
On macOS no agent starts until the macOS sandbox is built, because the engine refuses an unsandboxed launch there, so a Mac pre-release installs and opens and can do no work yet.
He then wrote "Use same open router key" and "Can we remove the Linux key ring".
The first is read as one key saved once for both Pi and OpenCode.
On the second he was told the trade: the engine's own encrypted file has its key beside it, so anything running as him inside Ubuntu can read it, as it can read an unlocked keyring, while the sandbox keeps agents out of both.
Asked "Shall I make that the rule: on Windows, Goblins keeps keys in its own encrypted file and stops using the Linux keyring?", he answered "Perfect."
The contract now says so, and the Windows launcher no longer has a keyring to unlock; holding the file's key under his Windows sign-in is listed for after 2.0.
To build: on WSL the store is the file without a record having to say so, a way to save a key at a hidden prompt without the web app, since the `secret-tool` command he was given saves into the keyring and is withdrawn, and the OpenCode entry in the agent catalog; then the live runs of Pi and OpenCode on a low-cost open model.
His Linux keyring stays installed and unused: it holds one item that could not be identified while locked.
He also wrote "Make sure we have all the other remaining work that needs to be done for the release completed today."
He was told that every gate cannot close in a day: the day's target is the signed pre-release, the stable release as scoped is about a week of continuous work, and everything on the after 2.0 list is about three weeks.
On the context layer he wrote "I don't think it should be a scope change to add Redis. I think we should have the best context layer to start out with." and "I think we should have all of this, buttoned up in the first release."
He was asked which he wants in the first release, the current scope with the Redis context layer or everything on the after 2.0 list, and answered "current scope plus redis context layer and mobile...distributed execution will be 2.1".
The contract and `scripts/production-preflight.py` now hold 64 gates for 2.0: D02 to D06, D08 and D09 and H01 to H04 moved in with the acceptance text they had on December 6, their boxes open, and the two results recorded in the release line for D04 and D06 sit under section D.
The orchestrator's reading, for him to overrule: Redis and the embedding model are used when present and never required, as he was told before he chose; and the items he did not name (the code editor, shared browser profiles, image editing, the delivery extras G03, G07, G08 and G10 to G14, local speech to text and the live multi-machine tests) stay after 2.0.
He was told the estimate grows to about ten days of continuous work for the stable release, mobile needing a real phone in his hand.
He also asked whether JEV is implemented for decision modeling: `decision_model.rs` holds it as an optional classifier, off by default, with a daily call cap, a confidence floor and the built-in rules as the fallback, and gates B06 and B07 are open for what is missing, which is the import of his V1 decide block, seven of V1's eleven classes, and a provider's address written in engine code.
On goblins working in the same files he wrote that "being smart about the exact line or places that you're working" is what a private product does and that "we can have a similar approach with our context layer that we can share if we design correctly".
The orchestrator's reading, for him to overrule: the edit record keeps the lines changed against the base and not only the paths, two goblins in separate sections of one file both continue, the wake is for overlapping lines or a test merge in conflict, and a session's digest and a read tool say who has pending changes where.
The contract's sentences under A say so, and the assignment and overlap worker on `worktree-agent-ad8d25ee1634ccc18` was told.
It is not a shared live buffer: goblins still work in separate worktrees and do not commit, so the comparable form is each worktree's diff against the base.
More workers started that morning, each on a local branch in its own worktree: `worktree-agent-a108bd800d28f8d59` on the release workflow, a stable release without the Mac installer and the pinned Mac entitlement; `worktree-agent-a7dbac20e6e836518` on the key file under WSL, saving a key at a hidden prompt and the catalog entries for OpenCode and Gemini CLI; and `worktree-agent-ad8d25ee1634ccc18` on assignment and overlap.
Merged and pushed that morning: the shows engine (`898d476`), with a security fix round of four mediums and five lows still on `worktree-agent-ae3ad3ba36f60323b`, and the desktop links, Edit menu and microphone (`a037a93`), with a fix round of two highs on `worktree-agent-aea4928a3bf07c61a`: a framed https page opened the system browser with no press on macOS and Linux, and the signed entitlement set was not pinned.
Neither fix round is merged, so nothing goes to `main` before they are.
The release workflow change is merged as `31b4eeb`: `macos-sign` now decides `included` or `absent` before any signing and every later job checks that one output, a stable tag whose Mac certificate is not the company's publishes Windows and Linux alone, and the Mac entitlement is written in the workflow and read back exactly.
Older lines of this document that say such a stable release is refused describe the workflow before that merge.
It has never run and is under a security review, which starts from the worker's own list: where the fact that a stable release already carried the Mac comes from, the draft job running a repository script while it holds the release permission, and the four allowed combinations of pre-release, signer and Mac.
Asked "When CI is green and the open security fix rounds are merged, may I merge pull request 43 into `main` with a merge commit without asking you again?", he answered "Yes, merge then".
That is his word for that one merge under those two conditions; it names no tag and no release approval, which stay his by hand, and no later merge to `main`.
The merge is a merge commit and never a squash, because a gate's evidence must sit on a commit reachable from `main` and the results recorded so far are on this branch's own commits.
He also wrote "Make sure you're closing gates and contracts as they come, and that they're useful contracts, and that you're not wasting your time. I want everything completed as soon as everything is verified."
A read-only audit of all 64 gates was started for that: it drafts the evidence line of every gate that can close once the branch is on `main` and names the acceptance sentences too vague to verify, with a rewording for him to accept or not.
On the decision model he wrote "make sure that is released in V2 and it's easy control. Whether that's through settings or through the CEO or connected to OpenRouter, enabled through OpenRouter essentially, or Pi or whatever"; a design pass for it, one for the Redis context layer and one for mobile were started, none of which builds anything.
A read-only audit of all 64 gates at `a037a93` counted 4 closed, 4 that close once the branch is on `main` (D03, D04, D06 and D08, whose live Redis results exist), 5 that are one test or one recorded run away (A02, B10, D05, E02 and G04), 10 that need live proof, 36 partly built and 5 not started.
A pull request run tests GitHub's merge commit and not the branch's own, so an evidence line is recorded from a run started by dispatch on the branch, or from a run on `main` after the merge.
The audit named acceptance text that no test could meet or that repeated another gate; the owner was shown each rewording with three defaults for the phone (Tailscale required, the phone as his own phone across every project, and terminal typing and approvals allowed from it) and asked "Shall I apply those contract rewordings and build mobile with those three defaults?", and answered "Yes, go ahead".
The rewordings are in the contract: E03 is a recorded review against `DESIGN.md`, D02 says what a hit carries, the recall test has a recorded floor and bound, a root issue is a failure that recurs in two quests, Send now is only for an agent that takes input during a turn, G09, A07 and E09 no longer repeat F05, section B and C03, and B06 names the eleven classes.
The shell suite's request for `/undefined` came back in CI on `a037a93`, as an image request from the page, and stops every later browser suite from running, so it is what keeps CI red.
On the phone he confirmed the design's direction: "Mobile is a PWA, just like we had in V1, well, similar, connects over Tailscale mesh network."
On the Browser tile he wrote that it "should look like a slim browser" with "its little URL tab at the top", "like its own window that gets tiled in"; that with a local site of the project open "you can literally like talk in the chat and then update the browser on the right hand side"; and that with several local sites running the empty tile could show "little cards" with "the Goblin Crew of the website name or project" and "the preview of like the main just screen".
`DESIGN.md` and gate E07 say so now, and the section "Design for the Browser tile" is being extended for it before its engine half is built; the web half that is merged draws the address in the title line and has no cards.
He then wrote "We want a universal native browser like Claude code", and, told that this means one Chromium of our own beside the engine shown live in the tile because the shell's system webviews differ on each platform, "Yes, exactly. We want to ship our own Chromium, do it that exact way. It should keep your sign-ins."
So gate E06 is in 2.0 and the contract has 65 gates: a profile per project that keeps his sign-ins, a goblin acting on a site only after he allows it, and no goblin ever handed a cookie or the profile's files; the connector's own tools that write cookies and storage to a file must be kept from goblins by the engine's allowlist.
He was told that live editing beside the chat is the project's own dev server pushing changes to the open page, that the preview must be the server running from the quest's own worktree, and that the engine reloads only a site with no such server.
In the same message he wrote "Goblin should be able to have full computer use with permission"; the contract says control of the owner's whole desktop is after 2.0, and he was asked whether he means desktop applications beyond the browser before that line changes, so it has not changed.
Shown the computer use design and asked "Do you want only the goblin's own screen in 2.0, or also control of your own Windows apps with approval per app?", with the recommendation of the screen in 2.0 and his own applications first in 2.1, he answered "Go with your recommendation, keep working".
The contract says so: gates E12 and E13 are in 2.0, which makes 67, and control of his own applications is named first for 2.1.
A probe on his machine with the sandbox's base mounts showed that a program inside cannot start a Windows program: WSL's interop interpreter `/init` is not mounted there and the registration carries no fixed-binary flag, so the exec fails; `wsl_interop_probe.sh` beside the other scripts repeats it, and step 2 of the design makes it a test.
At 22:49 UTC on December 9 (after the block dated 17:10 below, whose hour was written an hour ahead), written near the end of the weekly allowance; it is newer than everything below.
What is running: one worker on `wip/train-1` (pull request 63), building in the Ubuntu build folder `goblins-target-a`, and one local session preparing the website pull request; both report to the orchestrator session when they end.
Five cloud sessions the owner started (pull requests 51, 54, 55, 56 and the branch `wip/playbook-editing`) send no note when they end, so they are checked only by reading their pull requests, and none is reviewed yet.
The security review of pull request 64 (`wip/owner-cards` at `63b3732`) came back as a fail with one high, three medium and six low findings, from reading the code only; the press gate, the exec path, the authority checks and the web readers were found sound.
High: when the folder of a run request is a worktree the asking agent can write, the command the owner reads does not decide what runs, because the files it runs (a test script, a planted module, a build wrapper) are the agent's and can change after the card is shown.
The fix for it: refuse a folder the asker can write, show the absolute path of the program and refuse one inside an agent-writable folder, and drop relative entries from the search path.
Medium: a run's output goes back to the asker with only cosmetic redaction, so it can carry a credential split into short words.
The fix for it: the lines stay on the card for the owner and reach the asker only when the owner chooses that on the card, and a terminal screen never goes back.
Medium: a key asked for by variable name is delivered to every agent of the project, and the asker names the slot.
The fix for it: an engine-written line saying who receives the value, delivery scoped to the asker, a refusal of well-known credential names, and a correction of the claim in `docs/capabilities.md` that the value never reaches a goblin.
Medium: look-alike letters pass the text check, so two different commands can draw the same; the fix is to refuse characters outside ASCII in the command and the folder.
Low: the folder is not checked again at the press.
Low: a clean exit does not kill the process group, and a dropped connection leaves a card running.
Low: the typing path inherits a different environment, and an uncertain typed run can still launch later.
Low: the caps are per conversation only, and the client refuses a list over 64 cards.
Low: the agent's own words are drawn without saying whose they are.
Low: the CEO wake migration takes an index that the integration branch and `wip/web-routes` also take, so the last to merge re-appends its migration.
Two more changes are owed on the same pull request.
The claim that the protocol has no message asking for a code was wrong: the pinned schema crate defines elicitation, a request from an agent for input by form or by web address, and the engine does not handle it yet, so an agent's request for a sign-in code should arrive as a card with a field.
A run's result should resume the asking goblin's own session at its next safe point, with the CEO only told that it happened, instead of the CEO relaying it.
No fix round has started, because a build needs disk space that is not there.
The owner's system drive had under 2 GB free on this evening's check.
The Ubuntu disk file is 348 GB and holds 309 GB: about 135 GB of it is this work's build folders (`goblins-target-*` and `goblins-verify` in the Ubuntu home), of which only `goblins-target-a` was in use, and 127 GB is an unrelated folder of the owner's.
The second drive letter is a virtual disk whose file sits on the system drive, so moving anything to it frees nothing.
Deleting inside Ubuntu gives no space back to Windows until Ubuntu is shut down and its disk file is compacted from an administrator window, which stops every running worker.
The owner was shown the numbers and asked whether to delete the finished build folders and the Windows caches; nothing is deleted until he says so, and no worker that builds starts before there is room.
He answered "Yes, do 1 to 3": the Windows caches and every build folder in the Ubuntu home (`goblins-target-*` and `goblins-verify`) were deleted, which took Ubuntu from 309 GB to 176 GB used and the system drive from 1.9 GB to 13 GB free.
Ubuntu was trimmed and shut down, but the compaction of its disk file has not run: the administrator prompt was cancelled or timed out, and it is raised again only on his word.
Until it runs the file keeps its size and new builds reuse the freed space inside it; the compaction itself shuts Ubuntu down, so no build should be running when he accepts it.
Every worker now needs a fresh build folder.
Pull request 63 is at `3fc2518` with all eight branches and every local check passed; it merges when its GitHub checks pass.
The website pull request is open in the website repository as number 93, for the owner to approve; it is not merged or deployed.
The weekly allowance stood at 94 percent at 23:15 UTC with six days to the reset and no usage credits, so no new worker is started.
The fix round for pull request 64, the elicitation card and the second pre-release wait for the reset or for his word on credits.
Pull request 63 then merged into the integration branch as `343a5a6`, after its linux check job's limit was raised from forty to sixty minutes because the combined tests pass in about forty-seven; pull requests 49, 47, 50, 57, 60 and 61 closed as merged with it.
The next step is the pull request from the integration branch to `main`, opened right after this line was written; merging it, the version change to `2.0.0-2`, the tag and the second pre-release have not started.
That pull request is number 65, and it is not merged: in its release validation job two tests in `crates/goblinsd/tests/screen_routes.rs` failed on a wait that ran out, after passing twice on pull request 63.
They are `test_releasing_or_closing_lets_go_of_every_held_key_and_button` and `test_a_failed_lift_ends_the_screen_instead_of_handing_back_held_keys`; they depend on timing and need a fix, not a re-run.
The five cloud pull requests (51, 54, 55, 56 and 62) are still drafts with no review.
The weekly allowance stood at 98 percent early on December 10 UTC, with the cloud sessions still drawing on it, so the orchestrator session stopped there.
On the owner's word the disk was cleaned: the Ubuntu disk file was compacted, and the old build folders, the engine checkout in the Ubuntu home and the V1 gate tooling were removed or were being removed, together with the second drive letter and its backing file.
`NM_HOME` is no longer set, and every worker needs a fresh build folder.
The owner was told that the product is not yet usable as his daily tool, with 4 of 68 gates closed in the audit below, and was asked whether to cut the 2.0 scope down to the CEO pane tried on one real project.
He answered "Keep full 2.0 list", so every 2.0 gate in the acceptance document stays in scope and nothing is cut.
Minutes later he revised that answer: "Again, maybe we don't cut down right to just the CEO pane. I think the whole app will function. I think there's definitely a lot of features that may not be utilized, but I think the core engine and all of that is critical, not just the CEO pane itself. So revise and clean up those production gates. I think there are way too many. I would agree. I think we went way over the top. So trim the fat."
So the engine and the whole app stay, and the gate list is to be trimmed.
A trim from 68 gates to 44 was proposed to him; he answered "yes", and it is applied in `docs/production-acceptance.md`.
Staying in 2.0 beside the four closed gates: A01, A02, A04, A05, A07, B01, B02, B03, B04, B05, B08, B09, B10, C01, C04, C05, C07, C08, D02, D04, D05, D07, E01, E02, E03, E05, E07, E09, E10, E11, G01, G04, G06, G09, H05, H06, H07, H08, H11 and H12.
Moved after 2.0: A03, A06, A08, B06, B07, B11, C03, C06, C09, D01, D03, D06, D08, D09, E06, E08, E12, E13, F06, H01, H02, H03, H04 and H09.
Narrowed while staying: A04 to stages that start from their predecessors' verified head, B02 to the three agents he uses (Claude Code, Codex and Pi), E05 to reading and commenting on a diff, and E07 to the live preview of a local site.
Code already merged for a gate that moves out stays in the tree and its tests still have to pass; the gate only stops blocking the release.
Moving B11 out leaves goblins on the machine's own network, which the review of pull request 64 used in its escalation path; he was told so.
The second drive letter is gone: he ran the removal himself, and the system drive then had 368 GB free.
Near 17:10 Central on December 9 the pre-release `v2.0.0-1` was published on GitHub as a pre-release, on the owner's word.
Told that the draft had to stay a draft because its Mac app is signed under a person's name, and that nothing was on the website, he wrote: "I don't care if it's under a different name. Or if it's signed under a person's name, that's fine for now. fix any remaining owkr".
So a pre-release whose Mac app is signed by a person may be published until he says otherwise; its notes now say who signed the Mac app instead of "Do not publish", and the release workflow still writes the old sentence, which is edited at publishing or changed in the workflow.
The stable 2.0 and the installer on the website are still not done: the stable build needs every gate closed, and the website lives in another repository, where a page for the pre-release is prepared as a pull request for him to approve before it goes live.
The fresh orchestrator session that was started did not run: the app asked the owner to trust its folder first, and he had not yet; until he does, work continues from the old session, sparingly.
The run, sign-in and key cards are draft pull request 64 (`wip/owner-cards` at `63b3732`), with a security review running; its terminal sign-in stays the sandboxed login session and is not a run request, because a run request runs as the owner outside the sandbox.
Near 16:25 Central on December 9, one change to the state below: everything reviewed and ready goes through a single pull request, 63 (`wip/train-1`), because each engine branch merged alone made the others stop merging.
Its worker first combined the web routes, the context layer, the phone engine and the goblin screen (tip `bab8982`, 29 owner routes denied to a phone and listed in the pull request), and was then told to merge the integration tip, the landing train (`wip/landing-train` at `b092ff2`), accounts and usage (`wip/accounts-usage` at `6073d01`) and the README with What's New (`wip/readme-whats-new` at `1c1c010`) into the same branch, to make the web's usage reader accept a reply without `used_ratio`, and to add the Away report's line for `revised_proposal`.
When pull request 63 is green, merge it and close 49, 47, 50, 57, 60 and 61 as carried by it; then open the pull request from `feat/v2-integration` into `main`.
State near 16:00 Central on December 9, written at 91 percent of the weekly allowance for a fresh session to continue from; it is newer than everything below it in this section.
Start a new session from this file instead of continuing the one that wrote it: that session's context had passed 790,000 tokens and each wake of it cost about a quarter of a percent of the week, which was most of the spend in its last two hours.
Give every worker and reviewer an explicit cheaper model; they inherit the orchestrator's otherwise.
The owner's standing words, all quoted further down: merge complete, reviewed, green work without asking; tag pre-releases of finished work; publish the stable 2.0 when the gate check passes, saying first what becomes public; never publish a pre-release draft whose notes forbid it.
On `main`: `ca59b55`, tagged `v2.0.0-1`, with the signed draft release; the owner has the install steps and has not yet reported a run.
On `feat/v2-integration` and not yet on `main`: the merge train list (46), the clock and load fixes (59), the decision model screens (45) and engine (53), and the context layer through design step 5 (48), plus the design sentence for run cards.
The next step for those is one pull request from `feat/v2-integration` into `main`, its checks, a merge, `main`'s own two runs, and then the tag `v2.0.0-2` after the version is changed in eight places (`Cargo.toml`, `apps/desktop/src-tauri/Cargo.toml` and `tauri.conf.json`, `apps/web/package.json` and its lock file, `apps/web/src/ui/help/help-content.ts`, and both `Cargo.lock` files) and the What's New entry and README list are brought up to what that build holds.
Open pull requests into `feat/v2-integration`:
49 `wip/web-routes` at `60e3ecf`, 47 `wip/phone-engine` at `3cd49d0` and 50 `wip/goblin-screen` at `f9970db` each had their fix rounds and no longer merge cleanly alone; a worker is combining them, with the context layer, on `wip/train-1` and opens one draft pull request, classifying every owner route the phone's table has not seen as denied to a phone and listing them. Merge that one pull request when it is green and close 49, 47 and 50 as carried by it.
57 `wip/landing-train`: follow-up done (`b62ab44`), the web now reads the merge hold (`9576d41`), and a worker is adding the `updating` state to the web reader, refusing hidden characters in a hold's reason, and merging the integration tip again to fix `TaskClass::Deep` in `tests/delivery_policy.rs`, which the decision model's eleven classes broke; merge it when green.
60 `wip/accounts-usage` at `6073d01`: fix round done (a saved key reaches only the first account, a full-access turn charges no account, account names lowercase, no invented `used_ratio`, a link file per account); still to do on the web side, the usage reader in `apps/web/src/settings-api.ts` near line 146 requires `used_ratio`, which the engine no longer sends, so make it optional and draw the limit and its reset.
61 `wip/readme-whats-new` at `1c1c010`: the README checked against `origin/main` and What's New opening once per release; merged by hand with the integration tip; merge it when green.
58 `wip/retention` at `b8b83eb`: not reviewed; it deletes and archives data and needs a full security review first, and its snapshot and restore overlap pull request 51.
51 `wip/backup-uninstall`, 54 `wip/v1-parity-web`, 55 `wip/root-issues`, 56 `wip/scheduled-asks` and the playbook editing session are cloud sessions' work, none reviewed; seven more cloud cards were proposed and wait for the owner's click (task takeover, lasting permissions, conversation search, shared rules and skills, agent qualification, connectors from the registry, AG-UI conformance).
A worker builds run cards and the cards for an agent's sign-in, a missing key and an expired sign-in on `wip/owner-cards` and opens its own draft pull request; the run request is a command an agent asked for, run as the owner, so it needs a security review before it merges.
Small things owed: a line in the web's Away report for the act kind `revised_proposal`; the Windows gaps the README names (`gh` not installed by setup, `goblinsd` not on the path inside Ubuntu, the OpenRouter key linking to Pi only when its probe asks); context design steps 6 to 8; the product tester's own copy of the head.
Questions the owner was asked and has not answered, which must not be asked again unless he raises them: whether to apply the audit's 35 contract rewordings; the fine or the coarse grid for the light theme's wall (the proofs are on `worktree-agent-a9df81aea334f6e73` at `5291d75`, not pushed); whether `v2.0.0-2` may be tagged without asking (his later "complete all remaining work and publish" is read as covering it); and whether to add three ideas from another open source project he pointed at: a look-only scope for a paired phone in 2.0, and an undo for one turn and a frame budget after 2.0.
He also named the three agents he will use, Codex, Claude on his subscription and Pi with an OpenRouter key, so Codex qualifies on his machine once the qualification run exists and he has signed in.
Two scratch worktrees outside the repository, one for hand merges on branch `wip/readme-whats-new` and one for the release fix, can be removed.
Near 15:35 Central on December 9 the first signed pre-release was built: the tag `v2.0.0-1` was moved to `ca59b55` on the owner's yes, release run `48402335424` passed every job with its five signing steps approved for that run, and a draft release "Code Goblins 2.0.0-1" holds twelve files: the signed Windows MSI, the notarised Mac disk image and app archive, the Debian package, their update signatures, `preview.json` and `SHA256SUMS`.
The draft is not published and must not be: its own notes say so, because the Mac app is signed under a person's name.
The MSI's SHA-256 is `718be72c638a47e797ffc2f6731d4fc9c37cc2822416cae732f34ae929585751`.
The owner was given the steps to install it from the draft; that install is the first run of any installer on a real machine, and what it shows decides what goes into `v2.0.0-2`.
Merged into the integration branch since the tag: 46 (merge train list), 59 (clock and load fixes) and 45 (decision model screens, with the hand merge); none of them is in the first build.
Fix rounds pushed and on their checks: 49 (web routes, `60e3ecf`), 57 (landing train, `b62ab44`), 53 (decision model engine, `cc4102d`, with a deterministic test), 48 (context layer second round and design step 5, `140ad99`), 47 (phone engine, `3cd49d0`), 50 (goblin screen second round, `3058061`, with a fix for a Mac build error and a lint in progress), 60 (accounts and usage, fix round in progress), 61 (README and What's New, `7c7ed15`).
Still to do on these: after 49 merges, add a line to the web's Away report for the new act kind `revised_proposal`; classify the web routes as denied in the phone's route table when 47 and 49 meet; give the phone and screen fixtures' shapes to the web workers that build their tiles.
The README worker found three gaps the first build has on Windows: setup does not install `gh`, which Ship and Merge need; `goblinsd` is not on the path inside Ubuntu, so a key is saved in Settings; and the OpenRouter key links to Pi only when Pi's probe asks for a sign-in.
Near 14:55 Central on December 9 the owner wrote "continue and complete all remaining work and publihs".
It is read as: keep building and merging until every 2.0 gate is closed, tag the pre-releases that carry finished work without asking each time, and publish the stable 2.0 release when the gate check passes; it is not read as publishing a pre-release draft whose own notes say not to (the workflow writes "Do not publish this pre-release" when its Mac app is signed under a person's name), and he was told this reading.
Whoever publishes says first, in the conversation, exactly which release and files are about to become public.
Pull request 53's Linux job failed on one test of the decision model that assumed an order between an ask and a settings change with nothing holding that order; a fresh worker is making it deterministic with a test-only pause point and pushes to `wip/decision-model-engine`.
Near 14:45 Central on December 9 the owner said what the product must feel like: "it's as easy as I tell the CEO what I want. It's a software factory. He gets it done. He builds it. He only asks me when he needs me or for verification or review of a plan or some kind.", and of sign-in, "Ideally, everything's through the chat, right?"
He plans to use Codex, Claude on his subscription, and Pi with an OpenRouter key, and wants every agent served and installed over the protocol "so it's universal".
Asked about commands he must run himself, he was shown this recommendation and answered "Yes, build it": a run card runs a command that needs no typing inside the card, showing its last lines and then how it ended; a command that needs typing opens a terminal tile beside the conversation, which closes by itself on a clean end and stays open on a failure; the card keeps the command, where it ran and how it ended.
`DESIGN.md` says so now, in the Command Center paragraph.
A worker builds it with the other missing cards, the ones for an agent's sign-in, a missing key and an expired sign-in, on `wip/owner-cards`, started from `origin/wip/decision-model-web` because pull request 45 changes the same card queue.
A second worker writes the README and an in-app What's New for the pre-release on `wip/readme-whats-new`, with every claim checked against `origin/main`; the What's New screen ships in the build after the first.
He was told what the first build holds and lacks, and that the eight cloud cards start only on his click; he started playbook editing (`wip/playbook-editing`), and seven still waited.
Near 14:25 Central on December 9: pull request 52 merged into `main` as `ca59b55` after its five checks passed, and `main`'s own two runs on it were started.
Asked "Shall I move the `v2.0.0-1` tag to the fixed commit once `main` is green?", the owner answered "yes complete all remaining work": the tag `v2.0.0-1` is deleted on the remote and pushed again on `ca59b55` once both of `main`'s runs on it are green, and the release steps are approved as before; that covers this one move of this one tag.
The first release run finished its other signing steps with the owner's approval: the engine manifest signed, and the macOS signing step was approved and running.
The allowance stood at 79 percent, rising about ten points an hour; reviews now run on a cheaper model than the orchestrator's.
Pull request 45 now holds the decision model screens' last round and a hand merge of the integration tip (`53db944`): eleven files resolved keeping both card kinds, 2,863 unit tests, type check and build passing locally; merge it when its checks are green.
Two fresh workers, each from a short brief, took the fix round for the web routes (pushing to `wip/web-routes`, a local build folder) and the follow-up for the landing train (pushing to `wip/landing-train`, a local build folder); each pushes after a clean scan and does not watch the checks.
State near 14:05 Central on December 9, newer than everything below it in this section.
The weekly allowance stood at 76 percent used, up from 51 percent seventy five minutes earlier; most of that rise was the orchestrator's own session, whose context had grown past half a million tokens and is read again on every wake, so the next session should start fresh from this file rather than continue that one.
The owner was told at 75 percent as promised; no new work starts until what is open has landed, and the seven cloud cards that were proposed and not started should stay unstarted until the allowance resets on December 16.
The tag `v2.0.0-1` was pushed on `1012dcb` after `main`'s two runs passed, and the release run `48387163215` failed at "Sign the Windows program": the three Azure names arrived empty, because a called workflow gets an environment secret only when its caller passes it by name.
Nothing was signed for Windows and no release was drafted; the engine manifest signing step, approved in the same run, passed, and the macOS build was still queued.
Pull request 52 into `main` (`fix/release-signing-secrets`, commit `db6e9e4`) passes the three secrets by name and adds a repository rule that fails when a called workflow reads a secret its caller does not pass; it is merged when its checks are green.
The fixed build then needs a tag, and the owner was asked whether to move `v2.0.0-1` to the fixed commit (recommended, since nothing was released under it) or to use `v2.0.0-2`, which means changing the version in eight files; do neither without his word.
Open draft pull requests into `feat/v2-integration`, with the state of each:
45 `wip/decision-model-web`: reviewed and verified, on a last small round (provider id in the confirm, Turn off after a remount, the worst case a day field).
46 `wip/merge-train-web` at `1b7137c`: reviewed, verified, follow-ups done; merge it when its checks are green.
47 `wip/phone-engine`: reviewed (3 medium, 8 low), on its fix round; it conflicts with the integration tip until the worker merges it.
48 `wip/context-layer` at `60a894a`: on a second fix round (a split secret, unscrubbed error replies, unquoted list and search replies, a failed pack build that resume skipped); steps 5 to 8 of its design are not built and wait for the allowance.
49 `wip/web-routes` at `613b542`: plan revise, file save with history and notes, and upload storage, all checks green; passing an upload to an agent's prompt is not built.
Its security review found nothing critical or high, and its fix round was not sent, to save the allowance; give this list to a fresh worker.
Medium: the file save refuses a `.git` path part by name only (`projects.rs` near 356), so on a project under `/mnt/c` the short name `GIT~1`, a trailing dot or space, or a stream suffix reaches `.git/config`, which then runs programs at the next git call; compare the device and inode of every opened folder and of the target with the repository's git folders, and refuse a part with a colon, a trailing dot or space, or a short-name form.
Medium: history is split on bytes git allows inside a subject or an author (`projects.rs` near 367 to 385 and 933), so a goblin's commit can forge rows, or the header above a diff, or break the whole view; use NUL-separated output and parse by position, and do not let one bad or oversized entry fail the list.
Low: the idle-session check runs once and matches a session's folder exactly, so a session started during a save or in a subfolder is missed; approve and decline skip the staleness check when `revision` is left out, which must become required before a phone can approve; checks are not marked stale when the folder sync after the rename fails or the engine stops before the loop; a staged `.goblins-save-` file survives a crash; a review note's path is not validated as a relative path; revise skips the Away guard; an upload's name may hold bidi and zero-width characters, orphaned upload files escape the quota, and the write runs on an async worker under a lock.
The reviewer would deny every one of these routes to a paired phone; classify them so in the phone's route table when both branches meet.
50 `wip/goblin-screen` at `17aac10`: on a second fix round (a wedged screen that nothing ends, the picture qualification's served check, evicted records that could run again, the display check read once).
53 `wip/decision-model-engine` at `3e94413`: on a follow-up round (the CEO's switch needs a word for on or off and refuses a negation or a question, eight low items); its settings window now carries `worst_case_per_day` and `is_spend_bounded`.
57 `wip/landing-train` at `7f87a0e`: fix round done and verified with nothing critical or high; only its tip builds, and the product tester's own copy of the head is not built.
Its verification left a follow-up that was not sent, to save the allowance; give it to a fresh worker with this list rather than resuming the old one.
Medium: failures that are not returns no longer count toward the CEO's lock, so nothing bounds how often the CEO retries a landing a goblin can make fail (`landing.rs` near 752); cap those too, and treat rows stored before the `returned` flag as counting.
Medium: the gate-input check still misses files a test runner discovers in a directory, ignored manifests and shims (`.npmrc`, `.cargo/config.toml`, `node_modules/.bin`), a nested `.cargo/`, test runner configuration files and a renamed build script, and the refusal sentence and `docs/operations.md` do not say so; count the ignored manifests and nested folders, and say plainly what is not counted.
Low: the model's invariant for a merge onto another base reduces to "verified" and checks nothing about the report (`specs/tla/MergeTrain.tla` near 159 and 256); the precheck calls a tracked file that the tip replaces with a directory "in the way" and returns the task to a worker who cannot fix it (`train.rs` near 216); conflict markers are checked only while the merge is unfinished; when the entry has no recorded base the wake says "merged on the verified head".
46 merged into the integration branch as `312a2fe` after all eleven checks passed.
59 `wip/reliability-fixes` at `ced9fec`: the agent retry probe on the store's clock, no `PATH` search for profiles a request does not name, goblin naming from a trigger-kept table, and the Herdr timeout test; not security reviewed, and it needs none beyond a read of its migration.
58 `wip/retention` at `b8b83eb`: steps 3 to 10 of the retention design (measuring, a bounded clearing pass, archiving settled quests, vacuum, disk levels, shared caches per project, snapshot and restore, the web's storage lines); it deletes and archives data and replaces four delete-forbidding triggers, so it needs a full security review before it merges, starting with `housekeeping.rs`, the archive's row removal, and the shared caches that every goblin of a project can write.
Its snapshot and restore overlap the cloud session's backup and uninstall on pull request 51; keep one, and settle which when both are reviewed.
51, 54, 55 and 56 are the cloud sessions' pull requests (`wip/backup-uninstall`, `wip/v1-parity-web`, `wip/root-issues`, `wip/scheduled-asks`); none has been reviewed, and each needs a security review before it merges.
Three more workers had not reported: the reliability fixes (`worktree-agent-a88b8c652048cfde4`, four commits, in final checks), accounts and usage (`wip/accounts-usage`), and retention with storage limits (`wip/retention`, committing step by step).
The design proofs are on `worktree-agent-a9df81aea334f6e73` at `5291d75`, not pushed: the light theme's wall drawn in characters, a still character field while a show's picture loads, and one row for every two-way setting; the owner was shown the pictures and asked to pick the fine or the coarse grid, and `DESIGN.md` changes only on his answer, to "The light theme shows the same scenes as a still drawing in small characters, in one ink on the canvas, drawn by a script from the same pixel art."
The two web pull requests 45 and 46 change the same eleven files, so the second to merge is resolved by hand, keeping both sides; a scratch worktree for that is at a local folder, and the release fix was made in a local folder.
Near 13:10 Central on December 9, pull request 44 merged into `main` as `1012dcb`, a merge commit with parents `b22bc66` and `b69bcd0` whose tree equals the checked tip's; all eleven checks had passed on `b69bcd0`.
The tag `v2.0.0-1` goes on `1012dcb` once `main`'s own two runs on it are green, because the question the owner answered named "once `main` is green"; the app version on `main` is `2.0.0-1`, no release exists yet, and the `release` environment takes `v*` tags.
The owner then wrote "keep runnign until all work is complete", and "when work is compelte you hav my go to merge to main and contineu with next workers keep moving until all v2 production requirments are satisified".
It is read as: each piece of work that is complete, reviewed and green on its pull request is merged to `main` through the integration branch without asking, and the next workers start without asking, until every 2.0 gate is closed; it names no tag after `v2.0.0-1` and no publishing of a release, so those still need his word at the time.
A second batch of four cloud sessions was requested, on the same terms as the first: moving a stalled task to another agent for A07 (`wip/task-takeover`), permission requests that persist for B09 (`wip/lasting-permissions`), conversation search for C09 (`wip/conversation-search`), and shared rules and skills with lean sessions for A01 (`wip/shared-rules-skills`).
A read-only audit of every open gate against the tree of `1012dcb` is running, to replace the December 8 audits for planning; its list of unplanned work is what the next workers are started from.
Both web pull requests are in fix rounds after their security reviews, which found nothing critical or high: 45 (two medium: Settings not refreshed after a card is applied, and a confirm line that could name a renamed project) and 46 (three medium: one 404 hiding every train for the session, a read error dropping a project's waiting landings from the count, and a goblin's quest title used as a desktop notification's title).
The engine worker for the decision model was told three more things from that review: the ceiling write takes the settings revision, a card's digest must cover the settings revision so an older card cannot grant a revoked project again, and only a missing route or a quest with no route may answer 404.
Later on December 9, after the owner wrote "i just turned it off in settings continue" about Remote Control: the app accepted cloud sessions, and four were requested, each cut from `origin/feat/v2-integration` and told to return one draft pull request into `feat/v2-integration`.
They are composer and chat parity with V1 on the web (`wip/v1-parity-web`), scheduled asks and recurring work for A06 (`wip/scheduled-asks`), root-issue detection and filing for A08 (`wip/root-issues`), and backup, recovery and safe uninstall for H08 (`wip/backup-uninstall`).
A cloud session sends no note when it ends, so its result is read from its pull request; none of the four may push to `feat/v2-integration` or `main`.
The weekly allowance stood at 51 percent used when they started.
Two web workers finished and their branches are pushed for GitHub's checks as draft pull requests into `feat/v2-integration`, each with a security review running: 45 is the decision model's Settings section, its Command Center cards and the quest's route (`wip/decision-model-web`, tip `65fbf24`), and 46 is the merge train in the Command Center (`wip/merge-train-web`, tip `5f19ba5`).
Both were verified against the fixture controller only, both change the same shared web files (the card queue, the fixture controller, the feature driver and map, `package.json`), so the second to merge needs its conflicts resolved by hand, keeping both sides.
The decision model's web side shows no worst-case money a day yet, because the engine's fix round has not fixed that field's name; it is one optional field on the cap row when it lands.
The merge train worker measured the wall's contrast near the foot of the right-hand tiles below 4.5:1 for rows that already exist (2.14:1 at worst in the Quests tile); that is a finding for the E03 design review, not changed by its branch.
The landing train's engine branch (`worktree-agent-a59dbd1cae92ced29`) had its security review, 0 critical, 0 high, 4 medium and 7 low, and is in its fix round: a git failure that is not a conflict must not be blamed on the worker, reasons are cleaned where they are stored, the refusal for a task that changed its own gate must hold for a gate started through `cargo`, `npm` or a shell, and the adversary must differ from the implementer.
Near 14:15 on December 9: told of the allowance and asked whether to turn on usage credits or pace the work, the owner answered "I approve continue building all now use the cloud", and of hosted sessions "I do like it in 2.1"; so work continues at full pace, the allowance may run out, and places to run stays in 2.1.
The app again refused a cloud session while he is on Remote Control, so two more workers started locally with a different way of checking: each builds little on this machine, pushes its own `wip/` branch after the scan, and opens one draft pull request into `feat/v2-integration` so GitHub runs the full suite; they are `af4ec92c2d9620566` (the routes the web already calls, branch `wip/web-routes`, a local build folder) and `aabea1e8da9039a88` (accounts and usage, `wip/accounts-usage`, `-j`).
Near 14:00 on December 9, three things the next session must know first.
The plan's weekly allowance is the nearest wall, not the machine: it stood at 27 percent used that morning and 49 percent by early afternoon with ten to twelve workers running, it resets on December 16, and usage credits are off, so at that pace all work stops within a day; pace the workers to the allowance and tell the owner before starting more.
Asked "Shall I push the `v2.0.0-1` tag and approve the release steps myself once `main` is green, or keep those two yours by hand?" the owner answered "Yes" and then "You approve": for that pre-release only, the orchestrator pushes the tag on the merge commit of pull request 44 and approves the release environment's steps; publishing the draft release and any later tag need his word again.
He wrote "Use the cloud!!" for moving independent pieces to cloud sessions, but the app refuses to start one while he works over Remote Control; two briefs were ready (the routes the web already calls, and accounts and usage), each to return one draft pull request into `feat/v2-integration`, which runs the checks on GitHub's machines because the workflows run on every pull request.
For 2.1, places to run: he asked how a provider's hosted sessions could use the subscriptions already signed in, with no extra key, and stay universal. What the documentation says, read that day: Claude Code starts a hosted session with `claude --cloud "<task>"` from the current repository's branch on GitHub, it counts toward the same plan limits with no charge for the machine, it needs the subscription sign-in and not an API key, and no command lists sessions or reads their status or result; for Codex a start from the command line is not documented and cloud work shares the plan's allowance and may use more of it; and the Agent Client Protocol has an active proposal for a remote transport over streamable HTTP and WebSocket that is not in the stable specification. The design direction given to him: one contract for every provider, a branch in and a branch back through the same checks, with each provider's start and status commands kept as catalog data, and a paired machine of his own as the way that needs no provider feature.
Near 13:00 on December 9 the owner wrote "I give you permission to approve and merge everything that we have, and fully complete any partial build and then start any main work", and that he wants the pre-release out so he can start using it.
It is read as a standing permission to merge checked, CI-green integration work to `main` through its pull request without asking each time; he was asked whether it also covers pushing the version tag and approving the release steps, and until he says so those stay his by hand.
CI failed on `9e31a46` in both Linux jobs on one test of the hidden key prompt, which typed a line and started the prompt before the kernel had handed the line to the terminal; `b69bcd0` makes the test wait for the line, and it is the tip to merge once CI is green on it.
That day he also pointed at another product's character-drawn scenery as a detail he likes, asking for touches and not a redesign; a worker, `a9df81aea334f6e73`, is building proofs in pictures (the light theme's wall drawn in characters from Goblins' own scenes, and a loading picture), and one sentence of `DESIGN.md` changes only if he accepts them.
State near 12:10 on December 9, newer than the two states below it and replacing them where they differ.
The remote `feat/v2-integration` is at `9e31a46`, under draft pull request 44, and `main` is at `b22bc66`; nothing merges to `main` again without the owner's word.
Since the merge to `main` the branch gained, each checked on the merged tree before its push: the key file under WSL with the hidden key prompt and the engine's proof of itself before the token is sent (`aa09406`, `8257af8`), landing group D (`1cd1431`), assignment and overlap on a quest's card (`073da53`) and in the engine with two rounds of review fixes (`9e31a46`), the shows follow-up on the picture pool (`3b6bbd2`), gate B11 in the contract (`88f6e96`) and C02's evidence replaced by the run on `b22bc66` (`8398b59`).
The last engine check ran at a load of 17 on 14 processors: 917 tests passed and one timing test failed, a different one from the run before, and each failed binary passed three times in a row when rerun on the same commit.
A worker, `a88b8c652048cfde4`, is removing the causes: the agent retry test moves a clock, the restart test stops depending on the speed of the Windows disk, the Herdr timeout test stops depending on the speed of its handshake, and goblin naming stops scanning every kept quest.
Known and left: a choice between two overlapping quests made while one of them is Ready is not checked for a ring, so a follow-up that brings that quest back could close one; the way out is cancelling a quest.
In fix rounds after review, none merged: the goblin's screen (`a92ca618833ff690b`, eleven items, with step 0 and step 2 of the network design), the context layer (`a55d7a49a70393931`, eleven items, then steps 5 to 8), and the decision model (`a4dfe8e6a6ac93741`, seven steps built, three medium and six low findings, plus the CEO's playbook lines and the failure notice).
Building, started that morning: the engine side of the phone, steps 1 to 3 (`a37381dff2ebc147e`, a local build folder); the merge train list in the Command Center (`a4af6895792bdec97`); the decision model's Settings section and the route on a quest's card (`a3f635309937b3e39`), against the three fixtures of the decision model branch; and landing group C with the merge train steps (`a59dbd1cae92ced29`), which was also asked whether a train entry is verified on the moved base and whether a textual conflict is found locally and named.
Next for the engine as places free: step 1 of the network design (the tool socket), then steps 3 to 7; the six-step qualification with live runs once the owner has saved his key through `goblinsd key save`, which needs a build of the pushed tip and an engine running on his state folder; the engine side of the browser; retention; push for the phone.
State near 11:20 on December 9, newer than the 10:00 state below it and replacing it where they differ.
Pull request 43 is merged into `main` as the merge commit `b22bc66`, whose tree equals `348feb9`, after all eleven checks passed on that tip; the owner's "Yes, merge then" covered that merge and no later one.
The one CI failure on the way, on `368d440`, was the sandbox test that compiled before its handshake; `348feb9` fixed the test.
`feat/v2-integration` is ahead of `main` by the key file branch with its review's fixes (`aa09406`; 850 engine tests passed on the merged tree) and by notes in this document.
No gate was closed at the merge: D03 and D04 stay open because the context layer, now in its fix round, changes the code under both (the Redis writers and how the embedding model is set), and their runs repeat once it merges; C02's evidence line is to be replaced by the run on `b22bc66`.
Three branches reported after the 10:00 state and two are not merged.
The goblin's screen, `worktree-agent-a92ca618833ff690b` at `d39bdbb`, five engine steps: its review found one high (a goblin can stand in for another quest's display), two medium and six low; the fix round has two parts, kept in `pending-messages`, and the high one closes with step 0 of the network design.
The context layer, `worktree-agent-a55d7a49a70393931` at `2749c1f`, steps 1 to 4: its review found two high (a goblin's rewrite of a pinned note keeps the owner's pin, and a key can travel between goblins inside a note or a path), five medium and four low; its fix round is kept in `pending-messages`, and steps 5 to 8 are not built.
The key file branch is merged; one follow-up, a proof that the listener knows the token before it is sent, is kept in `pending-messages`.
The app refuses to start or resume workers until the owner removes `core.worktree` from the shared config, as the working rules below say; he was asked at about 10:35 and reminded by a notification, and had not answered when this was written.
Still running then, started before the fault: `a59dbd1cae92ced29` landing group D then group C, `ad8d25ee1634ccc18` the overlap fix round, `ae3ad3ba36f60323b` the shows follow-up, `a4dfe8e6a6ac93741` the decision model, and `a500d0e4709a620ee` the screen side of assignment and overlap.
The owner then wrote "You run it" of the config repair, which was done, and every kept message was delivered; and he put a network of its own for each sandbox into 2.0 as gate B11, in the words quoted in its design section.
State near 10:00 on December 9, for whoever resumes; it replaces the 08:15 state that stood here.
The remote `feat/v2-integration` is at `fcff976`, checked on Linux and on Windows before the push: it adds to `5fd069e` the pictures, drawings and generated components in the stream (`171e15d`) and the Phone tile opened from Settings (`fcff976`).
Every CI job was green on `5fd069e`, the first tip green everywhere since the checks were tightened, and `release-validation.yml` dispatched on the branch with `qualification=local-embeddings` passed on `7727e3b` as run 48316821414.
Local `feat/v2-integration` is at `5c5b57b` plus this note, ahead of the remote by the Browser tile's address line, tabs and site cards (`16843a1`), a fix that refuses direction-override characters in a site's address (`b2e121c`), the shows security fix round (`45b817a`) and groups A and B of the landing review (`5c5b57b`).
`b2e121c` passed every web check on Linux (2,177 unit tests, 478 views of 128 features, the copy suite in WebKit and Firefox); `5c5b57b` was in its engine, Linux web and Windows runs when this was written and is pushed only when all three pass.
The merge of pull request 43 into `main` follows a green CI run on that pushed tip, with a merge commit, on the owner's "Yes, merge then"; that answer covers this one merge and no later one.
After the merge: evidence lines for D03 and D04, a fresh result for C02 from `artifacts.browser.mjs`, and no other gate closed until its own test exists.
A second reviewer read both fix rounds after they merged, and each has a short follow-up on its own branch that must merge before a version tag.
Shows, `worktree-agent-ae3ad3ba36f60323b`: eight of nine findings are closed; once the 64 MiB picture pool is full, which takes five or more chats holding pictures, a goblin under its share can still push out another's, so the project-wide pass is being changed to take only from the chat that holds the most, `shows::is_hidden` gains the invisible characters outside the control and format classes, and one refusal sentence is corrected.
Landing, `worktree-agent-a59dbd1cae92ced29`, group D of ten items: the squash merge must carry the engine's own subject and body so a goblin's commit messages never reach the default branch, removing an entry whose merge may have happened must say so, the CEO must be refused a second landing while a push may have happened, titles and bodies are clipped after they are made safe, issue references are broken and not only the keywords, and error notes are cleaned before they reach a prompt; the same worker then continues with group C and the merge train steps.
Reported that morning, reviewed, and each in a fix round on `worktree-agent-<id>`:
`ad8d25ee1634ccc18`, assignment and overlap, steps 5 to 8 of its design: at every stage boundary the engine records the base lines each quest changed, holds plan work whose claims meet a running quest, wakes the CEO once when two running quests change lines fewer than three unchanged lines apart, and ends each new session's prompt with the open quests of its project.
It runs no test merge, on purpose: a test with real `git merge-file` shows every conflict among 330 pairs of edits falls inside that margin, and building trees from a goblin's worktree would run attribute filters on files a goblin controls.
Its review found nothing critical or high; the round lets the owner overrule the CEO once, refuses a decision that would leave quests waiting on each other in a ring, stops an unrecordable file name from holding every new node of the project, bounds what the git commands at a boundary cost, pairs edits again when a paused quest resumes, and proves the diff is taken against a commit id recorded at creation.
`a7dbac20e6e836518`, the key file under WSL, `goblinsd key save <provider>` at a hidden prompt, and the variables two more agents read: its review found nothing critical or high; the round makes the command refuse a connection file that is not the owner's own and prove the engine before a key is sent, says in the documents that the encryption key lies beside the data so the folder's permissions are the protection, and pins the whole map of providers to agents in a test.
Started that morning: `a500d0e4709a620ee`, the screen side of assignment and overlap (the quest card saying which of the three choices was made and why, the lines a quest changed, and the owner's decision on an overlap), in a local web folder.
Still building: `a4dfe8e6a6ac93741` the decision model (a local build folder), `a55d7a49a70393931` the context layer (`-f`) and `a92ca618833ff690b` the goblin's own screen, steps 1 to 5 (`-g`).
Found and not fixed: creating a stage chat runs goblin naming over every quest not yet removed (26.7 thousand SQLite steps behind 100 finished quests, 1.09 million behind 5,000), so a tick that starts a stage grows with kept quests; and `compiled_daemon_native_and_interactive_mcp_sessions_survive_restart_without_replay` fails in full runs while other builds are running, on its 10 second request limit, and passes alone.
The owner's OpenRouter key is in the Linux keyring, because he ran the withdrawn command; after the key file branch merges he enters it again with the new command, from a build that has it and with the engine running that same build, and the copy in the keyring stays until he removes it.
Not started and next for the engine as places free: the engine side of the phone (steps 1 to 3 and 6) and of the browser (steps 1, 2, 4, 5 and 9 to 11), the six-step qualification with live runs of Pi and OpenCode once the owner has saved his key again, retention steps 3 to 10 with the new overlap and shows tables, the routes the web already calls, attention and notifications from the shell, shared rules and skills, the child cap, code between stages and the loop stage, scheduling, root issues, lasting permissions and search, the macOS sandbox, the V1 importer, uploads and the app updater.
Not started for the web: the decision model's Settings section and quest route, the context pack on the quest card, the merge train list in the Command Center, the phone side of the shell, the screen tile, and the reload of a local site after edits.
The desktop round's stricter option of proving the engine on every dictation press was declined, since a reload already proves it.
The first try at those checks waited fifteen minutes behind the workers for a build place; the orchestrator's own check now runs without the lock, and the Windows web check runs in its own local worktree, because a merge into the main worktree during a run changes the files under it.
The orchestrator's web check has its own local folder, run by `wsl_verify_web_apart.sh`, so it runs beside the engine check in a local check folder.
Heavy builds in WSL now go through `wsl_build_slot.sh` in the orchestrator's local folder, a lock that every worker takes, raised to three places after a measurement of two builds holding both places for ten minutes showed a peak of 3.9 GB of WSL's 12 GB at a load of 5 on 14 processors; the restart of December 8 coincided with the disk at 3 GB free, so the disk is what to watch.

State for whoever resumes, written on December 8 near 23:35 Central; it is newer than everything below it and supersedes it where they differ.
Read this block, then the owner's notes that follow it, then the design sections named here; a new account cannot message the workers of this session, so each unfinished branch below is picked up by a fresh worker told to start from that branch.

Where the code is.
The remote `feat/v2-integration` is at `9b36768`, pushed near 00:58 on December 9; nothing is merged locally that is not pushed.
It holds everything named in the status sections below plus that night's merges: the sandbox on by default with three reviews' fixes and macOS refusing to launch an agent without a sandbox; the stop on Critical merges without the owner; the owner session, so the page no longer carries the instance token, with its review's two mediums closed (the Windows engine proof bound to one launch code and one address and checked again just before the window opens; the attacker test run as an agent the engine itself launches); the sign-in step that acts on the engine's outcome; copy on select that works in Chromium, WebKit and Firefox and says when a browser refuses; the title count, card notifications and What's New; Send alone with numbered marks on the plan review; the focus light, the message foot, text zoom and no Command Center button on Home; one workshop scene as the wall of the whole stage in the night theme; and the macOS launch check with the sandbox facts job.
Checked before that push: every browser suite on Windows (24 suites, 416 views of 112 features) and the engine check in a local check folder (731 passed, and one that passes alone, see below).
CI on the tip before it, `f1f3e62`, was green everywhere except the job `linux`: the release validation passed, and the macOS desktop job passed for the first time with the launch check in it, so the app built from this tree has started from its dmg on a real Mac, shown the title for missing Herdr and ended cleanly.
The job `linux` failed in the shell browser suite with a request for the address `/undefined`, which also happened once on Windows in a full run and not in four runs of that suite alone or after the home suite; `9b36768` makes the fixture controller name the kind of request and the page that made it, so the next failure says where it comes from. Until that is found and fixed, CI is not reliably green and the pre-release is not tagged.
The repository is public, so every pushed branch and this document are public: keep machine details and the owner's name out of what is added here.
Three unfinished branches are pushed as backups, which no workflow builds: `wip/shows-engine`, `wip/retention-steps-3-4` and `wip/tier-stages`; each ends in a commit marked wip that was never built or tested.
That makes three engine tests which failed once in a full run that night and pass alone every time, each of which launches real processes and waits on a deadline: the sign-in link one (its fixture race was fixed), `a_stretch_keeps_at_most_five_hundred_records_and_lists_at_most_five_hundred_acts` in `away_mode.rs`, and `compiled_daemon_native_and_interactive_mcp_sessions_survive_restart_without_replay` in `crates/goblinsd/tests/daemon_composition.rs` (the fixture's first milestone did not appear within its 20 seconds).
The likely common cause, not yet measured: every launch now goes through Bubblewrap, so a launch takes longer and deadlines sized for a bare process are close to their limit when other builds run; measure a sandboxed launch on the CI runner before changing any deadline.
The macOS desktop job on `039ed61` showed that the sandbox follow-up had broken the macOS build: `memfd_create`, `MFD_CLOEXEC` and `TIOCLINUX` exist only on Linux. `f1f3e62` confines the Bubblewrap launcher to a Linux-only module. Nothing on this machine can compile for macOS, so every change to `harness/` or to anything that calls `libc` is proven for macOS only by that CI job; read it after each push.
The wall's daylight version for the light theme is not built: the first attempt at remapping the night pixels washed out the mountains and turned the lantern glow brown (the draft is `11-day-attempt-under-night-regular.png` in the scratch folder `one-wall`), so the light theme still shows no scene although `DESIGN.md` asks for one.
goblinsd sends `Cache-Control: no-store` on every response, hashed assets included, so the scene files download on every load; marking `/assets/*` immutable is a small engine change nobody has made.
A third security review, of the sandbox follow-up alone, found nothing critical or high and one medium, fixed in `039ed61`; it left two lows as accepted: a folder swapped for a link between the check and the mount by a process already running as the owner, and a sign-in link that a second process of the same agent could replace while a sign-in is pending (bind the links folder only into the sign-in run).
When two web rounds merge, the full browser suite runs on the merged tree even if each ran it alone: that run caught Copy on a finished message copying a focused terminal's selection, fixed in `0524051`.

Why CI was red for a day, and the rule that follows.
Each failure was a real fault that only the Linux runner could show, found one at a time because the same step failed first each time: the desktop smoke waited for a title the shell no longer shows; the runners lacked Bubblewrap; the Windows installer check released its COM objects by chance; the plan review suite's wait held a backspace byte and never waited; the copy suite dragged through padding outside the visible panel on Linux's layout; and the live smoke's gates wrote marker files beside the project, which the sandbox now refuses.
All six are fixed, the last two in the unpushed merges, and four have a repository rule.
The rule: a push that changes the web app or a gate is preceded by the browser suites on Linux in WSL (the copy suite takes `GOBLINS_TEST_ENGINE` for WebKit and Firefox) and, when `gates.rs` or the sandbox changed, by `scripts/live-herdr-smoke.py` against a real Herdr; a check that only CI runs is a check that fails only after the push.
On `5bb88f2` the jobs `linux` and `linux-candidate` failed for the last two causes and `macos-sandbox` passed; `039ed61` carries both fixes, and its runs, with the first macOS launch check, are read with `gh run list --branch feat/v2-integration`.

The machine.
C: has 109 GB free since the owner turned hibernation off and compacted the Linux disk file to 259 GB on December 8.
The orchestrator's engine check runs in its own local folder through `wsl_verify_full.sh <tip>`; nobody else may touch that folder.
Local build folders are left from that evening's workers and can be removed when no worker needs them.
The helper scripts are copied to the orchestrator's local folder (scan, verify, cache cleanup, the Linux watch); the session scratch folder may be gone.
PowerShell started slowly under load that evening; Git Bash with `MSYS_NO_PATHCONV=1 wsl.exe -e bash ...` was reliable.
Pace, by the owner's word: two engine workers and two web workers at most, one heavy thing at a time each.

Branches that hold unfinished work, all local, none pushed; each worktree is under `.claude/worktrees` of the Codex checkout and may hold uncommitted files, which were committed as a commit marked wip where the handoff says so.
`worktree-agent-a248fafd308adf51f`, web: the night wall is merged; left undone is the daylight scene for the light theme, which needs either drawn art or a better palette mapping than the first attempt.
`worktree-agent-af1d29729a1fb67f1`, engine: finished and merged; nothing is left on it.
`worktree-agent-a8a9654373499d2a6`, web and engine: the owner session and its review fixes are merged; not verified by anything on this machine are the Windows proof and the redeem against a live engine (its two live tests are ignored).
`worktree-agent-a7fae0cd72ff7d249`, pushed as `wip/shows-engine`, engine: the engine half of shows and the CEO's own tools, three commits and a wip commit of twelve files; the design is the section on shows and the Crew tile.
`worktree-agent-acc376c46144d771d`, pushed as `wip/retention-steps-3-4`, engine: retention steps 3 and 4, one commit and a wip commit of seventeen files.
`worktree-agent-a237f7159de35931d`, pushed as `wip/tier-stages`, engine: step 1 of the Critical stop is merged; step 2, the stages that run, is a wip commit of seven files, barely begun.
`worktree-agent-af7592fff69e6fea9`, web: its three commits are merged; left undone is its list of what else fails when every browser suite runs on Linux Chromium and on WebKit.

The first release, by the judgment the owner left to the orchestrator.
It is the signed pre-release `v2.0.0-1`, which GitHub does not serve as "latest", so the website keeps V1 until 2.0.0.
Everything on its list is pushed in `9b36768`, and the macOS job has passed; what is left before the tag is CI green on the tip, which needs the `/undefined` request in the shell suite found and the three timing-dependent engine tests understood.
Then, on the owner's word of December 8: the pull request to `main`, the tag `v2.0.0-1`, the approval of the `release` environment's deployments, and a report of each step; a later session has his word again first.
Before 2.0.0 and the website: one real run with a signed-in agent on Windows, Linux and a Mac; the desktop faults from the platform audit (links that leave the app, the Edit menu, the microphone, native notifications, the title count); the macOS sandbox; and each remaining gate either closed or named in the release notes.

What to start next, in order, as slots free: owner session steps 3 and 4; the shows engine; the desktop round from the audit; the macOS sandbox steps 3 to 8 (its facts are established, see that section); landing and the merge train; the routes packages 2 to 5; retention steps 3 to 10; then the rest of the evening audit's list.
Every merge still goes: ancestry check for `817adb6`, merge check, scan of every commit with `scan_range.py`, checks on the merged tree, then a push that is confirmed with `git ls-remote`.
On December 8 near 21:20 the owner wrote: "Keep working and complete all production-ready changes for the full sign-off", adding that a handoff of work for after the launch is fine; nothing in that is his word to merge to `main`, push a tag or deploy the website, which he is still asked for separately.
On December 8 near 21:45 the owner read the pictures of the tile surface, the plan review and the CEO's chat and wrote the notes below; the rules are in `DESIGN.md` and a web round is building them.
On the tile surface: "it should all be the same fill color in the background so the tiles can kind of blend together", the image at the foot "looks terrible", and "just leave it the way it was"; the gradient of `cec912f` and the art under the conversation come out, and Home keeps its scene, which he has not been shown in that form.
On the tile's title line: the name needs "a little bit of room" under the top edge, and instead of a standing mark the focused tile gets "a left to right pulse that creates that light on the very top of the tile"; the light resting as a thin line after the pass is the orchestrator's reading, kept so the tile that takes typing and dictation stays findable.
On the plan review's actions: "You could just have the button that says send", and Approve and Decline show only while nothing is in the notes: "once you have stuff loaded in, then you don't need it".
On marking: he asked whether selecting a component puts the cursor in the note field with it attached and shows "the little square for that annotation number next to it"; the first was built, the number was not, and it is now a rule.
On the CEO's chat: the lines that say a card waits in the Command Center become one ("can you consolidate into one?"), a finished message shows the date and time next to the goblin with copy, and the working goblin shows while the CEO works, as in "the V1 modern chat".
He asked whether the CEO is always running; it is not: the engine watches continuously and wakes the CEO with one message when something it must react to is committed, and the chat shows the working goblin only during a turn.
A bare "Yes" in the same message answers a question that cannot be identified, so it is treated as no approval of anything: not the D: drive, the Unreal folder, the WSL compaction, the merge to `main` or the tag.
On the mandate and the website he wrote: "Don't stop until we continue and complete everything that's in the production ready plan for V2, even the changes that are coming after that are documented for production readiness or production plan. And then get the website updated with the right installed, the final install for Mac and Windows and Linux."
That is his word to update the website with the final installers once they exist; the installers still need the merge to `main`, the tag and the release approvals, which remain his.
On December 8 near 22:05, on hearing that copy on select failed in CI on Linux only, he wrote: "Make sure function is correct and works on all platforms".
The working rule from it: a feature is not done when it passes on Windows Chromium alone.
The page is drawn by WebView2 on Windows, WKWebView on macOS and WebKitGTK on Linux inside the desktop app, and by the owner's own browser after `goblinsd open`.
Anything that touches the clipboard, the microphone, notifications, drag, a link that leaves the app or a modifier key is checked on Chromium and on WebKit, a worker's report says per platform what was verified and what was not, and the proof goes into CI wherever that engine can run there.
The macOS app has compiled in CI and never been launched; a launch check on the macOS runner is queued with the desktop round, beside the window title count and native notifications.
On December 8 near 22:05 he wrote: "Yes to your recommendation keep working and complete all", "Why sandbox not universal" and "Complete all v2 production remaining work".
The yes follows the question put to him just before, whether his earlier bare yes was about removing Home's Command Center button too, where removing it was the recommended answer; it is read as that, and as agreement with the two readings he was shown (Home keeps its scene, and the focus light rests as a thin line), and as nothing else.
It names no deletion, no merge to `main` and no tag, so the D: drive, the Unreal folder, the WSL compaction, the merge and the tag still wait for his word.
Home's button under the composer is removed in `DESIGN.md` and in the round on `worktree-agent-a70d6f8d53cd84d9f`.
On the sandbox: it is Bubblewrap, a Linux mechanism, which also covers Windows because the engine runs inside WSL2 there; macOS has no Bubblewrap and runs agents unsandboxed, which the second review recorded as failing open.
His question is read as an instruction to close that: the macOS sandbox, which the contract already lists, moves up, with a design pass first and the engine's sandbox tests running on the macOS runner in CI, since there is no Mac to develop on.

Status as of December 8 at 19:50 Central, the newest; read it before the older status below.
`feat/v2-integration` holds Away mode in the engine with its follow-up round (`8decdac`, `0cfc2fe`), the Files and Git tiles (`4383b29`) and three web contract fixes (`40bbd9b`): a check may come without a commit, a rule may have no previous count, and a pull request link must be an https address.
The merged tip passed fmt, clippy, 603 engine tests and the model checks in the Linux clone, and on Windows 1,206 web unit tests, the build and every browser suite with the 288-view feature walk.
The Linux desktop smoke went red on `2396502` because the first launch work dropped the word Disconnected from the window title while `scripts/native-desktop-smoke.sh` still waited for it.
`3f3fb79` waits for the title the shell shows, and a repository rule now refuses a waited title the Linux shell cannot show.
The source and release validation jobs went red on the Away tip because a new test starts a session inside the sandbox and the runners had no Bubblewrap.
`7fd308b` installs it, allows unprivileged user namespaces and proves the sandbox starts, in the three jobs that run the source checks, and the rule that guards the keyring packages now guards these too.
Tests that return early when Bubblewrap is missing are being removed by the sandbox worker, so a missing sandbox fails on Linux.
The contract's Away lines now say how the engine checks the switch and a changed decision (`c87f169`); the owner has not read that wording.
A change to an Away decision reaches the CEO as a request it confirms with the owner, because anything holding the instance token can send one; revisit that once the owner session below lands.
A second security pass on Away (`2396502..0cfc2fe`) found nothing critical or high and confirmed that the first review's bypasses are closed.
Open from it, for a short third round on `worktree-agent-ae33901556a70cf78` when an engine build slot is free: nothing caps the records, holds and acts of a stretch, so a CEO calling in a loop can grow the report until turning off cannot finish; acts that arrive while the switch is turning off are missing from the report; a deleted switch row is seeded again as off at the next open; `silence()` runs before the check that the chat is the CEO's, so an unreadable switch with an unparsable log fails every turn; a goblin question with fewer than two or more than eight choices can never be decided and holds that goblin until Away ends; and a second concurrent turn-off gets an error although the switch went off.
Two limits the engine cannot close, which the owner has not been told in these words yet: whether an answer or an approved plan deletes data is declared by the CEO and cannot be checked by the engine, and any newest owner message containing the word away or afk lets the CEO turn Away on, so the judgment that he asked for it stays with the CEO.
Checks and rules (`worktree-agent-a62b65a12082916c1`, steps 1 to 4 of the design below) pass their own checks and merge cleanly, and are in a fix round after a security review and a code review.
The round's items: an explicit git directory for every engine git call in a worktree, with the worktree's `.git` read-only in the sandbox, because an agent can replace `.git` and have the engine's own git run its command; an owner decision bound to the kind, the path, the blob at base and the content; unreadable base rules fail the gate; a size cap on files read from a worktree; a nested repository is a finding; a folder risk path covers the files under it; no silent fallback for an unknown previous count; only a removed feature path loosens; check rows kept per receipt; and unknown ids and tasks without a tier answered like the neighbouring routes.
The largest open security item, confirmed again by that review: `crates/goblinsd/src/control.rs` writes the instance token into the page it serves without authentication, and a sandboxed agent shares the network, so an agent can fetch the page and call any owner route.
A design for an owner session that the page does not carry is in the section "Design for the owner session" and is not built, and the sandbox on by default (the first four steps of its design, further down) is being built on a local build folder.
Until both land, an owner decision, a permission answer and the Away switch are only as strong as that token.
The Browser tile (gate E07) and the app update (gate H07) each have a design section further down; neither is built.
Web workers running: the Away row wired to the engine's routes, and tile swap by drag with the recorded contrast check and goblin mentions.
Pushes are held while a desktop qualification run is in flight when its verdict is wanted, as it was for the smoke fix.
Both CI fixes are confirmed on GitHub: the source checks pass with Bubblewrap installed, and the Linux desktop smoke passes on `976c3d3`.
Tile swap by drag and by Alt, Shift and an arrow key, the contrast check with corrected tokens, and goblin mentions are merged as `2a7fe07` and pushed; the merged tree passed 1,350 web unit tests and every browser suite with 294 views of 80 features.
Checks and rules is merged as `4e6270f` after its fix round (`9b16355`, `ae7fb9b`); the merged tip passed fmt, clippy, 647 engine tests and the model checks in the Linux clone.
The fix round first blanked the owner's global git configuration for worktree calls at my request, which would have broken Git LFS, signing and filters; `ae7fb9b` undid that and kept the explicit git directory, with a test.
A second security pass confirmed the git binding, the decision digest and the fail-closed gate, and left these open, which a third round on `worktree-agent-a62b65a12082916c1` is closing and which block a release, not this branch: a rule's path pattern can make matching take exponential time and hang the engine; changed files are each capped but all held in memory at once; goblin-written paths and rule names reach the owner unescaped in findings, beside the digest he would approve; engine status and diff look inside a submodule folder a goblin could replace; and three small ones (a link swapped in between the length check and the read, the file mode missing from the fixed-file digest, and `git worktree remove` outside `git_command`).
That round builds in the Linux clone's own target folder, a local build folder, so do not run a merged-tree check there until it reports.
On the evening of December 8 the owner gave three sets of notes, all being built and all in `DESIGN.md` except the last, which waits for its design.
On the Away report: "that could be a full modal pop-up that goes over the center of the screen", with what needs him "the main thing at the top with a little button", and V1's return report as the reference, "they had like some icons and goblins. It was pretty clean and I liked it."
V1's report is in WSL at the project folders in WSL and `internal/afk/report.go`.
On the workshop: "It bothers me that the chat input boxes are not in line between CEO and a goblin when it's tiled in", a nicer tile surface with "some of that artistic background, or maybe a gradient", speech to text that is "global across the entire app, depending on where your cursor was or whatever focused chat pane you were in", and copy "based on select and drag and release".
On the CEO chat as the live window, for about twenty goblins at once: "there should be a way to kind of make grids or squares with more tiles", and "bring that back to the CEO chat and just kind of show me and just give me a cool, hey, look at this, Overlord, almost showing off some of the goblin work as it's happening, especially with images", "a live chat window that keeps getting updated as these goblins work for you", "universal in our AGUI, essentially harness connection via ACP".
Its design is in the section "Design for shows and the Crew tile", with rules in `DESIGN.md` and acceptance text under C03 and E02; its web half is being built against the fixture controller and its engine half waits for a build slot.
Notes on a plan review card (gate E08) are merged on the web side as `7f25ad2`: a phrase, a stage or a point on a picture takes a note, and the notes go back with the decision in one request bound to the revision shown.
The engine does not serve it yet, so the live app offers only approve and decline. It must: report `revision` on both proposal reads; serve `POST /v2/portfolio/proposals/{id}/revise` with `{operation_id, revision, notes}` (at most 16 notes, 2,048 bytes a note, 512 bytes a quote, unknown fields refused; anchors are `phrase {component_id, start, end, quote}`, `part {component_id, part_id}` and `point {component_id, x, y}`, where a component is `stages` or `{node}:{index}`); check every anchor against the stored plan; in one transaction refuse with 409 unless the proposal is pending at that revision, then record the state `revising` and deliver the notes once to the proposing chat, labelled as the owner's review of that revision; and accept a new plan under the same id as the next revision, which it refuses today.
Approve and decline carry no revision yet, and dictation on the card stays off until the composer's dictation exists: its Dictate button was never wired, which the workshop notes worker is building.
The owner then read a picture of the plan review card and could not tell how it works: what Approve and Decline mean, whether a note is added or sent, why the note field has no arrow to add a note to the selection on the left, whether questions in a long page (V1's Scrawl pages) can be answered with one press and travel with the notes, and whether the tile can go full screen and flex.
That round is merged as `b117a09` and its rules are in `DESIGN.md`: the note field says what it attaches to and adds with an arrow, the actions are named Approve plan, Decline plan and Send notes to the CEO with one line each, a question sits in its stage and is answered with one press, and every tile kind can maximize over the CEO's column.
For questions the engine must add `spec.questions` to a plan (at most eight, each `{id, question, options[2..8], recommended?, node_id}`, kept with the revision) and accept the revise anchor `{kind: "question", question_id, option_id}`, one per question, whose text equals the option's label.
He also asked that the application run lean, watch its own data over time and keep it clean, with retention and the context layer, "whether it's from Redis or SQL", well managed; the audit of everything the engine writes and the design for retention and housekeeping are in the section "Design for retention and housekeeping"; its step 1 starts when an engine build slot is free.
The sandbox on by default is built on `worktree-agent-af1d29729a1fb67f1` in four steps (692 engine tests) and is not merged: the start check, mounts only from the engine's records, the default with a full-access grant and an agent home, and probes, sign-ins, logins and installs in the profile with the link served at `GET /v2/agents/{id}/sign-in-link`.
A security review of those four commits found one critical and two high problems, which the same worker is fixing before anything else: a sign-in method's environment reaches the Bubblewrap launcher itself, so an agent can have a library of its own loaded outside the profile; the default environment mode passes the engine's whole environment into the sandbox on the wrapper and Pi launch paths; and a chat run on a registered checkout leaves a `.git` directory writable, so the engine's git can be made to run a command.
It also left two medium ones (a full-access grant keyed only by chat id with no end, and a session-bus check that reads only the engine's own variable and is made once) and lows on seccomp, nested user namespaces, a home shared by all chats of one agent and no disk quota.
A second security review, of the whole branch at `5bfb33e` on December 8, found nothing critical or high and cleared it to merge: the launcher's environment is closed to agent input, `.git` is read-only, and the grant is bound to one chat instance and folder for eight hours.
Its mediums are in a follow-up round on the same branch, building in a local build folder: tool stores admitted `/proc`, `/run/user`, `/mnt/c` and another project's checkout, so admission becomes an allow rule under the home, `/opt` or `/usr/local` with a count cap and the resolved path bound; the instance token was compared with a plain comparison while the sandbox can reach loopback, so it becomes constant-time, with no failure limiter because every loopback client looks alike and a limiter would let an agent lock the owner out; the sign-in link is served only while a sign-in is pending; terminal sessions get a filter that denies `TIOCSTI`, or are refused where the kernel allows it; engine diffs run with `--no-textconv --no-ext-diff`; and arguments go to Bubblewrap through a descriptor so `--clearenv` can be used everywhere.
What the sandbox does not buy, which the documents must say: a gate runs the project's own commands, which the agent can edit, so a pass is not trustworthy unless the check scripts are listed under the rule for files that may not change without a decision; the network is shared, so loopback services and abstract sockets are reachable; and macOS runs agents unsandboxed for now.
Still open from both reviews, all low: nested user namespaces, a home shared by all chats of one agent, and no disk quota.
The same round adds what makes the default usable: a tool-store list as data, read-only, so a goblin can reach cargo, rustup and node without seeing the owner's home, and gates run inside the profile; the owner's global git configuration stays in force on purpose.
Retention steps 1 and 2 (the lean tick and a version on every table) are being built on a local build folder.
The Linux browser step fails in CI on a real fault that never showed on Windows: in the plan review's sent state an image whose object URL was revoked is still on the page; its worker is finding the lifetime bug.
The Windows installer content check failed twice because its script exported the installer's streams without releasing the records it had read; `ecebdfe` releases them and adds a repository rule.
Also running: the Away screens with those notes (`worktree-agent-ae99bf03fef23b0d1`), the workshop notes (`worktree-agent-acb782ae17c9541a3`), notes on a plan review card for gate E08, the web half of the Browser tile against the fixture controller, and the app update's transition function in the desktop crate.

Status as of December 8 at 15:40 Central, written by the session that resumed this work on another account.
That session restarted the three stopped workers on the owner's yes and started five more.
The TLA+ models merged as `010b027`, and their CI job passes.
`feat/v2-integration` was pushed on December 8 with everything up to the repository rules merge and this section; pushes are batched because each one starts the long desktop builds.
On `558ca03` the scripts suite passed in the Linux clone and the web checks passed on Windows; the engine checks last ran on `39b85bb`, and nothing under `crates/` changed between the two.

Each of these is a local branch in its own worktree under the main checkout's `.claude/worktrees/`, unmerged unless stated, and backed up to GitHub under the `wip/` name where one is shown.
To finish one: read its last commits, merge it into `feat/v2-integration` with `--no-ff`, run the checks below on the merged result, then push.
A worker listed as running belongs to that session; if the session has ended, read the branch's last commits before building on it, because they may hold unfinished edits.

- `worktree-agent-aab51f2e4aa64f90d` (`wip/agent-install`): agent install from the registry into versioned folders, probe, protocol sign-in, plain failure reasons, routing for installed agents, setup status, update with rollback.
  Finished and merged as `39b85bb`, which passes the checks in the Linux clone.
  A security review found nothing critical or high, and these findings are still open on this branch and block a release, not a push:
  - Medium: `agents/failure.rs` (`redact_word`, `plain`) lets a secret in an agent's or npm's error text reach the append-only `agent_events` journal and the API, for example a sign-in link with a token in its query string, a `"api_key": "value"` pair, or a JWT.
  - Medium: `agents/install.rs` does not pin what it installs: an archive without `sha256` is unpacked and run unchecked, and a package spec that is a web or git address is accepted in place of an exact version.
  - Low: unpacking has no size limit and no guard against a symlink member; a manifest version named `probe` collides with the probe folder; readiness is keyed by profile id and not by the probed program; archive downloads follow redirects to any host; operation rows are written before the request is validated.
  - The owner decided on December 8 that an update asking for a fresh sign-in keeps the working version running (acceptance document, section H); the code still switches at once and must change.
  - The engine and the web contract disagree on two replies: the engine sends an agent's icon as an https address where the contract accepts only a same-origin path, and the sign-in reply is `{agent, sign_in}` where the contract expects `{card_id}`.
  - From the TLA+ model of agent updates, each with a trace: between the catalog write and the status write of a switch the agent still reads as ready, so a new chat is routed to a version that is not signed in, for good if the engine stops there (`update.rs` `update_locked`, `switch_when_quiet`); the busy check is not atomic with the switch, because a turn can be queued under the chat service's own lock after the check; and a turn whose launch is uncertain after a stop does not block a switch (`active_executables`).
  - Seen in the code by the modeller and not modelled: an existing chat keeps the agent version it was created with, so the long-lived CEO conversation never moves to an update; nothing returns to the previous version when a switched version then fails real work; a switch can wait forever for a quiet moment; and a first install points the catalog at the agent before its probe, with only the ready flag keeping work away.
- `worktree-agent-a41ba0ecaed7733f0` (`wip/ceo-under-load`): the CEO under load: follow-ups into existing sessions, grouping, caps that count open work, tick cost, and a fifty request load test.
  Reported with the fifty request load test green and four engine defects fixed, the largest a chat step that read every conversation on each pass.
  Merged locally as `a1387d2` (tip `ddbf189`) after a fix round that the worker reports fixed all fourteen findings, each with a regression test: the code review's eight below and the model checker's five plus a launch cut off by a stop that stayed "running".
  A quiet pass now reads each open plan once and writes none; its cost is the same for 1 or 30 waiting tasks in a plan and grows only with open plans, bounded at 64 plans of 32 nodes, and the engine still decodes each open plan's JSON, which the step counter does not see.
  The checks on the merged result were running when this was written.
  The review's medium findings, now reported fixed: the cost test cannot see plan parsing and saving, which every pass does for every open plan; a follow-up whose held task can never become ready waits forever with no wake; and the list of held work is cut off at 128 live and 16 ready tasks, so a follow-up can open a new session.
  The low ones: a session count read outside the claiming transaction, a session tick quadratic in queued sessions, a wake that may stick to a replaced CEO chat, no wake when a node is dropped at a plan deadline, and a load test that never checks each finished task is reported in exactly one wake.
  Its work makes these lines of `docs/portfolio-and-mobile.md` wrong, still to be corrected: 30, 54, 56, 57 and 119.
- `worktree-agent-adfe8aa662ce6be06` (`wip/shell-wiring`): merged as `af7604c`.
  Its second round merged as `93ec4b0`: one shared press for every engine operation (`use-operation-press.ts`), a first run that offers only ready agents and lasts until the CEO has a turn, the slash menu in goblin tiles through the one composer, a copy check in the design lint that removed four disclaimer lines, and the code review's fixes.
  Two things it could not settle in the web app, both for the engine: the CEO setup route requires a registered `project_id`, so the first run now makes the owner choose a project for the CEO, where `DESIGN.md` says the CEO works across every project; and the shell test fixture still answers `/v2/agents` with 404 by default although the engine serves it.
- `worktree-agent-a3d373ae295daf304`: the feature map tied to the code's types, a driver command that opens a feature by id against the fixture controller and runs the design checks, a browser test that walks the whole map, and the skill `.agents/skills/goblins-verify/SKILL.md`.
  Merged as `d2d1651` with 54 features, and the web checks pass on the merged result.
  The driver is `node tests/feature.mjs [feature] [--theme night|light] [--width desktop|phone] [--out picture.png]` in `apps/web` after a build, and the walk covers 192 views.
  A new tile kind, launcher tool, card kind or first-run step without a map entry fails `tsc`, so the Quests tile must add its entry when it merges.
  It found that six of the nine launcher tools in `DESIGN.md` are not in the new shell yet and show as disabled: terminal, browser, files, Git, quests and connections. Quests is in flight; the other five are remaining work for the shell, and the older workspace at `#legacy` still holds a terminal and a browser.
- `worktree-agent-a1f44d0888f87f8e7`: the Quests tile from `DESIGN.md`: each quest as a live stage map with one block per check, the checks of a chosen stage with their evidence, and the project's rules, on typed contracts with "not reported yet" where the engine serves nothing.
  Merged locally as `4894707` (tip `1b052ee`); the plan card and the tile draw stages through one file, `apps/web/src/ui/stage-graph.tsx`, top to bottom with stages that run together side by side.
  From live engine data today it shows quests, stages with their goblins and states, a verify stage's gate receipt as its check, and the reason a waiting quest waits.
  Everything else says "not reported yet" until the engine serves two routes, which belong to step 6 of the remaining work:
  `GET /v2/tasks/{id}/checks` returning `tier` and `stages` as a list of `{step_id, kind, depends_on, checks}` with `kind` one of plan, implement, verify, repair or review, each check with `id`, `name`, `result` (passed, failed or not_run), an optional `summary`, `ran_by` (`{kind:"engine"}` or `{kind:"goblin", step_id}`), and for a passed or failed check `commit` and `evidence {receipt_id, command?, output?, findings}`;
  and `GET /v2/projects/{id}/rules` returning `{rules: [{id, name, count, previous_count}]}`.
  Known gaps: `/v2/tasks` is still read through the shell's older unvalidated reader, a task whose stage is queued still shows working pips, and the engine's waiting reasons are not written in one style.
- `worktree-agent-aefd26e048cc08c73`: the five-card tour led by the CEO and the five ideas in the Help tile, with every teaching sentence in `apps/web/src/ui/help/help-content.ts`, the one file the design lint allows them in.
  Merged locally as `6598665`; the owner asked for it on December 8 and `DESIGN.md` has the Tour entry.
  Two cards say less than `DESIGN.md` intends, so that the product claims nothing it does not do yet: the quest card's press starts a new quest and leaves out "open a quest to see what passed" until the Quests tile lands, and the Away card says only that Shift Tab switches modes, because Away is a local setting until the engine work lands.
  Help's older line "Go away: the CEO decides and reports back" makes that claim already and is true only once Away mode merges.
  Whether the tour was offered is kept in local storage as `goblins-tour`, the way the mode and theme are kept.
- At 15:15 the owner interrupted the session, which stopped the keys, CEO, release and feature map workers; he then said to continue, and each was resumed from its transcript with its uncommitted edits intact.
- The agent install fix round is on the integration branch as the one commit `e99b70c`, taken from the branch tip `4789af5` as a tree.
  The worker reports every finding listed above fixed with a test except one, and the merged result passes the checks in the Linux clone with 544 tests.
  Two reviews of the round then found more, and a third round on the same branch is fixing them; they block a release, not a push.
  Life cycle, each traced: a failure journaled but not applied before a stop is never applied (`agents/observe.rs`); a login's `sign_in` marker is never cleared when the probe changes nothing else, which refuses every later sign-in (`agents/sign_in.rs`, `agents/mod.rs`); a second update before the first has worked replaces the proven fallback with an unproven version (`agents/life.rs`); a waiting candidate is switched on a probe from before a restart; and a probe or first turn that times out or gives no answer leaves the agent failed with nothing returning.
  The exploration test drives only the transition function, so its invariants about routing, switching and the catalog hold on a hand-written copy of the store and the service.
  Security: the archive check and the extractor parse an archive differently, so a hostile archive whose checksum the registry lists can pass the check and then extract a symlink or a parent path (`agents/archive.rs`); the fix is one in-process parser that both checks and writes.
  Redaction still passes a secret inside a word that holds a web address, a key and value separated by spaces, and short or single-class tokens (`agents/failure.rs`); sign-in method arguments and the turn failure report reach storage unredacted.
  An agent that writes inside its own install folder fails its next probe as changed and is rolled back, so what real agents write there must be established.
  Round three is on the integration branch as the one commit `14ac582`, picked from the branch's `37581aa`.
  Both reviewers confirmed the high findings closed, each with a test on the real store: archives are unpacked in-process by one reader that both checks and writes, accepting only `.tar.gz` and `.zip`, and the three life cycle bugs are fixed.
  A fourth round on the same branch takes what they found new.
  A passing failure on an updated agent's first turn, such as a network error, now rolls the update back and nothing retries; return only on a crash, a missing program or no answer, and otherwise after a failed fresh probe.
  Long-name and extended header records in an archive are not counted against any budget and the unpack thread cannot be cancelled, so a small hostile archive can hold a thread and race the cleanup of its staging folder.
  Redaction now hides dated model names and checksums, so the checksum mismatch message cannot be acted on.
  Lower: a digest error leaves a version unpinned silently, the checksum and the unpack open the download separately, and a first install that needs sign-in shows the wrong reason.
  Rounds four and five are on the integration branch as `005be6e` and `36fbe97`: all ten follow-ups fixed, and every made-up secret in the tests built at run time by `made_up_value` in `agents/failure.rs`.
  An updated agent that fails in an unclear way is now held on the new version, shown as failed with the agent's own words, and probed again at the controller's next look; only a crash, a missing program or no answer returns it at once.
  GitHub's secret scanner had reported three made-up values from round three as incident `42896787`, each a random-looking literal assigned to a variable named `token`; the owner marked it on December 8 and `4a8bf8a` adds a repository rule that matches exactly those lines.
  The scan before a push now also counts such lines and lines holding the owner's first name.
  The life cycle is now one transition function in `crates/goblins-core/src/agents/life.rs`, with an exploration test that stops between any two writes.
  Not fixed: the sign-in reply is still `{agent, sign_in}` where the web contract expects `{card_id}`, because the Command Center has no step card that carries an agent, a version, steps and a login session and closes when a probe passes; that card source, its route and a `step` kind are separate work.
  A conversation moves to an updated agent only when the new version reports `loadSession` and accepts `session/load` with the saved session id; otherwise it stays on its last version.
  Its work makes these lines wrong, still to be corrected: `docs/harness-protocols.md` 89, 94, 138 to 143 and 170, and `docs/operations.md` 110.
  Not verified live: real registry downloads, the redirect and address checks against real hosts, real agents and sign-in.
- Started on the evening of December 8, each on its own worktree branch.
  The Windows first launch that prepares WSL, Ubuntu and missing packages itself, as one explicit state machine behind ports (gate H06); it touches only the desktop crate and builds on Windows with `CARGO_TARGET_DIR` set to a local build folder.
  Corrections to the lines of `docs/portfolio-and-mobile.md`, `docs/harness-protocols.md` and `docs/production-publisher.md` listed in this section as wrong.
  The terminal and connections tiles for the shell.
  Composer parity for gates C06 and C09: drafts that survive a reload, Up and Down history recall, Escape to stop, the interrupt key and `@` file mentions.
  A stable generated name for every goblin, assigned by the engine at session creation from a data file and shown in the crew row, the tile title and the Quests tile; on December 8 the owner looked at the sidebar, which shows the stage's role where the name belongs, and asked whether each goblin still has its own name with its task under the CEO.
  The website page's downloads and truth pass, in the website repository's worktree, with nothing pushed or deployed.
  Merged since: the terminal and connections tiles with a reading pass (`e3e2c68`, `f34c0e9`), composer parity (`516a9ce`), and the checks timeline with role portraits (`37fbf19`), each verified on the merged tree.
  The Windows first launch is built on `worktree-agent-a1d2aeee9f36be44d` and not merged: a security review found that the elevated step located `wsl.exe` through the `SystemRoot` environment variable, which a process running as the user can point at its own program, and that Ubuntu, the Linux user and the packages were installed with no press; a fix round is running, and every change to the machine must wait for one press on a window that names what will be done.
  Goblin names are built on `worktree-agent-ab2c6dfd811a30a34` and not merged: the engine assigns a name from V1's list of first names when a session is created, and a review asked for the assignment order to come from the stored creation time and for creation not to read all history.
  Started on the night of December 8: the checking tiers, rules and the two Quests routes in the engine (steps 1 to 4 of the design below, with the first stage of a quest that has not started), the Files and Git tiles, and the version set to `2.0.0-1` with a rule that keeps every place it is stated in step.
  The Quests tile rework merged as `ceab6a7` after the owner asked for a roadmap and for the goblin styling to be fixed.
  The stage map is a line that branches and joins, laid out by `apps/web/src/ui/stage-graph-layout.ts`, left to right when its own width fits the stages and top to bottom otherwise; quests are grouped under their project; and every portrait sits in one round frame, placed by per-portrait ear line and head center in `apps/web/src/ui/goblin-art.ts`.
  Its pictures are in the owner's kept folder and were sent to the owner.
  The tour's review fixes merged as `4e90970`: its quest card now opens the Quests tile, and `apps/web/src/shell/preferences.ts` keeps the tour and tile area working when storage refuses.
- `worktree-agent-ae33901556a70cf78`: Away mode in the engine (remaining work, step 2), ported from V1's AFK contract at the V1 archive in WSL.
  Built at `0902c91` with 527 tests passing: the switch as one transition function in `crates/goblins-core/src/away/switch.rs`, routes under `/v2/away`, the CLI `goblinsd away`, and the tools `goblins_away_switch`, `goblins_away_decide` and `goblins_away_hold`.
  Not merged: a security review blocks it, and a fix round is running on these findings.
  - High: the owner's words the CEO quotes are never matched against a message he sent, so a CEO can invent them.
  - High: a hold whose request id is reused in a later stretch makes turning off fail and roll back, which the owner cannot reset, and the failing tick stops CEO wakes.
  - High, and wider than Away: anything holding the instance token in `<state>/connection.json` is the owner, agents are not sandboxed by default, and `from` is supplied by the client.
  - Medium: an unreadable switch is treated as not-Away when asking; `merge` checks the switch in a separate call from the `gh pr merge` it guards, and ship, push and commit do not check it; permission requests and connector approvals still reach the owner and expire after 300 seconds; the owner-only boundary rests on the CEO declaring `deletes_data` and choosing to hold.
  - Low: the model test's items, decisions and landings are hand-written model code and do not drive the real store.
  What the engine cannot yet do for Away: the CEO has no landing path, there is no verified backup, and there is no spend figure for a stretch.
  The web app now reads and switches Away through those routes (merged as `dc6eb86`): the mode word, Shift Tab, the sidebar row, Help and the tour all use the engine's switch, an unreadable switch is never shown as off, and the return report opens as one centered panel with what needs the owner first, as he asked on December 8.
  The report still lacks from the engine: a spent figure, whether a finished quest merged or failed, which goblin an item under way belongs to, and `changed_to` on a decision that was already changed, which the web contract already accepts.
- `worktree-agent-ad388aa3b597faa70`: the engine side of provider keys and environment variables: a keychain store, the routes the web contract describes, and delivery to an agent's session.
  Merged locally as `31ec7b8` after its fix round (tip `61a707c`), which the worker reports fixed all nine findings below; a second security pass on that round and the checks on the merged result were running when this was written.
  The round added: a stream scrubber that holds back any tail that could begin a secret and matches base64, URL, JSON and hex forms; `catalog/agent-variables.json`, which says which agents read which provider variable, with `POST /v2/keys/{provider}/agents/{agent}/remove`; `catalog/sensitive.json` for sensitive and refused names; a recorded store choice in `secret-store.json` with `POST /v2/secret-store` to change it; and the secret type in its own module, cleared on drop.
  Not fixed, and the largest open item in this area: ACP sessions run inside Bubblewrap only when a chat or task asks for it, API chats default to off, and probes, logins and installs never use it. Without it an agent can read the file store with its key and every unlocked keyring item over the session bus, so a key's limit to named agents holds only inside the sandbox. The contract says agents run through ACP run inside the sandbox.
  The second security pass found no blocker for the merge and left these, for a short third round on this branch:
  - Medium: `remove_key` in `environment/keys.rs` deletes the refusal rows, so removing a key and saving it again offers it once more to an agent the owner had taken it from.
  - Medium to low: `switch` in `secrets/mod.rs` copies, records, then deletes, so a crash or a failed delete leaves a secret in both stores; only items listed in SQLite are moved; and `read_record` follows symlinks and checks neither owner nor mode.
  - Partly fixed: the older Pi and non-ACP streams still scrub each chunk alone, and a value cut across two `tool_call_update` records is not caught.
  - Low: the refused variable names miss several that load code (`GIT_PAGER`, `GIT_EXTERNAL_DIFF`, `GLIBC_TUNABLES`, `OPENSSL_CONF`, `RUSTC_WRAPPER`, `DOTNET_STARTUP_HOOKS`, `ELECTRON_RUN_AS_NODE` and others); the sensitive name rules miss `PASSCODE`, `*_CREDS`, `*_SEED`; the scrubber's per-chunk cost and its map of streams have no cap; proxy addresses with credentials still pass to every child.
  - The reviewer's smallest sound change for the sandbox gap: run agent sessions, probes, logins and installs under the Bubblewrap profile by default on Linux and refuse to start without it; macOS has no equivalent profile yet.
  - A design for that was made from the code on December 8 and is the next engine work, after the agent install fix round, since it changes `agents/probe.rs`, `login.rs`, `install.rs` and `sign_in.rs`. Its decisions:
    `SandboxMode::Disabled` becomes `FullAccess` with no default, and gate B10's Plan, Standard and Full map to `ProjectReadonly`, `ProjectWrite` and `FullAccess`, the last needing an owner grant recorded with its scope and time, made only on a route that needs the instance token.
    Probes, sign-ins and installs always run in the profile, and at start the engine runs the profile on `/bin/true`; if that fails every agent shows as not ready with one step card and nothing runs unsandboxed.
    Mounts come only from the engine's records by agent id, never from a caller: a writable home per agent and account under `state/agents/<id>/home/<account>`, the install folder read-only, the worktree in the chosen mode, the git common folder and bridge folder read-only, and a tool-store list shown in Settings; any other path inside the state folder is refused, `state/secrets` included, which validation does not refuse today.
    Each agent's existing login is not copied into its new home, so the owner signs each agent in once more.
    Sign-in links leave the sandbox through `$BROWSER` and an `xdg-open` that run `goblinsd internal-open-link`.
    The broker stays the stdio bridge over loopback that exists today (`bridge.rs`, `mcp.rs`): it must list allowlisted tools as native tools, respect the allowlist when listing, take tokens from the secret store, and run an OAuth flow, none of which it does yet.
    On macOS the equivalent is `sandbox-exec`, without mount or process isolation.
    Steps, each mergeable alone: the startup self-test; no caller mounts and grants; the agent home with the sandbox on by default; probe, sign-in, login and install in the profile with the link shim; native connector tools; keychain tokens and OAuth; sandboxed stdio connectors; the macOS profile.
    Risks to test first: logins an agent keeps in the system keyring, toolchains installed under the owner's home, `git add` against a read-only common folder, and a session bus on an abstract socket, which the shared network would still reach.
  `acp_says_so_when_a_turn_ends_without_an_answer` failed once from a race in `harness/acp.rs` between the agent's startup message and the prompt; it belongs to the agent install fix round.
  Built in commits `fe6dc91`, `3520c02`, `b272a6a`, `17e6d1e` and `4863c47`.
  It adds `crates/goblins-core/src/secrets/` (Secret Service on Linux, Keychain on macOS, an AES-256-GCM file with its key beside it when no keyring exists), the routes for keys and environment, delivery through the session environment only, `child_process.rs` as the one way to start agent, login and npm children from an empty environment, a secret type that cannot be printed or serialized, and `[redacted]` in place of echoed values.
  It also fixed the two review findings in its scope and took `Command::new` sites from 23 to 19.
  Open on it: it is merging the current integration branch and passing the rules; its isolated keyring test skips where gnome-keyring is missing, as on CI, and must not; the macOS backend has never been compiled.
  A security review of `4863c47` found no stored value leaving through a response, error, argument list, URL or descriptor file, and these findings, which a fix round is working on:
  - High: `Journal::emit` scrubs each stream chunk alone, so a key an agent prints in token-sized pieces is journaled unredacted, and encoded forms are never matched.
  - Medium: saving a key puts it in the environment of every signed-out agent and grants it for good to any that then probes ready, where the contract limits it to agents that read that provider's variable.
  - Medium: the rule that a sensitive name must be a secret matches whole words only, so names such as `OPENAI_APIKEY` or `GITHUB_PAT` are stored plain and returned.
  - Medium: the store is chosen once per start and any bus error means the file, so keys can silently move between the keyring and the file.
  - Medium, macOS: Keychain user interaction is never turned off, so a locked keychain raises a dialog from the daemon.
  - Low: the Secret Service backend deletes before it creates; a plain variable may be named `PATH` or `LD_PRELOAD`; the secret type's guard is a text count that child modules can bypass; the file store's key is not written atomically.
  - The encrypted file protects only against the data file leaking alone: its key sits beside it, and any process running as the owner can read both, as it can read unlocked keyring items over the session bus.
    Whether ACP sessions run in a sandbox that hides the state folder and the session bus decides if per-agent limits are real, and the worker was asked to establish that.
  Its work makes lines 51 and 126 to 128 of `docs/harness-protocols.md` wrong, still to be corrected.
  The agent install fix round starts from the integration branch once this is merged, because both change `agents/probe.rs`, `install.rs` and `sign_in.rs`.
- `worktree-agent-a0b1ebf01a26b23c5`: the release workflow that turns a tag into signed installers, a signed update manifest and a draft release, in commits `0d581c5`, `9b27460` and `578efb2`.
  Merged as `9307b0e` after five rounds and a last review that said to merge; what follows is its history and what is still open.
  Its first security review found that three of its four signing jobs break the rule in `docs/production-publisher.md` that a signing job runs no repository or package code.
  The Windows job runs the Tauri CLI and a PowerShell Gallery module with the signing identity live, the update job runs an npm package with the update key in reach, and the engine job runs a repository script with the engine key; pre-release tags also skip the `main` check, and no hashes pass between jobs.
  It was then restructured in commits `d7c7d21`, `9f6b8e1`, `2db5b70`, `6a705d2`, `fa6ccf1` and `6833060` so that a signing job has no checkout, installs nothing unpinned and signs only files whose hashes it was handed, and merged the integration branch as `be948f2`.
  A second review confirmed the signing jobs now meet the rule and found one new high problem, which a third round is fixing: the MSI is signed with only the program inside it checked, so the unprivileged bundling job could add files or an install-time action.
  The same round makes `sha256sum --check` strict, compares the publisher after signing, and re-checks the pinned minisign release and its key format.
  Running the scripts suite in WSL from a Windows worktree needs `GIT_DIR` and `GIT_WORK_TREE` set, because Linux git cannot follow the worktree's `.git` path.
  The fourth round (commits `ae6facd`, `f798d7e`, `51b4f68`, `f9035ce`) replaced the deny-list with exact equality against `apps/desktop/src-tauri/windows-installer-content.txt`, split the content check from the signature check, and added a pull request job in `native-desktop.yml` that builds an unsigned MSI and runs the content check.
  Most of that expected content can only be recorded from a real build, so the branch was pushed as `wip/release-pipeline` and run `48165707605` of the desktop workflow was dispatched on it; it is expected to fail and list the real tables, which the worker then reviews, records and pins, with the WiX binary's hash, before a second run and a last review.
  Windows now ships an MSI and not an NSIS installer, because the NSIS uninstaller is generated and signed inside the bundler; the MSI installs per machine with an administrator prompt, a pre-release tag must be numeric such as `v2.0.0-1`, and each run asks for five approvals.
  On December 8 the owner chose the MSI on my recommendation, for long-term maintenance; `DESIGN.md` now says the app installs from each platform's own signed package and that the first launch prepares what the machine lacks.
  The worker is moving the development build from NSIS to the same format.
  The app's first launch does not yet prepare WSL itself: it checks WSL and Ubuntu and names the command to run, so running the WSL install with administrator rights, showing each step and surviving the restart is product work still to build.
  The workflow cannot enforce its own rules against someone who can push a changed workflow under a version tag: the boundary is the `release` environment (owner as required reviewer, administrator bypass off, deployments from `v*` tags only) and a tag ruleset on `v*`.
  Agents on this machine act through the owner's own GitHub token, which can push tags and approve deployments; no agent pushes a version tag or approves a release deployment, and a separate identity without those rights is the owner's to set up.
  Not resolved: the `.p12` password is a process argument to `security import`, and the Linux build's `apt` packages and Node binary are pinned by version and not by hash.
  Its work makes line 37 of `docs/desktop-lifecycle.md` and line 11 of `docs/production-publisher.md` wrong, still to be corrected.
  It has never run and cannot be proven until the owner has placed credentials and a pre-release tag is run.
  As written it reads, from an environment named `release`, the secrets `AZURE_CLIENT_ID`, `AZURE_TENANT_ID`, `AZURE_SUBSCRIPTION_ID`, `ENGINE_SIGNING_KEY`, `APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD`, `APPLE_API_KEY`, `APPLE_API_KEY_ID`, `APPLE_API_ISSUER`, `TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`, the variables `SIGNING_ENDPOINT`, `SIGNING_ACCOUNT`, `SIGNING_PROFILE`, `SIGNING_PUBLISHER` and `APPLE_SIGNING_IDENTITY`, and the repository variables `TAURI_UPDATER_PUBLIC_KEY` and `ENGINE_SIGNING_PUBLIC_KEY`.
  It also needs the version in `tauri.conf.json`, still 0.1.0, set to the tag's version, and the installer does not yet prepare WSL.
  The fifth round (`8a8abb6`, `1cbdb2f`, `19ba832`, `f3cec13`) pins the MSI summary properties, accounts for every stream and storage in the installer file, refuses to install an older version over a newer one, and adds `.github/CODEOWNERS`; run `48175646961` passed its Windows content check with no differences.
  The reviewer's last pass found nothing blocking and three low items.
  The code owner list missed files a release reads, and `fb9a757` widened it to the whole `.github/` folder, the manifests and lock files, `build.rs`, `Info.plist`, the attributes files, `deploy/` and `docs/production-acceptance.md`, whose checkboxes the stable release gate reads.
  The stream listing loop also ends on an error result, and a table with a crafted name could forge a summary line; both are a sixth round on the same branch, to be proven by one more run on `wip/release-pipeline`.
  Accepted and unchanged: Tauri 2.13.0's installer template looks up the install folder under the current user's registry while the installer runs elevated, so a process running as that user can point an upgrade at a folder it can write to.
  Removing that takes a newer Tauri that drops the lookup for per-machine installs, or our own copy of the template kept in step on every Tauri upgrade.
  Unproven until a credentialed pre-release run: Azure signing, the signed installer's stream check, Apple signing and notarisation, minisign with the update key, and the update path.
  The sixth round (`a2be27b`, `f19ff1a`) fixed both and merged as `0fcc288`; run `48178333893` passed the Windows content check on it.
  The website links a download as `releases/latest/download/<asset name>`, as V1's page does, which needs asset names that do not change between versions.
  The draft job uploads `Code-Goblins_<version>_x64.msi`, `Code-Goblins_<version>_aarch64.dmg` and `Code-Goblins_<version>_amd64.deb` with their signatures, the macOS update bundle, `latest.json` or `preview.json`, and `SHA256SUMS`.
  A seventh round adds byte-for-byte copies as `Code-Goblins_x64.msi`, `Code-Goblins_aarch64.dmg` and `Code-Goblins_amd64.deb`, listed in `SHA256SUMS`, so the website's links never change.
  macOS is built for Apple silicon only.
- The SIQstack website page for V2 is branch `feat/goblins-v2` in a local worktree of the separate `SIQstack-Website` repository; the branch is pushed as a backup on the owner's instruction, and it must not be merged or deployed without his go-ahead.
  A read-only survey on December 8 (he said "Yes, open it") found the page is not ready to go live, and that merging it now would replace the live V1 Windows installer on the site's `main` with "Coming soon".
  The site is Next.js on Vercel, `goblins.siqstack.com` serves `/goblins`, the route is `src/app/goblins/page.tsx`, the content is in `src/data/goblins.ts` and `src/components/goblins/`, and CI runs the content check, tests, type check and build.
  It offers no download (`goblins.ts:40` marks the release pending); its six V2 screenshots do not exist yet and come from `npm run goblins:sync-media` once the release has them; its artwork is V1's.
  Statements that are not true until the work behind them lands: "signed installer" and "notarized app" (`InstallTabs.tsx:10,16`), "Updates take one press" (`InstallTabs.tsx:36`), Away mode (`GoblinsLanding.tsx:17`, `goblins.ts:94`), the live tiles (`GoblinsLanding.tsx:15`, `goblins.ts:91`), the installer setting up WSL2 (`InstallTabs.tsx:11`), and a download promised in `public/llms.txt:23`.
  V1 leftovers: the Work card reads `.siqstack/content.json:111-120`, which overrides `projects.ts`, and `ServicesBento.tsx:149` still describes V1.
  The branch tracked `origin/main`, so a plain push would have aimed at `main`; it now tracks `origin/feat/goblins-v2`.
  A pass on December 8 left six local commits on that branch, `ab2396b` to `e51752e`, not pushed, with every check the site's CI runs passing.
  `src/data/goblins.ts` now holds one record with the release state, the version and each installer's unchanging name and `releases/latest/download/` address; while the state is `pending` the page links no file.
  Going live is one line, `state: 'released', version: 'v2.0.0'`, then `npm run goblins:check-release`, which fails unless the newest release is that tag, `SHA256SUMS` lists every installer and every address answers, then the deploy on the owner's word.
  Every claim on the page was tied to a gate or to `DESIGN.md` or reworded, the V1 leftovers on the Work and Services cards describe V2, and `public/llms.txt` promises no download while pending.
  The page still needs six captures from the real app in `docs/screenshots` at the release tag: `desktop-window.webp`, `hero.webp`, `goblin-tile.webp`, `command-center.webp`, `playbook.webp` and `away-recap.webp`.
  For the owner to decide: the page says Windows 10 or 11 while only Windows 11 was tested; it says Ubuntu 24.04 on amd64 with no support matrix written; and its macOS step assumes the default disk image.

## Remaining work, in order

This list was written before the trim of December 10: skip every item that belongs to a gate that moved after 2.0, and follow the order in the first section of this file.

1. Merge the work in flight.
2. Away mode in the engine, ported from V1's AFK contract (rules are in the acceptance document, section A).
   After it, assignment and overlap, which the owner put into 2.0 on December 8 with "Yes add it all for 2.0": one engine record of what is running, where, on what and since when; stages that name what they will touch; a wake when two running goblins edit the same file; one line per open quest at the start of a session; and the CEO's choice among adding work to the session that holds it, queueing it, or starting a new session, with the reason on the quest's card.
   It is not started: it changes the same controller files as Away mode and waits for an engine build slot.
3. Remove the older per-agent drivers so ACP is the only driver, then qualify each starter agent live.
4. Wire the web contract to real routes: accounts, keys and environment in the keychain, usage and spend, updates, storage.
5. Shared rules and skills, lean sessions and the compaction capability (acceptance document, section B).
6. Checking tiers wired into tasks, the loop stage, and connectors as native tools through the broker.
   With it, the checking design the owner approved on December 8: the engine's built-in rule kinds with rules kept in the project's repository, and the Quests tile's stage map with one block per check (`DESIGN.md`, Layout; acceptance document, section G).
   Items G10 to G14 in the acceptance document are the part he placed after 2.0.
7. macOS: the built-in sandbox mirroring Bubblewrap, a launch service and a real run in CI.
8. Release: stable channel, signed and notarised installers on GitHub Releases, one-press updates, the installer for Ubuntu's missing tools.
9. README with final screenshots, the update note, the website page, then publication on the owner's explicit approval.

On December 8 the owner added a verification standard, to be built into that work as code and not left as prose:

- A feature map: one typed list in the web app of every feature by its product name, how it is reached and what marks it on the page, checked against the tile kinds and launcher tools in code so that it cannot drift.
- A driver that a worker calls to open a named feature against the fixture controller, run the in-page design checks in `apps/web/tests/inspect-ui.mjs` and save a picture, so that a worker verifies its own UI work without exploring the page each time.
  Start both after the shell wiring branch merges, because that branch changes the feature set.
- Each state machine the acceptance document names (agent install, update and rollback; CEO wakes and once-only decisions; the Away switch; the merge train) becomes an explicit transition function with a test that explores every event sequence up to a bound and asserts the contract's invariants.
- TLA+ models, for the protocols that cross a controller restart or two clients.
  On December 8 the owner said "Yes you can download", and Java 21 and TLC 2026.12.06 are in WSL in a local folder; both downloads matched their published checksums.
  `specs/tla/CeoWake.tla` and `specs/tla/AgentUpdate.tla` are merged as `010b027` with `scripts/check-models.sh` and a `models` job in `check.yml` that has not run yet.
  Both describe the contract and pass in about a minute, 1,921,004 and 12,125 distinct states.
  Changed to follow the code as built, they break the contract in eight ways; the variants and their traces are in the owner's kept folder, which lasts only as long as that session's scratch folder.
  The five in the CEO wake went to the CEO under load fix round: wakes lost while a successor CEO has not started, a wake duplicated after a stop, a question stored and tracked in two writes, a wake queued to a conversation that was just replaced, and an approved step left never run when the engine stops between claiming it and creating its task.
  The three in agent updates are listed with the agent install findings.
  A model does not check the code: after a fix, a regression test must drive the real controller through the trace.
  Lean is not installed and nothing here needs it yet.

## Gate audit of December 9 at `1012dcb`

This audit was written before the trim of December 10 and before the merges of December 9: the entries for the 24 moved gates no longer block 2.0, and several other gates have moved forward since.

A read-only audit of every open gate against the tree of `main` at `1012dcb`, from the code and test names with nothing run; it replaces the two audits of December 8 for planning.
Totals: 1 ready (D04), 56 partly built, 7 with nothing substantial (B11, C05, D01, E06, E12, E13, H09), and 4 closed.
"In flight" below means a worker or a cloud session held it on December 9; "queued" means designed and not started.

What each open gate still lacks:

- A01: no owner rules or skills folder is bound into any agent's session; no test hands the CEO role to a successor on a different agent (cloud session `wip/shared-rules-skills`).
- A02: the wake is one line per task, not grouped by project (`ceo_wake.rs` `compose()`); no test holds the single builder slot behind a goblin's open question; then a live CEO.
- A03: no parent and child task record, no bridge tool for a goblin to start a child, no child cap, and no test that drives one parent through cap, routing, cancellation, priority and starvation.
- A04: a dependent stage starts from the frozen base, not its predecessors' verified head; connectors and lane are instruction text only; no owner edit or save of a playbook; no stop for the direction the owner approves as pictures; no loop stage at all.
- A05: deleting steps are refused, not run after a restorable backup (needs H08); the report's spend is not reported (needs the turn record); the CEO cannot land Deep or Critical work.
- A06: start time and repeat exist on a plan, but no tool or screen sets them and missed runs are skipped silently (cloud session `wip/scheduled-asks`).
- A07: a stalled task cannot move to another agent; the only pause is native takeover, which is refused for ACP (cloud session `wip/task-takeover`).
- A08: no fingerprint and no issue filing; the turn record has no tokens, cost, tool errors or stall mark; `/v2/usage` is unserved (cloud session `wip/root-issues`; the turn ledger with accounts and usage).
- B01: the client sends no capabilities at initialize; the role rides in the prompt text; no reader for the MCP registry format, OAuth callback or keychain token store; the ratchet does not count `HarnessVendor` branches; no task-level test of a registry agent.
- B02: the qualification run sends one prompt and cancels all permissions, with no cancel step, second turn or connector call; routing gates on the probe and there is no qualified state or "not yet qualified" word; `README.md` claims turns for agents with no recorded run; then live runs of Claude Code, OpenCode and Pi.
- B03: `wrapper.rs`, `pi_rpc.rs`, `steering.rs` and the native profiles are still live; nothing moves a native session id to session load.
- B04: one home per agent and no `/v2/accounts` (in flight); no callback forwarded into WSL; no "needs a forwarded connection" state.
- B05: a usage limit takes the whole agent out of routing; `/v2/usage` and the per-use warning are missing (in flight).
- B06, B07, B08: the decision model, the eleven classes, the price catalog, the ceiling and the owner's controls (in flight, engine and web).
- B09: outside Away a request expires after 300 seconds; no test answers a request after a restart (cloud session `wip/lasting-permissions`).
- B10: the macOS sandbox returns unavailable; then live runs on WSL2 and a Linux desktop.
- B11: nothing built; the design is in this file (queued).
- C01: tool, permission and sub-agent events ride inside one custom event; no official AG-UI client in the web app; one assistant id per run; no pinned version; no HTTP reconnect test.
- C03: only the plan card takes notes; a line chart is a static bar list; no run with the engine feeding two browsers.
- C04, C05, C06: timestamps, copy, logos, the picture viewer, attachments and the skill list (cloud session `wip/v1-parity-web`); tool rows cannot show terminal output because the client sets no terminal callbacks; the upload route (in flight on `wip/web-routes`); file mention search runs in the page over a list cut at 10,000 paths.
- C07: the queued row has no Edit; the composer has no line saying a message is queued; no test drives a queued message through an uncertain, failed or cancelled turn.
- C08: no engine route runs one command under the chat's sandbox and records it.
- C09: drafts live in one browser's storage; no engine draft record with a revision; search (cloud session `wip/conversation-search`).
- D01, H09: no importer for rulings, memory files, lessons or the startup catalog, and no rehearsal script.
- D02 to D09: the context layer (in flight; pull request 48 holds steps 1 to 4).
- D04: ready, from the evidence line on `84b11c1`, if the owner accepts environment variables as "configurable model"; repeat the run after the context layer merges.
- E01: closing the last window ends the app and the tray; Restart UI equals Reconnect, with no Restart controller and no Stop engine; drafts and layout sit in storage tied to an origin that changes with the engine's port; then installed runs on Windows and macOS.
- E02: one assertion away, counting requests in the crew suite.
- E03: no review record exists.
- E05: file save, permissions, history and notes routes (in flight); single-line comments only; unified view only; no opener for the editor or file manager; only the pull request link.
- E06, E07: the browser engine (queued); the web lacks a site approval card kind and ignores the reloaded message.
- E08: no revise route (in flight); the question card sends no annotation; no number keys; only four card kinds where V1 had eleven; no answer history; no native notifier.
- E09: charts and tables have no open action and no tile kind.
- E10: the light theme has no scenes; rendered contrast is measured in the night theme only; no suite emulates touch.
- E11: accounts, usage, updates, storage, CEO choices and compact routes (in flight); diagnostics in Settings, This computer (pull request 97); no step cards for a missing key, a locked keyring or an expired sign-in; catalog sign-in still routes on a declared state; no project environment file linked into worktrees; key rows show no characters of a key (pull request 97).
- E12, E13: the goblin screen and computer use (engine in flight, tile queued).
- F06: each worktree builds its own target folder and no package store is shared or linked at worktree creation.
- G01: size limits, repair budgets and the model for each role are constants, not policy; no contract template per tier; helpers get no tier.
- G04: a reviewer equal to the worker is accepted on direct creation; every tier stage runs on one reviewer; the tester's sandbox holds the source and attachments are text only.
- G06: Deep and Critical landing, the hold and the train (in flight, engine and web); no installation name on branches or receipts; the default branch comes from a cached ref; a squash landing is recognised only from this engine's own receipt.
- G09: the storage view, the limit and housekeeping (in flight on `wip/retention`).
- H01 to H04: the phone's engine side (pull request 47), its web side (queued), push and the Tailscale reader (not started).
- H05: the Debian package carries the Herdr Core 0.1.23 whose checksum the build verified and depends on git, bubblewrap, passt and xvfb; `scripts/check-linux-package.py` fails a package without them in the release job and in the Linux job of `native-desktop.yml`, whose smoke now starts the installed app with no engine running and requires its own engine on the packaged Herdr Core; that smoke passed on a runner for the first time on pull request 99, the release workflow has never run signed, then clean installs.
- H06: on Linux and macOS setup only reports and installs nothing; the Debian package now depends on `passt` (H05), and no other package list has it.
- H07: built on `feat/h07-agent-programs`: each agent's program is recorded with its installed and offered version (catalog `agent-programs.json`, table `agent_programs_v1`, `program_finding` never calls a program current because its adapter is), an owner-installed program keeps its own update command, and the setting to apply agent and connector updates by themselves when idle (off by default, `/v2/updates/preference`, `may_apply_now` never picks the app or a busy agent). Wired together on the same branch: every check, `GET /v2/updates` and both presses included, reads the agents' programs at once, one cold read per agent at a time (a reading is kept as long as a fetched registry, 15 minutes by default, and taken again when the adapter changes), and lists each with `part` `program`, its installed and offered version, the state `elsewhere` (Goblins never applies it) and the reason, such as the owner's update command, or as unchecked with the reason, a failed reading included; adapter rows say `part` `adapter`. The web reads `part` (optional, so an older engine still parses), keys rows by kind, id and part, and shows a program row with its name, both versions and the reason, with no button and outside Update all and the notice. The controller's one-second tick claims a check every six hours without a new timer, runs it apart from the tick, and when the setting is on and Away is off applies only what `may_apply_now` allows through the per-agent press path; just before each agent it asks again whether the agent is idle, the setting is still on and Away is still off, and stops the agents after it otherwise. Operation IDs are `auto.` and a digest of the check's time and the agent, so each attempt is in `agent_operations` like a press; an error mid-pass keeps what the pass already applied or refused, and the tick prints the applied, the refused and why a pass stopped. Still open: a refusal kept where the owner sees it, not only printed; starter programs installed into versioned folders of their own; running an owner's update command; proving an applied automatic update and a busy agent left alone on a machine with Bubblewrap; the desktop updater is unwired and has no plugin.
- H08: snapshot, same-machine restore, clone (new identity, cache namespaces, bridge tokens and phone address; phones and workers revoked), per-module versions that refuse a newer state or backup, an owner-only database and archive months, the scheduled archive of settled quests on the controller's tick and `goblinsd uninstall` are built and tested (`backup.rs`, `backup/restore.rs`, `archive.rs`, `uninstall.rs`, `tests/state_backup.rs`, `tests/safe_uninstall.rs`, `goblinsd/tests/storage_api.rs`); chats with no quest and the bound CEO chat's old turns are archived after 14 days since pull request 104; still missing: the web cannot show an archived chat; the Windows MSI and the Linux package do not run `goblinsd uninstall` and no screen offers backup, restore or uninstall; the restore test that mounts a folder needs Bubblewrap; a restore and uninstall on a clean machine are not recorded.
- H11, H12: final screenshots, the line that the Mac follows, the website change and a publish step.

Work nobody holds yet, one branch each, in the order it should start:

1. Qualification and one driver (B02, B03, B01): the six-step run, a qualified state that gates routing, the "not yet qualified" word, rollback keyed on qualification, then deleting the older drivers and moving native session ids to session load.
2. Connectors from the MCP registry (B01): a `server.json` reader, an allowlist, an OAuth callback and keychain tokens.
3. AG-UI conformance (C01): standard events, an id per text segment, a pinned version, the official web client and an HTTP reconnect test.
4. The V1 importer and its rehearsal (D01, H09).
5. Delegation and code between stages (A03, A04), after the branches that change `tasks.rs` have merged.
6. The engine-run loop stage (A04), beside `task_checks.rs`.
7. Playbook editing, the wake grouped by project and the blocked-question test (A04, A02).
8. Stream and queue completion (C03, C04, C07, E09), after the parity branch merges.
9. Engine-kept drafts and the `!` route (C08, C09, E01).
10. Command Center cards (E08, E11): number keys, the seven missing card kinds with engine sources, step cards, annotations and answer history, after pull requests 45 and 46 merge.
11. Git tile remainder (E05), after `wip/web-routes` merges.
12. Settings remainder (E11): diagnostics, host-managed controls, removing the declared sign-in state, the project environment file.
13. Design proof (E02, E03, E10): the one-poll assertion, daylight scenes, light-theme contrast on every tile, touch emulation, then the review record.
14. Delivery hardening (G01, G04, G06), after the landing train merges.
15. Shared caches (F06); needs a Linux host with user namespaces.
16. Phone push and the Tailscale reader (H03, H04), after pull request 47 merges.
17. Install path (H05, H06, H07): a clean install of the Debian package on a Linux desktop, setup steps on Unix, the three-part agent update.
18. Desktop lifecycle and the app updater (E01, E08, H07); needs Windows and macOS runs and a signed release.
19. The macOS sandbox (B10); needs a Mac.
20. The WSL sign-in callback (B04); needs Windows.
21. Browser web pieces (E06, E07): the site approval card and the reloaded message.
22. Release documents (H11, H12).

What only the owner can supply: a Claude Code sign-in, an OpenCode key and the OpenRouter key saved again through the engine; a second account of one provider; a token that reads Actions billing; a clean Windows 11 machine without WSL, a clean Linux desktop on X11 and on Wayland, a Mac, and a real phone on Tailscale; the company's Apple membership; a copied V1 home with its project mapping; Mobbin access and the E03 waivers.

Contract wording the audit could not test or found in conflict, each with the wording proposed to the owner; none is applied until he says so:

1. H05 and H12 form a cycle: no stable build until every gate closes, yet H12 closes only by publishing it. Proposed: H05 closes on a signed stable candidate draft from `main`, H12 on its publication, and the stable build requires every gate except H12.
2. The drivers are removed "once Claude Code and Codex pass", but Codex is not qualified in 2.0. Proposed: once Claude Code, OpenCode and Pi pass.
3. Two conditions for being given work. Proposed: a new or updated version is probed, then qualified, and only a passing run makes it eligible.
4. B09 "persistent" is ambiguous. Proposed: a request stays open with no client connected and across a restart until its turn ends, answerable from any paired client, with no lasting grants in 2.0.
5. No interface reports what fills a context. Proposed: shown where the agent reports it, and said so where it does not.
6. The protocol may define no system prompt field. Proposed: where the pinned version defines one, otherwise as the first block of the first prompt.
7. "The engine never opens a browser" against the pinned Chromium. Proposed: never for a sign-in.
8. A saved Anthropic key would sign a subscription agent in per use. Proposed: except an agent signed in to a subscription, unless the owner picks the key for it.
9. Send now: no protocol field advertises input during a turn. Proposed: a message sent during a turn queues and the composer says so, and Send now returns when a pinned protocol version defines it.
10. C08 names PowerShell though every agent runs inside WSL2. Proposed: drop it, or limit it to the owner's own terminal.
11. "Harness-specific image transport". Proposed: the image transport each agent advertises over the protocol.
12. D02 "the same hits from Redis and from SQLite" contradicts D06's semantic hits. Proposed: every hit carries its provenance with or without Redis, and without it the call answers keyword-only and says so.
13. The latency bound will flake on shared runners. Proposed: a dispatched live run fails below the recorded recall floor or above one and a half times the recorded p90, with eight clients searching while one index rebuilds.
14. "No approval is decided from the cache" is a property, not a test. Proposed: a test fails the build when a module other than the cache readers uses the Redis client.
15. "The CEO starts a task". Proposed: a task the CEO proposes starts on the owner's approval, or on the CEO's decision while Away.
16. Away "including landing verified work" against the Critical row. Proposed: Mechanical and Standard land, Deep and Critical wait for the owner.
17. "A test merge": the engine uses line proximity. Proposed: change lines within three unchanged lines of each other against their base.
18. Work per tick. Proposed: does not grow with waiting plan nodes or history, and at most linearly with queued sessions.
19. A root issue on a public host. Proposed: the filed issue holds only the fingerprint, the failing check and file paths.
20. A tier "frozen" yet raised. Proposed: set at creation and recorded, afterwards only raised, each raise recorded.
21. Risk by "path and size". Proposed: risk paths match by path; size and spread choose among Mechanical, Standard and Deep.
22. "Without reading the code" and "strongest model". Proposed: a tester whose sandbox holds the built product and not the source; the model the policy names for the adversary role.
23. "The train splits". Proposed: the second entry, verified again on the new tip, fails and returns to its worker, and the next entry lands.
24. A squash by another installation. Proposed: recognised when the host reports its pull request merged at that head, or the engine holds a merge receipt.
25. Pre-release Macs are signed under a person. Proposed: every stable installer carries the company's name, and a pre-release Mac signed by a person is labelled so.
26. "Changed from history" against once-only decisions. Proposed: a changed answer is a new decision linked to the first, refused once the asker has acted.
27. A06, H01 and H02 have no acceptance sentence and A07's move appears only in its title. Proposed: one testable sentence for each.
28. The required E09 and the deferred image editing share an id. Proposed: rename the deferred one.
29. "The browser installed once" and "Chrome". Proposed: the pinned Chromium in both.
30. Seven sentences are repeated across sections. Proposed: keep each once.
31. "Not redesigned" and "V1 directives" cannot be tested. Proposed: Away passes a V2 test mapped to each V1 test, and the directive list is named.
32. "System tray" names no behaviour. Proposed: a tray icon that keeps the app running after its last window closes and reopens it.
33. "V1 delivery modes" is undefined. Proposed: name the four tiers.
34. E03's evidence cannot be a CI artifact that expires. Proposed: the review and its captures are committed.
35. `docs/capabilities.md` still says a native desktop wrapper is outside this build; that is a document fix.

## Engine design for checks, rules, assignment and overlap

Made from the code on December 8 by a read-only design pass.
Steps 1 to 4 (checks and rules) are built on `worktree-agent-a62b65a12082916c1` and in a fix round after two reviews, listed under work in flight; steps 5 to 8 (assignment and overlap) are not started.
It rests on these facts.
`checking.rs` defines the tiers and `decide`, and nothing at task creation calls it; `playbooks.rs` `instantiate` drops the playbook's tier and class.
Every task runs plan, implement, verify and review with repairs capped at 3 (`tasks.rs`).
A gate receipt binds the command, both fingerprints, HEAD and the environment digest (`gates.rs`).
The paths an agent edits reach only each turn's `events.jsonl`, so they cannot be queried by project or session.
Each stage starts a new chat whose prompt is built once in `add_chat`.

Checks and rules, one worker, in four steps that each merge alone:

1. Tier at creation.
   `create_task` stores `{tier, reasons, raises}`: the higher of `decide` on the built-in class and on the classifier's class, raised to the playbook's floor and by risk paths from policy and from the rules file.
   Each passed gate runs `decide` again on the real diff and may only raise.
   Files: `checking.rs`, `delivery_policy.rs`, `playbooks.rs`, `application.rs`, `tasks.rs`.
2. `rules.rs`.
   The rules file is `.goblins/rules.json` in the project's repository: `{rules: [{id, name, kind: forbidden_text | count_down | fixed_files, text, paths, except, counts, files}], risk_paths, features}`.
   It is read at the base commit and evaluated over the paths changed since base, with literal text only.
   In a quest's own edit of that file, lowering a count or adding a rule passes; raising a count, removing a rule or adding an exception fails unless `rule_changes_v1` holds the owner's decision for that exact file digest.
3. Checks on the verify step, as rows in `task_checks_v1` written where the gate passes.
   A failed rule leads to a repair as a failed gate does; gate and review checks are derived, and a check the tier requires that the engine does not run is `not_run`.
4. Routes: `GET /v2/tasks/{id}/checks`, `GET /v2/projects/{id}/rules` and an owner-only `POST /v2/projects/{id}/rules/decisions`, with a test that parses the replies against `apps/web/src/settings-api.ts`.

Assignment and overlap, a second worker, in four steps:

5. The edit record.
   The ACP wrapper keeps `edits.json` of worktree-relative paths from diffs and from edit, delete and move locations, the reconcile copies it into `chat_edits_v1`, and `task_sessions_v1` ties chat, task and project with a start time.
   `git status` at each stage boundary catches edits made through a shell.
6. Claims and assignment.
   `NodeSpec` gains `touches` (folders or `feature:id`, empty meaning the whole project) and `assignment {choice: join | queue | new, behind, reason}`.
   A node waits, naming the quest it waits for, while its claims overlap an active task's claims or recorded edits.
   The next safe boundary is the held task reaching Ready, which the queue already waits for.
7. The overlap wake.
   Each tick one query joins new edits to other active tasks in the project into `edit_overlaps_v1` with a unique pair, which with the wake transaction makes the wake fire once across a restart.
   Both tasks hold before their next step, and `goblins_overlap_decide` names the one that continues.
8. The session digest: `add_chat` adds one line per open quest in the project, up to a cap.

The halves share only `TaskRequest.touches` and lines in the router.
Pure functions that get an exhaustive bounded test: `claims_overlap`, `classify_rule_change`, `overlap_hold`, and that a tier never goes down.
No new TLA+ model: admission runs in the scheduler's one transaction, and the once-only wake is the cursor protocol `CeoWake.tla` already models.
Established while building steps 1 to 4: goblins do not commit in their worktrees, because no stage prompt asks them to and the sandbox mounts the shared Git folder read-only.
So a check carries `commit` only when the worktree was clean at HEAD, and the web contract takes `commit` as optional.
Not established: whether real ACP adapters report a diff or a location for every write; the engine has no feature map to read, so `features` in the rules file is a proposal; and the web app has no field for `assignment` yet.

## Design for carrying V1 over

Made on December 8 by a read-only study of the V1 archive and the V2 code, for gates D01, H09, B06 and B07; none of it is built.
The study read structure and counts only, never the text of a ruling or a memory.

What the V1 home holds, in the V1 archive in WSL:

- The owner's dated rulings, word for word, in `data/overlord.md`, with no tier markers, so every one counts as pinned.
- 84 logged answers to goblins' questions in `state/rulings/ruling-*.json`.
- 1,829 fact files in `data/memory/` with frontmatter, `MEMORY.md` with one pin, a memory archive, and 1,777 decided lessons in `state/lessons/decided/`.
- The startup catalog `data/memory/startup.json`: version 1, 1,832 sources and 4,094 byte ranges, each with a SHA-256; its schema is in `build-clone/docs/contract/memory.md`.
- `data/routing.json` with 10 lanes and no decide block, so the decision model was never turned on in this home.
- V1's classifier is code and not data: 11 classes, each with risk and complexity, decided by ordered patterns over the ask; its only labelled cases are its own tests.

What V2 lacks: project notes hold editable text for one project and overwrite on save, with no fleet scope, byte range, digest, authority, tier or expiry; there is no place for the answer log, the lessons or the catalog; there are 4 task classes with keywords in code; and `decision_model.rs` has one provider's address written into the engine.

The design, in steps that each merge alone:

1. Engine: `classification.rs` with `crates/goblins-core/policy/classification.json` holding V1's 11 classes, their risk, the ordered patterns and the escalation set, and a parity test against cases ported from V1's own tests.
   It needs the `regex` crate and widens `TaskClass`, which changes checking tiers and playbook files, so it belongs with or after step 1 of the checks design.
2. Engine: the decide block as data with a required base address and no provider named in engine code; an answer may raise a class or tier and never lower it; each call stores the tokens and cost the reply reported.
3. Script only: `dispatch-policy.py` carries a V1 decide block across switched off and prints every V1 key it did not carry.
4. Engine: `goblinsd v1-import --from <copy> [--dry-run] [--project <v1 name>=<v2 id|unmapped>]`.
   It runs offline under the controller lock, reads only a copy, and refuses if a source file changed while it read.
   Original bytes are kept once per file by digest, and a record is a byte range into them with its authority (ruling, fact, history, answer or lesson), scope, projects, tier, expiry and approval; text is never re-encoded.
   Records cannot be updated or deleted, retirement is append-only, and only the owner retires a pinned record.
   Every V1 project name must be mapped to a V2 project or marked unmapped, and unmapped records are visible to the owner only.
   A second run over the same copy writes nothing; a changed copy makes a new import that supersedes the old one.
   The dry run prints counts and refusals, never record text.
5. Script only: `scripts/v1-rehearsal.py` for H09, which imports a read-only copy into a scratch state folder, rebuilds every source file from the stored ranges and compares digests, checks counts against its own, and checks that no project sees another's records.

The owner must check himself: the project mapping (9 of the catalog's 22 project names match no folder in the owner's projects folder), a few of his rulings as the import shows them, which V2 account each lane maps to, and whether to turn the decision model on.
Not established: whether each catalog digest still matches its file, whether the Windows copy and the WSL archive are identical, and whether new tables require a higher `SCHEMA_VERSION`.
The real V1 briefs and all ruling text stay out of the V2 repository.

## Design for the usage, accounts, updates, storage and compaction routes

Made from the code on December 8 by a read-only design pass, for gate E11 and the acceptance text on the turn record, prices, updates and disk; none of it is built.
What exists: each turn has a state and timestamps, and `usage.json` holds context used, context size and the agent's own cost figure, copied onto each turn (`harness/acp.rs`, `harness/service.rs`); tokens by kind exist only in the older drivers; a provider's "limit reached until" is recorded with its retry time (`agents/failure.rs`); agents already update beside the old version and roll back; the engine measures only free disk space; no file carries a price; no model name is written in any crate, but `decision_model.rs` names one provider's address; ACP has no request that asks an agent to compact.

- One settings table, `owner_settings_v1`, for the price ceiling, the storage limit, the automatic-update choice and the stall limit.
- The turn record: `turn_ledger.rs` with `turn_records_v1` keyed by chat and turn, written once at the stall or the end: agent and version, account and model, first and last event, how it stopped, tokens by kind, context, cost with its source, tool calls and tool errors, and the stall mark.
  A cost the engine does not know is empty, never zero; rows are kept 13 months; a bridge tool `goblins_usage` gives the CEO what the Usage tile shows.
- Prices: `providers.json` gains price per million tokens, context size, open weights and tool support, refreshed daily with the seed as fallback; with no saved choice on a per-use key the engine picks the cheapest open-weight model with tools under the ceiling, among the models the agent itself reported.
- The update checker, `updates.rs`: agents through the life cycle that exists; the app by reading the signed manifest every six hours, with apply answering 501 until the in-app updater exists; Herdr Core moves only with an app release because it is pinned; connectors and the browser have no rows because Goblins installed none.
- Storage, `storage.rs`: a cached walk of `worktrees/`, `agents/` and `chats/`; only agent versions that are not current, previous or candidate are regenerable and are cleared oldest first over the limit; a worktree is never cleared this way.
- Compaction: "Compact now" sends the agent's own advertised compaction command as an ordinary turn, and the route answers 501 where the agent advertises none.
- The web contract in `apps/web/src/settings-api.ts` changes where the engine cannot honestly fill a field: several account and usage fields become optional, storage reports regenerable bytes per kind, updates gain a needs-sign-in state and an unchecked list, and models gain the ceiling.

Steps, with new routes in a new `crates/goblinsd/src/usage_api.rs` so that none touches `api.rs` or `tasks.rs`: 1 settings table and storage; 2 the turn ledger, which conflicts with work on `harness/service.rs`; 3 the usage event from the prompt reply in `acp.rs`; 4 the usage, accounts, contexts and compact routes with `goblins_usage`; 5 the catalog, the models route, the ceiling and the default pick; 6 the update checker.
One worker takes 2, 3 and 4, another 1, 5 and 6.
Not established, because the pinned SDK's source is not on this disk: whether the prompt reply carries token counts, and whether the agent's cost figure is cumulative.

## Design for one driver, shared rules and skills, lean prompts and uploads

Made from the code on December 8 by a read-only design pass, for gates B03, A01, D07 and C05; none of it is built.
What exists: `harness/wrapper.rs` is both the Herdr per-turn entry that ACP also uses and the older native driver, and `pi_rpc.rs` runs only for one option; only the older drivers give takeover, live steering, token counts by kind and a notice when the agent wrote to stderr.
Each stage's prompt is built once from role, goal, stage data, every frozen skill body in full and tool hints; notes are joined and silently cut at 32 KiB with no cap on their number and no author; nothing writes or links a rules file or a skills folder anywhere; ACP sends one text block per prompt, and request bodies are capped at 2 MiB.

- One driver: the contract allows deleting the older drivers only after Claude Code and Codex pass qualification over ACP.
  Keep the Herdr entry, move `Journal` to its own file, delete the native driver, `pi_rpc.rs`, `steering.rs`, `mcp_config.rs`, takeover and the native options; takeover and "send now" are dropped and the documents say so; the ratchet test ends with no exemptions.
  Chats stored with a native kind stop loading, so the owner chooses between archiving them and refusing to start.
- Rules and skills: `<state>/shared/AGENTS.md` and `<state>/shared/skills/<name>/SKILL.md`, and in a project its `AGENTS.md` and `.agents/skills/`.
  Where each agent reads them is data in `catalog/agent-context.json` by registry id; a contained turn binds them read-only at those places, nothing is copied and nothing sits under an agent's version folder, so an agent update cannot touch them.
  Before the prompt the wrapper journals a `context_pack` event with digests of the rules, skills and notes and the ids of dropped notes, which is the proof a session received them.
- The lean first prompt, under byte budgets in this order: role; owner rules; playbook rules and the goal; stage data; one line per open quest, at most 20; one line per skill, at most 32; notes up to 16 KiB, pinned first then newest, each whole or left out and listed by id as stowed; tool hints.
  Notes gain an author and a pin and are capped at 64 per project; a `.goblins/notes/` folder at the base commit opts a project in; a `notes_dropped` event shows on the quest's card.
- Uploads: `POST /v2/chats/{id}/attachments` with a raw body up to 20 MiB, kept under `<state>/attachments/<project>/<sha256>` within 256 MiB and 500 files per project; an image goes as an image block where the probe recorded image support and everything else as a resource link; a paste over 8 KiB becomes a file through the same route.

Steps: 1 move the tests that use native fixtures onto the stand-in ACP agent; 2 a live qualification of Claude Code and Codex over ACP, which step 3 waits on; 3 delete the drivers; 4 notes and budgets; 5 the shared folder; 6 compaction recovery, provable only live; 7 the upload engine; 8 the composer.
Not established: each agent's own rule and skill paths, and whether adapters read a file link outside the worktree.

## Design for the owner session

Made from the code at `99d5732` on December 8 by a read-only design pass.
Steps 1 and 2 are built and merged as `3bcd5b6`: `LaunchCodes` beside the terminal tickets, `POST /v2/launch-code` and `POST /v2/launch`, `goblinsd open [--print]`, one `open_in_browser` in `child_process.rs` for every address the engine opens, and the shell opening Home with a code on all three platforms; a code was redeemed once from Windows by hand and its second use was refused.
They are inert while the page still carries the token, which step 3 removes.
A security review of the two commits found nothing critical or high and judged them sound to merge.
For step 3 and before a release it left: the code is 244 random bits and not the 256 the text says, because it is made from two UUIDs; expired codes are never purged and the cap of eight drops live ones; on Windows nothing proves that the program on the forwarded port is the engine, so a program that took the port first would be shown in the trusted window and handed the code, which a nonce answered with a keyed digest computed inside WSL would close; and `open_in_browser` accepts any https address, which matters once sandboxed sign-in links use it.
Step 3 must strip the fragment with `history.replaceState` before any render or fetch, keep the token only in `sessionStorage`, treat a 403 on redeem as final and never fall back to the tag, remove the tag in the same commit, and prove that no unauthenticated response carries a credential.
Because script in the app's origin could then read the token from `sessionStorage`, everything that origin renders from goblins (markdown, pictures, previews, the Browser tile) must stay inert, and previews must stay on other origins.
It closes the finding that the page carries the instance token to anything that can open the loopback port.
It rests on these facts.
`crates/goblinsd/src/control.rs` writes the instance token into `index.html` (lines 461 to 472), and `authorize` (132 to 163) serves `/` without a credential and accepts that token on every owner route.
The same function exempts `/v2/agent/tools/call`, which takes a bearer per chat (`api.rs` 1235 to 1256) read from `bridges/<chat>/bridge.json`, bound read-only with the agent's install folder (`application.rs` 433 to 441).
`harness/sandbox.rs` gives a private process space and shares the network; it never binds the state root, where `connection.json` is, but does not refuse a caller's mount inside it.
The web app reads the tag in `apps/web/src/shell/app.tsx` and `workspace-state.tsx` and sends a header on every request (`client.ts` 163 to 171); nothing needs a credential the browser sends by itself.
On Linux and macOS the shell reads `connection.json` (`record.rs` 78 to 91); on Windows it gets only the address (`wsl-host.sh` 66 to 84).
The CLI reads `connection.json`, and the phone has its own listener, pairing code and cookie; neither uses the tag.
`apps/web/src/panes/connections.tsx` frames previews that agents serve on other loopback ports.

The mechanism: the page gets the existing instance token by redeeming a single-use launch code, and keeps it in the tab's `sessionStorage`, which browsers key by origin including the port.
`POST /v2/launch-code` needs the owner token and returns 64 hex characters.
The engine keeps only the code's SHA-256 and its expiry, in memory beside the terminal tickets: 60 seconds, eight at most, removed on first use, gone at exit.
`POST /v2/launch` redeems it under the Host check and the Origin check that every mutation has.
The CLI and the shell pass the code in the address fragment, which is never sent in a request, so no log holds it, and the page removes it with `history.replaceState` before it renders.

Steps, in this order, because the web step breaks the app without the first two:

1. Launch codes in the engine: `application.rs`, `api.rs`, `control.rs` (exempting `/v2/launch` from the token check only) and `main.rs` for `goblinsd open [--print]`, which runs `xdg-open` or `open` with no new crate.
   Tests: a code works once then is refused; a code expires; minting needs the owner token; a forged or other-port Origin cannot redeem or mutate; a bridge capability cannot mint.
2. The desktop shell: `record.rs` mints after its token check; `wsl-host.sh` gains `open`, answering `code=` from `goblinsd open --print`; `wsl.rs` accepts only 64 hex characters; `engine_windows.rs` adds it after `reach`.
   Tests: the home address carries a well formed code; the host script never prints the token; a live run redeeming once from Windows.
3. The web app and the removal, in one commit: a new `apps/web/src/owner-session.ts` called in `main.tsx` before the app renders; a 403 clears the stored token and shows "run `goblinsd open`"; the tag is deleted from `control.rs`, and `session_api.rs`, `fixture-controller.mjs` and `live-herdr-smoke.py` stop relying on it.
   Tests: no unauthenticated response carries a credential (`/`, every asset, `/v2/health`, every `/v2` route), and a browser suite in which the fragment is gone after load, a reload works, and a second browser profile without a code gets 403.
4. A test that plays the attacker under the real sandbox profile on Linux: it fetches all of the above, replays a used code, forges Origin and reads `connection.json`, and every attempt fails.
   Correct `docs/architecture.md`, `docs/desktop-lifecycle.md` and `docs/RUN.md` where they describe the tag.

After it a sandboxed agent still reaches the static page, `/v2/health`, `/v2/launch` without a code, its own bridge capability and ports it opens itself; none of these yields the token, because codes travel by pipe, fragment and process arguments outside its process space and its own pages are another origin.
An agent that is not sandboxed and runs as the same user reads `connection.json` and remains the owner; only the sandbox changes that, which is why both pieces are needed.
Rejected: a cookie, because cookies ignore the port, so the browser would send it to an agent's preview server on another loopback port; the shell injecting the credential while browsers use a code, because that is two mechanisms and puts the token into the Windows shell; a socket with no TCP listener, because no browser or webview loads a page from one and WSL forwards none to WebView2; and a second secret for owner decisions, because the first token still starts any command.
Not established: whether a browser's stored history keeps the first address after `replaceState` (its code is spent by then); whether a bridge tool can create a chat with mounts the caller chose; and whether a Windows program can take the forwarded port and receive a code, since the Windows shell checks health only.

## Design for the Browser tile

Made from the code at `976c3d3` on December 8 by a read-only design pass for gate E07; none of it is built.
It rests on these facts.
The terminal streams on a WebSocket opened by a single-use ticket and paced by credit (`crates/goblinsd/src/api.rs` 1266 to 1381, `apps/web/src/shell/terminal-screen.tsx` 95 to 141).
A goblin's only MCP server is the engine's bridge, so each connector call passes `mcp.rs` 130 to 222, which never resends an uncertain call (`harness/acp.rs` 354 to 364, `bridge.rs` 797 to 870).
The engine starts each connector outside the sandbox, per project folder (`mcp.rs` 449 to 556).
A goblin shares the engine's network, so a browser beside it reaches its dev server on localhost, inside WSL (`harness/sandbox.rs` 80 to 144).
The shell loads only the engine's origin (`apps/desktop/src-tauri/src/main.rs` 222 to 245).
Playwright MCP attaches to a running Chromium with `--cdp-endpoint`, and its own guards are documented as not a security boundary.
The Chrome DevTools Protocol's `Page.startScreencast` emits frames that must each be acknowledged, and `Input.dispatchMouseEvent` and `Input.dispatchKeyEvent` take viewport pixels.

The mechanism: the engine starts one headless Chromium per project beside the goblin's sandbox, in a Bubblewrap profile that binds no home and no project, with a profile folder deleted at stop.
It keeps one protocol socket and gives the endpoint to Playwright MCP, so the goblin and the tile act on one page, and the engine closes any second page.
The tile opens a ticketed socket like the terminal's and paints JPEG frames on a canvas, so it is live in a plain browser too, there is no second browser engine in the shell, and only pixels reach the app's origin.
Take control is one message: the engine lets a call in flight finish or become uncertain, then refuses goblin calls before a record is written and turns the owner's pointer and keys into input events.
Release, or a closed socket, hands back and queues one message to each goblin that was refused.
A preview is the same browser at an address the owner opens while in control: `http` or `https`, except the engine's own listeners and the debugging port; `file:` is refused.
Bounds: one unacknowledged frame per viewer, fifteen frames a second, 512 KiB each, 4 KiB inbound, no page logs; at phone width the tile shows frames without control.

Steps:

1. The browser service: new `crates/goblins-core/src/browser.rs` and a tool profile in `harness/sandbox.rs`, with `tokio-tungstenite`, already in the lock file, as a direct dependency.
   Tests: units for the address policy and the caps, and engine tests with a stand-in browser for pacing, the one-page rule and owner-only input.
2. Routes: new `crates/goblinsd/src/browser_api.rs`, `application.rs`, `control.rs`.
   Tests: a ticket needs the token and the Origin and works once; a bridge capability mints none; closing the socket releases control.
3. The tile: new `apps/web/src/browser-api.ts`, `shell/browser-tile.tsx`, `browser-screen.tsx`, `browser-model.ts`, with the tile kind, the launcher, the feature map, the fixture controller and a browser suite.
4. Install: a pinned `@playwright/mcp`, Chromium installed under the state root, its libraries through `wsl-setup.sh`, and a probe that needs one frame; it waits on connector install.
5. The goblin's side: a `browser_endpoint` argument template, the refusal in `mcp.rs`, and the actor and hand-back message in `bridge.rs`; it waits on the owner session and, for native tools, on the broker.
6. Delete the framed preview (`control.rs` 109 to 126); Chrome DevTools MCP becomes catalog data with its usage statistics turned off.

Shapes: `POST /v2/browsers/{project_id}/ticket` answers `ticket` and `path`; `GET /v2/browsers/{project_id}/ws` takes the ticket.
Outbound: binary JPEG frames, `ready {width, height}`, `page {address}`, `driver {who, chat_id, tool, refused}`, `closed {reason}`.
Inbound: `ack`, `take`, `release`, `open {address}`, `pointer {action, x, y, button, clicks, delta_x, delta_y, modifiers}`, `key {action, key, code, text, modifiers}`.
Rejected: a child webview, which is unstable in Tauri, sits on the Windows side away from WSL and cannot be reached by a goblin's MCP; letting Playwright MCP launch the browser, because there is no documented way to learn its port; holding goblin calls during take control, because a held click lands on a changed page; and `file:` pages.
Open, and to settle in step 1 before the port exists: a goblin shares the network, so it could attach to the browser's debugging port directly, bypassing the refusal and reading any project's session.
The candidate fix is a browser started with a debugging pipe and no port, behind an engine socket whose address carries a secret that only the connector's arguments hold.
Not established: Chromium under Bubblewrap in WSL 2 and on macOS; a screencast from the headless build; Playwright MCP reusing the existing page beside a second client; and a page a goblin paints to look like a sign-in form, which the tile must label as the goblin's page.

## Extension of the Browser tile design: a slim browser, local sites, profiles and site approval

Made from the code at `5237a6b` on December 9 by a read-only pass for gates E07 and E06, after the owner settled three things: Goblins ships its own pinned Chromium, the same on every platform, beside the engine and shown live in the tile; each project keeps a browser profile with his sign-ins; and E06 is in 2.0. None of it is built, and it changes the section above where they differ.
Facts added.
The terminal ticket is now `api.rs` 1475 to 1560 and the shared network `harness/sandbox.rs` 729 to 754.
Each goblin turn starts a new sandboxed wrapper under `--die-with-parent` and `--unshare-pid` (`harness/service.rs` 650 to 686, `sandbox.rs` 731, 733), so a dev server a goblin starts ends with its turn; an owner terminal can be started in any project folder, a quest's worktree included, is not sandboxed and runs until he stops it.
Herdr reports each terminal's pid, kept with the session's folder (`herdr.rs` 140, `session/mod.rs` 441 to 446); every project shares one loopback, so an address alone never says which project serves it.
A `route` show carries no address, and catalog preview profiles hold a label, an address and project roots written by the owner.
Show pictures are checked by their headers with no decoder and served by digest (`projects.rs` 162 to 172, `api.rs` 1356 to 1381).
A connector call passes an exact allowlist and then the approval gate before it is saved as pending (`mcp.rs` 150 to 197).
The repository pins no Playwright MCP yet.
That connector has tools that carry a session out as text: `browser_storage_state`, `browser_set_storage_state`, the cookie, localStorage and sessionStorage tools, `browser_network_request` (request headers, so the Cookie header), `browser_route`, `browser_evaluate`, a `filename` argument on several tools, and an `isolatedContext` name the caller picks.
Tauri is pinned at 2.13.0, where a child webview compiles only with the unstable feature (`window/mod.rs` 1235), and wry 0.58.2 passes extra browser arguments only to WebView2.

Why not a child webview: it is three engines, exists only behind an unstable feature, sits on the Windows side away from the engine and the agents, only one of the three has a protocol a connector could attach to, and it does not exist in a plain browser tab or on the phone.
What makes the painted browser feel native: the page laid out at the canvas size times the device pixel ratio and following the tile; dragging selects text and Ctrl C asks the engine for the selection; a paste sends its text up to 32 KiB; text from an input method arrives when committed; a file chooser opens the system picker and the bytes go through the engine; downloads land in the profile's folder and are offered for saving.
What it cannot do in 2.0: more than fifteen frames a second, sound, browser extensions and password managers, and native pop-ups such as a select list may draw nothing.
Live editing beside the chat is the project's own dev server pushing changes to the open page, so the engine has nothing to do; the preview must be a server started in the quest's own worktree, and since a goblin's server ends with its turn, a quest's server runs in a terminal.

Decisions, each for the owner to overrule.
One Chromium per project with tabs: at most four of the owner's and four goblin tabs; a goblin drives only the tabs its own connection created; the owner sees every tab, drives his own at any time and a goblin's only after take control; the one-page rule becomes that a call acts on the caller's own tab.
The owner's tab is a tab of the project's browser and not a second browser, because the profile is shared.
The address line holds a tab button with the count, back, forward, reload and the address; in his own tab every control is live, in a goblin's tab the address is read only and the controls work only while he is in control, and "Open in my tab" copies the goblin's address into a tab of his own.
The address always shows scheme, host and port in full; a loopback address that is not a site of this project says so; a goblin's tab names its goblin even when idle, which is the label for a page painted to look like a sign-in form.
A project's local site is a listener on loopback or the wildcard address owned by a process that descends from a live session whose folder is the project's or one of its quests' worktrees; the engine's own listeners never count.
The engine knows the running sites by reading the kernel (`/proc/net/tcp`, the process tree under each session's pid, descriptor links) every five seconds only while cards are requested or a tab is open, capped at 1,024 processes and 32,768 descriptors, starting no process; a goblin's declaration, a project file's port and terminal output are refused as sources.
Cards: the empty tile lists the sites of every project, newest first, at most 24; opening one binds the tile to that site's project and opens a tab of the owner's there; the picture is a 640 by 400 JPEG of at most 192 KiB taken in a throwaway isolated context, one at a time across the engine, when the site appears, at most once a minute after its edits and when older than ten minutes, only while cards are on screen, checked by `raster()` and kept in memory by digest, at most 48; a site that does not answer keeps its picture dimmed with the time.
Reload after edits: never a goblin's tab and never a page holding a socket to its own origin; otherwise the owner's tab on a site in a folder reloads when a turn ends and the digest of pending edits for that folder changed, or when a quest lands there, not within 30 seconds of his last input, with one Settings switch that is on.
At phone width back and forward fold into a menu, cards run one to a row, and switching tabs, reloading, opening cards and approving sites work; page input and take control do not.
The profile is `<state>/browsers/profiles/<project_id>`, owner-only, with no saved passwords and third-party cookies blocked; at rest only its permissions protect it, the same trade as the key file; the browser's sandbox binds only its profile and the Chromium install, no agent sandbox binds anything under the state root, and the connector moves into a sandbox that binds only its worktree; the profile never enters backups, the archive, diagnostics or a transfer, is protected owner data in retention with its caches regenerable up to 512 MiB, and goes with the project or on his press.
Chromium is the headless shell revision the pinned connector declares, with a digest per platform in `catalog/browser.json`, fetched and verified into `<state>/browsers/chromium/<revision>` on first use (about 100 MB, to be measured); Linux and WSL need a few system libraries through `wsl-setup.sh` and the package's dependencies; the update checker watches the pin, and a switch is one way once a profile has been opened.
Site approval: the engine refuses before the call is written, between the allowlist and the save in `mcp.rs`; a call to a site not allowed for the project raises one card naming the site and the goblin, the answer is kept in `browser_sites_v1`, and the refused goblin gets one message when he answers.
The engine's protocol socket is the backstop and runs on a pipe with no debugging port, which settles the open question above: it shows each connector only its own tabs, passes an allowlist of protocol methods and refuses every cookie and storage method, fails a document request to a site not allowed, and refuses typing into password fields, raising a sign-in card instead.
Never offered to a goblin: every storage, cookie, localStorage and sessionStorage tool, `browser_network_request`, `browser_route`, any call with `filename`, and `browser_evaluate` and `browser_run_code` except on the project's own local sites; `browser_file_upload` only with paths inside the caller's worktree; the connector starts without the storage or devtools capabilities; `isolatedContext` is allowed for testing signed out and is never the boundary.
The threat this adds: on a site he approved, a hostile goblin or a page that instructs it can act as him there and read what the pages show; it is bounded by approval per site and project on a card that says "acts as you on this site", every tab visible with take control, every call recorded with its site, no cookie as text, third-party cookies blocked, no downloads or unallowed navigation in a goblin's tab, approvals waiting while Away, and one profile per project.

Steps; 7, 8 and 12 are web only and can be built against the fixture controller now.
Step 1 gains the pipe socket, tabs, the profile, the site gate and the method allowlist, with `connector_sees_only_its_own_tabs`, `tab_caps_refuse_the_ninth`, `protocol_socket_refuses_cookie_and_storage_methods` and `document_request_to_unallowed_site_fails`.
Step 2 gains the new messages, with `go_on_goblin_tab_needs_control` and `paste_over_32_kib_is_refused`.
Step 4 gains the pinned Chromium, its libraries and the checker entry, with `chromium_with_wrong_digest_is_refused` and `pin_matches_connector_revision`.
Step 5 gains tool classification, the site card, the password refusal and upload paths, with `pinned_connector_has_no_unclassified_tool`, `storage_and_filename_tools_are_never_offered`, `unallowed_site_refuses_before_write_and_raises_one_card`, `second_call_while_card_waits_raises_none`, `allowed_site_is_remembered_per_project` and `password_field_typing_is_refused`.

7. The address line and tabs (web): `ui/browser/address-line.tsx` in place of the address bar, `browser-model.ts`, `browser-screen.tsx` and the fixture; tests that the owner's tab navigates without control, a goblin's tab only while driving, "Open in my tab" copies the address, an unlisted loopback address is marked and a goblin's tab names its goblin when idle, with the browser suite at both widths in both themes.
8. The cards (web): `browser-sites.ts`, `shell/browser-cards.tsx`, `ui/browser/site-card.tsx`, the fixture routes and a sample picture; tests that a list with an unknown field is refused, a long name is cut and drawn as text, a site that does not answer keeps its dimmed picture and another project's card binds the tile there.
9. Kernel discovery and the list route (engine, needs no browser): `browser/sites.rs`, tested on recorded `/proc` text: `listener_outside_project_sessions_is_not_listed`, `engine_listener_never_listed`, `closed_socket_leaves_next_scan`, `scan_over_cap_keeps_last_list`.
10. Pictures: `picture_not_jpeg_640x400_is_dropped`, `one_capture_at_a_time`.
11. Profile storage, clearing and the E06 runs in WSL: `profile_path_is_owner_only_under_state`, and live `sign_in_survives_browser_and_engine_restart` and `second_project_lacks_the_cookie`.
12. Reload after edits and its Settings switch, waiting on `chat_edits_v1`: `page_with_own_origin_socket_is_never_reloaded`, `no_reload_within_30s_of_owner_input`.

Shapes.
Inbound, new: `tab {action: show | new | close, tab?, address?}`, `go {to: back | forward | reload}`, `copy`, `paste {text}`, `text {text}`.
Outbound, new: `tabs {tabs: [{id, owner: you | goblin, chat_id, title, address}], shown}`, `page {tab, address, can_back, can_forward, local, started_by_chat_id}`, `driver` with its tab, `reloaded {tab, chat_id}`, `copied {text}`, `chooser {tab, multiple}`, `download {id, name, size}`, and `refused {address, reason}`, which the web half already reads.
`GET /v2/browsers/sites[?project_id=]` answers `{scanned_at_ms, truncated, sites: [{id, project_id, quest_id?, address, name?, name_from: profile | page | null, started_by {kind: goblin | terminal, id}, goblins: [chat_id], answers: bool | null, checked_at_ms, picture {sha256, width, height, taken_at_ms} | null}]}`, with `GET /v2/browsers/sites/pictures/{sha256}`.
`GET` and `PUT /v2/browsers/{project_id}/sites/{site}` with `{decision: allowed | refused}`, `DELETE /v2/browsers/{project_id}/profile`, `POST /v2/browsers/{project_id}/uploads`, `GET /v2/browsers/{project_id}/downloads/{id}`, and the card `{kind: site, project_id, site, chat_id, tool}`.
Rejected: a child webview, a second browser for the owner, `isolatedContext` as the boundary, an address carried in a route show, scraping terminal output, decoding pictures in the engine, and holding a goblin's call while its card waits.
Only a real run in WSL proves: the headless shell under Bubblewrap, screencast frames from it, cookies surviving a restart, the engine reading descriptors of a sandboxed process, the connector working through the filtering socket, select pop-ups, the clipboard and input methods, and the frame rate at a large tile.
For the owner, with the recommendation that is being built: Chromium fetched at setup and not bundled in the installers; its security fixes taken between releases from a signed browser file; one press on a quest's card starts its dev server, sandboxed, with the command from the project file read at the base commit and shown to him first; an approval means "acts as you on this site" per project; reload after edits on; the empty tile lists every project's sites; and Away holds site approvals for him.

## Design for the app update and its rollback

Made from the code at `976c3d3` on December 8 by a read-only design pass for gate H07.
Step 4 is built and merged as `1f5a8c9`, compiled for tests only because nothing calls it yet; the other steps are not started.
As built, `update::transition` in `apps/desktop/src-tauri/src/update.rs` has the seven states and eight events below with three changes: `Pending` says whether the package or the engine is being prepared; `Restart` carries the shell's own version, because on Windows the installer exits the shell and only the new shell can say the package landed; and `Activity` is the engine's stop-when-quiet answer with its counts of running and queued turns.
The version pair is a type that can hold only a higher target, a bounded exploration reaches all 41 reachable states and checks seven invariants after every step, and the model is its own `specs/tla/AppUpdate.tla` (4,705 distinct states), because the agent model switches in one write while the app has a switching window, a package restart and a state restore.
The model found one thing for the later steps: an ask must come through a running engine, so a return has to finish before a new ask is read.
Corrections to the plugin facts below, from its source: `tauri-plugin-updater` 2.14.1 requires Tauri 2.12 or later, not 2.13; it always refuses a package signed for another version, and `requireSignedVersion` only adds refusing a signature that carries no version; where `pkexec` fails on Linux it falls back to `sudo` with a password prompt; on Windows it runs `msiexec /i /passive /promptrestart`; and it brings in reqwest 0.13 beside the shell's 0.12.
`scripts/update-manifest.py` already writes the manifest the plugin reads.
It rests on these facts.
Every package is signed with minisign, bound to its file and version, and listed in `latest.json` or `preview.json` (`.github/workflows/release.yml` 1025 to 1060, `scripts/update-manifest.py`).
The Tauri updater plugin 2.14.1 needs Tauri 2.13, offers only higher versions, verifies the minisign signature before installing, and with `requireSignedVersion` refuses a package signed for another version; it installs a deb through `pkexec`, runs `msiexec /i /passive` and exits on Windows, and deletes the old macOS bundle after the swap.
A Windows major upgrade removes the old product, refuses an older MSI and ignores the fourth version field.
The WSL engine is already verified, installed beside the old one and returned to when it exits before answering, but only once found stopped (`apps/desktop/src-tauri/src/engine_windows.rs` 590 to 657, `wsl-host.sh` 88 to 142).
On macOS and Linux the engine runs inside the package and calls its own path, so a swap would change running turns (`engine_unix.rs` 91 to 102).
An older build already refuses a newer schema, so a return needs the earlier state (`crates/goblins-core/src/state.rs` 193).
The elevated Windows entry accepts two fixed words, and a turn cannot write the state or install folders.

The mechanism, on every platform: the shell calls the plugin from Rust only.
`tauri.conf.json` holds the update public key, which the release gate compares with `TAURI_UPDATER_PUBLIC_KEY`, and `requireSignedVersion`.
Two addresses are compiled in: `releases/latest/download/latest.json`, which GitHub never points at a pre-release, and, for a pre-release build, `releases/download/preview/preview.json`, which a small workflow replaces when the owner publishes.
The package goes first and never touches the engine, which runs from `versions/<version>` outside it.
The new shell installs its engine beside the old one, probes it, stops the old one only when no turn is queued or running, starts the new one, and records `Switched` in `update.json` when an engine of its own version answers.
Otherwise it selects the previous engine and Home, still in `versions/`, restores the state copied before migration, and says why.
Quests, queued messages and terminal names carry across in the engine's state.
On Windows the MSI installs in passive mode, so Windows Installer itself asks for consent once, naming the signed publisher; on macOS the bundle is swapped in place and the shell restarts; on Linux the deb installs through `pkexec`, and where nothing can ask for the password the row fails with that reason and the release address.

Steps:

1. Engine: `goblinsd stop --when-quiet`, under the lock `when_quiet` takes. Tests: an active turn refuses, an idle engine stops, and Herdr jobs stay.
2. Engine: copy each database before migrating, and `state restore`. Test: a restore returns the old bytes.
3. Engine: the checker and its routes (new `crates/goblins-core/src/updates.rs`), reading the manifest every six hours on the controller tick, agents through the registry code and Herdr Core against its pin; connectors and the browser stay unchecked until Goblins installs one. Tests: one notice when the set grows; applying the app records the ask and installs nothing.
4. Desktop: `update.rs` with one `next(state, event)`. States: `Idle`, `Pending`, `WaitingForQuiet`, `Switching`, `Switched`, `Returned`, `RolledBack`. Events: `Asked`, `PackageInstalled`, `PackageFailed`, `Probed`, `Activity`, `EngineAnswered`, `EngineFailed`, `Restart`. Invariants: only `Asked` leaves `Idle`; only an empty `Activity` enters `Switching`; outside `Switching` the selected engine has answered before; the previous folder stays until `Switched`; a returned version needs a new `Asked`; `Pending` is always a higher version. Tests: a bounded exploration as in `crates/goblins-core/src/agents/life.rs`, and `specs/tla/AgentUpdate.tla` gains a `Return` step that only a new `AppUpdate.cfg` enables.
5. Desktop, Unix: run the engine from a versioned copy (`engine_unix.rs`). Tests: Linux and macOS runners with a stub engine.
6. Desktop, Windows: split install from select in `wsl-host.sh`, drive steps 1 and 2, and persist the returned version. Tests: recorded output, and the live checks by hand.
7. Desktop, release and web: the configured plugin, `update.json`, the notice, the gate check and the preview workflow.

Routes: `GET /v2/updates` keeps today's fields and gains `unchecked[]`, `waiting_for[]`, `is_new` per update and the state `needs_sign_in`; the apply and preference routes are unchanged; `POST /v2/updates/notice/seen` is new.
`GET /v2/updates/app/shell` answers 204: the page opens it after an app apply, and the shell cancels the navigation and reads the ask.
For the shell only, through the engine's own client: `GET /v2/updates/app/ask`, `POST /v2/updates/app/report` and `POST /v2/engine/stop-when-quiet`.
Rejected: `createUpdaterArtifacts`, because it signs inside a job that runs npm code; returning the Windows shell, which needs downgrades allowed or an uninstall with two consents; and a watcher left by the old shell, because Windows exits the shell at install.
A limit the owner has not decided on: no platform returns the shell package itself, so a new shell that cannot start at all waits for him to install the previous one, while the engine and its state do roll back.
The contract says the app "rolls back if the new one does not start", so either that sentence is narrowed to the engine and state or a way to return the shell is designed.
Not established: whether release files download without a sign-in; whether a new engine can adopt terminals when the Herdr pin moves; and, provable only on a real machine, the consent prompt, an upgrade between real MSI versions, the engine copy under the macOS hardened runtime, `pkexec`, and a return with a terminal open.

## Design for shows and the Crew tile

Made from the code at `75d808f` on December 8 by a read-only design pass, after the owner asked for the CEO's chat to be the live window on about twenty goblins; none of it is built.
His words are quoted in the status under work in flight, and the rules are in `DESIGN.md` (Shows, Crew tile) and in the acceptance document under C03 and E02.
It rests on these facts.
Every turn opens with an owner line (`apps/web/src/stream-items.ts` 650), so a wake (`crates/goblins-core/src/ceo_wake.rs` 288 to 296) reads on screen as the owner's words, which the contract forbids.
A journal belongs to one running turn and drops picture bytes (`harness/acp.rs` 1154 to 1168).
The shell draws an `image` widget as a file row and a diagram or an A2UI body as a note (`apps/web/src/shell/artifact.tsx` 80 to 91).
No Home showcase exists in the code or its history; the legacy page drew pictures only in decision cards.
A goblin's bridge scope is its worktree project (`bridge.rs` 38 to 48), whose PNG and JPEG files the picture route serves with a digest (`projects.rs` 505 to 528).
The largest tile count is six (`apps/web/src/shell/tile-layout.ts` 26), and each goblin tile reads its own turn.
One 2.5 second poll carries every chat and quest (`apps/web/src/shell/use-shell-data.ts`).
Four sessions run at once by default (`resources.rs` 216), so twenty goblins running together needs the admission policy raised on a machine that can carry them; the screens must show twenty either way, running or waiting.

Shows: a show is a row in one engine table, never a turn or a prompt.
A goblin makes one with the bridge tool `goblins_show`; the engine makes one, without a model, from a PNG or JPEG block in ACP updates and from a stage's first plan.
The engine stores pictures by digest, names the goblin, quest and stage from its own records, computes a change from the worktree, and adds the CEO's line from a fixed list, so the line costs no tokens.
The existing poll reads shows, and each sits after the turn that was newest when it arrived.
The CEO's next wake lists at most twelve, and no show causes a wake.
Each goblin gets one show in three minutes and the chat eight in ten; the rest stay on their squares.
The Away return report counts the shows it withheld.

The grid: a tile kind, `crew`, draws the crew as squares from the same poll, with the current step from a new `activity` field on the chat record.
Squares cannot be dragged, so there is still no free canvas; the limit of six tiles stays and the sidebar stays the list.

Steps; 1 to 3 are web only on the fixture controller:

1. Draw `image` and diagram widgets in the stream, and a `ceo-wake-` turn as a note and not as the owner's line.
2. `apps/web/src/ui/stream/show.tsx`, a shows model and fixture routes, with tests for order, folding, refused fields and a browser suite.
3. `apps/web/src/shell/crew-tile.tsx` and its tile kind, with layout units, arrow keys, phone width and reduced motion.
4. Engine: `shows.rs`, the tool in `bridge.rs` and the routes; tests for traversal, SVG, oversize, repeats, limits, Away and a restart.
5. Engine: `activity.json`, copied into the chat record like usage; bounded, with a redacted label.
6. Engine: automatic shows, tested with a stand-in agent.
7. Engine: the wake lines and the report count; a show alone wakes nobody.
8. Web: the poll and the Settings switch, then a read-only A2UI body.

Shapes: `goblins_show {id, kind, caption, pictures?, widget?, path?}` answers `{show_id, placed}` and refuses unknown fields.
`kind` is `picture`, `pair`, `diagram`, `chart`, `change`, `route`, `explain` or `progress`; `caption` is one line of 180 characters; `pictures` is one or two `{path, label?}` from the caller's worktree, 4 MiB each; `widget` is 24 KiB of the existing schema; `path` names a changed file.
The record in `shows_v1` is `{seq, chat_id, quest_id, stage, goblin, origin, kind, line, caption, pictures[{sha256, width, height}], widget, change, in_chat, created_at_ms}`.
Routes: `GET /v2/shows?after_seq=`, `GET /v2/shows/pictures/{sha256}` and `PUT /v2/shows/quiet`.
Later on December 8 the owner added: "reporting into the CEO, showing off, but also showing how cool things are and saying like explaining how they work and why they did it certain ways. Progress checks and stuff, updates."
So `explain` carries a short title and a few plain sentences with an optional diagram or picture, and `progress` carries how far a quest is and what just happened; the engine makes progress shows itself, without a model, when a stage passes, a check passes or fails or a plan is made, and the web side reports the exact fields it chose.
He also asked that the CEO's chat carry no Command Center button: it is a live log to read, and a card that was raised appears in it as one quiet line.
Then he corrected the reading of the chat as a log: "the chat is not truly a log. It's a live conversation, like I would be talking in Claude Code, just making it more exciting and fun with like only information that would be important for me. None of the stuff that's unnecessary or not a major architectural decision or visual, essentially. From an overseer of a software factory, the stuff that would be important."
So placement in the chat is by importance and decided by the engine through `in_chat`: a picture, a pair, a diagram, an explanation and a route marked architectural are placed, within the limits; a progress update and an ordinary change stay on the Crew squares and in the goblin's tile; and the CEO can present any show at its next wake with a tool of its own, in its own words of up to 240 characters, which is the only way routine work reaches the chat.
The engine's own progress shows therefore never enter the chat by themselves.
And he described the CEO's part: "it's explaining things to you, showing you all the things. It's that combination of everything. It's the main orchestrator. So it's like checking in to see how things are going. When you talk to him, he can answer anything about the goblins, about the orchestration. He'll also show you cool things along the way, report progress checks, all that stuff. All AGUI, ATUI components, visuals, images passed, for mockups that were generated or stuff that's ready."
For the engine that means CEO tools which do not exist yet: read who is doing what and since when, read a quest's stages, checks and rule counts, list recent shows, present a show in its own words, and put a picture or a component into its own reply; the gate audit already lists that the CEO has no tool to read checks or rule counts.
A progress report in the chat is then the CEO's own message, made at a wake it already has, never an automatic line.
And he asked for "explaining things that I may have not understood teaching": an explanation is written to teach him in plain words, the tool's description must ask goblins for that, and every show offers a quiet Explain this that puts a question into the CEO's composer without sending it.
Rejected: a CEO turn per show, which costs tokens and waits on the single wake; a show as a turn, which would read as the owner's; twenty tiles, which would hold twenty streams; pictures read from the worktree at display time, which would change or vanish; and server thumbnails, which need an image decoder.
Not established: whether real agents send picture blocks; the size of the chats reply at twenty goblins; whether the name the CEO calls the owner is a setting; and the AG-UI event for outside clients.

## Design for retention and housekeeping

Made from the code on December 8 by a read-only audit and design pass for gates D07, F06, G09 and H08, after the owner asked that the application run lean, watch its own data over time and keep it clean, with retention and the context layer, "whether it's from Redis or SQL", well managed; none of it is built.
It extends the storage design and the lean prompt design above.

What grows today, largest and unbounded first; nothing was run, so sizes are the limits the code states.
Worktrees with their build output, under `<state>/worktrees` (`projects.rs`): one per task, removed only on the owner's press, which refuses unlanded or dirty work; cancel and restart keep them.
Build and package caches: one `target` or `node_modules` per worktree, and the sandbox home and `/tmp` are memory with no size.
Agent and engine versions (`<state>/agents/<id>/<version>`, up to 4 GiB unpacked, and `versions/<commit>`): one per update, never removed.
Turn folders (`<state>/chats/<chat>/<turn>`, journal capped at 32 MiB): one per turn, never deleted.
SQLite rows: 85 tables, and nothing deletes tasks, chats, turns, sessions, gates, events, bridge tokens or tool results of up to 4 MiB each; ten tables forbid delete by trigger.
The SQLite file (`state.rs`): one connection, WAL, `synchronous=FULL`, no `auto_vacuum` and no `VACUUM`, mode 0600; it never shrinks, and nineteen modules have no table version.
Work per tick: most passes read partial indexes, and `crates/goblinsd/tests/ceo_under_load.rs` holds them flat behind 5,000 finished items, but it skips the agent pass, where `agents/observe.rs` `observe_turns` scans all of `harness_turns` every second, `reconcile` rewrites every unfinished turn every second, and `ceo_wake.rs` loads every CEO turn.
List routes: the web shell polls chats and tasks every 2.5 seconds, and both parse every stored row on the tick's thread.
Logs and Herdr: `<state>/desktop-engine.log` is appended and never rotated, and the engine never asks Herdr to forget a terminal.
Git: a fetch per task, and a local and a remote branch per delivery that are never deleted.
Notes and prompts: 512 KiB a note with no count cap; a prompt cuts notes at 32 KiB silently, adds every skill whole and stops at 256 KiB.
Redis: `goblins:orch:v1:*` lives 15 seconds and `goblins:vec:v1:*:doc:*` an hour with 512 chunks a project, but the index key has no TTL, `maxmemory` is never read, and SQLite lists the index after its vectors expire; without Redis, SQLite serves, and the repository index is SQLite text of 8 MiB a project.
Temporary files (`.write-*`, `.staging-*`, `.registry-*`, `shipping/*.md`, `speech-tmp/*`) go on success and on failure but never after a crash, and sixteen test files keep a `TempDir` in a static that never drops.
Backups are by hand, cover the database and the identity only, and have no restore; web drafts stop at 30.

The policy: `crates/goblins-core/policy/retention.json` is the seed, `owner_settings_v1` holds the owner's changes, and Settings shows both.
Regenerable things are deleted oldest first: crash leftovers after a day, versions other than current, previous and candidate, caches over the limit, and a landed clean worktree after 3 days.
History is archived: a task whose worktree is removed, with its chats, sessions, gates and turn folders, after 14 days.
Protected things have no action at all: unlanded or dirty work and its branches, whatever a live task, an open plan, the bound CEO chat or an uncertain operation refers to, and the owner's decisions, receipts, notes and secrets.

One pass: `housekeeping.rs` runs last in `Application::tick`.
Its state is one row, and one pure `next(state, facts, policy, now)` returns one action a tick, of at most 64 rows, 2,000 directory entries or 8 MiB.
A unit goes copied, verified, removed, and each action can be repeated, so a crash resumes.

The archive: one versioned, owner-only SQLite file per month under `<state>/archive`.
A unit is one such task or an idle chat: its rows and turn files as gzip with a SHA-256.
Live rows and folders go only after the copy reads back equal; `archive_index_v1` keeps one small live row per unit, and a read route returns it in the live record shapes.
Delete triggers on archived tables allow a delete only for an id in `archive_moved_v1`, and the newest `harness_turns` row stays, because `away.rs` stores its rowid.

SQLite: new files get `auto_vacuum=INCREMENTAL` and a WAL size limit; the pass frees 256 pages a tick and truncates the WAL when idle; one `VACUUM` at start converts an existing file when free space is twice its size.
Redis: two functions in `redis_cache.rs` become the only writers and both require a TTL; the pass scans 100 keys a tick, expires strays, drops unused indexes and deletes a manifest whose vectors are gone.
Measurement: `storage_samples_v1` gets one row per day, kind and project from a cursor walk every six hours; `GET /v2/storage` keeps the contract's fields and adds optional ones, and `clear` runs the pass now.
Limits: one pure `disk_level` gives `ok`, `warn` (a card and a clear) or `hold` (the existing floor) and reads the state disk too; a gate reserves the largest build measured for its project, not 256 MiB; project and goblin budgets are checked at stage boundaries, where the task waits with a card and nothing is killed; the sandbox `/tmp` gets a size; and an archive month is deleted only after a newer verified snapshot or on the owner's press.

Steps, each mergeable alone:

1. Lean tick: index the turn update time, save on change, read only open CEO turns (`harness/service.rs`, `agents/observe.rs`, `ceo_wake.rs`). Test: the step test includes the agent pass and counts writes.
2. Every module uses `state::migrate`. Test: each refuses a newer state.
3. Policy, samples and the storage routes: `retention.rs`, `storage.rs`, `crates/goblinsd/src/usage_api.rs`, `apps/web/src/settings-api.ts`. Tests: `may_remove` over every combination of facts, and replies that parse against the web contract.
4. The pass for regenerable things and Redis: `housekeeping.rs`, `crates/goblinsd/src/application.rs`, `redis_cache.rs`. Test: every bounded sequence with a stop between actions converges.
5. The archive: `archive.rs`. Tests: a unit is always live or archived, and steps are equal behind 100 and 5,000 tasks.
6. SQLite upkeep in `state.rs`. Test: the file shrinks after an archive.
7. Disk levels and budgets: `resources.rs`, `tasks.rs`, `gates.rs`. Test: `disk_level` over every threshold.
8. Shared caches as data: `crates/goblins-core/catalog/tool-caches.json` and `harness/sandbox.rs`. Test: two worktrees share one store.
9. `goblinsd snapshot` and `restore` over the whole state tree. Test: a restore equals its snapshot.
10. The Settings storage view.

Shapes: a policy kind is `kind, class, keep_days, keep_count, action`; `housekeeping_v1` is `state, unit, cursor, next_due_ms`; `archive_index_v1` is `kind, id, project_id, settled_at_ms, month, bytes, sha256`; `storage_samples_v1` is `day, kind, project_id, bytes, files`.
`GET /v2/storage` adds `reclaimable_bytes`, `disk {free_bytes, floor_bytes, level}`, `projects`, `trend` and `held`; new routes are `GET` and `POST /v2/storage/retention`, `GET /v2/storage/archive/{kind}/{id}` and `POST /v2/storage/archive/delete {operation_id, through_month}`.
Rejected: moving rows through `ATTACH`, which is not atomic across files under WAL; a flag on archived rows, which keeps the file and the lists growing; `VACUUM` while serving; and deleting the owner's branches.
Not established: whether Herdr bounds its finished terminals; the size of each agent's own transcripts; whether Bubblewrap accepts a size for a temporary file system; whether one build cache is safe for goblins building at once; and whether the Redis account may `SCAN`.
The development machine showed the same faults on December 8: build folders, a stale `target` in `/var/tmp` and crash dumps filled the disk, which the note on disk below records.

## Design for the Critical stop, tier stages, landing and the merge train

Made from the code on December 8 by a read-only design pass for gates G01 and G06 and the landing part of A05; none of it is built.
It answers a defect: only a test calls `checking::requires_owner`, so Critical work merges without the owner.
`GateService::merge` in `gates/delivery.rs` takes a project, a gate and a head, a task's worktree is its own project (`worktree_project_id`), and no bridge tool commits, ships or merges today.
The contract's sentences it builds: Critical "Approves in the Command Center before merge" with "a security review and an adversarial test on the strongest model"; Deep has "a tester that uses the running product without reading the code" and the merge train; "the train splits, the passing task lands and the failing task returns to its worker"; "an ordinary verified task lands without owner action"; and "merge hold, merge train and exact-head merge authorization".

Steps, each mergeable alone:

1. The Critical stop. `GateService::merge` calls a new `tasks::checkout_owner(db, project_id)`, which matches `worktree_project_id` or the worktree path against the project's `cwd`, so a worktree registered under another id is still found. When `checking::requires_owner(tier)` holds, and a task with no recorded tier counts as Critical, the merge needs an owner decision whose digest frames `critical_merge`, the source project, the task, the gate id and the head, in the manner of `rules::decision_digest`. The decision is a row in `rule_changes_v1` written only by the owner route `record_rule_decision`; a new commit changes the head and the gate, so the digest no longer matches. The refusal comes before `delivery_intent` and names the task, the reason and the head to decide on. Away changes nothing: the CEO records the refusal as a hold and the return report lists it. Tests first, in `tests/delivery_operations.rs`: `test_merge_refuses_critical_head_without_owner_decision`, `test_owner_decision_is_void_after_a_new_commit`, `test_merge_refuses_critical_worktree_registered_under_another_project`, `test_no_bridge_tool_or_away_decision_records_a_merge_decision`. It leaves open the card, and a head that no task owns merges as today.
2. Stages that run. `TaskStepKind` gains `ProductTest`, `SecurityReview` and `AdversarialTest`, and `CheckStage` gains `AdversarialTest`. In `tasks.rs`, `finish_review` on approval calls a pure `next_tier_stage(tier, steps since the last verify)` and adds that chat; `Ready` comes only when none remains. Each stage is a read-only chat from the frozen `reviewer` template (the adversary from the policy's `escalation_lane`), ends in the `parse_review` verdict, is bound to the gate by `assert_fresh`, and sends a change request to `repair`. A passing product test names attachments the engine hashes; without them it is `not_run` and the task stops. The plan prompt asks for acceptance checks, recorded before `Implement` is added. `task_checks::report` derives these checks from the steps, and `tier_checks` keeps only the merge train and the owner approval. Tests first: `test_deep_task_runs_product_test_before_ready`, `test_critical_task_runs_security_review_and_adversarial_test`, `test_product_test_without_attachments_is_not_run`, and an exhaustive `test_next_tier_stage_never_reaches_ready_with_a_required_stage_missing` in place of a model. It leaves open where a read-only tester writes its attachments, and the stage list in `apps/web/src/settings-api.ts` widens with it.
3. Landing. A new `landing.rs` owns `merge_train_v1(project_id, position, task_id, state, data)` under its own schema, with a unique index that allows one active entry per project. `TaskService::land` enqueues; the tool `goblins_land {id, task_id, evidence}` in `bridge.rs`, for the assigned CEO only, and `POST /v2/tasks/{id}/land` call it, and while Away the same transaction writes the decision with a new landing subject. `Application::tick` drives the first entry through commit on the task's verified fingerprint, run, ship, merge, merge status and then cleanup when Away is off, each under an operation id derived from the entry. It refuses a task that is not `Ready`, a required check not passed, a stale receipt and an unreadable switch; a Critical head without its decision parks as `awaiting_owner` and frees the slot. An uncertain operation makes the entry uncertain, which keeps the slot without a retry until the owner removes it. Each ended or parked entry wakes the CEO once through a new `ceo_wake` cursor source. Tests first: `test_ceo_lands_a_standard_task_without_owner_action`, `test_land_refuses_a_task_with_a_required_check_not_run`, `test_land_while_away_records_the_decision`, `test_restart_mid_landing_never_repeats_a_merge`. Deep and Critical refuse until step 4, and the card and its listing route are left open.
4. The train and the hold. Before merging, the tick fetches and, when the head lacks the default tip, merges that tip into the task worktree, reruns the gate and `check_passed_gate` with that tip as base, and ships the new head; agent stages are not rerun. A conflict or a failed gate marks the entry failed and returns the task to its worker through `repair`; entries behind it continue on the tip without it. `merge_train_hold_v1(project_id, reason)` is set and released only by owner routes, and `merge` refuses while held. `report` derives the merge train and owner approval checks from the entry and the decision. Tests first: `test_two_tasks_ride_one_train_and_the_failing_one_returns_to_its_worker`, `test_second_entry_is_verified_again_after_the_first_merges`, `test_hold_stops_merges_and_release_resumes_in_order`. Model: `specs/tla/MergeTrain.tla` with its configuration, picked up by `scripts/check-models.sh`: one active entry, no merge while held or unverified on the current tip, no Critical merge without its decision, no uncertain merge repeated.

Out of scope for 2.0: speculative or batched trains, reordering, trains across projects and the host's own merge queue.
A stand-in cannot prove that the host honours `--match-head-commit`, that a tester did not read the code, that the approver was the owner, or that a push between fetch and merge is caught.
Honest today: no bridge tool records the owner's decision, but any holder of the instance token passes as the owner until owner session step 3 and the default sandbox land.

Settled by the orchestrator from the contract's words, for the owner to overrule:
The CEO lands verified work, also while Away, except Critical, which stays with the owner.
A train update makes a new head, so a Critical approval is asked again for that head while the review is not repeated, because the authorization is for an exact head.
Cleanup of a landed worktree waits for the owner while Away, as every deletion does.
A tier is chosen at creation and can only be raised afterwards, by a risk path or the classifier, with each raise recorded; the code's raise at a passed gate stays.

## Design for the routes the web already calls

Made from the code on December 8 by a read-only inventory of every route the web calls or validates that the engine does not serve, or serves in another shape; none of it is built.
There are 38 gaps: the sign-in outcome on the web 1; plan revise and questions 5; file save, history and notes 6; uploads 4; the skill list, search and the CEO runner 4; 15 already designed in the sections on the Browser tile, the app update and the usage, accounts and storage routes; and 3 in flight with shows.
Engine files are under `crates/goblins-core/src` except `api.rs` and `control.rs` in `crates/goblinsd/src`; web files are under `apps/web/src`.
The web reads 404, 405 and 501 as "not reported yet" (`ui/loadable.ts`), so a served route refuses with 400, 409, 413 or 422.
Untyped engine errors answer 400 (`control.rs`), so each 409 needs a typed conflict.
A repeat follows `commit` in `gates/delivery.rs`: the same `operation_id` and digest returns the record, and another digest is refused.

Package 1, gate H06, web only: the sign-in outcome.
`POST /v2/agents/{id}/sign-in` answers `{agent, sign_in: {outcome, method_id, session_id}, methods: [{id, name, description, kind}]}` and the web expects `{card_id}`, so the first run's Sign in fails to parse today.
The engine's reply stays and the web changes: it draws the step card of `DESIGN.md` from the outcome.
`signed_in` reloads the agents; `terminal_started` opens a Terminal tile on `session_id`; `choose_method` lists `methods` and a pick posts again with `method_id` and a new `operation_id`; `not_signed_in` shows `agent.reason.message` and offers Sign in again.
The web reads `agents[].sign_in.session_id` so a reload reopens that terminal, and it stops sending `account_id`, which answers 422.
Tests: `test_sign_in_terminal_started_opens_terminal_tile`, `test_sign_in_choose_method_reposts_with_method_id`, `test_sign_in_not_signed_in_shows_reason`, `test_sign_in_refuses_reply_without_outcome`.

Package 2, gate E08: plan revise and questions.
`GET /v2/portfolio/proposals` and `GET .../{id}` add `revision` of at least 1, the state `revising`, and `spec.questions: [{id, question, options: [{id, label}], recommended?, node_id}]`, built on `PlanSpec` and `ProposalStatus` in `portfolio_queue.rs`; at most 8 questions of 300 bytes, 2 to 8 options of 120 bytes, unique ids, `node_id` a node of the plan, `recommended` one of the options, unknown fields refused.
`POST .../{id}/revise` takes `{operation_id, revision, notes: [{anchor, text}]}` and answers `{proposal: {id, state: "revising", revision}}`, built on `enqueue_guarded` in `harness/message_queue.rs`: the check, a new `portfolio_proposal_revisions_v1` row and the queued message in one transaction; at most 16 notes and 8 answers, text 2,048 bytes, quote 512, ids found in the stored plan, a point within 0 to 1, an answer's text equal to its option's label, and 409 unless the plan is pending at that revision.
`POST .../approve` and `.../decline` take `revision` and answer 409 on another one, because an approve could otherwise land on a plan the owner has not seen.
`propose` takes the same id only while `revising`, as the next revision.
A phrase's `start` and `end` index a markdown split only the web performs, in UTF-16 units, so the engine checks only the node and the quote.
Tests: `test_proposals_report_revision_and_questions`, `test_plan_questions_refuse_unknown_node`, `test_revise_queues_notes_once`, `test_revise_refuses_stale_revision`, `test_revise_refuses_anchor_outside_plan`, `test_revise_repeat_returns_recorded_reply`, `test_propose_while_revising_becomes_next_revision`, `test_propose_same_id_refused_while_pending`, `test_approve_refuses_stale_revision`, `test_decline_refuses_stale_revision`, and schema mirrors in the manner of `crates/goblinsd/tests/checks_api.rs`.

Package 3, gate E05, with a security review before it merges: file save, history and notes.
`POST /v2/projects/{id}/file` takes `{operation_id, path, expected_sha256, content}` and answers `{file: {path, content, sha256}}`, built on `commit`, `read_project_bytes` in `projects.rs` and `ensure_writers_idle` in `gates.rs`.
The path is relative (`validate_relative`), has no `.git` component and no symlink component, and names an existing regular file; nothing is created, deleted or renamed.
The content is at most 512 KiB as the read allows and holds no NUL, and the file on disk is checked the same way.
It answers 409 unless the file's digest equals `expected_sha256`, checked before the intent and again before the rename, or while a session runs in that folder.
The write is a `create_new` sibling with the old mode, synced and renamed over, so no link carries it outside the root; the record keeps `{path, sha256}` and a repeat answers 409 if the file changed since.
`GET .../permissions` answers `{can_edit_files}` from the save's checks without writing.
`GET .../history` answers `{commits: [{id, subject, author, chat_id?, committed_at_ms}], truncated}` through `git_read`, at most 200 commits and empty on an unborn HEAD; `chat_id` is omitted because nothing ties a commit to a chat.
`GET .../history/{commit}` answers `{commit, diff, truncated}`; the id is `[0-9a-f]{7,64}` passed after `--end-of-options`, must be an ancestor of HEAD, runs with `--no-ext-diff --no-textconv`, and is cut at 2 MiB on a line.
`GET .../notes` answers `{notes: [{id, path, line, text, head, created_at_ms}]}` at the current HEAD, 500 at most; `POST .../notes` takes `{operation_id, path, line, head, text}`, keeps them in a new `project_notes_v1` with the operation id as the note's id, caps text at 2,048 bytes, treats `path` as a label it never opens, answers 409 when `head` is not HEAD, and tells the CEO once through a new wake cursor source.
The web's note has one `line` and unbounded text while the contract asks for range comments, so the web adds `end_line` and the cap.
Tests: `test_file_save_writes_and_makes_gate_stale`, `test_file_save_refuses_path_outside_worktree`, `test_file_save_refuses_symlink_component`, `test_file_save_refuses_git_directory`, `test_file_save_refuses_file_changed_since_read`, `test_file_save_refuses_binary_content`, `test_file_save_repeat_writes_once`, `test_permissions_true_for_idle_project`, `test_permissions_false_while_session_runs`, `test_history_lists_commits`, `test_history_refuses_unknown_project`, `test_commit_diff_returns_diff`, `test_commit_diff_refuses_option_shaped_id`, `test_commit_diff_refuses_commit_outside_history`, `test_notes_list_only_current_head`, `test_notes_refuse_unknown_project`, `test_note_reaches_ceo_once`, `test_note_refuses_moved_head`.

Package 4, gate C05, with a security review before it merges: uploads, storage first and prompt delivery second.
`POST /v2/chats/{id}/attachments/{operation_id}` takes raw bytes and an `X-Goblins-File-Name` header and answers `{attachment: {id, name, kind, bytes, width?, height?, created_at_ms}}`, where `id` is the SHA-256 and `kind` is `image`, `text` or `file`; it is built on the speech upload, `image_dimensions` and a new `chat_attachments_v1`.
`GET /v2/chats/{id}/attachments/{sha256}` answers the bytes with the image route's headers, PNG and JPEG only.
`POST /v2/chats/{id}/turns` and `.../queue` take `attachments: [sha256]`, at most 8, each uploaded to this chat's project.
A file is at most 20 MiB (413) and a picture 8 MiB, an empty one is refused, and a project stops at 256 MiB or 500 files (409).
`kind` comes from the bytes, never from the name or a declared type, and SVG is never a picture.
The name is a label of 255 bytes that never becomes a path; a folder is one request per file.
Bytes live at `<state>/attachments/<project>/<sha256>` with mode 0600, staged then renamed, never run or unpacked.
An unused upload is swept after a day and a used one leaves with its chat's archive unit, under the retention policy.
An image goes to the agent as an image block where the probe recorded support, otherwise as a link to a read-only bind.
Tests: `test_upload_stores_by_digest`, `test_upload_refuses_over_size`, `test_upload_refuses_over_project_quota`, `test_upload_name_never_becomes_a_path`, `test_upload_repeat_returns_same_attachment`, `test_attachment_read_returns_picture_with_digest`, `test_attachment_read_refuses_svg`, `test_turn_carries_image_block`, `test_turn_refuses_attachment_from_other_project`, `test_queue_keeps_attachments`, `test_queue_refuses_unknown_attachment`, `test_unused_upload_swept_after_a_day`.

Package 5, gates C06, C09 and E11: the skill list, search and the CEO runner.
`GET /v2/projects/{id}/task-skills` adds `description`, the first body line cut at 120 bytes, from `available_skills` in `delivery_policy.rs`; the body stays in the engine.
`GET /v2/search/chats?q=&limit=` answers `{hits: [{chat_id, turn_id, role, excerpt, created_at_ms}], truncated}` from a new FTS5 table `chat_search_v1` over turn text and final replies; `q` is at most 512 bytes and 16 words, each quoted so operators are words, the limit is 40, `role` is owner or agent, and the excerpt is plain text of 240 characters.
`GET /v2/portfolio/ceo/choices` answers `{choices: [{id, name, harness, is_recommended, is_current}]}` of ready agents only, from `overview` in `agents/overview.rs`; `is_recommended` has no engine source, so it is dropped or seeded as registry data.
`POST /v2/portfolio/ceo/runner` takes `{choice_id, operation_id}`, answers `{choices}` and builds on `succeed_ceo`; a repeat creates no second successor chat.
Tests: `test_task_skills_carry_description_not_body`, `test_task_skills_refuse_unknown_project`, `test_chat_search_finds_turn_text`, `test_chat_search_treats_operators_as_words`, `test_chat_search_refuses_empty_query`, `test_ceo_choices_list_ready_agents_only`, `test_ceo_runner_repeat_creates_one_successor`, `test_ceo_runner_refuses_agent_not_ready`.

## Design for the macOS sandbox

Made from the code on December 8 by a read-only design pass, after the owner asked "Why sandbox not universal"; none of it is built.
The contract says "macOS is a supported platform" and that agents "run inside a file sandbox that is read-only or limited to the project: Bubblewrap on Linux, and Apple's built-in sandbox with the same two modes on macOS".
Today macOS runs agents and gates unsandboxed (`NotSandboxedYet` in `harness/sandbox.rs`), which the second security review recorded as failing open.

The mechanism: `/usr/bin/sandbox-exec` with fixed profile text and every path passed as a `-D` parameter, so no path is spliced into the text.
It is per launch, needs no signing, and is what other agent tools and build systems run on macOS 15; its man page has said deprecated for years, and releases after 15 are not verified.
If Apple removed the binary the kernel sandbox would remain, and the fallback is a `goblinsd` subcommand that calls `sandbox_init_with_parameters` and then execs, fed the same text and parameters.
Rejected: App Sandbox entitlements, which are static per signed binary and cannot name a per-launch worktree; and a Linux guest, which loses Xcode and Homebrew and is not Apple's built-in sandbox.

The profile's shape, deny by default: fork and exec only from system folders, admitted tool stores and the worktree; signals and process information only within the same sandbox; reads of the system and of what the engine records; metadata only on each ancestor folder; read and write for the worktree, the agent's home and a temporary folder; a deny on writes under `.git` and on unlinking or renaming the worktree's root, without which an agent could rename the worktree into its home and edit `.git` there; network as on Linux; and no keychain service, no IOKit and no process list.
Agents keep tokens as files in their own home, as on Linux, and the owner signs each in once inside the sandbox; an agent with no file fallback stays unsigned.

Steps, each mergeable alone:

1. Fail closed now. Delete `NotSandboxedYet` and each uncontained branch taken for it, so macOS answers `Unavailable` with one reason and one step and the existing card and refusals apply; only a full-access grant runs a chat. The platform answer becomes a pure function of the target name. Test first: `test_macos_without_a_sandbox_refuses_every_launch`. Until step 6 macOS launches no agent without that grant.
2. A runner job. `macos-sandbox` on `macos-15` in `.github/workflows/check.yml`: the pinned Rust, the sandbox suites of `goblins-core`, then the system's sandbox denials uploaded so one push lists every denial; about 20 minutes with a 30 minute limit. Its first push carries a facts script that settles the unknowns below in one run.
3. One plan, two renderers. Neutral today: `admit_project`, `admit_mount`, `project_records`, `contain`, `validate_path`, the loader refusal, tool-store mounts and the grant. Bubblewrap-only: `check`, `base_arguments`, `bind`, `bind_file`, `home_arguments`, `tool_arguments`, `terminal_arguments`. `gate_launch`, `agent_launch`, `install_launch` and `prepare` fill one `Plan` (writable, read-only, hidden, home, temp, links, opener, network, own session, variables, command) rendered by `bubblewrap::render` or `seatbelt::render` through a two-variant enum, and `Containment::Bubblewrap` becomes `Contained`. Test first: `test_bubblewrap_arguments_are_unchanged_by_the_plan`.
4. The Seatbelt renderer as pure text, compiled on every Unix so Linux tests it against golden files. It emits `sandbox-exec -p text -D... /usr/bin/env NAME=value... program`, so agent variables are set inside and never on the launcher; the launcher keeps an empty environment and `DYLD_*` is refused by the engine without leaning on System Integrity Protection. Paths are canonical (`/private/var`). Tests first: `test_seatbelt_profile_starts_from_deny_default`, `test_seatbelt_profile_takes_every_path_as_a_parameter`, `test_seatbelt_profile_denies_writing_git_inside_the_worktree`, `test_seatbelt_profile_never_allows_the_security_server`, `test_seatbelt_launch_sets_agent_variables_inside_the_sandbox`, `test_seatbelt_launch_refuses_dyld_variables`.
5. Behaviour on the runner, with shell attackers only: `test_seatbelt_profile_compiles_and_runs_true`, `test_seatbelt_profile_denies_reading_ssh_keys`, `test_seatbelt_profile_denies_reading_connection_json`, `test_seatbelt_profile_denies_writing_outside_the_worktree`, `test_seatbelt_git_is_read_only_under_another_letter_case`, `test_seatbelt_worktree_cannot_be_renamed_to_free_git`, `test_seatbelt_symlink_into_the_owners_home_is_denied`, `test_seatbelt_keychain_lookup_fails_without_a_prompt`, `test_seatbelt_cannot_read_another_process_environment`, `test_seatbelt_cannot_signal_outside_its_sandbox`, `test_seatbelt_refuses_a_setuid_program`, `test_seatbelt_cannot_reach_a_unix_socket_outside_its_folders`, `test_seatbelt_reaches_loopback_and_resolves_names`.
6. The start check and the wiring. The check requires a root-only `/usr/bin/sandbox-exec`, a passing `/usr/bin/true`, and a sandboxed read of a canary in the state folder that fails, so a sandbox that denies nothing refuses. `HOME` and `CFFIXED_USER_HOME` point at the agent's folder and the temporary folder is one the engine makes. The link shim is a read-only folder first on `PATH` holding `open` and `xdg-open`. The Linux-only gate on `crates/goblins-core/tests/agents/main.rs` lifts; the reach, probe, environment, git configuration, git pointer, gate and tool store attacks port directly, and the launcher, planted library and fixed-path tests get macOS versions. Test first: `test_seatbelt_start_check_refuses_a_sandbox_that_denies_nothing`. To be documented as open: process ids are global, nothing ends the sandbox with its parent, and every loopback service is reachable.
7. Terminals. Gates and other non-terminal launches get their own session, so `TIOCSTI` fails without a controlling terminal; takeover and login keep the terminal, with `TIOCSTI` denied by an `ioctl-command` rule if it compiles, else documented as on Linux. Test first: `test_seatbelt_gate_cannot_push_input_into_its_terminal`.
8. Toolchains. The catalog gains Homebrew per subfolder under `/opt/homebrew` and `/usr/local`, never `var`, and the folder from `xcode-select -p`. Tests first: `test_seatbelt_git_and_cc_run`, `test_seatbelt_homebrew_var_is_not_readable`, `test_seatbelt_https_works_without_the_security_server`.
9. The shell and the release. No entitlement or Info.plist change, and never App Sandbox, under which a second profile is believed not to apply; a `macos-verify` job in `release.yml` runs the start check from the notarised app.

A runner cannot prove real agents signed in, an unlocked login keychain and its prompt, the privacy prompts for Documents, or a Mac with only the command line tools.
Manual checks before the release notes may say agents are sandboxed on macOS: on a clean Mac, sign in each agent with no keychain prompt; from a takeover try to read a real key, look up a keychain item, list Documents and list processes; and build with cargo, npm and clang.
Not established, and settled by the runner's first push: that `sandbox-exec` and `-D` exist there; that a later deny beats an earlier allow; that the root rename deny holds; whether a sandboxed process can apply a second profile, which would break the agents' own sandboxes and require turning those off in their manifests; that a setuid program is refused by default; that `same-sandbox` separates two launches; the `ioctl-command` rule; and that TLS needs only the trust agent.
The loop is slow because the only Macs are CI runners, so each push must carry as many questions as it can, and only the orchestrator pushes.
The first run of the `macos-sandbox` job, on `5bb88f2` on December 8 (macOS 15.8.2 on arm64, with System Integrity Protection disabled on the runner), settled most of them.
Established as true: `sandbox-exec` is there and takes `-D` parameters; a later deny beats an earlier allow; a deny on unlinking the root keeps the folder from being renamed or removed while its contents stay writable; a setuid program is refused; `same-sandbox` stops a signal between two separate launches; an `ioctl-command` rule compiles and stops `TIOCSTI`; `CFFIXED_USER_HOME` moves the home Foundation reports; `DIRHELPER_USER_DIR_SUFFIX` moves the temporary folder; https works with only the trust agent allowed; `sandbox-exec` execs in place; and a keychain lookup fails without a prompt.
Established as false: a process already inside a profile cannot start a second `sandbox-exec` (`sandbox_apply: Operation not permitted`), so an agent that sandboxes its own tools must have that turned off in its manifest when it runs inside ours.
Still open: whether deny default hides the owner's home, because the probe's read list was too narrow for any program to start (exit 134), so the next push must allow the system's own folders and repeat it; whether `CFFIXED_USER_HOME` moves preferences; and everything that needs System Integrity Protection on, an unlocked login keychain or a real agent, which a runner cannot show.

For the owner: macOS launches no agent until step 6 unless he records an unsandboxed grant; whether Homebrew is admitted by default; who runs the manual checks and on which Mac; and that agent tokens are files in the agent's home, not keychain items.

## Design for attention in the desktop shell, launch checks and the platform audit

Made from the code on December 8 by a read-only design pass, after the owner wrote "Make sure function is correct and works on all platforms"; nothing was built or run, and facts about Tauri and wry come from the pinned source.
On Windows the shell holds no token: only the answers of `wsl-host.sh` leave Ubuntu.

The audit, read from the code, of where the three webviews differ; every row is a gap to close or to prove.
Copy on select (`shell/use-copy-on-select.ts`): expected to work in WebView2, unproven in WKWebView and WebKitGTK, and Cmd C is likely dead on macOS because the menu in `main.rs` has no Edit items.
Dictation (`shell/use-dictation.ts`): WebView2 asks for the microphone again whenever the engine's port changes; the released macOS app would be refused, because `release.yml` signs with the hardened runtime and no audio-input entitlement; WebKitGTK cannot capture at all because wry never enables media streams.
Notifications (`shell/use-card-notifications.ts`): WKWebView has no Notification API, and the request goes unanswered in the other two.
External links (`shell/markdown-text.tsx`, `ui/git/outcome-line.tsx`): refused on all three, because `on_new_window` denies, so a pull request link or a sign-in link does not open from the desktop app.
File drop: not built, and Tauri's own handler swallows drops until `disable_drag_drop_handler` is set.
Shortcuts (`shell/tile-swap.ts`, `dictation.ts`): on macOS Cmd X, C, V, A and Z are likely dead without an Edit menu, and Option Shift with an arrow also selects text.
WebSocket and streams: a plain http page, so no mixed content; whether `http://127.0.0.1` is a secure context in the two WebKit shells is unproven.
The Browser tile's canvas uses calls all three support; its engine half is not built.

Steps, each mergeable alone:

1. The title count, computed by the shell from the engine and not forwarded from the page, which is less trusted and may be throttled when hidden. The engine gains `attention.rs` and `GET /v2/attention` (owner token) answering `{"waiting": [{"id", "who", "title"}]}` with the web's ids, empty while Away silences, and `goblinsd attention --follow` printing one bounded JSON line per change. The shell runs that client as a child (the bundled binary on Unix, a new action in `wsl-host.sh` on Windows) and validates each line. `status::window_title(status, waiting)` is the only title writer: a status always wins, so `(3) Code Goblins` shows only when connected, and a follower that exits clears the count. Badge: the dock badge on macOS and an overlay icon on Windows; Linux is out. Tests first: `attention_lists_what_the_web_queue_lists` (a fixture shared with `decision-queue.test.ts`), `attention_is_empty_while_away_silences`, `attention_needs_the_owner_token`, `the_title_counts_only_when_connected`, `an_oversized_line_is_refused`, `the_host_script_follows_attention_without_the_token`, the title rule in `scripts/test_repo_rules.py` extended, and a Linux smoke stage waiting for `(1) Code Goblins`. For review: card titles then leave Ubuntu for Windows.
2. Notifications raised by the shell with `notify-rust`, not the Tauri plugin, which replaces `window.Notification` in the engine's page and registers seven page commands. The setting moves to the engine because browser storage fails even for tabs (the engine listens on a new port at each start, so the origin changes): `GET /v2/notifications` answers `{"enabled", "desktop"}` and `POST` takes `{"enabled"}`, where `desktop` is true while a shell follower called within ten seconds. The web row reads it and offers the browser's permission only when `desktop` is false, so the page needs no mark that it runs in the shell. Once only: `POST /v2/attention/announce {"client", "focused", "ids"}` marks cards in a durable table and returns the newly marked ids; Away marks nothing, off or focused marks and returns none, and a web caller gets none while the desktop is attached. The text comes from the engine: project, "CEO" or "Goblin", then the question or plan title or the fixed "Asks to run a tool", one line of 120 characters. A press focuses the app and opens `#card=<id>`, which a new `shell/card-link.ts` validates. Tests first: `a_card_is_announced_to_one_caller_only`, `a_focused_caller_marks_and_gets_none`, `nothing_is_marked_while_away_is_on`, `web_gets_none_while_desktop_is_attached`, `an_announced_card_survives_restart`, `the_text_never_carries_a_command`, `a_press_opens_that_card`, a two-page browser suite and a smoke stage with a recording stand-in daemon. For review: the announce route, the card link and the new crates. Unproven: every real toast.
3. A macOS launch check in CI: `scripts/native-desktop-smoke-macos.sh` with a small Swift helper, run by the macOS step of `native-desktop.yml`. It attaches the dmg, copies the app, removes the quarantine mark, records the signature facts, starts the app with its own state folder, reads the window's name through the window list, waits for `Code Goblins | Herdr Core <version> is not installed`, saves a picture, ends the app and requires that no `connection.json` was written. It cannot prove Home in WKWebView, a notarised launch, prompts, menus or Intel.
4. A real run on the Windows machine: `scripts/windows-desktop-live.ps1`, run by hand. A read-only preflight names the one expected end title before launch, the script starts the app once, logs each distinct title, and when connected finds the document and the Command Center button through UI Automation, checks `/v2/health` on that port and saves a picture. One launch, no retry, titles verbatim, evidence kept local.
5. From the audit, not yet designed in detail: an Edit menu on macOS; the microphone entitlement and usage string in macOS signing, and media streams enabled for WebKitGTK; the shell opening https links in the system browser through one https-only opener; and the drop handler for uploads.

For the owner: notifications on or off by default; whether card titles may leave Ubuntu for Windows; `notify-rust` in the shell's lock file; a single instance guard on Windows; the microphone entitlement in macOS signing; an Edit menu on macOS; and the shell opening https links in the system browser.

## Design for the decision model and smart routing

Made from the code at `4d46f70` on December 9 by a read-only design pass for gates B06, B07 and B08, after the owner wrote that a decision model is "a critical part of orchestration and task routing, or even model routing" and must ship in V2 with "easy control", through Settings, through the CEO, or "enabled through OpenRouter essentially"; none of it is built.
V1 was read at `c6c3449e3`, the contract's V1 reference, with `git show c6c3449e3:<path>` in the project folders in WSL, whose checkout is older and has no `internal/decide`.
It rests on these facts.
`crates/goblins-core/src/decision_model.rs` holds a provider's web address in a constant (line 30), sends two fields only that provider understands (line 135) and reads the key from an environment variable (line 303), all three against the contract.
Its settings (lines 41 to 91) are a model, an API, a key variable, named projects with no wildcard, a floor of 0.8, at most 100 calls a day and a switch for billed calls; it knows four classes (111 to 118).
`settle` (339 to 353) keeps Deep and Debug and otherwise lets the answer replace the rules' class, so a Build task can move to the mechanical lane.
`reserve` (243 to 274) writes the row before the call, counts a rolling 24 hours, counts an uncertain call and never repeats one, and a test (404) proves that across a restart.
`delivery_policy.rs` has four classes (22 to 29) and a keyword `classify` (83 to 134), keeps `decide` in the private file `dispatch-policy.json` (270 to 272, 300 to 336) so it is set only by hand, and branches on two agents by name at 585 to 590.
`crates/goblinsd/src/application.rs` 671 to 688 asks the model only when the worker is Automatic; `tasks.rs` 2282 to 2288 and `task_checks.rs` 313 to 319 take the highest tier of the rules' class and the model's, so a tier already cannot go down, and `checking.rs` 93 to 103 records each raise.
`catalog/providers.json` holds only `id`, `name` and `env`: no address, no models, no prices.
`apps/web/src/settings-api.ts` has model prices (176 to 191) and provider keys (196 to 206) and no ceiling or decision model; the quest view shows only the tier, and `ui/cards/stage-routing.tsx` draws a radar of what a stage needs.
V1 has eleven classes in `internal/routing/execution.go`: scout, mechanical, implementation, architecture, review, verification, debug, migration, deployment, security and rescue, matched by ordered patterns, with a lane named after the class winning, the mechanical lane for narrow work and the escalation lane for risky work.
V1's decide settings (`internal/decide/decide.go`) are a model, an API (chat by default, or system-one), a key variable and project, a floor of 0.6, a base address, the uses and the projects, with no list meaning every project and no daily cap; `docs/commands/decide.md` defines triage (already fixed, duplicate or open, floor 0.8, a proposal only) and `score` (a labelled set with a money budget and a worst case per call).
The owner's V1 archive has a routing table of ten lanes at the V1 archive in WSL and no decide block to import: the only one is a proposal of December 4 in `state/cg-jev-decisions.status` (`typesafe/jev-1.14`, system-one, two projects), never written to the file, and the V1 key was removed with V1.
Measured in V1 on 320 labelled issues: the rules agreed on 301, a small chat model on 304 and JEV on 315, at 186 ms a call, for 0.11 dollars in all.
Left out of V1 on purpose, and out of this design: answering goblins' questions (near chance) and judging whether a repair is complete (60 to 66 percent right).

Decisions, each for the owner to overrule.
The engine makes the call itself over HTTPS and not through an agent's turn: it is one closed question of a few hundred tokens answered in a fraction of a second with a certainty, where a turn adds an agent start, tools, seconds and no strict schema, and hands a brief that may be hostile to something that can run tools.
The address and the key's provider come from catalog data, and the engine speaks two wire formats chosen by the model's record and never by a provider's name: chat completions with a JSON schema, and the System One choice format; `semantic_index.rs` is the precedent for an engine call to a model.
Judgments that need tools, such as checking a claimed fix in the source, run as ordinary helper quests through an agent.
Settings move from the policy file to SQLite so nothing is edited by hand, and the key is read from the secret store by provider id.
The provider's address is pinned when the owner turns the model on, and a refreshed catalog that changes it stops calls until he confirms, so an edit to the catalog cannot redirect where his key is sent.
The model answers the class, one of the eleven; the tier is the highest of the rules' class, the model's class, the playbook floor and the risk paths, so it only rises; the lane follows the model's class and goes below the rules' lane only when the owner allows it and never below the default lane at Deep or Critical; effort comes from the lane.
The built-in rules apply whenever the model is off, not granted for the project, without a key, over its cap, below the floor, slower than ten seconds, wrong or uncertain, each recorded with a closed reason code.
In 2.0 it is used for the kind of every task, for triage as a proposal only, and for evaluation through `score` and the agreement shown in Settings; never for assignment and overlap, goblins' questions, whether a repair is complete, or anything that merges, deletes, spends, messages or touches credentials.
The CEO may read the state and the decisions, turn the model off, turn it on only by quoting the owner's newest message under the Away rule in `away/switch.rs`, and propose a card written by the engine and bound to a digest of its settings, which the owner's press applies exactly; it never changes the cap, the model, the ceiling or the projects, and no card is raised while Away is on.
Disclosure stays explicit and takes one press: Settings lists every registered project with a checkbox, the project-add card carries a switch that is off, the first-run offer lists projects by name, and each grant records when and how it was made.

Shapes.
Tables, in a new migration of `decision_model::SCHEMA`, with the rows of `routing_decisions_v1` copied in as use `kind`:
`decision_settings_v1(id=1, revision, enabled, provider_id, address, model_id, protocol in chat_schema or system_one, model_is_owner_choice, daily_cap 0 to 1000, confidence_floor 0.6 to 1.0, use_kind, use_triage, lane_may_go_down, changed_at_ms, changed_by in owner, owner_card or v1_import)`;
`decision_disclosure_v1(project_id, granted_at_ms, granted_by)`;
`decision_calls_v1(call_id, use in kind or triage, item, project_id, input_sha256, provider_id, model_id, started_at_ms, finished_at_ms, outcome, proposed, confidence, reason_code, input_tokens, output_tokens, cost_micros, cost_source in reported_tokens or worst_case, price_dated_ms, unique on use and item)`.
Routes: `GET /v2/decision-model` answering `{decision_model}`; `POST /v2/decision-model` taking `{revision, enabled, provider_id, model_id, daily_cap, confidence_floor, uses, lane_may_go_down}`; `POST /v2/decision-model/projects` taking `{revision, project_ids}`; `POST /v2/decision-model/address/confirm` taking `{revision}`; `GET /v2/decision-model/decisions?limit=20` answering `{decisions}`; and `GET /v2/tasks/{id}/route` answering `{route}`.
CEO tools: `goblins_decision_model`, `goblins_decision_model_switch {on, owner_words}`, `goblins_decision_model_propose {model_id?, daily_cap?, project_ids}` and `goblins_triage {project_id, issue}`.
Reply shapes, as zod schemas in `settings-api.ts` and JSON fixtures in `apps/web/src/gallery/` that both sides test against:
`reasonCode` is one of answered, below_floor, off, not_granted, no_key, over_cap, timeout, unreachable, key_rejected, no_credit, rate_limited, http_error, invalid_reply, too_long, previous_call_uncertain, ask_held_secret, ask_empty_or_long, address_changed, over_ceiling;
`taskClass` is one of mechanical, build, debug, scout, review, verification, architecture, migration, deployment, security, rescue;
`decisionModel` is `{enabled, revision, state: off | on | needs_key | needs_model | needs_projects | over_cap | address_changed | failing, provider: {id, name, key_is_set, address_known} | null, model: {id, name, protocol, input_price?, output_price?, is_owner_choice, is_over_ceiling} | null, choices: model[], ceiling: {per_million, currency} | null, price_list?: {source, dated_ms, currency}, confidence_floor, daily_cap, window: {calls, uncertain, spent?, worst_case_per_call?, frees_at_ms?}, uses: {kind, triage}, lane_may_go_down, projects: [{id, name, may_send, granted_by?, granted_at_ms?}], last_failure?: {at_ms, reason}, agreement?: {days, answered, same_class, raised, lane_down}}`;
`decision` is `{call_id, use, item, task_id?, project_id, at_ms, model, outcome: answered | abstained | failed | uncertain | not_asked, proposed?, confidence?, reason: reasonCode, rules_class?, class?, effect?: same | raised | lane_down | kept_rules, cost?, cost_source?}`;
`questRoute` is `{class, class_by: rules | decision_model | playbook | owner, rules_class, decision?, stages: [{stage, lane_wanted, lane, agent, model, effort?, fallback: string[], reason, needs: [{axis, need: 0..1, model: 0..1 | null}]}], tier, tier_raises: [{from, to, by: rules | decision_model | playbook | risk_path | gate, reason}]}`.
No reply carries text written by the model, and the words for each reason come from a fixed map on the web side.

Steps for the engine, each mergeable alone, tests first.

1. The eleven classes (B06): `classification.rs` and `policy/classification.json` (class, meaning, risk, escalates, minimum tier, ordered patterns, dropped sections) with the `regex` crate, which matches in linear time; `TaskClass` widened so that `build` accepts `implementation` and a stored `deep` reads as `architecture`; class-named lanes in `wanted()`.
   Tests: `eleven_classes_match_v1_order` on synthetic phrases ported from V1's tests and never its private briefs, `the_ask_drops_boilerplate_code_spans_and_paths`, `a_stored_deep_class_reads_as_architecture`, `a_class_named_lane_wins_and_escalation_wins_over_it`, `class_minimum_tier_only_raises`, `every_playbook_file_still_parses`.
2. Catalog address, prices and the settings tables: `providers.json` gains `api` and per model its prices, context size, `tool_call`, `structured_output`, `open_weights` and a date; the ceiling lives in `owner_settings_v1`; the address constant, the key variable and the provider-only fields go.
   Tests: `no_provider_address_in_engine_code`, `the_key_comes_from_the_store_by_provider_id`, `a_changed_catalog_address_stops_calls_until_confirmed`, `the_default_is_the_cheapest_open_weight_with_structured_output_under_the_ceiling`, `a_model_over_the_ceiling_runs_only_as_the_owners_choice`, `the_request_has_only_chat_completions_fields`, `old_decisions_migrate`.
3. Spending bounds: tokens and cost recorded, the worst case counted when a reply reports no usage, unfinished calls marked uncertain at open, one notice per run of failures, and the secret scrubber run over the ask before it is sent.
   Tests: the existing restart test adapted, `an_unfinished_call_is_uncertain_at_open_and_counted`, `a_reply_without_usage_counts_its_worst_case`, `an_ask_holding_a_stored_secret_is_not_sent`, `one_notice_per_failure_run`, `the_key_is_absent_from_record_and_body`, `a_redirect_is_not_followed`.
4. `settle` and the route record.
   Tests: `settle_never_lowers_a_tier` over all eleven classes, `the_lane_goes_down_only_when_allowed_and_never_below_default_at_deep_or_critical`, `an_answer_outside_the_closed_set_fails`, `every_task_is_classed_with_the_model_off`, `the_route_reply_parses_against_the_web_fixture`, `needs_are_null_without_a_catalog_fact`.
5. Control: `crates/goblinsd/src/decision_api.rs`, the bridge tools and the proposal card.
   Tests: `only_the_owner_changes_cap_model_or_projects`, `the_ceo_turns_it_on_only_quoting_the_newest_owner_message`, `the_ceo_may_always_turn_it_off`, `a_card_applies_exactly_what_it_showed`, `no_card_while_away`, `the_settings_reply_parses_against_the_web_fixture`.
6. Triage and evaluation: `goblins_triage`, which reads through `gh` only, and `goblinsd decide score`.
   Tests: `triage_never_closes_labels_or_comments`, `triage_removes_closing_keywords`, `score_stops_before_the_budget`, `score_rejudges_reused_answers_at_this_floor`, `score_refuses_unknown_labels_first`.
7. The V1 import: `goblinsd v1-import` writes the routing table itself with an owner-only mode, V1 harness names map to registry ids through `catalog/v1-harnesses.json`, a V1 decide block maps to the settings table with its projects recorded as granted by the import, and the dry run names every V1 key it did not carry; `README.md` near line 205 and `docs/dispatch-policy.md` are corrected.
   Tests: `a_v1_table_without_decide_imports_routing_on_and_the_model_off`, which is the owner's real case, `a_v1_decide_block_needs_only_a_key`, `the_dry_run_names_every_key_not_carried`, `a_second_import_writes_nothing`.

Steps for the web, one each after engine step 2: the schemas, client and fixtures; `ui/settings/decision-model-section.tsx` with `decision-reasons.ts` after the Keys section; `ui/quests/quest-route.tsx` in the quest detail, feeding the radar from `needs` with a null axis drawn as not known; and the "may send briefs" switch on the project-add card.
Only a live call proves: that the default model honours a strict JSON schema, that the System One endpoint still answers in its shape, real latency and cost and whether replies report usage, whether the public catalog lists the owner's model with a price, how refusals for a bad key, no credit and a rate limit map to reason codes, and agreement on the eleven classes against his own work.
For the owner, with the recommendation that is being built as the default: his own model if `score` shows it within the ceiling, else the cheapest open-weight model under it; the lane may go down as in V1, within the guard above; briefs are sent for no project until he grants it; 200 calls in any 24 hours; and the CEO switches it on or off only by quoting him.

## Design for the phone

Made from the code at `4d46f70` on December 9 by a read-only audit and design pass for gates H01 to H04, which the owner moved into 2.0 that day; none of it is built, and the choices at the end are his.
It rests on these facts.
The phone does not get the shell: `crates/goblinsd/src/mobile.rs` 57 to 128 serves its own small page (`mobile_assets`, a 269 line script) and eleven `/api/*` routes, never `ui_dist` and never a `/v2` route.
The listener starts only from the flags `serve --mobile-listen --mobile-origin` (`main.rs` 66 to 71, `control.rs` 542 to 560), and the desktop app passes neither (`engine_unix.rs` 150 to 163), so under the app pairing answers "mobile gateway is not configured" (`api.rs` 717 to 721).
A pairing code and a device token are each 64 hex characters, a code lasts ten minutes and works once, a token thirty days, and only hashes are stored (`goblins-core/src/mobile.rs` 29 to 31, 69 to 80, 167 to 196).
The cookie is `__Host-goblins-mobile` with Secure, HttpOnly and SameSite Strict, every request reads the device row again so a revoked device fails its next request, and there is no rate limit and no last-seen time.
The owner session and the phone are separate: the phone never sees the owner token and the owner listener never accepts the phone's cookie; issuing a code needs the owner token and is refused while Away.
The pairing screen exists only in the old workspace, and the shell's Settings has no phone row.
Notifications are the browser's, only while the page is open; there is no push, no VAPID key and no subscription anywhere.
The Browser tile has no engine side yet, which gate E07 covers.
A repeated answer already does nothing and a different one is refused (`questions.rs` 156 to 163, `harness/service.rs` 1121 to 1134), and nothing records which client decided.
The three remote mobile branches are ancestors of the integration branch, so nothing of theirs is outstanding.
The phone workflow's path filter leaves out `apps/web/src`, and `docs/portfolio-and-mobile.md` lines 141, 153 and 155 are stale.
Today a phone can see questions and task titles for granted projects, answer questions and, if granted, hold a text conversation with the CEO; it cannot see a goblin's stream, a terminal, the browser, files or diffs, answer a permission or a plan, or be notified.

Decisions, each for the owner to overrule.
The phone listener serves the same built shell and the same `/v2` handlers behind device authentication, and the old page and `/api/*` are deleted, so there is one client to test and the gates' features are the shell's.
A device is the owner's phone with the owner's reach minus a deny list, classified route by route, and the per-project and CEO grants retire, because the shell has no per-project filtering.
The listener's settings live in state and the engine starts it on a fixed loopback port, because the app passes no flags and Tailscale Serve needs a stable port.
Private Tailscale access means: both listeners bind only to 127.0.0.1; the phone reaches the engine only through Tailscale Serve inside the tailnet and never Funnel; the certificate is Tailscale's for the machine's tailnet name; the engine runs no Tailscale command and the desktop shell runs only the two status commands, which read; and Settings shows the `tailscale serve` command for the owner to run himself.
The credential is split: an HttpOnly cookie `__Host-goblins-device` and a key in the header `X-Goblins-Device` kept in IndexedDB, both hashed by the engine, because a cookie ignores the port and an agent's preview server on another port would receive it.
A pairing code is 12 Crockford base32 characters shown as text and as a QR picture of the address with the code in its fragment, lasts ten minutes and is void after five wrong tries, because on iOS a camera scan opens Safari and not the installed app, so the code must be typeable.
Push goes from the engine straight to the browser vendor's push service with VAPID and the standard payload encryption built on `aws-lc-rs`, already a dependency; the payload holds a card id, its kind and a count and never text, endpoints are limited to an allowlist of push hosts, and where push is unavailable the count shows when the app opens.
Each card is pushed once after a 30 second grace and never while Away is on or unreadable.
Revoking a device ends its sockets, streams, terminal tickets and push subscription in the same call, and every decision records `decided_by`.

Steps, each mergeable alone, tests first.

1. Engine, phone settings and a self-started listener that still serves the old page: `goblins-core/src/phone.rs`, `control.rs`, `api.rs`, `main.rs` with the flags kept as an override.
   Tests in `goblinsd/tests/phone_api.rs`: `the_phone_listener_starts_from_saved_settings_after_a_restart`, `setup_refuses_a_non_https_origin_or_a_non_loopback_address`, `an_unpaired_phone_reaches_only_health_pairing_and_assets`.
2. Engine, pairing version 2: a second migration in `goblins-core/src/mobile.rs` (kind, failures, last seen, key hash, push columns), the QR picture, the new routes.
   Tests: `a_code_works_once_within_ten_minutes`, `five_wrong_codes_void_the_code_and_a_new_one_works`, `a_paired_device_never_counts_against_the_unpaired_limit`, `the_cookie_alone_or_the_key_alone_is_refused`, `pairing_codes_are_sixty_bits_of_crockford_base32`.
3. Engine, what the phone may reach: `goblinsd/src/phone.rs` mounts the shared handlers through one table of allowed and denied routes, the terminal socket checks the phone origin, one cancellation handle per device, and `decided_by` on questions, permissions, approvals and proposals.
   Tests: `every_owner_route_is_classified_for_the_phone`, `the_phone_cannot_reach_keys_environment_secret_store_agents_setup_workers_or_pairing`, `revoking_a_device_closes_its_terminal_and_stream_within_a_second`, `a_phone_answer_and_a_different_desktop_answer_record_once`, `a_repeated_answer_after_a_lost_reply_wakes_the_ceo_once`, `no_phone_response_carries_the_owner_token`.
4. Web, desktop side: a Phone row in Settings opening `shell/phone-tile.tsx` with the address, the QR and code, the devices with last seen, and Revoke.
   Tests: `shell/phone-model.test.ts` and `tests/phone-settings.browser.mjs`.
5. Web, phone side: `owner-session.ts` returns a device session when `GET /v2/device` answers, `client.ts` sends the device key, a pairing screen, Settings hides denied rows, the listener serves `ui_dist`, and the old page, `/api/*` and the old pairing pane are deleted.
   Tests: device cases in `owner-session.test.ts` and `tests/phone.browser.mjs` in place of the old phone suite, with the real engine behind a TLS proxy and WebKit phone emulation: pairing by fragment, the Command Center pager and advance after an answer, a different answer from a desktop context refused, terminal echo, a goblin's stream, a revoke ending the session within a second, and reconnect after the proxy restarts; the workflow's path filter gains `apps/web/**`.
6. Push: `goblins-core/src/push.rs`, an engine-side card list with the web's ids and a `push_sent_v1` table, `/v2/device/push`, and push handlers in the service worker.
   Tests: `the_payload_matches_the_rfc_8291_vector`, `the_vapid_token_verifies`, `an_endpoint_outside_the_push_services_is_refused`, `a_card_is_pushed_once_after_the_grace_and_never_while_away`, and a browser suite in Chromium that delivers through the developer tools' push call.
7. Desktop shell: a read-only Tailscale status reader in `apps/desktop/src-tauri/src/tailscale.rs`.
   Tests: `only_status_subcommands_are_run`, `a_funnel_on_the_phone_port_reads_refused`, `a_missing_cli_reads_not_installed`.
8. Documents: `docs/portfolio-and-mobile.md` lines 128 to 159, the README where it describes the phone, and `docs/capabilities.md`.

Shapes.
On the owner listener with the owner token: `GET /v2/phone` answering `{listener: {port, origin | null, running}, devices: [Device], push: {enabled}}`; `POST /v2/phone/setup {origin, port}`; `POST /v2/phone/pairing {label}` answering `{pairing: {id, code, expires_at_ms, address, qr_svg}}`; `POST /v2/phone/devices/{id}/revoke`; and `Device` is `{id, label, kind: "owner_phone", created_at_ms, expires_at_ms, idle_expires_at_ms, last_seen_at_ms, status: pending | paired | revoked | expired, push}`.
On the phone listener, with Host and Origin pinned and no forwarded header trusted: `GET /v2/health`, the shell's files, `POST /v2/device/pair {code}` setting the cookie and answering `{device, key}`, `GET /v2/device`, `POST /v2/device/forget`, `GET /v2/device/push-key`, `POST /v2/device/push {endpoint, keys}`, `POST /v2/device/push/remove`, `GET /v2/device/notice/{card_id}` answering `{title, kind}`, and every other `/v2` route allowed or denied by the table.
Denied to a phone: keys, environment writes, the secret store, tool stores, agent install, update and sign-in, setup, the launch code, pairing itself, workers, task cleanup, worktree removal, clearing an index and applying updates.
The push payload, encrypted, is `{card, kind, count}`, and `decided_by` is `{client: "desktop"}` or `{client: "phone", device_id}`.

Security.
The phone listener can be reached by any node on the tailnet, by agents on the same machine and by whoever holds the phone.
Behind Tailscale every request arrives from 127.0.0.1, so limits are global and not per address: five wrong tries void a code, twenty failed pairings in ten minutes void every pending code until the desktop issues a new one, unauthenticated requests are limited to sixty a minute, and a valid device and the desktop's own issuing are never limited, so the owner cannot be locked out.
A stolen phone, until revoked, can do what the table allows, which with terminal typing is a shell as the owner; it is bounded by a seven day idle and thirty day absolute expiry, a desktop notice on every pairing, last seen, `decided_by`, immediate revocation and lock-screen notices without text.
Turning on Tailscale's certificates puts the machine's and the tailnet's names into public certificate logs.
Not established: how Tailscale marks a Funnel request to the backend, whether a sandboxed agent can reach the Tailscale socket (the sandbox must not bind it), and whether a cookie set in Safari carries into the installed app on iOS.

Only a real phone proves: Safari trusting the certificate on a cellular connection, storage in the installed app, the push prompt, delivery and tap, reconnect after the app was suspended, and typing in a terminal with the on-screen keyboard.
The owner's script, after he has installed and signed in to Tailscale on both devices himself: run the shown `tailscale serve` command; on cellular open the address, add it to the home screen and type the code; send the CEO a message, open a goblin's stream and type in a terminal; page through cards, open a diff and approve; turn on notifications, lock the phone and raise a card, then again while Away; answer on the phone and try a different answer at the desk, then two minutes of airplane mode; and revoke the phone while its terminal is open.
Each step leaves a picture or a recording and a record in the engine, and each gate's evidence line names the phone, its system version and the Tailscale versions.

For the owner, with the recommendation: Tailscale required for the gates, with his own proxy left as a documented unassisted way; the phone as the owner's phone and not per-project grants; no text in a push; terminal typing and approvals allowed from the phone, with a biometric check left for 2.1; seven days idle and thirty absolute; the `tailscale serve` command shown and never run for him; the QR crate in the lock file; a thirty second grace before a card buzzes the phone; recordings kept out of the public repository; and renaming the machine before certificates are turned on.

## Design for the context layer

Made from the code at `4d46f70` on December 9 by a read-only audit and design pass for gates D02 to D09, after the owner moved the Redis context layer into 2.0 and asked whether goblins share what they learn; none of it is built.
It adopts the lean prompt design and the retention design above where they overlap, and uses a token budget where they use bytes.
What reaches a session today, which is the forgetting the owner worries about.
Plan and Implement prompts carry every note frozen when the task was created, sorted by title and cut at 32 KiB with no notice (`tasks.rs` 628 to 636, 2375 to 2376); Repair, Review and follow-up prompts carry none (2377 to 2378, 2394 to 2402).
A note a sibling writes after a task was created reaches that task only if its goblin calls `goblins_context_list`.
No code reaches any prompt, and `goblins_repository_search` searches the stage's worktree project (`bridge.rs` 818, `tasks.rs` 1377 to 1383), which is never indexed, so a goblin gets no hit at all, keyword or semantic.
The CEO's project returns hits only after the owner presses refresh, and any new commit makes the index stale until the next press (`repository_index.rs` 221, 284 to 288).
`goblins_orchestration_current` from a stage is scoped to its own worktree project too (`bridge.rs` 196 to 197), so a goblin sees its own sessions and not where its siblings work.
Redis serves a 15 second copy of the orchestration snapshot and the semantic half of repository search, and nothing a session starts with comes from it.
Nothing records who wrote a note, what a prompt dropped or what other goblins are editing.

The gates, each with what is missing.
D02: a search hit is only a path and an excerpt (`repository_index.rs` 29 to 33), with no commit, blob, line range or digest, and notes have no author or origin.
D03: the HNSW index is built, written with an expiry and searched by scope (`semantic_index.rs` 239 to 321), but the index key never expires, `maxmemory` is never read and the throughput evidence is forty searches; its result can be repeated now.
D04: a loopback embedding client with the model's digest checked before and after each use (63 to 140), set only by environment variables that the desktop app never sets; its recorded result stands for the code it ran.
D05: project filter, scope tag, HEAD checked before and after a search, and the model and dimension in the index name; nothing tests a changed model or dimension, two projects on live Redis, or an archived project's cached snapshot.
D06: a keyword page with five places kept for semantic hits (353 to 367, 513 to 537); notes are keyword only, the two lists are not merged by rank and there is no labelled corpus.
D07: a silent byte cut, a refusal over 256 KiB, follow-ups sent away from a session that is 80 percent full, and compaction events parsed and logged with nothing reacting; no test.
D08: cached values live 15 seconds and are checked against a digest and revision held in SQLite, with a live test of expiry, eviction, poisoned values, a killed client and a paused server; nothing tests the semantic side, where vectors expire after an hour while the manifest stays.
D09: six raw counters at `GET /v2/orchestration/diagnostics`; no rate, no latency, no embedding health and no history.
`release-validation.yml` lines 55 to 98 still run both live Redis tests on every pull request that touches `crates/**`, but a pull request run checks out GitHub's merge commit, which is never in the release line.
To record on a real commit: `gh workflow run release-validation.yml --ref feat/v2-integration -f qualification=local-embeddings`, taking the sha from the run's line "Redis qualification source commit".
The owner's Ubuntu has no Redis and no embedding runtime, nothing listens on their ports, and the Ollama on his Windows side holds no embedding model and cannot be reached from WSL as his networking is set, so on his machine the layer serves keyword only until he installs both inside WSL.

Decisions, each for the owner to overrule.
One call, `ContextService::retrieve`, serves prompts, tools and routes, so "the same call and no error without Redis" is a property of one function with a test.
SQLite owns every text and source, and Redis holds only ids, vectors and copies, each with a TTL, so losing Redis loses no fact.
Keyword and semantic results are merged by reciprocal rank with keyword rank breaking ties, which keeps the leading exact match and needs no score calibration.
An item goes into a prompt whole or is left out by id, because half a note misleads more than a missing one.
Tokens are estimated as bytes divided by four and the prompt says it is an estimate, which avoids a tokenizer dependency.
Code is served only from an index built at the stage's base commit, so a goblin never reads another revision as its own.
There is one agent note per task, which later stages of that task update, so notes grow with the work and not with each turn.
A test that fails the build stops the approval and lease modules from reading the cache or a context pack.

Steps, each mergeable alone, tests first; steps 0, 1 and 2 can run together, then 3, then 4 and 5, then 6 and 7, and 8 any time after 3.

0. Record D03 and D08 with the dispatch command above.
1. Writers and Redis facts in `redis_cache.rs`: `put_value` and `put_vectors` become the only writers and take a TTL of one second to seven days, `ensure_index` records each index in `redis_indexes_v1`, and `facts()` reads the server and memory information.
   Tests: `ttl_refuses_zero_and_over_a_week`, and in `tests/context_cache_boundary.rs` `only_redis_cache_writes_redis` and `no_authority_module_reads_the_cache`, the second over `gates.rs`, `controller.rs`, `resources.rs`, `portfolio_queue.rs`, `away.rs`, `harness/permission.rs` and the worker ledger.
2. Notes as records, a second migration in `projects.rs` and `bridge.rs`: the author comes from who is calling and never from an argument, existing agent notes are marked as such, a write past 64 notes is refused naming the oldest unpinned agent notes, a unique index allows one agent note per task, and `.goblins/notes/*.md` is read at the base commit and is read-only in Goblins.
   Tests in `tests/project_notes.rs`: `agent_notes_are_marked_capped_and_one_per_task`, `a_stage_cannot_write_as_the_owner`, `repository_notes_are_read_at_the_base_commit`.
3. `context.rs`: code split into line-aligned chunks in `repository_chunks_v1` shared by both searches, note vectors under their own scope, and the pure functions `fuse` and `pack`.
   Tests: `fusion_keeps_the_leading_exact_match_and_adds_semantic_only_items`, `pack_keeps_items_whole_and_lists_what_it_stowed` exhaustive to six items, `retrieval_is_keyword_only_and_errorless_without_redis`, `retrieval_reports_the_reason_when_redis_refuses`, `every_code_item_reproduces_from_git_show`.
4. The pack at session start, in `tasks.rs`, `bridge.rs` and the web: Plan, Implement, Repair and follow-ups get a pack built from the title, goal and plan, Review gets only notes the owner pinned, `context_packs_v1` records each pack, every item carries a one line source header, the prompt ends with what was left out, the quest card shows which mode served it, the tokens used and what was dropped, the search tools resolve to the stage's source project, and the tools `goblins_context_get` and `goblins_context_pack` are added.
   Tests: `a_stage_prompt_names_every_source_and_what_was_left_out`, `a_goblin_searches_its_source_project_not_its_worktree`, `the_quest_says_which_notes_were_dropped`.
5. Index upkeep in `repository_index.rs`, `semantic_index.rs` and `application.rs`: an opted-in project is indexed again when HEAD moves, at task creation or landing, one build at a time; vectors live 24 hours, and past their expiry the search reports `vectors_expired` and queues a rebuild.
   Tests: `an_opted_in_project_reindexes_when_head_moves`, and live `live_expired_vectors_fall_back_with_the_reason`, `live_changed_model_or_dimension_never_reads_the_old_index`, `live_two_projects_never_share_semantic_hits`.
6. Detection and health in `context_probe.rs`, `api.rs`, `catalog/context-hints.json` and Settings: environment variables still override, otherwise the probe looks on loopback for Redis 8 with search and for an embedding runtime's model list at start, every five minutes and when Settings refreshes; the hint lines are data, and the probe starts no process.
   Tests: `health_is_keyword_only_with_one_hint_when_nothing_runs`, `the_probe_module_spawns_no_process`, `health_reply_parses_against_the_web_contract`, and live `live_health_reports_hybrid_rates_and_latency`.
7. Compaction recovery in `harness/acp.rs` and `tasks.rs`: a compaction event on a task's turn posts one task message pointing at `goblins_context_pack`, and the next prompt repeats the pack.
   Test with the stand-in agent: `a_compaction_brings_back_the_stage_pack_once`.
8. A labelled corpus in `tests/fixtures/retrieval/` of 40 files and 24 queries (identifiers, paraphrases and cross-project negatives), with `live_recall_and_latency_on_the_labeled_corpus` and `live_eight_clients_search_while_one_rebuilds` added to the workflow's embeddings step.

Meeting the line-level edit record: the context layer stores and caches no edits; the assignment worker owns `chat_edits_v1` and one read function for pending edits by project and paths, `retrieve` renders its results as `work` items within a 400 token share and adds under any code item it overlaps who has pending changes at which lines, and the per-session digest of open quests is rendered inside the pack and not as a second list; until that function lands `work` is empty, so step 4 does not wait.

Shapes.
`RetrieveRequest` is `{project_id, revision, query, budget {notes: 4000, code: 3600, work: 400}, exclude: [id]}`.
`ContextPack` is `{pack_id, served_by: hybrid | keyword, fallback: null | redis_absent | redis_error | busy | timeout | model_absent | model_changed | dimension_changed | vectors_expired | index_stale, revision, used_tokens, budget_tokens, timings_ms {keyword, embed, knn, total}, items: [{kind: note | code | work, leg: pinned | keyword | semantic | both, tokens, text, source}], stowed: [{kind, id, tokens, reason: "budget"}]}`.
A note's source is `{note_id, author: owner | ceo | agent, task_id, goblin, origin: local or a repository path at a commit, updated_at_ms, sha256}`, a code item's is `{path, commit, blob, start_line, end_line, sha256}`, and a work item's is `{task_id, goblin, path, ranges, as_of_ms}`.
Tables: `context_entries_v1` gains author, task, goblin, pinned, origin and digest with one agent note per project and task; `repository_chunks_v1` is a full-text table of project, path, blob, start line, end line and body; `context_packs_v1(task_id, stage_id, chat_id, pack_json, compactions, created_at_ms)`; `redis_indexes_v1(name, model, dimension, created_at_ms, last_used_ms)`; and `context_samples_v1(day, leg, count, errors, p50_ms, p95_ms)` kept 90 days.
`GET /v2/context/health` answers `{serving, line, redis {state: absent | found | in_use | refused, port, version, maxmemory, policy, used_bytes, reason}, embedding {state, model, digest, dimension, reason}, rates {cache_hit, hybrid_share, semantic_added}, latency_ms {keyword, embed, knn, total: {p50, p95}}, window}`, and `GET /v2/tasks/{id}/context` answers the packs without their text.
An item's header reads like `[code src/tasks.rs:628-636 at 1a2b3c4, keyword and semantic]`, and the footer names what was left out for the estimated budget and the tool that reads one.

A stand-in cannot prove HNSW ranking, eviction under a memory limit, reconnect after a pause, throughput with several clients, a real model's identity and dimension, recall, embedding latency or a real agent's compaction; the workflow's dispatch records all but the last, and the owner's machine then needs two checks only, Settings saying what serves after he installs, and one live compaction with a signed-in agent.
For the owner, with the recommendation: a Redis found on the usual port is used only after one press, since his projects' containers may own it; an installed embedding model is used when exactly one is installed, pinned at first use, with a switch; both run inside WSL; the embedding model is the small one CI has qualified; a session starts with about 8,000 estimated tokens of context; at 64 notes a write is refused rather than a note archived silently; and indexing is asked once when a project is added, on by default.

## Design for computer use

Made from the code at `58a7858` on December 9 by a read-only pass, after the owner wrote "Goblin should be able to have full computer use with permission"; none of it is built, the contract's line that control of the owner's whole desktop is after 2.0 is unchanged, and which part ships in 2.0 is his to say.
If he meant only the built-in browser, gates E06 and E07 cover it and only step 1 below is needed, which the Browser tile needs anyway.
Facts.
A tool result reaches an agent only as text (`bridge.rs` 1288 to 1298), so a screenshot reaches the model today as base64 inside text, and the whole result is kept in its SQLite row (`mcp.rs` 217).
Every connector call passes `McpService::call`: the allowlist, a pending record before the call, and an uncertain call never sent again (`mcp.rs` 150 to 224); connectors start outside the sandbox, one per project folder.
The sandbox shares the engine's network with a private `/tmp` and `/run`, refuses a session bus on an abstract socket and does not look for an abstract X11 socket (`harness/sandbox.rs` 123 to 157, 729 to 777).
On macOS goblins run only under a full-access grant, and the engine is a child of the app.
On Windows the engine already starts Windows programs through interop for links (`child_process.rs` 7 to 16, 113).
A grant cannot be a question, because the phone answers questions and an answer grants nothing; approvals are hidden while Away.
CI already drives the app on a virtual display.
A read-only stage loses servers and browsers (`bridge.rs` 283 to 286), yet the Deep tier's tester must use the running product.
Not established, and it matters today whatever is decided: whether a sandboxed goblin can start a Windows program it wrote through interop, and whether the owner's X server trusts a sandboxed goblin on its abstract socket; step 2 settles both with tests.

Two surfaces.
A goblin screen, one per quest: the engine starts a virtual display in its own sandbox with no network, binds its socket into that quest's sandbox, and `goblinsd screen` is a connector that captures and sends input on it; the goblin starts its own build there; a read-only stage keeps its screen, which gives the tester the running product; Linux and Windows through WSL, not macOS; nothing of the owner's is on it, it needs no system permission and it breaks no sandbox.
The owner's own applications: the signed shell binary in a second mode serving the tools on stdio, started by the engine as one connector for the machine, never listening on a port; on Windows through the capture and input interfaces of the system, where input cannot reach elevated windows or the secure desktop; macOS later, because the system's grants would sit on the app and every unsandboxed goblin would inherit them; Linux on X11 only, and never on Wayland, where the per-application rule cannot be enforced.
The server is written here and not adopted: no candidate found has an application allowlist, a front-window check, a stop or a mark; `mobile-mcp` is adopted as a pinned catalog connector for the Android emulator.

Permission for the owner's applications.
One card per application per project, asked by `goblins_computer_access`, naming the goblin, the quest, the application with its publisher, the tier, the goblin's reason as its own words, the duration (this quest, today, or the project until revoked), "also while Away" off, and the line that pictures of the application go to the agent's provider; answered once, in the desktop app only.
Tiers: look (pictures of that application's windows), click (plus left click and scroll), full (plus typing, keys and drag, inside that application).
Ceilings from `catalog/computer-apps.json`: browsers look only, terminals and editors click at most, file managers and launchers look at most, and password managers, system settings, security and credential prompts and Goblins itself never.
Full still refuses typing into a password field, keys in a system file dialog, opening any address or file, and a concealed clipboard; a Critical quest gets look at most; no setting allows every application without a card.
Before every input the server checks that the session is unlocked on the default desktop, that the front window's process matches the grant, that the window under the point belongs to it and that the pointer is where it left it, and stops when the front window changed afterwards.
The owner's own pointer or key stops it at once, as does Stop in the title line, the tray and the phone; nothing runs while locked, while Away unless the grant says so, or without the shell; the phone never grants or drives; one goblin acts at a time.
What bounds the damage is mechanical: the granted application and tier, the refusals, five actions a second, the stop, and a record of every action with its picture kept 14 days; ungranted windows, notifications and Goblins itself are painted over before a picture leaves the helper.
What one approved application can still do: speak as him in a mail or chat program, write anywhere through a save dialog, run code through an application's own console, and paste what the clipboard holds.

Steps, each mergeable alone; the recommendation stops 2.0 after step 6.

1. Engine, pictures as images: the bridge maps an image part to an image block, pictures are files and not rows, and the qualification run records whether an agent passes a tool picture to its model: `test_bridge_returns_picture_as_image_block`, `test_tool_picture_is_a_file_not_a_row`, `test_agent_without_tool_images_gets_no_computer_tools`.
2. Engine, the sandbox's reach: an abstract X11 socket treated as an abstract bus is, and `test_sandboxed_goblin_cannot_reach_an_abstract_display` and `test_sandboxed_goblin_cannot_start_a_windows_program`.
3. Engine, the action record in `computer.rs` with the rate limit and the picture sweep, and `goblins_computer` beside `goblins_browser`: `test_every_action_has_a_record_and_picture`, `test_sixth_action_in_a_second_is_refused`, `test_uncertain_action_is_never_resent`.
4. Engine, goblin screens: `screens.rs`, `goblinsd screen`, the socket bind and the display package in the WSL setup: `test_screen_socket_is_bound_only_into_its_quest`, `test_screen_has_no_network`, `test_screen_server_clicks_and_types_into_a_test_window`, `test_screen_ends_with_its_quest`.
5. Engine, screen routes on the Browser tile's frame socket and take control: `test_screen_ticket_works_once_with_owner_token`, `test_goblin_refused_while_owner_drives`, `test_bridge_capability_mints_no_screen_ticket`.
6. Web, the screen tile on `browser-screen.tsx`, opened from the goblin's tile and its Crew square.
7. Engine, grants: requests, grants, the seed file, the tool and owner routes: `test_one_card_per_app_per_project`, `test_grant_decided_once`, `test_away_ceo_cannot_grant`, `test_phone_has_no_grant_route`, `test_never_app_refused_without_card`, `test_tier_ceilings_hold`, `test_critical_quest_is_look_only`.
8. Shell, the computer-use mode on Windows, tested against a test window in Windows CI: `other_app_in_front_refuses`, `click_point_in_other_window_refuses`, `password_field_refuses_typing`, `physical_input_stops_injected_does_not`, `ungranted_windows_are_painted_over`, `mark_is_not_captured`, `own_window_is_never_a_target`.
9. Engine, one connector for the machine: `test_desktop_connector_is_one_per_machine`, `test_refused_while_locked_or_away`, `test_one_goblin_on_the_desktop_at_a_time`.
10. Web, the card, the grants with Revoke in Settings, and Stop in the title line.
11. A live run by the owner, `scripts/computer-use-live.ps1`: one application granted at full, a typed line checked, a refusal with another application in front, a stop when he moves the mouse, a refusal while locked, and a last picture that shows only the granted application.

Gates proposed: E12 a goblin screen and E13 the computer use tools (pictures as images, a record of every action, no uncertain action repeated) under the recommendation, which makes 67; E14 permission per application and E15 safety on the owner's desktop if his own applications are in 2.0 on Windows, which makes 69.
Shapes: `goblins_computer {operation_id, target: {screen: true} | {app: app_id}, action: screenshot | zoom | click | move | drag | scroll | type | key | open_application | read_clipboard | wait, ...}` answering an image block and `{state, refusal?, width, height, windows}`; `goblins_computer_access {request_id, app_ids, tier, reason}`; refusals `not_granted | never | tier | not_frontmost | target_elsewhere | password_field | file_dialog | locked | away | owner_input | busy | rate | critical_quest`; tables `computer_requests_v1`, `computer_grants_v1` and `computer_actions_v1`; pictures under `<state>/computer/<project>/` kept 14 days; routes under `/v2/computer` for requests, decisions, grants, revoke, stop, actions and pictures, and `/v2/screens/{project_id}` for the ticket and the frame socket.
Rejected: a third-party desktop server, any listener on the Windows side, a grant implemented as a question, unmasked whole-screen pictures, the server inside the shell's window process, and macOS and Wayland in 2.0.
For the owner, with the recommendation: goblin screens in 2.0 and his own applications as the first item of 2.1; no setting that allows every application; grants for a quest, a day or until revoked, with Away off unless he opts in; Stop from the phone; the emulator's device granted by card; and pictures kept 14 days with the provider named on every card.

## Design for a network of its own for each sandbox

Made from the code at `006d352` on December 9 by a read-only pass, with the unmerged screen branch at `d39bdbb` read beside it; none of it is built.
Asked "Shall I put a network of its own for each sandbox into 2.0, as recommended?", the owner answered "Go with your recommendation and keep building until complete", so it is gate B11 and the contract counts 68.
It answers three findings of the screen review: a goblin can stand in for another quest's display through an abstract socket, the start check must refuse an ordinary desktop, and a goblin reaches every loopback service of the machine.

Facts from the code.
Every launch but a screen shares the engine's network: `base_arguments` adds `--unshare-net` only for `SandboxNetwork::Disabled` (`harness/sandbox.rs` 729 to 777), and the start check, gate, agent and install profiles pass `Shared` (164, 398, 443, 482).
Only the agent's program is inside Bubblewrap.
A turn is a Herdr session running `goblinsd internal-harness-run <launch.json>` outside the sandbox with the owner's rights (`harness/service.rs` 632 to 686), and that wrapper starts Bubblewrap around the provider (`harness/wrapper.rs` 580 to 596, `harness/launcher.rs` 94 to 143).
Probes, installs and logins use the same `launcher()` (`agents/probe.rs` 408, `agents/install.rs` 381, `agents/login.rs` 26).
A gate is the exception: Herdr runs the Bubblewrap command line itself, with no engine process between (`gates.rs` 224 to 233, `harness/sandbox.rs` 380 to 420).
The tool bridge is loopback TCP.
The agent starts `goblinsd mcp --bridge <descriptor>` inside the sandbox as a stdio server (`application.rs` 514 to 523, `harness/mcp_config.rs` 42 to 110, `harness/acp.rs` 360 to 370).
It reads an origin and a capability from the descriptor on every call and posts to `<origin>/v2/agent/tools/call` (`bridge.rs` 1254 to 1308).
The origin must be a numeric loopback address (`bridge.rs` 1000 to 1020), and the engine's one listener is loopback TCP (`control.rs` 512 to 538).
`prepare` already refuses a sandbox without network that has a bridge, in the words "the local MCP bridge needs shared networking" (`harness/sandbox.rs` 650 to 652).
On the engine's port the tool route, `/v2/launch`, `/v2/engine-proof`, `/v2/health` and the terminal socket take no instance token, and the Host and Origin checks stop a browser, not a goblin that writes its own headers (`control.rs` 132 to 172).
The start check reads `/proc/net/unix` and refuses an abstract or TCP session bus (`harness/sandbox.rs` 123 to 157); the screen branch adds the same for an X display.
On the screen branch a quest's display is `Xvfb :0 -nolisten tcp -nolisten local` in a sandbox with `--unshare-net`, its socket folder is bound read-only at `/tmp/.X11-unix`, `DISPLAY` is `:0`, and the engine's own connector opens the socket file directly.
So an impostor gets the other quest's application under test, not the engine's connector.
The sandbox is given the owner's proxy variables (`child_process.rs` 39 to 46).
A sign-in link leaves through `internal-open-link`, and nothing in the engine knows that some agents then wait on their own loopback for the browser's redirect.
The WSL setup table lists six tools (`apps/desktop/src-tauri/src/wsl.rs` 127 to 158, `wsl-setup.sh` 25).
CI installs Bubblewrap and lifts Ubuntu's namespace restriction in three workflows, guarded by `scripts/test_repo_rules.py` 24.
`docs/capabilities.md` 50 already says the network is shared, down to the local network and cloud metadata addresses.

Facts measured on the owner's machine (WSL2 with NAT networking, Ubuntu 24.04.4, kernel 6.6.87.2, Bubblewrap 0.9.0, AppArmor not enabled).
`unshare -rn` works without privilege, `/dev/net/tun` is there with its module loaded, and a tap device can be made inside such a namespace.
The profile starts in 6.2 ms at the median with the shared network and 6.7 ms with `--unshare-net` (150 runs each, interleaved, machine under load).
`unshare -rn true` takes 1.9 ms against 0.7 ms for `true`, and one start of the engine binary takes about 5 ms (debug build).
From today's profile a sandbox connects to an abstract socket and to a loopback port of the engine's namespace.
With `--unshare-net` both are refused, and a socket file bound read-only still answers.
In the other direction an abstract name bound inside is absent from the host's `/proc/net/unix`, and the host cannot reach the sandbox's loopback port.
The owner outside reads the sandbox's listeners from `/proc/<child>/net/tcp`, and a helper that joins the namespace reaches `127.0.0.1:5173` inside.
Bubblewrap's `--info-fd` names the child and its net namespace, and `--block-fd` holds the program until one byte arrives.
Closing that pipe without a byte also starts the program, and a held child is not yet tied to its parent.
Killing Bubblewrap alone and then closing the pipe ran the program as an orphan; killing the named child ended everything and the program never ran.
The profile's `--dev` makes Bubblewrap move its child into a second user namespace, while the net namespace belongs to the first.
Joining by the child's own namespaces fails with "Operation not permitted".
Joining the owning user namespace, found with the `NS_GET_USERNS` request on the net namespace, works.
A program started after that join is root there, enters the net namespace by its `/proc` path and configures it.
The sandboxed program cannot change the interface, also not from a user namespace it makes itself.
With libxcb 1.15, `:77` goes to the abstract name first and to the file only after a refusal.
A full path as the display reaches neither socket, because that code is compiled only for macOS until 1.16 (`src/xcb_util.c` 149 to 153 at 1.15).
From 1.16 a full path is accepted and the abstract name is then not tried at all.
A socket bound to the abstract name that does not listen makes a second bind fail with "Address already in use" and makes libxcb fall through to the file.
The resolver in `/etc/resolv.conf` is `10.255.255.254`, which sits on the host's `lo`; systemd-resolved also listens on `127.0.0.53`; there is no IPv6 route; a database of the owner's listens on a loopback port that every goblin can reach today.
`passt` has the candidate `0.0~git20240220.1e6f92b-1` in universe, 163 KB, depending on libc only; `slirp4netns` has `1.2.1-1build2`; `nft` is installed.

What goblins use the network for, and how each keeps working.
Model providers, package registries and git over HTTPS and SSH are plain outbound connections; a routed namespace carries them unchanged, with no proxy variable to honour.
SSH keys stay the agent's own, as today.
DNS needs work: the resolver on WSL sits on the host's `lo` and the stub of systemd-resolved is `127.0.0.53`, and neither is the sandbox's own loopback any more.
The launcher writes the sandbox's `/etc/resolv.conf` with one forward address and the host's `search` line, and the helper maps that address to the host's first resolver.
IPv6 is as on the host; this machine has no IPv6 route, so a sandbox gets IPv4 and its own `::1`.
The bridge moves to a socket file, described below.
A goblin's own dev server listens on the sandbox's loopback, where the goblin's own tools reach it in the same turn as today.
Two quests can then listen on the same port, which fails today.
The engine reaches it through a reach socket, described below.
Three uses not in the review also lean on the shared loopback today.
A sign-in whose browser redirect lands on a port the agent opened on loopback.
The framed preview in Home when a goblin, not a terminal, started the server.
A proxy or a local model server the owner runs on loopback.

Candidates.
`pasta`, from the `passt` package, runs without root and joins an existing namespace: it puts a tap device inside and carries its traffic through ordinary sockets on the host.
With `--config-net` it copies the host's address and routes into the namespace, so there is no second address plan.
Its manual page for Ubuntu 24.04 says what it does when left alone: `-t` and `-u` default to `auto`, which publishes every port bound in the namespace on the host; `-T` and `-U` default to `auto`, which brings every port bound on the host into the namespace; and the gateway's address is mapped to the host's loopback unless `--no-map-gw` is given.
So its defaults would rebuild the shared loopback, and five options must always be set.
It says it terminates when the process whose namespace it joined is gone.
It writes its pid file "once initialisation is done"; in the source the file is opened before pasta locks itself down and written after the tap is set up (`passt.c` 280, 312, 336 at `2024_02_20.1e6f92b`).
It handles only the terminate and quit signals (`passt.c` 222), so an interrupt from a terminal would end it; it must not sit in the terminal's process group.
The form in its manual, `pasta PID`, cannot work here, for the measured reason above.
`slirp4netns` attaches the same way and has a ready descriptor and an exit descriptor built in, plus a socket for adding forwards later.
It gives the namespace an address plan of its own with a built-in resolver, is slower, treats IPv6 as experimental, and is the tool its own users are leaving; it stays the fallback if step 4 finds a blocker in pasta.
An engine proxy reached over a socket file, with no route at all, needs nothing installed and is the tightest.
It breaks every program that does not honour proxy variables: Node's built-in fetch unless asked, raw sockets, SSH, databases.
It is right where the client is known to honour a proxy, which is the browser, and it is rejected for goblins.
Scoping abstract sockets with Landlock needs kernel 6.12 and says nothing about loopback.
A seccomp filter cannot read a socket address, and a supervisor that inspects each connect is a large new boundary to own.
Redirect rules inside the namespace feeding an engine relay would carry TCP only and is pasta written again.
Rejected: `pasta` or `slirp4netns` attached by PID, pasta starting Bubblewrap as its own child (it would share the terminal's signals and own the process tree), any forward that opens a port on the host for every goblin listener, and forwarding the engine's port into the sandbox for the bridge.

The mechanism.
Bubblewrap makes every namespace, the net namespace included, for every sandbox, always: `--unshare-net` leaves the `network` parameter and sits in the fixed list.
A network is something added to a closed sandbox, never something taken from a shared one, so a helper that is missing or fails leaves no network, not a shared one.
What adds it is a launcher, `goblinsd internal-sandbox-launch`, which `launcher()` returns in place of the bare Bubblewrap command, and which a gate's stored command line starts with.
It runs outside the sandbox with the owner's rights, lives exactly as long as one sandbox, and holds no state the engine needs, so a turn still outlives an engine restart.
A sandbox with no network, such as a screen, needs no launcher.

The sequence at launch.
1. The launcher makes two pipes and starts Bubblewrap with `--info-fd`, `--block-fd` and a generated `/etc/resolv.conf` given as `--ro-bind-data`, leaving the inherited argument and filter descriptors open for it.
2. It reads the child's pid and the net namespace id from the info pipe, opens `/proc/<child>/ns/net`, and checks that it is the namespace Bubblewrap named and not the launcher's own.
3. It asks the kernel for the user namespace that owns that net namespace.
4. It starts `pasta` as its own child: in a session of its own, with the parent-death signal set, after the child joins that user namespace, which makes it root there and nowhere else.
5. The command is `pasta --foreground --config-net --netns /proc/<child>/ns/net --pid <fifo> -t none -u none -T none -U none --no-map-gw --dns-forward 169.254.1.1 --quiet`.
6. The pid file is a FIFO the launcher already holds open; one line read from it is readiness, and end of file or pasta's exit is failure.
7. On readiness the launcher writes one byte to the block pipe, and Bubblewrap drops its capabilities and starts the program.
8. On failure the launcher kills the named child, then closes the pipe, then exits with the reason; the program never ran.
9. When Bubblewrap exits the launcher ends pasta and exits with Bubblewrap's status; pasta also ends by itself when the child is gone.
Nothing sleeps or polls; the start check's ten seconds bound a failure and are not a wait.
If the machine has no default route, the launcher starts no helper and the sandbox has loopback only, as the machine itself has no network.

What the goblin sees.
`lo` with `127.0.0.1` and `::1`, and one interface carrying the host's own address and default route; IPv6 only when the host has it.
`/etc/resolv.conf` with `nameserver 169.254.1.1` and the host's `search` line.
Its user id and files are as today, and it cannot change the interface or the routes.

How the host's loopback is kept out.
`127.0.0.0/8` and `::1` inside are the namespace's own.
`-T none -U none` stop the host's loopback ports from appearing inside.
`-t none -u none` stop a goblin's listeners from appearing on the host.
`--no-map-gw` stops the gateway's address from leading to the host's loopback.
`--dns-forward` is the one door: port 53 of one address, to the host's first resolver.
Because the namespace carries the host's own address, a connection to that address stays inside.

The bridge.
The engine opens a second listener, a socket file in a folder of its own under `<state>/bridges`, serving the tool route and nothing else, and the route leaves the TCP port.
The descriptor names the socket in place of an origin, the folder is bound read-only into the sandbox like the descriptor's folder, and the capability still decides the scope.
The bridge then works with no network at all, so a review stage without network keeps its tools, and a chat under a full-access grant and macOS use the same socket.

The engine reaching a goblin's server.
The launcher listens on a reach socket under `<state>/reach/<session>`, a folder `admit_mount` refuses, so no sandbox can see it and nothing on any network can.
For a request it starts one relay that joins the namespace as pasta did, drops every capability, and either lists the sandbox's listeners or connects to a loopback port inside and carries the bytes.
An address then names its sandbox, which answers the Browser section's "an address alone never says which project serves it" for sandboxed servers.
A published port is the only way onto the host's loopback: an engine listener on `127.0.0.1` relaying to one reach socket.
The engine opens one in two cases only: for the port in the `redirect_uri` of a sign-in link an agent handed out, for the life of that login session, and on the owner's press for a preview.
The browser of the Browser tile becomes one more sandbox with no route.
Its only way out is an engine proxy over a socket file, relayed from a port on the browser's own loopback.
The engine answers a loopback address in a tab from the reach socket of the session that tab belongs to, and fetches any other address after site approval.
Chromium skips a proxy for loopback unless `<-loopback>` is in its bypass list.
A loopback port of the machine that the owner allows, for a proxy or a local model server, is given to the helper as `-T <port>`; the list is empty by default and no request can add to it.

The virtual display is unaffected: a socket file is not tied to a network namespace (measured), and the screen's sandbox already has `--unshare-net`.
The abstract name a client tries first is then one of the sandbox's own, so a goblin can stand in only for itself.

Cost per sandbox.
Two more processes, the launcher and pasta.
About half a millisecond for the namespace and about five for the launcher's start; pasta's own start and memory are not measured, because it is not installed, and step 4 records them.

macOS has no abstract sockets and no network namespaces, so the first two findings do not exist there.
The third does, and the tool socket of step 1 is shared code.
A Seatbelt rule that denies loopback would also cut a goblin off from its own dev server, so that choice belongs to the macOS section.

The smaller step that closes the first finding alone.
A full path as `DISPLAY` does not work on Ubuntu 24.04, as measured.
What works: the engine binds the abstract name of the goblin display in the shared namespace before any agent starts, and never listens on it.
A second bind then fails, and a client that tries the abstract name is refused and falls through to its quest's socket file (both measured).
The display gets a number of its own, not 0 and not 99, so the name never collides with a desktop's display.
If the name is already taken when the engine starts, screens are refused with that reason.
It does not cover any other abstract name, the session bus and a desktop's display included, so the start check still refuses those desktops.
It does not cover loopback TCP, a client that does not fall back after a refusal, or the moment between an engine's exit and its next start, when a sandbox that outlived it can take the name; that is detected, not prevented.
Step 7 deletes it.

What the start check becomes.
It stays: Bubblewrap missing, unable to start, or replaceable by the owner's account.
It gains: the helper missing or replaceable, each with one reason and one step.
It gains a proof in place of an inference: the engine binds a canary abstract socket and a canary loopback port, runs the real profile with a small program of its own inside, and refuses unless both connects fail.
A sandbox that shares the network refuses, as a macOS sandbox that denies nothing will.
It loses: the read of `/proc/net/unix`, the abstract or TCP session bus, and the X display on an abstract socket or a loopback port.
An ordinary desktop on X11 or Wayland then starts agents.
Ubuntu's restriction on unprivileged user namespaces is as today: the existing step for Bubblewrap covers it.

Steps, in build order.
0. Hold the display's abstract name, on the screen branch: `crates/goblins-core/src/screens.rs`, `screen_connector.rs`, tests in `harness/sandbox.rs`.
   Tests: `a_goblin_cannot_take_the_name_of_the_goblin_display` (from a sandbox on the shared network the bind fails, and a client trying the abstract name first reaches the quest's socket file) and `a_taken_display_name_refuses_screens`.
   Merges alone.
1. The tool socket: `crates/goblins-core/src/bridge.rs`, `crates/goblinsd/src/control.rs`, `api.rs`, `application.rs`, and `harness/sandbox.rs` for the folder in `contain` and the refusal at 650.
   Tests: `a_sandboxed_bridge_calls_a_tool_with_no_network` (tools need no network), `the_loopback_port_does_not_serve_tool_calls`, `the_tool_socket_serves_only_tool_calls`, `a_bridge_reaches_the_engine_again_after_a_restart`.
   Merges alone.
2. Telling the owner and installing: `apps/desktop/src-tauri/src/wsl.rs` and `wsl-setup.sh` gain `pasta` from the package `passt`; `.github/workflows/check.yml`, `release-validation.yml`, `release.yml` and `scripts/test_repo_rules.py` gain the package.
   Tests: the table tests with the seventh tool, and the rules test failing a source-check job without it.
   Merges alone, ahead of need.
3. The launcher with a stand-in helper: new `crates/goblins-core/src/harness/contain.rs`, `harness/launcher.rs`, `harness/sandbox.rs` (the gate's command line, the kind of network in `SandboxedCommand`), `harness/types.rs` (`SandboxNetwork::Own`), `crates/goblinsd/src/main.rs`.
   Tests on real Bubblewrap: `the_program_starts_only_after_the_helper_says_ready`, `a_helper_that_fails_ends_the_launch_and_the_program_never_runs`, `a_killed_launcher_leaves_no_helper_and_no_sandbox`, `the_launcher_refuses_a_namespace_that_is_its_own`, `a_sandboxed_terminal_keeps_its_signals_through_the_launcher`.
   `Own` is chosen per request and `Shared` stays the default, so it merges alone.
4. pasta: `harness/contain.rs` and `harness/sandbox.rs`.
   Tests with real pasta through the fixture agent's commands in `crates/goblins-core/tests/agents/sandbox.rs`: `a_goblin_reaches_no_abstract_socket_and_no_loopback_port_of_the_machine`, `the_gateway_address_does_not_lead_to_the_machines_loopback`, `a_goblins_listener_appears_nowhere_on_the_machine`, `two_goblins_listen_on_the_same_port`, `a_goblin_reaches_an_allowed_loopback_port_through_the_helper` (the data path without the internet), `the_helper_ends_with_its_sandbox`, `the_quests_display_socket_still_answers`.
   Live in WSL, recorded and not in CI: a name resolves and an https page loads inside a sandbox, and the same on a machine with systemd-resolved's stub.
   Merges alone behind `Own`.
5. The reach socket and published ports: `harness/contain.rs`, new `crates/goblins-core/src/reach.rs`, `agents/sign_in.rs`, `crates/goblinsd/src/api.rs`.
   Tests: `the_engine_reaches_a_goblins_server_through_its_reach_socket`, `no_sandbox_can_see_a_reach_socket`, `a_sign_in_redirect_reaches_the_agent_through_a_published_port`, `a_published_port_closes_with_its_session`, `nothing_is_published_without_a_sign_in_link_or_the_owners_press`.
6. Ports the owner allows: `harness/sandbox.rs`, a settings route, Settings in `apps/web`.
   Tests: `only_a_port_the_owner_allowed_is_reached`, `a_loopback_proxy_in_the_engines_environment_is_named_on_the_sandbox_card`.
7. The switch: `Shared` is deleted and a stored `shared` becomes `own` (`harness/types.rs`, the stored upgrade in `harness/service.rs` and `tasks.rs`); `base_arguments` loses its parameter; the new start check; the old refusals and step 0 are deleted; `docs/capabilities.md` 50, `docs/operations.md` 386 to 388 and `docs/harness-protocols.md` say the new thing.
   A gate saved before the switch holds a bare Bubblewrap line with the shared network; `gates.rs` fails it with that reason and does not start it.
   Tests: `every_profile_unshares_the_network`, `the_start_check_refuses_a_sandbox_that_shares_the_network`, `a_missing_helper_names_one_reason_and_one_step`, `a_desktop_with_an_abstract_display_and_bus_starts_agents`, `a_gate_saved_before_the_switch_is_failed_not_started`, `a_stored_shared_network_becomes_its_own`.
   It needs steps 1 to 5, and the screen branch merged first, because both change `base_arguments`.
8. The Browser tile's steps 1 and 9 change: the browser's sandbox has no route and uses the engine proxy, and sites are listed per sandbox from the reach socket, with the kernel walk kept for servers in an owner terminal.
9. Later: rules inside the namespace that drop the local network and the metadata addresses.

Migration.
The desktop app's setup table finds `pasta` missing at its next start and offers the one step it already offers for a missing tool; step 2 ships before step 7, so the owner is asked before anything depends on it.
On Linux without the app, the sandbox card says that `pasta` is not installed and to install `passt` and restart, and every agent is not ready until then, as with Bubblewrap.
No code path builds a profile without `--unshare-net`, and the start check proves it on a real sandbox, so nothing falls back to a shared network.

Risks and open questions, most serious first.
1. pasta was not run. Step 4's first test settles the join, readiness through the FIFO, the resolver on WSL and its end with the sandbox. If the join as root of the owning namespace fails on some Bubblewrap, pasta can make the join itself with `--userns /proc/<launcher>/fd/<n>`.
2. Sign-in by loopback redirect breaks at the switch unless step 5 is in; a link without a `redirect_uri` needs the owner's press on a listener the reach socket lists.
3. Ubuntu with AppArmor on: pasta runs under its own profile there, and whether that profile accepts this start is not established. CI's Ubuntu 24.04 runners have that profile active, with only the namespace restriction lifted, so step 4 answers it.
4. Still reachable after the switch: the local network, cloud metadata addresses, and probably a host service bound to the wildcard address, through an address of the host other than the one copied inside. The last is to be tested in step 4. `docs/capabilities.md` must keep saying so until step 9.
5. If the launcher itself is killed during the hold, the pipe closes and the program starts with no network and no parent (measured). It has no network at all and the same file sandbox. Closing the gap needs a small entry program inside the sandbox that treats a closed pipe as a refusal; decide in step 3.
6. The resolver forward in Ubuntu 24.04's pasta carries UDP only, so an answer too large for UDP fails. Whether the forward reaches `127.0.0.53` together with `--no-map-gw` in that version is not established; `-D` with the upstream resolvers is the other way.
7. WSL in mirrored networking mode, and a host with no default route, are not established; the second starts a sandbox with loopback only.
8. A socket path is limited to 108 bytes on Linux and 104 on macOS; a long state path needs the connect to go through an open folder descriptor.
9. Herdr's process budget per session counts the two extra processes.
10. Every test suite that starts a real sandbox needs `passt` on the machine after step 7.

Where the code or the measurements differ from the screen review's summary.
libxcb 1.15 does not accept a full path to a socket on Linux; 1.16 and later do, and then skip the abstract name.
Attaching a helper by PID cannot work with the engine's profile.
A gate has no engine process around Bubblewrap.
The engine's port has routes that take no instance token.
The Browser sections plan one Chromium per project, and their site discovery reads the engine's own `/proc/net/tcp`, which will no longer show a goblin's listeners.
Sign-in redirects, the framed preview and loopback proxies also depend on the shared network.

What the owner is to be told with the recommendation: `passt` is added by the setup step he already presses; goblins keep the local network until step 9; a sign-in that needs a loopback redirect gets a port published for that login only; no loopback port of his machine is open to goblins unless he lists it; and the framed preview of a server a goblin started ends with the switch, replaced by a press and later by the Browser tile.

## How to work here without losing time

- On December 8 the scan before a push found a made-up signed token and a cloud access key id in a redaction test, in commit `817adb6` of the agent install branch, before anything was published.
  The integration history was rebuilt without that branch's commits, with the same final tree, and the agent install work is taken from that branch as a tree and committed as one commit, never merged.
  Before any merge with `--no-ff`, run `git merge-base --is-ancestor 817adb6 <branch>`; a branch that holds it gets its own commits cherry-picked instead.
  The old line is kept locally as `backup/integration-before-clean` and must never be pushed.
  `scripts/test_repo_rules.py` now fails on a credential-shaped literal in any tracked file, and the scan before a push reads every commit in the range, not only the final difference.
- The secret scanner reads every commit of a push, so a later commit that removes a made-up value does not help: the earlier commit still shows it.
  On December 8 round four of agent install added a test line with a flag `--password` followed by a made-up value, round five replaced it, and the two were pushed as two commits; the scanner reported the first as incident `42897292`, a "Generic CLI Secret".
  When a worker's later commit cleans up secret-looking test values from its earlier unpublished commit, pick them as one commit.
  The rules test now also fails on a flag such as `--password` or `--token` followed by a literal value, and on a random-looking literal beside a secret-like name; the scan before a push counts both across every commit.
  Later that day the scanner reported a Git tile test line as incident `42898350`, a "Generic High Entropy Secret": a row of file names in which a word ending in auth was followed by the next row's text, in commits `c5fa7f9` and `4383b29`.
  `d76c2c0` widens the rule to auth and bearer, names inside longer names, any quoted literal and a pair split across two quotes; run over the pushed range it reports exactly those two commits and nothing else.
  That incident is a false positive that only the owner can mark in his GitGuardian dashboard, and the pull request's scanner check stays red until he does.
  These rules only approximate the scanner. The same engine can be run before a push with GitGuardian's own command line tool, `ggshield`, which needs the owner to sign it in to his GitGuardian account himself; that was proposed to him on December 8 and is not set up.

- Disk. On the evening of December 8 the C: drive fell to 3 GB free, a desktop link step failed for want of space and the WSL machine restarted at 19:23, its second restart that day; kernel panic notes from 17:16 are among the crash dumps.
  What had grown: the WSL disk file `ext4.vhdx` (316 GB on C:), 7 GB of old WSL crash dumps in the Windows temp folder, the 9 GB desktop build folder, 30 GB of incremental cache in a local build folder, and a 32 GB `target` folder inside a local build folder, left by a qualification run on December 7.
  What was done, deleting nothing of the owner's: the crash dumps and the desktop build folder were moved to a folder on the Dev Drive, with a directory link left at a local build folder so that path still works; the two caches inside WSL were removed, which leaves the checkout in `/var/tmp` with its five changed files.
  WSL then used 240 GB of a 316 GB file, so its builds reuse freed space and the file stops growing; giving that space back to C: needs the disk file compacted with WSL shut down, which waits for the owner's word.
  The largest thing inside WSL is one of the owner's local folders at 127 GB, with no build running.
  The D: drive is a Dev Drive kept as one file, the Dev Drive's image file, and holds the removed no-mistakes tool's folder (24 git worktrees, none with uncommitted files, and its repositories are the 37 bundles in the owner's kept folder), a disk trace and small caches; the user variable `NM_HOME` still points there.
  The owner said that evening he does not think the drive is needed and that he could approve removing it; before it goes, move a folder on the Dev Drive back, and ask him for a plain yes naming what is deleted.
  `wsl_free_idle_cache.sh` in the session scratch folder removes the incremental cache of every engine build folder that no cargo or rustc process is using; run it between rounds.
  Three engine builders with several browser suites at once is what was running when the machine restarted; keep to two.
- Never export `GIT_DIR` or `GIT_WORK_TREE` in a shell that then runs cargo tests or anything else that makes a git repository.
  On December 9 a worker had exported both for the Python rules suite, and a test's `git init` wrote `core.worktree`, naming that worker's folder by its `/mnt/c` path, into the config every worktree shares.
  Linked worktrees, the main worktree among them, kept working; git in the primary checkout answered `fatal: Invalid path '/mnt'`, and the app then refused to start any new isolated worker and to resume any stopped one, because it could not verify their worktrees.
  Set the two variables on the one Python command line only.
  The repair is `git config --file <primary checkout>/.git/config --unset core.worktree`; the app refused it to the worker, so it is the owner's to run or to hand to the orchestrator in his own words.
  Messages that could not be delivered meanwhile are kept as files in the orchestrator's local folder, each named for the worker it is for.
- A stand-in agent must answer the driver's handshake before it does anything slow: setup has fifteen seconds (`SETUP_TIMEOUT` in `harness/acp.rs`).
  The sandbox test that builds with cargo did the build before the handshake, took thirteen seconds on the CI runner when green and failed on `368d440`; `348feb9` runs the commands when the prompt arrives and gives a contained turn a limit sized for a compile.
- The engine builds and runs only on Linux. On the owner's Windows machine run cargo inside WSL against the worktree path under `/mnt/c`, with `RUSTUP_TOOLCHAIN=1.95.0`, a named `CARGO_TARGET_DIR` on the Linux disk and `CARGO_BUILD_JOBS=6`, and run git from Windows.
- Checks before any merge is pushed: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked`, and in `apps/web` `npx tsc --noEmit`, `npm test`, `npm run build`, `npm run test:browser`.
- A worker's own green run does not prove the merge: fetch the merged commit into the Linux clone and run the checks there.
  To bring an unpushed merge into the clone, pack it on Windows with `git bundle create <file> <clone HEAD>..feat/v2-integration` and fetch from that file in the clone; the main worktree is a worktree whose `.git` file holds a Windows path that Linux git cannot follow.
  a local folder exits 0 whatever the checks did, so read its `fmt exit`, `clippy exit` and `test exit` lines.
- The two engine build folders are a local build folder and a local build folder; they do not depend on the worktree path, so a new worker reuses a warm one.
- Quoting through `wsl.exe` from PowerShell breaks on embedded double quotes and parentheses; put the commands in a script file and run `wsl -e bash <script>`.
- Pushing: on December 8 the owner was asked whether `feat/v2-integration` may be pushed after each merge that passes its checks, and answered "Yes keep working", asking for all work to continue until a signed V2 install is available.
  Merging to `main`, a release tag and the website deploy were not part of that question and still need his word at the time.
- The owner's rules of December 8 for every change: no comments in code, with constraints put into names, types, tests and checks; no new markdown file without his request; no timer, sleep or retry as a fix; fix the root cause.
  `scripts/test_repo_rules.py` enforces what can be enforced, and `scripts/check.sh` runs it.
  Existing comments, about 2,190 lines of which some 1,040 are Rust doc comments, are still in the tree; removing them and turning the ones that state a rule into checks is a separate pass for a quiet tree.
- A new worktree starts from `main`, far behind this branch; fast-forward it to the integration tip first.
- Run at most two engine build workers at once; disk is short and each build folder costs several gigabytes.
- Never add a web dependency from Windows without checking `npm ci` on Linux; `apps/web/src/lockfile.test.ts` names what went missing.
- Pushing cancels the long desktop build in CI, so batch pushes.
- Agents in WSL: Claude Code is signed in and passed a live run over ACP through a local folder; Codex is signed in but its plan limit lasts until December 11.
- Start any agent in WSL from the Linux home, never from a `/mnt/c` folder.
- Work in the main worktree.
  The primary checkout that the worktrees hang off sits on `feature/production-publisher-preflight` with 22 modified files from before this work.
  They are the old web shell, already preserved on the pushed branch `feat/web-shell-snapshot`; leave them alone.
- After any push, confirm it landed with `git ls-remote origin refs/heads/feat/v2-integration`.
  On December 8 a push that named several branches at once printed success for this branch while GitHub kept the old tip, because a backup job pushed one of the other branches at the same moment.
- CI on `4b0ffb8` passed every job that finished, including the first Windows desktop build; the macOS desktop job was still running when this was written.
- Pi over ACP connects through a local folder but has not passed a live turn: its only provider has no balance.
- Any run through a per-use key uses a low-cost open-weight model, on the owner's instruction of December 8. On OpenRouter that day `z-ai/glm-5.3-flash` and `qwen/qwen3.8-flash` cost about 0.10 dollars per million tokens in and 0.35 out, and `z-ai/glm-5.4` and `qwen/qwen4-max` about 1.40 in and 4.40 out. Look the price up before a run and never pick a premium model.
- The no-mistakes program, skill and daemon are removed from both Linux and Windows on the owner's instruction, and Goblins never uses them; deliver through the checks above.
  Its gate repositories are saved as bundles in the owner's kept folder and in the V1 archive in WSL.
  Projects in the owner's projects folder may still carry a `no-mistakes` remote that now points nowhere, and the user PATH still names its old program folder; both are harmless.
- Links opened inside WSL go to the Windows browser through a local folder, set as `BROWSER` in a local folder and as the default link handler.
- Sign-in on every platform follows one rule that the owner approved into the acceptance document on December 8: the engine never opens a browser, and the link goes to the screen the owner is looking at.

## Waiting on the owner

- Signing and notarisation credentials go into the protected release environment by his hand, at release time.
  On December 8 he said "signing credentials I give full permission what do you need".
  The V2 repository now has the environment `release`, made that day: he is its required reviewer, administrators cannot bypass it, and it deploys only from tags matching `v*`.
  `SIGNING_ENDPOINT`, `SIGNING_ACCOUNT` and `SIGNING_PROFILE` were copied into it from V1's `release` environment, and `SIGNING_PUBLISHER` onto the repository; these four are settings, not secrets.
  No secret is set yet, and none is set by an agent: a private key, a password or a certificate goes in by his hand, with commands that read a file or prompt him, so the value never passes through a chat or an agent's view.
  Still his, in this order: a federated credential on the Entra app V1 signs with, for `repo:fpresta0607@82167077/code-goblins-rust-v2@1486469215:environment:release`; the three Azure ids as secrets; the engine key pair and the update key pair, generated by him, private halves into the environment and public halves into the repository variables; and the five Apple secrets with `APPLE_SIGNING_IDENTITY`.
  He must keep the update key and its password in his password manager, because an installed app accepts updates only from that key.
  The Azure CLI is not installed on this machine, so the federated credential is made in the Azure portal.
  The subject carries numeric ids because this repository uses GitHub's immutable subject format: `gh api repos/fpresta0607/code-goblins-rust-v2/actions/oidc/customization/sub` answers `use_immutable_subject: true` with the prefix `repo:fpresta0607@82167077/code-goblins-rust-v2@1486469215`.
  The owner id is 82167077 and the repository id is 1486469215; the portal's form asks for both.
  The prefix is read from GitHub; the ending `:environment:release` follows the documented environment syntax and is proven only by the first credentialed run, whose error names the exact subject presented if it does not match.
  An earlier version of this section gave the subject without the ids, which would have saved without error and failed at the token exchange.
  Later on December 8 the release environment held the secret names `AZURE_CLIENT_ID`, `AZURE_SUBSCRIPTION_ID`, `AZURE_TENANT_ID`, `ENGINE_SIGNING_KEY`, `TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`, placed by him, and the repository held `ENGINE_SIGNING_PUBLIC_KEY` and `TAURI_UPDATER_PUBLIC_KEY`.
  Both public keys were read back and are well formed: the engine key is an Ed25519 public key and the update key decodes to a minisign public key, each equal to the public file he generated.
  His key files were in the owner's kept folder, to be saved in his password manager and then removed by him.
  Later still that day every name the release workflow reads was present: the eleven secrets and `APPLE_SIGNING_IDENTITY`, `SIGNING_ENDPOINT`, `SIGNING_ACCOUNT` and `SIGNING_PROFILE` in the `release` environment, and `ENGINE_SIGNING_PUBLIC_KEY`, `TAURI_UPDATER_PUBLIC_KEY` and `SIGNING_PUBLISHER` on the repository.
  He placed every secret himself; `APPLE_SIGNING_IDENTITY` was set for him from the certificate subject he pasted, and only the `macos-sign` job reads it; its value is on GitHub and is not repeated here.
  When given the Mac steps he said "i dont have a mac", after answering "Silicon" about his Mac earlier that day, so ask which it is before planning the Mac install check.
  He made the Apple certificate from Windows: an RSA 2048 key and a request with OpenSSL in WSL, the request uploaded at Apple's developer site for a Developer ID Application certificate, and the downloaded certificate joined with the key by `openssl pkcs12 -export -legacy`, whose older algorithms are the ones the Mac's `security import` reads.
  Not confirmed from here: that the federated credential is saved in Azure with the subject above, and that he has saved the private keys in his password manager and removed the folder.
  The app version lives in `apps/desktop/src-tauri/tauri.conf.json`, which the workflows read, and in the workspace `Cargo.toml`, the desktop crate's `Cargo.toml` and `apps/web/package.json`, all at 0.1.0; the pinned installer content uses a `{version}` placeholder.
  That command chain was proven with a throwaway key and a stand-in certificate; the Mac runner importing the result is proven only by the first signing run.
  On December 8, asked whether he already has an Apple Developer ID certificate, he answered "Yes", so the five Apple secrets and `APPLE_SIGNING_IDENTITY` are his to place and the release workflow keeps requiring them.
  He was given the exact commands for every step that day; when he says they are in, check that each name is present with `gh api repos/fpresta0607/code-goblins-rust-v2/environments/release/secrets` and the variables routes, which show names and never values.
  The release workflow accepts only a tag whose commit is on `main`, pre-release included, and requires `tauri.conf.json` to carry the tag's version, so the first signed build needs his word to merge to `main`, the version set to `2.0.0-1`, and his push of the tag `v2.0.0-1`.
  The release workflow reads these names, checked against the workflow files on December 8.
  Secrets in an environment named `release`: `AZURE_CLIENT_ID`, `AZURE_TENANT_ID`, `AZURE_SUBSCRIPTION_ID`, `ENGINE_SIGNING_KEY`, `APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD`, `APPLE_API_KEY`, `APPLE_API_KEY_ID`, `APPLE_API_ISSUER`, `TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`.
  Variables: `SIGNING_ENDPOINT`, `SIGNING_ACCOUNT`, `SIGNING_PROFILE` and `APPLE_SIGNING_IDENTITY` in that environment, and `ENGINE_SIGNING_PUBLIC_KEY`, `TAURI_UPDATER_PUBLIC_KEY` and `SIGNING_PUBLISHER` on the repository.
  The environment needs him as required reviewer with administrator bypass off and deployments only from tags `v*`; each run asks for five approvals.
  One-time steps: an Entra app with a federated credential for `repo:fpresta0607@82167077/code-goblins-rust-v2@1486469215:environment:release` and the Certificate Profile Signer role; the Developer ID `.p12` export and an App Store Connect API key; the update key from `tauri signer generate` and an Ed25519 engine key; and the version in `tauri.conf.json` set to the first tag.
  A tag ruleset on `refs/tags/v*` that restricts creation, update and deletion and blocks force pushes, with only the repository administrator able to bypass.
  A ruleset on `main` that requires a pull request with code owner review, dismisses stale approvals and blocks force pushes and deletion.
  He cannot approve his own pull requests, so agents need their own GitHub identity before that ruleset is turned on.
  V1 signs through Azure Trusted Signing with OIDC in an environment named `release`: secrets `AZURE_CLIENT_ID`, `AZURE_SUBSCRIPTION_ID` and `AZURE_TENANT_ID`, and variables `SIGNING_ACCOUNT`, `SIGNING_ENDPOINT`, `SIGNING_PROFILE` and `SIGNING_PUBLISHER`.
  Apple needs a Developer ID certificate and a notarisation credential, and he generates the update signing key himself so that only its public half is shared.
- On December 8 he said he marked GitGuardian incident `42894230` as a test credential; it was one made-up signed token that an earlier commit carried in a test in `crates/goblins-core/src/integrations/validate.rs`.
  The scanner's check on pull request 43 still read as failed on `7b6342f` minutes later; read it again after the next push.
- His Mac has Apple silicon (he answered "Silicon" on December 8), so the Apple silicon build the release makes is the one he needs and no universal build is required for him.
- The Mac app must be signed under the company: asked on December 8 whether to keep the personal certificate or use the company, he answered "Company".
  The certificate he made that day is an individual one, so the Mac secrets in place sign under a person's name and are good only for an unpublished pre-release that proves the pipeline.
  His steps, from Apple's pages read that day: get the company's D-U-N-S number (free, up to five business days, then up to two more for Apple to receive it), then ask Apple to change the individual membership to an organisation at `developer.apple.com/contact/request/migrate-individual-account`, which needs him to be the founder, a work email on the company's domain and a public company website.
  Apple's pages do not say what happens to the team id or the existing certificates, nor how long the change takes.
  Once the membership names the company he makes a new Developer ID Application certificate the same way as before and replaces `APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD` and `APPLE_SIGNING_IDENTITY`; the API key changes only if the team does.
  The release workflow refuses a stable release whose Mac identity is not the Windows publisher (`efd4d2b`, `3f8a012`): `macos-sign` reads the identity from the imported certificate, masks it and the name inside it before printing anything, refuses a stable tag before signing when the name is not `SIGNING_PUBLISHER`, and checks the signed app's own authority afterwards.
  There is no `APPLE_SIGNING_IDENTITY` setting any more; a setting's value is printed in public logs before a step can mask it, so it was removed from the repository and the environment.
  A pre-release with an individual's certificate is allowed and says in a warning and in the draft notes, without the name, that it must not be published.
  He then set a condition: "I guess my personal if it's gonna cost money though".
  Apple's pages, read that day, give one price for the program, 99 US dollars per membership year, which he already pays as an individual, and a free D-U-N-S number; they state neither a fee nor the absence of one for changing a membership to an organisation.
  So the company stays the plan unless Apple asks him for a payment during the change; if it does, he keeps the personal certificate, and then the contract sentence on the company's name and the workflow check that enforces it are both taken out.
  Later on December 8 he said he had the company's D-U-N-S number and that he sent Apple the request; the next step is his when Apple answers.
  He asked whether a friend on a Mac will still be able to use Goblins: yes, on Apple silicon, from the signed and notarised disk image, sent privately from a pre-release or downloaded from the public release; that friend may be the first real Mac install.
- An OpenRouter key with credit, saved by his hand, before Pi can pass a live turn.
  The `secret-tool store` command he was given on December 8 saves into the Linux keyring, which the engine no longer uses under WSL; the key is saved instead in Ubuntu with `goblinsd --state-dir <his state folder> key save openrouter`, which reads it at a hidden prompt and hands it to the running engine.
  It was not saved yet at 14:05.
- A Gemini CLI sign-in in WSL when its qualification is reached; only the Windows copy is on the WSL path today.
- A Mac for the clean install check; on December 8 he said he can run it on his own Mac.
- The `cg-ci-runner` Windows service from V1 is still installed; removing it needs administrator rights.
- A 127 GB Unreal Engine folder in the Linux home and the 200 GB Dev Drive file are the large disk users; both are his to keep or remove.
- Raising the WSL memory limit from 12 GB was proposed and not approved.
- Drive C fell to 24 GB free late on December 8, from 40 GB an hour earlier, because the WSL disk file grew to 309 GB under parallel builds.
  The Linux clone's incremental build cache, 19 GB, was removed to stop the growth, and no new engine worker is started until space is back.
  Space returns to drive C only when the WSL disk file is compacted, which needs every worker stopped for about ten minutes and his agreement on the moment; the incremental caches in a local build folder (25 GB) and a local build folder (16 GB) can be removed first, when no build is running.

## Notes and scripts outside the repository

- The last session's notes, with the owner's decisions in his own words and this machine's gotchas, are plain files in the owner's kept folder.
  Read `MEMORY.md` there first.
- Helper scripts from the last session are in the owner's kept folder: the live ACP qualification run, the engine chat check, the WSL browser change and the V1 AFK contract extract.
- The check runner used for every merge is now `wsl_verify_full.sh` in the orchestrator's local folder, run inside the private clone a local check folder; `scan_range.py` beside it scans a commit range before a push.
- V1's AFK contract, the source for Away mode, is the V1 archive in WSL in WSL.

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

# Capability boundaries

This describes the implemented standalone workspace, not every possible feature in the earlier architecture discussion.

## Included

- Optional owner-configured pre-dispatch routing lanes, optional closed-set JEV/chat classification, ordered same-model account profiles, explicit model/effort options, imported quota observations, role-specific agent selection and project-scoped task skills with frozen fingerprints. See [dispatch policy](dispatch-policy.md). Provider/account behavior still requires live qualification; consult the exact-commit CI record for source tests.
- The decision model's switch, project grant, daily cap and settings revision are checked again in the transaction that reserves a call, and any settings change in between records the call as not asked. A call already reserved is still sent if the owner turns the model off or revokes the project while it runs, within its ten second limit.
- CEO-authored graph proposals, portfolio dependency diagram and freshness labels for local resource measurements and imported account observations; none implies live distributed worker or direct provider quota monitoring.
- Approving or declining a proposal checks the revision the owner was shown only when the request names it, because the web app does not send it yet.
  The revision becomes required before a phone can approve a proposal.

- A Rust core/daemon/CLI, independent React build, one Home workspace, and saved project layouts.
- Structured Claude Code, Codex, and Pi conversations with exact request identities, ordered bounded events, provider session IDs, cancellation, restart reconciliation, and interactive takeover through Herdr.
- A durable autonomous task coordinator with isolated worktrees, frozen base commits, separate plan/worker/reviewer conversations, deterministic gates, bounded repairs, strict review verdicts, approval stops, and explicit resumption.
- Project registration, safe relative text-file views, changes, managed worktree lifecycle, context notes, and SQLite FTS5 search.
- A note write refuses a secret the engine holds even when it is copied with spaces or hidden characters inside it; a reworded secret, one in an encoding the scrubber does not know, or one split across two notes is not caught.
- Temporal task/session/turn/takeover observations with transactional SQLite history and authenticated cursor replay. Optional Redis 8 uses persistent native async connections for revision-checked snapshots and scoped HNSW repository search. See [temporal coordination](temporal-coordination.md).
- Opt-in ACP v1 conversations and explicitly configured task lanes, with adapter capability, plan, context and model/effort observations. Connections Doctor evaluates configuration without invoking a model. Contained writable turns can surface single-use permission requests in the authenticated Command Center; unrestricted, read-only and unsupported requests cancel. Live account and callback qualification, mobile ACP permissions and generic ACP live steering remain open.
- Completed A2UI v0.9/v0.9.1 JSONL fences can render a bounded basic catalog in chat. Layout, text and local input state use the official renderer. Decision cards allow display components and whole-surface annotations. Agent functions, external media and actions remain outside this surface.
- A versioned integration catalog with capability routing, declared login readiness, explicit credential references, environment handling, MCP allowlists, and browser profiles.
- The official MCP Rust SDK for stdio and streamable HTTP clients and for a per-chat stdio bridge. Bridge tokens grant one project and its assigned tools, not the controller API.
- Up to 8 uploaded files on a chat message, sent now or queued, each from the conversation's own project. A queued message keeps them across a restart, and a file a message holds is never swept. A PNG or JPEG goes to an ACP agent whose session reports image support as a picture; every other file, and every file for another agent, is a read-only link, and inside the sandbox its path is made from its digest and never from its name. A live Codex, Claude Code, Pi or ACP session has not been shown reading one.
- Live xterm terminal views over Herdr's framed attach protocol, bounded flow control, observation mode, resize, and view-only detach.
- Resource measurements, admission reservations, priority and queue reasons, plus required Linux systemd scopes where supported.
- Bubblewrap for every agent on Linux by default, mounts taken only from the engine's own records, and a home per agent; full access only with the owner's grant for a chat.
- Content-bound gate receipts, explicit Git commit, draft PR creation, and exact-HEAD merge requests through established Git/`gh` commands.
- Owner-authorized portfolio task graphs with dependency ordering, deadlines, bounded recurrence and durable dispatch claims.
- One CEO wake lists the tasks that finished or stopped grouped by project, each project's name once, in a stable order. A goblin's open question to the owner holds its task in the plan: the slot goes to the next eligible task and the held one shows that reason until the question is answered, the stage that asked is over or the task is cancelled. The engine does not pause or resume the goblin's session for this, and whether a live CEO reports to the owner in one message grouped by project is its own conduct under its guidance, not something the engine enforces.
- An optional separate loopback phone gateway behind operator-managed HTTPS, with project-scoped pairing, revocation, task summaries and owner questions. A separate portfolio grant enables the assigned CEO thread and its shared message queue.
- The owner's own paired phone, on a second loopback listener that it reaches only through Tailscale Serve inside the tailnet.
  A paired phone can start any command and type in any terminal, and a terminal is the owner's shell.
  The routes it is denied keep the owner token and pairing off the phone; they are not what limits a stolen phone.
  What limits a stolen phone is its expiry, revocation and the tailnet.
  Its web side and live Tailscale and physical phone qualification remain open.
- Durable mutation outcomes, operation history, and refusal to replay uncertain effects.
- Run requests: the CEO or a goblin asks through the bridge tool `goblins_run_request` for one command to be run as the owner, as an argument list in a registered project or one of its worktrees, or in `/usr` when it needs no project file, with why and what it changes.
  A run is refused unless no agent could have changed any part of what runs.
  The folders agents write are the engine's state folder, the folder of every conversation past or present that is not read-only, every folder a gate has run in and every managed worktree, derived beside the sandbox mounts, and a path is inside one when walking it step by step meets it by device and inode.
  The program is a bare name on the search path or an absolute path, its typed path, links, target and script interpreters are outside those folders, and it starts under its resolved file's own name.
  The folder is outside them and holds none, no argument holds a `..` component, a `$` or an encoded `file:` address, or leads into one from any position in it, read from the folder, the root, home or any folder another argument names, and shells, launchers, interpreters and Windows programs are refused.
  `sudo`, `doas` and `pkexec` take the program right after them, which passes the same checks.
  The command gets only `HOME`, the checked `PATH`, language, terminal and display variables and the user's runtime folder.
  The card says that files the command reads are not checked.
  The engine refuses a request whose arguments, folder or program path hold anything but printable ASCII, so no letter can pass for another, or whose texts hold control, hidden or direction characters, keeps it durably and lists it on `GET /v2/cards`.
  At most eight run requests from one conversation wait for the owner, and at most thirty-two from all conversations wait or run.
  At most three key requests from one conversation stay open, and at most sixteen from all of them.
  The list holds at most sixty-four cards and drops the oldest of the runs that are over first.
  The card shows the absolute path of the program with links resolved, and a conversation with full access can ask for none.
  Nothing runs until the owner presses Run on that exact request: the press carries the request's digest, a changed request is refused, two presses start one run, and no goblin, no CEO and no Away decision can press or decline it.
  A command that needs no typing runs with no terminal and no input under a ten minute and one megabyte bound in a process group that ends with it and with the engine, and its last lines reach the card as it goes; a command that needs typing runs in a Herdr terminal that the Home app opens beside the conversation and closes on a clean end, with the same environment as a quiet one, which is not saved.
  The whole rule runs when the card is made, at the press and again in the step that starts the command, a run that cannot start at once is shown as not started and nothing stays queued, and the owner can decline any run that has not run.
  A start the engine cannot confirm, or a run the engine lost in a restart, is shown as uncertain and never repeated, and a run that had not started then is shown as not started.
  The last lines stay on the card for the owner: they reach the asker only when the owner chooses Send output on that card, and a terminal's screen never does.
  Each end, and each decline with the owner's note, resumes the goblin that asked in a turn of its own conversation: a task's stage waits at its end for its open requests and takes the result before the task moves on, and any other goblin's conversation receives it through its message queue at its next safe point.
  The CEO is woken once: for its own request with how it ended and any lines the owner sent, as engine information, and for a goblin's only that it happened.
- Sign-in cards: an installed agent whose version is not signed in, or whose session was refused for want of sign-in, is listed on `GET /v2/cards` as one sign-in card for that agent and its one account, with the reason the agent gave, cleaned and clipped.
  One press starts the method the agent advertises over ACP through `POST /v2/agents/{id}/sign-in`; a link the agent hands out is shown for the owner's own device to open while the sign-in runs, a terminal method opens its login terminal beside the conversation, and the card closes itself once a probe finds the agent signed in.
  While an agent's `agent` method runs, the engine takes its ACP elicitation requests: a form of one text field is a card with a masked field, and a web address is a card that shows the address and its host and opens it only on the owner's press, https to a public host only.
  What the owner types goes only to that agent's connection, is held in memory and scrubbed from the agent's later words; declining or cancelling is answered as the protocol defines, and any other form or mode is refused to the agent.
  The capability is advertised only while signing in, so an agent asks nothing during a turn, and a terminal method still takes its code in its own login terminal.
  A sign-in that stops being accepted marks the account signed out and raises the same card with the cause `expired` and the reason the agent gave, cleaned of hidden and direction characters and clipped to one line.
  Cancelling a task closes the cards still waiting from its conversations.
  A paired phone lists cards, declines them and puts them away, and neither runs a command nor answers an agent.
- Key cards: the CEO or a goblin asks through the bridge tool `goblins_ask_for_key` for a provider key from the provider catalog or a project secret by its variable name, with why; a goblin asks only for its own project.
  A well-known credential name, listed in `crates/goblins-core/catalog/credential-names.json` for cloud, Git host, package registry, SSH and similar variables, is refused.
  A project secret is saved for the asking conversation's agent together with every agent that already receives that variable, stays for every agent when it was, and the card says which saved value it replaces; a conversation that runs no installed agent cannot ask for one.
  The card on `GET /v2/cards` names what needs the key and why, and its masked field sends the value straight to `POST /v2/keys/{provider}` or `POST /v2/projects/{id}/environment/{name}` as a secret.
  The card also says who receives the value, and the owner can decline it.
  The value never enters a card, a tool reply or the engine's log, but it does reach agents: once saved it is an environment variable of the conversations the card names, which can read it, print it into their chat or send it on.
  The card closes once the engine finds the key saved for the asker, and the tool then answers saved.
  No bridge tool reads or answers a key request.

## Execution ownership

Herdr owns terminals. Goblins does not implement another PTY daemon or infer task success by scraping a terminal. Native harness wrappers parse provider events and record private receipts; they are children of Herdr-owned jobs.

Resource reservations describe admission estimates. They do not become hard limits merely because a number appears in a card. Required systemd limits are applied to the job command; admission-only mode does not guarantee detached-child cleanup. MCP servers and independently opened browsers are not separately metered job reservations, though their consumption affects measured host headroom.

## Authentication and tool boundaries

A provider login remains in the provider's own storage unless a configured secret reference supplies an environment value. `declared_ready` is an operator declaration. No account authentication or subscription entitlement is inferred from an executable existing.

An agent can be signed in as several accounts, each in its own home, and new work goes to the first account that is signed in and not at its usage limit.
A saved provider key signs in only an agent's first account, `default`.
Another account is signed in only by its own sign-in, and its sign-in check and its sessions run without any provider key.
A turn run with full access uses the owner's own home and sign-in and takes no account, so a limit or a sign-out it meets changes no account's state.
An account name is 1-64 lowercase letters, digits, `_` or `-`; `default` always names the first account, and the Windows device names `con`, `prn`, `aux`, `nul`, `com1` to `com9` and `lpt1` to `lpt9` are refused, so no two accounts share a home on a disk that ignores case.
`/v2/usage` shows a plan at its limit with the provider's words and the reset time it stated, and never a used share that no provider reported.
Whenever an agent is probed, each of its other accounts held by a limit or a sign-out is checked again, so one whose limit stated no reset time comes back once the agent answers.
When every account of an agent is held, a new chat on it is refused, and routing and a task waiting for it give one reason that names each held account and until when.
Each account keeps its own sign-in link, which only that account's sign-in can write, and `GET /v2/agents/{id}/sign-in-link` names the account the link belongs to.
A second sign-in for an account whose login terminal is still open is refused.
A contained turn runs a program from the agents folder only when it lies in an installed version of its agent, so a program in a home or a link folder is refused and no account's home is mounted for another.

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
A review stage may look at and act on its quest's own screen, so it reaches whatever the builder left open there, such as a signed-in browser or a running program.
A goblin that outlives the engine can take the abstract name of the goblin display before the next start; that start then refuses every goblin screen with that reason, and this stays possible until each sandbox has a network of its own.
On macOS, Goblins 2.0 launches an agent only under the owner's recorded full-access grant, because the sandbox for macOS is not built yet: the sandbox status there is unavailable with that reason, and every probe, sign-in, install, gate, takeover and sandboxed chat is refused.
Still open, all low: agents can create nested user namespaces because the profile has no general seccomp filter, one agent's home is shared by all its chats so a configuration it writes in one project is read in the next, and agent homes have no disk quota.

## Verification boundaries

The fingerprint covers tracked and nonignored untracked content, deletions, executable modes, and symlink targets. It does not stage files. Ignored build inputs and external service/toolchain state require a meaningful `environment_digest` and a suitable repository check command. Matching scans detect ordinary concurrent edits; they are not an immutable filesystem snapshot against an adversarial writer.

A task's Ready state means its recorded checks and independent review passed for the observed contents. It is not a proof of absence of bugs. Provider reasoning, dependency completeness, and the strength of the selected tests remain external inputs.

Git commits, pushes, PRs, ready transitions, and merge requests are explicit user actions. A commit invalidates a receipt for the old HEAD. GitHub owns repository rules and any required merge queue. Persistent auto-merge for future commits is rejected. A requested/queued merge is not shown as a completed merge.
The merge train verifies a task on the default branch's tip it fetched last, and another merge can land between that fetch and the forge's merge; the engine then reads the base the forge merged onto from the merge commit and reports verified work on an unverified base on the entry and to the CEO, and requiring branches to be up to date before merging on the forge closes that window.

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

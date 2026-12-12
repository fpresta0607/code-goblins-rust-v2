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
- Opt-in ACP v1 conversations and explicitly configured task lanes, with adapter capability, plan, context and model/effort observations. Connections Doctor evaluates configuration without invoking a model. Each conversation has one permission mode the owner alone chooses, Supervised by default, then Auto-accept edits and Full access, and a request that asks waits in the Command Center with its exact command, folder and changes for as long as its turn runs, answered with Allow once, Allow in this chat or Decline; a Plan or review turn declines all but reads. Live account and callback qualification, mobile ACP permissions and generic ACP live steering remain open.
- Completed A2UI v0.9/v0.9.1 JSONL fences can render a bounded basic catalog in chat. Layout, text and local input state use the official renderer. Decision cards allow display components and whole-surface annotations. Agent functions, external media and actions remain outside this surface.
- A versioned integration catalog with capability routing, declared login readiness, explicit credential references, environment handling, MCP allowlists, and browser profiles.
- The official MCP Rust SDK for stdio and streamable HTTP clients and for a per-chat stdio bridge. Bridge tokens grant one project and its assigned tools, not the controller API.
- Up to 8 uploaded files on a chat message, sent now or queued, each from the conversation's own project. A queued message keeps them across a restart, and a file a message holds is never swept. A PNG or JPEG goes to an ACP agent whose session reports image support as a picture; every other file, and every file for another agent, is a read-only link, and inside the sandbox its path is made from its digest and never from its name. A live Codex, Claude Code, Pi or ACP session has not been shown reading one.
- Live xterm terminal views over Herdr's framed attach protocol, bounded flow control, observation mode, resize, and view-only detach.
- Resource measurements, admission reservations, priority and queue reasons, plus required Linux systemd scopes where supported.
- Bubblewrap for every agent on Linux by default, mounts taken only from the engine's own records, and a home per agent; working outside the sandbox only with the owner's grant for a chat.
- A command the owner types after `!` in a conversation runs in a terminal in its folder under its sandbox, recorded first, and never reaches the agent. A command holding credential-shaped text is refused, and a paired phone cannot send one to a conversation outside the sandbox.
- The permission modes govern an agent that cooperates: the agent runs the command or edit itself after the owner answers, as in T3 Code, so a card cannot bind an agent that lies about what it runs. The sandbox, on by default and off only by the owner's grant for one chat, is what holds against a hostile agent. Plan is enforced by the sandbox, which binds the folder read-only, and by a read-only bridge, not by the agent. A card shows the command, arguments, environment and input that were sent, and a request carrying anything else the card could not show can only be declined. Goblins does not broker each command in a trusted executor.
- Content-bound gate receipts, explicit Git commit, draft PR creation, and exact-HEAD merge requests through established Git/`gh` commands.
- Owner-authorized portfolio task graphs with dependency ordering, deadlines, bounded recurrence and durable dispatch claims.
- One CEO wake lists the tasks that finished or stopped grouped by project, each project's name once, in a stable order. A goblin's open question to the owner holds its task in the plan: the slot goes to the next eligible task and the held one shows that reason until the question is answered, the stage that asked is over or the task is cancelled. The engine does not pause or resume the goblin's session for this, and whether a live CEO reports to the owner in one message grouped by project is its own conduct under its guidance, not something the engine enforces.
- An optional separate loopback phone gateway behind operator-managed HTTPS, with project-scoped pairing, revocation, task summaries and owner questions. A separate portfolio grant enables the assigned CEO thread and its shared message queue.
- The owner's own paired phone, on a second loopback listener that it reaches only through Tailscale Serve inside the tailnet.
  The paired phone can check engine health, resources and diagnostics, see the ACP registry, agents, models, playbooks, integration catalog and dispatch quotas, and ask how a request would be routed.
  It can see update status and preferences, environment variable and keyring status, browser sites and their pictures, and approved SSH hosts and workers.
  It can list projects and worktrees, create worktrees, browse project files, images and changes, and read task skills and rule counts.
  It can inspect and refresh the repository index, including semantic indexing when configured.
  It can submit audio for dictation and delete a dictation by ID, but only the desktop can read project dictation history.
  The phone can create sandboxed chats, see the CEO assignment and start the assigned CEO in a sandboxed chat.
  For a chat outside the sandbox, including the CEO's, the phone sees only its ID, name, state and sandbox setting.
  Only in a sandboxed chat can the phone send or steer a turn, manage its queue, read turn output and events, run a command, inspect or start a takeover, change the approval mode or see and answer permission requests.
  A product-only tester has no project folder, so neither client can run a folder command in its chat.
  Only the desktop can grant Full access or let a chat work outside the sandbox.
  Both phone gateways show and accept answers to questions only when the engine can identify a sandboxed chat that asked them.
  This includes a held Away step, which belongs to the CEO chat that raised it.
  The owner's paired phone can correct an answer in a sandboxed asking chat.
  The project-scoped gateway accepts only plain answers, and only the desktop can attach files to an answer.
  The owner's paired phone can list issues and pull requests, read pull request details and read files at the reviewed head, but cannot read files from local commit history.
  It can request a commit, ship or merge and check the result under the project's usual delivery rules.
  The phone can switch Away on and off and see decision numbers and reconsideration links in its report.
  The phone can ask the CEO to reconsider an Away decision or decline a proposal with a note, even for an outside-sandbox CEO.
  Both messages reach the CEO as labelled notes that grant no permission and give no instructions.
  The wake and the bridge identify a decline note from a phone.
  The phone can approve a proposal only from a sandboxed chat, with sandboxed workers, reviewers and follow-up tasks.
  Approval applies to the requested revision or, if omitted, the revision the engine checked.
  The phone can list and search project context notes written by the owner or by an identified sandboxed chat.
  Only the desktop can write, pin or delete owner notes.
  For managed MCP operations and approvals the phone sees only the server, tool name, state and creation time.
  The phone can disconnect an MCP server but cannot discover its tools, call them, decide approvals or send browser actions.
  A sandboxed agent can still call a managed MCP server on the phone user's behalf if the server allows that tool and has `approval_required=false`.
  The server runs outside the agent's sandbox.
  The phone can see shows, key requests and proposals from sandboxed chats, open show pictures and change the quiet setting.
  It can read sign-in, update and CEO stop notices and see agent questions with links reduced to host names, but cannot answer or dismiss those cards.
  It can inspect sandboxed tasks, checks and edits, resume or land those tasks and view or remove their merge train entries.
  The phone sees Review and Shipped cards only for sandboxed tasks.
  It can approve a Critical merge only with the hash on a current Review card for that project and task.
  Only the desktop can approve a rule change.
  The phone can see and decide an overlap only if both tasks run inside the sandbox.
  It sees the CEO's choice without the CEO's explanation.
  Its choice is final, can overrule the CEO and records "Chosen from the phone" in place of any supplied reason.
  Session, workflow, plan and gate lists give the phone status information without commands or output.
  The phone can inspect current and past orchestration observations, stream changes and read diagnostics.
  Observations include identifiers, names, states, reservation status and times.
  Only in a sandboxed session can the phone read terminal output, attach, type, interrupt, kill or acknowledge an operation.
  The phone can cancel a turn, takeover, task, workflow or gate and stop a plan even outside the sandbox.
  Cancelling returns status without the work's contents.
  The phone cannot launch a standalone process, start a gate, submit a task, workflow or plan, approve a workflow node or create an unassigned question.
  It can use SSH Quick Connect to open a host the desktop has already approved.
  Only the desktop can add or revoke an SSH host.
  The desktop controls pairing and keeps the owner token.
  Expiry, revocation and the tailnet also limit access from a lost phone.
  Its web side and live Tailscale and physical phone qualification remain open.
- Durable mutation outcomes, operation history, and refusal to replay uncertain effects.
- Sign-in cards: an installed agent whose version is not signed in, or whose session was refused for want of sign-in, is listed on `GET /v2/cards` as one sign-in card for that agent and its one account, with the reason the agent gave, cleaned and clipped.
  One press starts the method the agent advertises over ACP through `POST /v2/agents/{id}/sign-in`; a link the agent hands out is shown for the owner's own device to open while the sign-in runs, a terminal method opens its login terminal beside the conversation, and the card closes itself once a probe finds the agent signed in.
  While an agent's `agent` method runs, the engine takes its ACP elicitation requests: a form of one text field is a card with a masked field labelled Sign-in answer, and a web address is a card that shows the address and its host and opens it only on the owner's press, https to a public host only, never `localhost`, a single-label name or a name ending in `.local`, `.localhost`, `.internal`, `.lan` or `.home.arpa`.
  A field card carries one line the engine writes from the agent's registry name, such as `Gemini CLI receives what you type`, and shows the agent's own title for the field and its message only as the agent's quoted words.
  What the owner types goes only to that agent's connection through `POST /v2/cards/{id}/answer` and is held in memory only while that sign-in runs, scrubbed from what the agent prints, reports or answers during it but not from its later sessions; declining or cancelling is answered as the protocol defines, and any other form or mode is refused to the agent.
  At most four elicitation requests from one agent wait at once, and the rest are refused to it.
  The capability is advertised only while signing in, so an agent asks nothing during a turn, and a terminal method still takes its code in its own login terminal.
  A sign-in that stops being accepted marks the account signed out and raises the same card with the cause `expired` and the reason the agent gave.
- Key cards: the CEO or a goblin asks through the bridge tool `goblins_ask_for_key` for a provider key from the provider catalog or a project secret by its variable name, with why; a goblin asks only for its own project.
  A project secret is asked for only by a name that reads as a secret, such as one holding `KEY`, `TOKEN`, `SECRET`, `PASSWORD` or `DSN`, so a name such as `RUSTFLAGS`, `HTTPS_PROXY` or `PIP_INDEX_URL` raises no card.
  A well-known credential name, listed in `crates/goblins-core/catalog/credential-names.json` for cloud, Git host, package registry, SSH and similar variables, is refused too, and so is a name the environment store would never save because it changes which program runs, what it loads, which certificates it trusts or which agent socket it uses, such as `SSL_CERT_FILE`, a name holding `CA_BUNDLE` or one ending in `_SOCK`.
  A project secret is saved for the asking conversation's agent together with every agent that already receives that variable, stays for every agent when it was, and the card says which saved value it replaces; a conversation that runs no installed agent cannot ask for one.
  The card on `GET /v2/cards` names what needs the key and why, and its masked field sends the value straight to `POST /v2/keys/{provider}` or `POST /v2/projects/{id}/environment/{name}` as a secret.
  The card also says who receives the value, and the owner can decline it through `POST /v2/cards/{id}/decline` until the key is saved.
  While Away is on, the engine neither answers nor declines a card.
  At most three key requests from one conversation stay open, and at most sixteen from all of them.
  The value never enters a card, a tool reply or the engine's log, but it does reach agents: once saved it is an environment variable of the conversations the card names, which can read it, print it into their chat or send it on.
  The card closes once the engine finds the key saved for the asker, and the tool then answers saved.
  No bridge tool reads or answers a card.
- Every card's text is one plain line: the engine refuses a goblin's why that holds control, hidden or direction characters or more than three marks stacked on one letter, and clips the same out of an agent's words; the Home app shows a card that breaks these rules as one that cannot be read, which the owner can put away.
  The list holds at most sixty-four cards, and cancelling a task closes the key cards still waiting from its conversations.
  A paired phone lists cards but sees only the host of an address an agent asks to open, and cannot answer, save or decline them.
- State backup, restore and a safe uninstall from the command line; see [state backup, restore and uninstall](#state-backup-restore-and-uninstall).

## Execution ownership

Herdr owns terminals. Goblins does not implement another PTY daemon or infer task success by scraping a terminal. Native harness wrappers parse provider events and record private receipts; they are children of Herdr-owned jobs.

Resource reservations describe admission estimates. They do not become hard limits merely because a number appears in a card. Required systemd limits are applied to the job command; admission-only mode does not guarantee detached-child cleanup. MCP servers and independently opened browsers are not separately metered job reservations, though their consumption affects measured host headroom.

## Authentication and tool boundaries

A provider login remains in the provider's own storage unless a configured secret reference supplies an environment value. `declared_ready` is an operator declaration. No account authentication or subscription entitlement is inferred from an executable existing.

An agent can be signed in as several accounts, each in its own home, and new work goes to the first account that is signed in and not at its usage limit.
A saved provider key signs in only an agent's first account, `default`.
Another account is signed in only by its own sign-in, and its sign-in check and its sessions run without any provider key.
A turn run outside the sandbox uses the owner's own home and sign-in and takes no account, so a limit or a sign-out it meets changes no account's state.
An account name is 1-64 lowercase letters, digits, `_` or `-`; `default` always names the first account, and the Windows device names `con`, `prn`, `aux`, `nul`, `com1` to `com9` and `lpt1` to `lpt9` are refused, so no two accounts share a home on a disk that ignores case.
`/v2/usage` shows a plan at its limit with the provider's words and the reset time it stated, and never a used share that no provider reported.
Whenever an agent is probed, each of its other accounts held by a limit or a sign-out is checked again, so one whose limit stated no reset time comes back once the agent answers.
When every account of an agent is held, a new chat on it is refused, and routing and a task waiting for it give one reason that names each held account and until when.
Each account keeps its own sign-in link, which only that account's sign-in can write, and `GET /v2/agents/{id}/sign-in-link` names the account the link belongs to.
A second sign-in for an account whose login terminal is still open is refused.
A contained turn runs a program from the agents folder only when it lies in an installed version of its agent, so a program in a home or a link folder is refused and no account's home is mounted for another.

The managed MCP broker enforces its own exact allowlists, project scopes, and approvals. Native harness tools or separately configured plugins are governed by the harness. Restricted reviewers constrain known provider configuration/tool surfaces, and Linux filesystem isolation adds a separate boundary; shared networking is not an outbound-service firewall.

A product tester's program runs in its own sandbox with no network, a read-only root, bounded memory folders and per-process limits.
Its total memory is capped only on a Linux machine whose user has a systemd user manager with delegated controllers; elsewhere the run and the Checks section say that no cgroup capped it.

A reviewer sandbox has a private HOME.
No request can add a credential or runtime mount to it.
Mounting a project does not grant the whole user's home, the whole Goblins state directory, or Windows drives.

On Linux x86-64 and in WSL2, the Browser tile previews running local sites from the selected project for the owner.
Setup installs a pinned Chrome for Testing headless shell and checks the archive's SHA-256 before unpacking.
The engine verifies the installed files before a browser start and runs the browser in Bubblewrap.
The sandbox can read its install, system libraries and fonts, and write only to a size-capped scratch profile and scratch folder that vanish when the browser stops.
Up to four projects can run a browser at once.
Each project runs a separate Chromium in its own network namespace with no route to the host, the local network, Tailscale, link-local addresses or the internet.
Its only way out is a small relay on the namespace's loopback that hands each connection to the engine over a private unix socket.
Each sandbox sees only its project's socket.
The proxy checks the listener identity of each site granted to an open tab or picture capture before forwarding data.
When the last grant ends, the proxy closes the site's connections.
The browser stops when the last tab closes or its last viewed site stops and no picture is being taken.
Every request a page makes is held until the engine has checked it, whatever its type.
The seccomp filter uses a deny list for debugging, cross-process access, kernel modules, mounts, namespaces, system administration and other sensitive calls.
For IPv4 and IPv6 it permits only stream and datagram sockets with the default protocol, TCP or UDP.
Building an allow list from a trace of the pinned shell is future work.
The browser cannot gain privileges, and its processes, open files and memory are capped.
The tile stays unavailable when the install fails verification or its sandbox cannot start.
Agent browser tools require a configured MCP provider such as Playwright MCP.

## What the sandbox does not buy

The sandbox protects the host from an agent; it does not make a gate's pass trustworthy.
A gate runs the project's own commands, and an agent that can edit the worktree can edit the scripts and configuration the gate runs, so a pass proves only what those files say.
A project that wants a trustworthy gate lists its check scripts under a `fixed_files` rule, so they cannot change without the owner's decision.
The network is shared: a sandboxed agent reaches loopback services, the engine's port included, every host abstract socket, the local network and cloud metadata addresses.
A review stage may look at and act on its quest's own screen, so it reaches whatever the builder left open there, such as a signed-in browser or a running program.
A goblin that outlives the engine can take the abstract name of the goblin display before the next start; that start then refuses every goblin screen with that reason, and this stays possible until each sandbox has a network of its own.
On macOS, Goblins 2.0.0-3 launches an agent only outside the sandbox under the owner's recorded grant, because the sandbox for macOS is not built yet: the sandbox status there is unavailable with that reason, and every probe, sign-in, install, gate, takeover and sandboxed chat is refused.
Still open, all low: agents can create nested user namespaces because the profile has no general seccomp filter, one agent's home is shared by all its chats so a configuration it writes in one project is read in the next, and agent homes have no disk quota.

## Verification boundaries

The fingerprint covers tracked and nonignored untracked content, deletions, executable modes, and symlink targets. It does not stage files. Ignored build inputs and external service/toolchain state require a meaningful `environment_digest` and a suitable repository check command. Matching scans detect ordinary concurrent edits; they are not an immutable filesystem snapshot against an adversarial writer.

A task's Ready state means its recorded checks and independent review passed for the observed contents. It is not a proof of absence of bugs. Provider reasoning, dependency completeness, and the strength of the selected tests remain external inputs.

Git commits, pushes, PRs, ready transitions, and merge requests are explicit user actions. A commit invalidates a receipt for the old HEAD. GitHub owns repository rules and any required merge queue. Persistent auto-merge for future commits is rejected. A requested/queued merge is not shown as a completed merge.
The merge train verifies a task on the default branch's tip it fetched last, and another merge can land between that fetch and the forge's merge; the engine then reads the base the forge merged onto from the merge commit and reports verified work on an unverified base on the entry and to the CEO, and requiring branches to be up to date before merging on the forge closes that window.

## State backup, restore and uninstall

`goblinsd --state-dir <state> backup --to <new path>` writes a backup whether the engine is running or stopped.
It holds a copy of the database taken through SQLite's online backup, the installation identity and the dispatch policy.
It holds a copy of each archived month too, because an archived quest's records and turn files are in no other place.
A month the database names and the archive folder lacks refuses the backup.
`manifest.json` beside them records the backup format version, every module's schema version, and the size and SHA-256 of each file.
The backup directory and its files are readable by the owner only, and a path that already exists is refused.

Saved keys are not in a backup.
The key file, the record of which key store is in use, the engine's connection record, bridge tokens, the turn folders of quests not yet archived with their launch records and transcripts, agent homes with provider sign-ins, the worker identity, worktrees and Herdr's own state are all left out.
The command prints the names it left out and never prints a value from them.
Restoring over the state directory the keys were saved in keeps them where they are; restoring anywhere else needs each key saved again.
A backup is not encrypted.
Its database holds project data, chat text, the hashed tokens of paired phones and their push addresses, and its archived months hold the launch records and transcripts of finished quests, so keep it on a private disk.

`goblinsd --state-dir <state> restore --from <backup>` checks the manifest, the exact list of files and every hash before it changes anything, and refuses a damaged or cut-short backup whole.
It refuses a backup written by a newer build with one reason and one step, a manifest path that leaves the backup, and any link or folder inside the backup.
It refuses while an engine holds the state directory.
It builds the restored state beside the existing one, opens the restored database once to prove it opens, and swaps the two directories in one step.
The replaced state stays beside it under a `before-restore` name until the owner removes it.
What a backup does not hold is moved across from the replaced state, and the next engine start finishes that move if the restore stopped after the swap.
Months archived after the backup are the exception: they stay with the replaced state, because the restored database does not know them.
Quests finished after the backup come back as live without their turn folders, so those months hold the only copy of their transcripts: removing the `before-restore` directory loses them.
A restore is refused while a folder or file of the state directory is mounted from elsewhere.

After a restore the engine starts with quests, cards and once-only decisions as the backup held them.
A launch, an input or a landing that was in flight when the backup was taken shows as uncertain and is not repeated.
A restore returns the engine to the moment of the backup, so work that was still waiting to start then starts after the restore, even where the engine ran it after the backup was taken.
Take the backup with the engine stopped when that matters.
A restore revokes every paired phone and enrolled worker, because the backup cannot know which of them were revoked after it was taken.
A restore keeps the installation identity in the backup. `goblinsd restore --as-clone` makes a copy for another machine instead: it gets a new installation identity, new cache namespaces and no chat bridge tokens or phone address.

`goblinsd --state-dir <state> uninstall` lists what it would remove and what it keeps, and removes nothing.
With `--backup <new path> --confirm` it writes a backup, verifies it, and only then removes what it listed.
By default that is the installed engine programs: the `versions` folder, the selection record, the installer's lock and the unpacked Herdr Core in the install directory, named with `--install-dir` or found when the command runs from an installed engine.
With `--remove-data` it also removes the files the backup holds, the engine's lock and connection record, and each managed worktree that the worktree cleanup check clears: nothing unlanded, nothing uncommitted and no ignored files.
A worktree that a terminal may still be running in stays, because a terminal outlives a stopped engine.
Every other worktree stays and is listed with its reason, and no branch is removed.
Keys, sign-ins and the transcripts of quests not yet archived stay because a backup does not hold them, and the owner removes them by removing the state directory.
A registered project's files, branches and commits are never changed; Git drops a removed worktree's entry from the Git data of the project it belongs to.
It refuses while an engine holds the state directory.

Settings, under Storage, takes the same backup while the engine runs through `POST /v2/storage/backup`, which only the owner's token reaches.
It takes a full path of a new folder outside the state directory whose parent exists, refuses a path that exists, a relative path, a path with `.` or `..` and one whose parent resolves into the state directory, and answers a repeated press under the same operation once; that memory of operations lasts until the engine restarts.
Settings shows the exact `goblinsd restore` and `goblinsd uninstall --backup <new path> --confirm` commands to run with Goblins quit, and the uninstall's list from `GET /v2/storage/uninstall-plan`, read by the running engine and read again by the uninstall itself.
No route restores or uninstalls from inside the running engine, and removing the package comes after the uninstall command.

These commands were run by automated tests on Linux in temporary directories.
No uninstall or restore was run on a real macOS machine or inside WSL on a real Windows machine.
The one-step directory swap on macOS is compiled and was not run.
The Windows installer's own removal does not call `goblinsd uninstall` and removes nothing inside WSL, and no registered service exists for an uninstall to remove.
The uninstall is the only caller of the backup today.
The engine's other deletions remove one record at the owner's explicit request or trim indexes it can rebuild, and none of them takes a backup first.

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

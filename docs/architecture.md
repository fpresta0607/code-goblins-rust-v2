# Architecture

## Service ownership

Goblins is a single local control plane with a serialized SQLite writer. Its Rust services compose around one `SessionService`; they do not each create a terminal supervisor or independent task scheduler.

| Service | Owns | Delegates |
| --- | --- | --- |
| `Application` | Trusted capability registration and service composition | API/CLI requests to domain services |
| `IntegrationService` | Versioned profiles and route eligibility | Provider execution to native drivers |
| `ProjectService` | Registered roots, managed worktree records, context and search | Repository operations to Git; discovery to Git/ripgrep |
| `ChatService` | Conversation/turn identities, native events, resume and takeover | Every invocation to `SessionService` and Herdr |
| `TaskService` | Development stage policy, repair budgets, independent review, resume | Chats, gates, worktrees and sessions to their existing owners |
| `GateService` | Verification receipts and explicit delivery intents/fences | Check commands, Git, and GitHub CLI |
| `McpService` | Configured connections, tool allowlists, approvals, effect history | Protocol handling to the official MCP SDK |
| `BridgeService` | Per-chat capabilities and project tools | Context/files to projects; external calls to the broker |
| `ShowsService` | Goblin shows, their pictures by digest and the quiet switch | Worktree files and diffs to projects |
| `SessionService` | Durable queue, admission, reservations and reconciliation | Persistent terminal lifecycle to Herdr; required limits to systemd |

Home is a React client of the same authenticated API used by the CLI. FlexLayout owns docking behavior; xterm owns terminal rendering; Herdr relays the actual bytes. No Go process sits between the client and the Rust services.

## Native execution and recovery

A native turn has an immutable request, a provider-session identity, private launch descriptor, ordered event journal, and final receipt. Its wrapper is launched as the actual Herdr job. The wrapper applies the real child environment, writes prompts to stdin, parses the provider's machine-readable output, and bounds time/output. It does not derive completion from ANSI output.

Before dispatch, the queue persists a launch identity, exact normalized argv/cwd, labels, expected core identity, and held reservation. A lost reply is reconciled against those fields. A missing or ambiguous match remains uncertain. It is never repaired by automatically launching a second agent.

A controller restart preserves jobs when their independently owned Herdr core and holders remain alive. The Linux service template and [operations guide](operations.md#optional-linux-user-service) explain the separate service ownership needed for service restarts. On restart, chats and gates reconcile with the saved sessions and receipts. Turn IDs and control operation IDs are stable across retries. An unknown input or tool result is not interpreted as a failed action that can safely be repeated.

The controller exclusively owns its private state directory. This is local ownership, not a distributed lease protocol. Delivery uses monotonically increasing local fencing tokens and checks exact receipt/HEAD identity before external effects. Multi-host admission and distributed delivery ownership are not enabled by this ledger. The separate `WorkerLedger` module implements prospective remote-only reservation and fencing primitives; it is not registered as a runtime execution target until authenticated worker transport and unified writer arbitration are qualified.

## Autonomous tasks

A task freezes its source commit, worker/reviewer configurations, check command, initial context, and repair policy. Git creates a separate worktree, which becomes a distinct registered project. The coordinator records stable stage IDs and child requests before scheduling them.

The task passes through planning, implementation, verification, optional repair, and independent review. Every coding/review stage has its own conversation. Review receives the task requirement, current diff, and test evidence; it cannot supply an arbitrary state transition. Its response must match the review verdict schema.

A failed deterministic command, a failed project rule or a rejected review consumes the repair budget.
The project's rules are read from `.goblins/rules.json` at the base commit and checked over the changed files where the gate passes, and their results are kept as check rows tied to that gate's receipt.
The request's limits default to three per failure signature and three overall, and the task's checking tier caps them: one repair for mechanical work, two for standard, and three for deep and critical.
The tier is chosen once when the task is created, and each passed gate decides again on the real diff and may only raise it, recording the raise.
Repeated freshness changes have a separate bounded restart count.
No loop has an unlimited automatic retry policy.

A pending tool approval stops advancement. An uncertain child or external effect stops it as uncertain. Explicit resume after human work requires resolved approvals and no active/uncertain child work. By default it verifies the current contents again. A new repair instruction or renewed budget is a separate operator action, with historical repair counts retained.

Ready is a verified/reviewed local result. Commit, PR creation, ready-for-review transition, and merge are separate actions. Worktree cleanup never force-deletes dirty work; removed task worktree registrations are archived from project navigation while task history remains.

## Goblin names

Every conversation gets a name when it is created, except one created as the CEO or as its successor, from the 450 names in `crates/goblins-core/catalog/goblin-names.json`, which carry V1's list over.
The name is stored with the conversation, never changes, and is served with it: in the chat record, in the session of each entry of the CEO's held work, in a follow-up route, and on the turn and takeover observations of `goblins_orchestration_current` and `goblins_orchestration_history`.
The SHA-256 of the conversation's ID picks its first name, and a name held by a goblin in play passes the choice to the next name in the list.
A goblin is in play while its quest is neither cancelled nor cleaned up, while it has an unfinished turn, an unfinished takeover or a message waiting in its queue, while its last turn failed, and for a day after its last message; these are the goblins the crew sidebar lists.
Indexes over those conditions keep the cost of naming a new goblin proportional to the goblins in play, not to the history.
When every name is held, a new goblin takes its first name, so two goblins in play can then share one.
Conversations created before names existed are named by the same rule the first time the chat service opens a state whose harness schema is recorded below version 3, in the order of the creation time each record carries and then its ID, and a CEO conversation, current or earlier, is left unnamed.
A conversation the owner binds as the CEO, or hands the role to, loses any name it had in the same transaction, so the CEO is never shown under a goblin's name.
Names belong to one installation: the name is stored with the session, so a restored snapshot keeps it, and two machines name their own sessions independently.

## Shows

A show is a piece of goblin work for the owner: a picture, a before and after, a diagram, a chart, a change, a route, an explanation or a progress update.
It is a row in `shows_v1`, never a turn, a prompt or a card, so nothing in it reads as the owner's words or waits on him.
A goblin makes one with the bridge tool `goblins_show`, and the engine, never the caller, fills in the goblin's generated name, the quest, the stage and the time from its own records.
The tool refuses unknown fields and checks every field against the bounds of the web schema in `apps/web/src/shows-api.ts`, and a refusal reaches the goblin with its reason.
A picture is PNG or JPEG by its content, at most 4 MiB, read from the caller's own worktree one path component at a time without following a symbolic link, and kept in `show_pictures_v1` by SHA-256 with its width and height, so a later edit to the file changes nothing.
A widget is at most 24 KiB and is a diagram, bar, line or metrics widget of the goblin-ui schema, and a change is the engine's own diff of the named file against the last commit.
One check, `shows::is_hidden`, covers every text a show carries: a control character, a Unicode format character such as a bidirectional override or a zero-width space, a line or paragraph separator, and the other characters that draw nothing (variation selectors, the combining grapheme joiner, Mongolian variation selectors, Hangul fillers, the blank Braille pattern and the Khmer inherent vowels) are refused in a caption, a title, an explanation, a progress line, a widget and the CEO's line, and a path that holds one is refused, so nothing in a show can be made to read differently from what it is.
A changed line that holds one shows it as a visible escape such as `\u{202E}`, because the owner must see that the file holds it.
Everything in a show is stored and served as plain text, and the same request ID from the same chat and the same maker, the goblin, the engine or the CEO, is the same show, so a goblin cannot take an ID the engine or the CEO gives a show.
A goblin makes at most sixty shows in an hour; the next is refused with that reason, and a repeat, an engine show or a presentation by the CEO does not count.
One show a goblin makes takes at most 64 KiB stored, which holds the largest widget with every text at its limit and a change of 96 lines of 512 ASCII characters, and all the shows kept under one goblin's chat take at most 4 MiB, about four thousand ordinary shows or an hour of the largest at the full rate; past either a show is refused with its reason, and both are checked before any picture is read.
The engine alone decides whether a show is placed in the CEO's chat, through `in_chat`, with one pure function over the show's kind, the quiet switch, Away and two limits kept as policy data in `shows::POLICY`.
A picture, a pair, a diagram, an explanation and a route are placed, at most one per goblin in three minutes and two in ten, and at most six of the goblins' in the chat in ten minutes, because the last two of the chat's eight places in ten minutes are kept for the CEO's presentations; a chart, a change and a progress update stay on the goblin's square in the Crew tile and in its own tile.
Nothing is placed while Away is on or its switch cannot be read, and each show held back that way is counted in that stretch's return report as `shows_withheld`; with the quiet switch on, nothing is placed and nothing is counted.
While Away is on or its switch cannot be read, the page also answers `in_chat: false` for a show placed before, so no client draws a show in the chat while the owner is away, and the stored placement returns when Away ends.
Indexes on the shows placed in the chat keep both limits to two bounded counts, and no tick reads the shows table.
A show never starts a CEO turn and never causes a wake.
Each project keeps at most 64 MiB of show pictures, and each chat a quarter of that, 16 MiB, which holds two pairs at the 4 MiB maximum so a goblin's newest before and after always fit, and which takes four goblins at their share to fill the project's pool.
A new picture that does not fit its chat's share makes room among that chat's own pictures; one that does not fit the project's pool makes room, one picture at a time, from pictures kept before shares existed and then from whichever chat holds the most bytes, counting the new picture with its own chat, so a goblin only ever takes from the largest holder, which is itself whenever every chat holds no more than an equal part of the pool.
A show's own pictures are never taken, and within a chat, pictures no show in the owner's chat uses go first, then the ones in the chat, and last the ones held back while Away that the owner has not seen, oldest first in each, so the pool can never fill for good.
A show whose picture was removed stays, and the picture route answers 410 with the reason that it made room for newer ones; a picture an agent sent that cannot be kept, or that is not a PNG or JPEG, becomes a progress note on the goblin's square that says why, so it never vanishes.
In the retention design a chat's shows and their picture uses are history that goes with the chat's unit when it is archived, the pictures are bounded per project as above, and the quiet switch and the wake's shows cursor are single rows; until the archive is built, shows are kept.
The owner reads shows in order with `GET /v2/shows?after_seq=`, at most 200 a page, a picture with `GET /v2/shows/pictures/{sha256}`, and sets the quiet switch with `PUT /v2/shows/quiet`.

The engine makes shows of its own without a model call.
When a quest's stage passes, or its checks pass or fail, the task service records a progress show in the same transaction as that change, naming the stage and the one that comes next, and such a show is never placed in the chat by itself.
In an ACP turn the wrapper writes small files beside the journal, as it does for usage: `activity.json` with the title of the newest tool call, `plan.json` once for the turn's first plan, and up to eight PNG or JPEG picture blocks the agent sent, decoded and named `picture-1` and onward.
The chat service copies the step into the chat record's `activity` field, which the Crew tile shows as a goblin's current step, turns the plan into a progress show and each picture into a picture show, and counts on the turn what it has shown so nothing is shown twice.
A plan's text goes through the same check as every show, and a plan that fails it becomes a note on the goblin's square that says why.
These files are written by the wrapper, which runs outside the sandbox; a turn's folder is under `<state>/chats`, which no sandbox mounts, so an agent cannot write them.
A picture block that is not a bounded PNG or JPEG by its content becomes no show.
Of the adapters installed on the development machine, codex-acp 2.13.0 sends an image block in a tool update when Codex generates an image, claude-agent-acp 0.115.1 sends one only when a model message carries an image, and pi-acp 0.0.35 sends none.

The CEO is the owner's one voice, and four tools are its alone, refused to any other chat and to a read-only scope as the Away tools are.
`goblins_crew` says who is doing what on the live quests, at which stage, since when and with which last step, and `goblins_quest` gives one quest's stages, its checks with their results and its project's rule counts.
`goblins_shows` lists the newest shows that are not in the chat, and `goblins_present` puts one there with the CEO's own line of up to 240 characters, once per show and within the same limits.
A presented show is a new row that carries the CEO's line, and the original row records which row presented it, so every client reads the same shows in the same order.
A wake that happens for another reason lists at most twelve shows that arrived since the previous wake and are not in the chat, newest first, by number and subject; no shows are listed while Away is on, and those are listed at the first wake after it.

## Verification identity

The workspace fingerprint records actual files, permissions, symlink targets and deletions, including nonignored untracked files. It does not rely on the Git index to represent unstaged edits. It refuses unsupported/incomplete states such as unresolved conflicts rather than issuing a partial receipt.

A gate binds the command and declared external environment digest to the input fingerprint. A zero exit is accepted only when the observed contents still match. Promotion checks the current fingerprint and the recorded commit identity. A commit SHA is never compared directly with a content fingerprint.

Ignored dependencies, external services, credentials and toolchain state are not magically included in a Git-content digest. Repository check policy must declare and verify those inputs. Check execution should use established tools such as native test runners, `just`, Lefthook, or a repository's own scripts.

## MCP, authentication, and browser control

Catalog records contain public configuration and credential references, not resolved secrets. Revision checks prevent stale catalog overwrites. Effective capabilities are registered by server code; a client cannot make an unimplemented transport eligible by adding a capability string.

Each chat receives a private descriptor containing a scoped capability and current controller origin. The provider launches the official-SDK stdio bridge with that descriptor path. It does not receive the controller's global API token or state-directory mount. The bridge rereads the descriptor for each call so a long-lived bridge can use a new port/token after controller restart.

The bridge fixes project identity server-side. It cannot accept `approved:true`, choose another project, or invoke a server outside its assigned scope. Review bridges cannot write context or call external tools. Registered task-worktree lineage can inherit source-project integration authorization only when the durable worktree path and Git common directory match.

The broker records a tool effect intent before calling the remote/stdin server. Exact allowlists and approvals are independent of tool discovery. A changed connection invalidates a pending approval. Tool outcomes are recorded and redacted for known credential values; lost results remain uncertain and do not replay. Catalog changes disconnect old cached peers.

Browser automation uses the configured MCP provider's tools. Preview pages are separate origins, with sandboxed frames and an origin policy derived from enabled registrations. There is no arbitrary web proxy on the authenticated controller origin.

## Resource admission and isolation

Reservations and measured usage answer different questions. Reservations keep the requested job budget within configured capacity. Current host headroom accounts for other applications. The scheduler avoids subtracting a running job's measured memory a second time from its reservation budget.

Admission uses memory, disk, CPU slots, concurrency, and sample freshness. CPU utilization is information, not a promise of idle capacity. Missing/stale measurements block admission. Measurements are scoped to the execution environment, including effective cgroup limits where detected.

Required systemd enforcement wraps the executable submitted to Herdr, not the `hc` transport client. Unique scope names derive from launch identities. Cleanup must be confirmed before a required reservation is released. An exited job and a retained cleanup reservation remain distinct.

Every agent runs in Bubblewrap on Linux unless the owner granted its chat full access, and the engine checks at start that the profile runs.
Probes, sign-ins, login terminals, npm installs and verification gates run in the same profile, with the owner's tool stores mounted read-only, and a sign-in page leaves it only as an https address to a public host handed to the owner's browser.
It mounts only the project and what the engine's own records give for the agent, never a path a request names, with a private HOME. Required sandbox failure has no uncontained fallback. Network sharing needed by model APIs does not enforce a destination allowlist. macOS admission does not claim Linux enforcement.

## Web and terminal boundaries

The loopback API validates Host and Origin. Protected reads/writes use the current controller token.
The page Home is served from carries no credential.
`goblinsd open` and the desktop shell mint a single-use launch code with the token and open Home with it in the address fragment, which no request carries; the page removes it from the address before anything renders and redeems it once at `POST /v2/launch` for the token, which it keeps only in the tab's session storage.
A code is 32 random bytes, lives 60 seconds, is kept by the engine only as its SHA-256, and is refused identically when wrong, used or expired.
A tab without a code or with a refused one shows one screen that says to open Goblins again.
Credentials are not put in URLs other than that fragment, nor in layout storage.

A terminal view obtains a short-lived, single-use attachment ticket through the authenticated API and sends it as a WebSocket subprotocol. The server rechecks terminal identity and forces observation mode when controls are unresolved. Browser render completion returns byte credit. Partial frame writes poison that connection; detach does not kill the terminal and input is not replayed after reconnect.

The native chat stream and terminal bytes are separate data models. Interactive takeover explicitly binds the same provider session to a Herdr terminal and blocks concurrent structured work for that conversation.

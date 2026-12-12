# Running Goblins V2

Goblins runs one Rust controller and serves Home to your browser. Herdr Core owns the persistent terminals and provider processes. Claude Code, Codex, and Pi remain separately installed and authenticated applications. The CLI and Home call the same local API and use the same durable queue.

These instructions target a native local controller on Linux or macOS, or a Linux controller inside WSL2. They do not configure a remote execution node. A browser on another computer does not, by itself, give the controller access to that computer's project files.

## Build and start

Use Rust 1.95 or newer, Git, and the exact pinned Herdr Core 0.1.23 executable. Node.js 24 and npm are needed for the React build. Node may also be required by an installed provider or MCP server; it is not needed to serve the built Home application.

From the repository root:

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

Use the loopback URL printed by the controller. Supply `--listen 127.0.0.1:4729` if you prefer a stable local port. The controller refuses a nonloopback listener. The API token is in the private state directory and is never put into a browser URL.

Keep the executable at a stable path while jobs are running: native turns and scoped MCP bridges invoke that executable. Keep state outside a project checkout so tasks cannot change it through ordinary project edits. The directory is private to the account; an existing state directory must already have private permissions. Use a distinct state directory for a second installation.

The following examples use a shell function to avoid repeating that path:

```sh
goblins() {
  /absolute/path/to/goblinsd --state-dir "$HOME/.local/state/goblins-v2" "$@"
}
```

This function forwards an argument vector. It does not build or evaluate a command string.

## Check the actual runtime

```sh
goblins doctor
goblins resources
```

`doctor` reports the controller version, platform, required Herdr version, actual resource capabilities, catalog revision, and routing decisions for registered projects. It does not send a paid provider request or log into an account. A declared login and a working executable are not evidence that a remote model request will succeed.

`resources` separates measured capacity, job reservations, queue waits, and available enforcement. Measurements describe the operating environment running Goblins. In a Linux guest they do not describe all resources or processes of the outer Windows or Mac host.

## Register a project and inspect it

Registration points at an existing directory; it does not copy, clone, or containerize it.

```sh
goblins project add --id app --name "My application" --cwd /absolute/path/to/app
goblins project list
goblins project files app --prefix src
goblins project file app src/main.rs
goblins project changes app
```

The file APIs enforce the registered project boundary and limit text output. Git-backed changes include the current branch, HEAD, and diff. Detached HEAD is supported for inspection and task worktrees; publication requires an explicitly chosen branch.

To keep a reusable project note, save this as `context.json`:

```json
{
  "id": "development",
  "title": "Development checks",
  "body": "Use cargo test for deterministic checks.\nKeep database migrations backward compatible.\n"
}
```

```sh
goblins project context app put --file context.json
goblins project context app
goblins project context app search "database migrations"
```

An update can include `expected_updated_at_ms` from the existing entry to reject a conflicting edit. Files preserve literal newlines. Any JSON `--file` input can use `-` to read stdin.

## Configure harnesses, authentication, MCP, and browsers

The initial catalog includes native JSON chat and terminal profiles for Claude Code, Codex, and Pi. Missing executables produce routing blockers. Existing login profiles start as `unchecked` and block routing. After completing the provider's login in the execution environment, explicitly set that auth profile's `readiness` to `declared_ready`. Goblins records your declaration; it does not silently claim to have authenticated the provider.

```sh
goblins catalog export --file catalog.json
```

Edit the exported `document`, retaining `revision` and `schema_version`. Import the snapshot when ready:

```sh
goblins catalog import --file catalog.json
```

The import replaces the catalog only if its revision still matches. Another edit requires a new export and reconciliation. Export never overwrites an existing file. A plain `CatalogDocument` can also be imported with an explicit `--expected-revision`; this replaces the entire document, so preserve the entries you need.

Each harness profile selects its executable, protocol, allowed project roots, environment/auth profiles, declared capabilities, optional MCP server IDs, browser profile, and routing rank. Native structured profiles use `json_lines` with empty argument templates. ACP profiles use `acp` with the exact trusted adapter executable and arguments; terminal profiles may also configure custom arguments. In Connections, discover registry entries, configure the installed adapter explicitly, then run ACP connection Doctor to identify local blockers. A configuration-eligible result is not an authenticated provider call. Effective capabilities come from the installed Goblins runtime, so a catalog cannot enable an unimplemented driver merely by declaring one.

An ACP agent from the registry needs no catalog edit: `goblins agent install <id>` installs the version the registry offers and adds its profile.
Each version goes into `agents/<id>/<version>/` under the state directory, and the profile names the absolute program in that folder.
An agent published as an `npx` package needs npm on PATH to install; one published as a binary needs `tar` or `unzip`.
`goblins agent status <id>` shows the agent's state and every version an install was started for.
A newly installed agent is probed, and it gets work only while its last probe passed; its readiness is never declared by hand.
`goblins agent probe <id>` asks the installed agent what it is again, without sending a prompt.
`goblins agent sign-in <id> --method <method>` signs the agent in through a method it advertises.
A terminal method opens the agent's own login as a session you attach to like any other, and the agent is probed again when that session ends.
`goblins agent update <id>` installs the version the registry now offers beside the running one and probes it there.
It takes over once no turn of the agent is queued, running or uncertain; a version that cannot be fetched or fails its probe never takes over, and the agent keeps the version it ran with the reason recorded.
A newer version that refuses a session for want of sign-in does not take over: the agent keeps the version it ran with, and the newer one waits for the owner's sign-in.
`goblins agent list` shows every installed agent with its state, its version and the version the registry offers, and the agents that can be installed.
`goblins agent models <id>` shows the models, modes and effort levels an installed agent reported.
`goblins setup` reports each dependency as found or missing with its version, whether a CEO is assigned and how many projects are registered.
Provider keys and secret variables are kept in the system keyring, or in an owner-only encrypted file in the state folder where no keyring can be reached.
Under WSL, which is how Goblins runs on Windows, they are always kept in that file and the Linux keyring is never opened, so nothing asks for a keyring password when WSL starts, and a move to the system keyring is refused.
A key an earlier version saved in the Linux keyring is not used under WSL: `GET /v2/keys` says so until a secret is saved again, and each such key is entered once more.
The encrypted file's key is a random key stored beside the data in the same owner-only folder, so anyone who can read that folder can read the keys: the same user, an administrator, a backup, or a copy of the WSL disk file.
The encryption protects only against a stray copy of the data file on its own, and it detects tampering.
`goblins key save <provider>` saves a provider key from a terminal without opening Home: it reads the key at a prompt that hides the typing, never from an argument or the environment, refuses to run when its input is not a terminal, and sends it to the running engine's `POST /v2/keys/{provider}`, so it is checked, probed and recorded as in Settings.
It prints whether the key was saved and which agents it signs in, never the key, its length or any part of it, and with no engine running it says so in one line.
A key typed at a terminal can be at most 4094 bytes on Linux, because the terminal cuts a longer line short, and a longer one is refused with nothing saved.
Every command that talks to the running engine, this one included, sends nothing unless `connection.json` is a regular file owned by you with mode 0600, read without following a link, inside a state folder owned by you that nobody else can open.
It then sends the program at the recorded address only a fresh random nonce, on `POST /v2/engine-challenge`, which needs no token, and sends the instance token, or a key, only after that program answers with the HMAC-SHA256, keyed by the token, of a fixed context, the nonce and the address it listens on.
A stale record whose port another program has taken, or a listener that answers wrongly, for another address or with an answer to an older nonce, is told nothing.

For example, save the following as `route.json`:

```json
{
  "project_dir": "/absolute/path/to/app",
  "selection": {"mode": "auto"},
  "required_capabilities": ["structured_chat", "coding"]
}
```

```sh
goblins catalog route --file route.json
```

The result explains why each profile is eligible or blocked. For a fixed choice, use `{"mode":"explicit","profile_id":"codex"}` as the selection.

Credentials belong in the provider's own login storage, a private credential file, or a named environment variable. Catalog secret references name those locations; do not put token values in literal environment entries or command arguments. A secret file must belong to the account and deny group/other access. An `external_login` profile uses the existing provider login and removes competing provider API-key overrides where the runtime knows their names. Marking a login `declared_ready` records your declaration, not a verified remote login check.

Goblins uses the official MCP SDK client over stdio or streamable HTTP.
Each stdio server starts in a fresh working directory under the engine state directory.
If a registered project contains the state directory, Goblins refuses to start any stdio server for that project.
This can happen when you register your entire home folder, so register the repository folder instead.
Use an absolute path for a server script, since relative arguments such as `node server.js` and project-local modules such as `python -m local_module` depend on the working directory.
Use a `{"kind":"project_dir"}` argument to pass the project path explicitly.
A server whose program lives inside a project runs code that goblins can edit.
Even listing tools starts the server, so keep trusted programs outside the project.
Registry imports require a public HTTPS endpoint for remote servers.
To use a local or private HTTP server, add it manually in Connections.

The exact `allowed_tools` list and project scope control what Goblins exposes.
An empty allowlist permits no tool calls.
Tools requiring approval appear in Home's approval flow.
The scoped provider bridge is generated automatically for chats and never receives the global controller token.
Agent browser actions use the configured MCP browser server and its supported tools.

For local-site previews on Linux x86-64 and WSL2, choose Download on the **This computer** card in Setup.
The same press installs Herdr Core when it is missing or out of date and has a pinned download.
The Browser is ready as soon as its files pass verification, even when Herdr Core needs the app to reopen.
Where the sandbox is unavailable, Setup reports that previews are unavailable and offers no browser download.
Setup downloads the pinned Chrome for Testing headless shell into the engine's private `browser` folder and checks its SHA-256 before unpacking.
The archive hash was computed from Google's official Linux x86-64 download when the release was pinned.
Setup reports when the Browser is missing, installing, ready, has a digest mismatch, or cannot start its sandbox.
Install Bubblewrap 0.8 or newer with your system packages if the sandbox is unavailable.
Chromium also needs its distribution's shared libraries and fonts.
A download or integrity failure leaves the Browser off and Setup offers another install.
The engine also refuses to start the browser while its `browser` folder is readable or writable by anyone but your account, and Setup says so in one line.
Bubblewrap grants read-only access to the verified install, system libraries and fonts, and writable access only to a size-capped in-memory profile and scratch folder.
The engine runs at most four project browsers at once, including browsers taking site pictures.
Each project gets its own Chromium process, scratch profile and network namespace with only its own loopback.
Closing the last tab or losing the last viewed site releases that browser once any picture in progress finishes.
If the browser control pipe closes, the engine stops the project sandbox and relay before admitting another project.
It has no route to this computer, the local network, Tailscale, link-local addresses or the internet, so a page cannot connect directly to a host service.
A relay inside the sandbox, started from the engine program itself, listens on that loopback and passes each connection over a private unix socket to the engine's proxy.
Only that project's socket is mounted in the sandbox.
The engine creates the socket with mode 0600 in an owner-only directory with mode 0700.
The proxy resolves no host names and forwards only to the loopback addresses of the running local sites of the project whose view made the request.
The proxy handles up to 32 connections per project.
It checks listener socket identities immediately after an idle period and at most once every 100 milliseconds during a burst.
Connections share a check only if it started after they connected, and the proxy waits for that check before forwarding data.
Closing a tab or detecting a stopped site releases its grants.
The last grant closes open and pending connections, and an idle connection closes after five minutes.
The browser can create only Unix, IPv4 and IPv6 sockets.
A system-call filter blocks debugging, key, kernel-module, mount, namespace creation, io_uring and userfaultfd calls.
The browser cannot gain privileges, and its open files, processes, memory and core dumps are capped.

## Start a structured conversation

Save `chat.json`:

```json
{
  "id": "app-chat",
  "project_id": "app",
  "title": "Application work",
  "selection": {"mode": "explicit", "profile_id": "codex"}
}
```

```sh
goblins chat create --file chat.json
goblins chat send app-chat --turn-id turn-001 --text "Explain the application entry point."
goblins chat events app-chat turn-001 --follow
goblins chat status app-chat
```

For longer text, use `chat send app-chat --turn-id turn-002 --file prompt.txt`. No whitespace is trimmed. A new turn uses the saved provider conversation identity; it does not guess the last conversation in a project. Each chat accepts one active turn at a time.

The event stream contains structured user, assistant, tool-lifecycle, usage, and outcome records. It is separate from a terminal snapshot. `--follow` prints JSON Lines and stops on a terminal or uncertain turn; Ctrl-C only stops following. Use `--after-seq` to continue reading from a known cursor. A `message` event contains authoritative message text; consumers rendering deltas should reconcile it instead of appending the same text twice.

Turn IDs are exact-message idempotency keys. If an HTTP response is lost, retry the same ID with the same text. A different message needs a new ID. A turn with an unknown outcome is not automatically replayed.

```sh
goblins chat cancel app-chat turn-002 --operation-id cancel-turn-002
```

Retain an operation ID when retrying a control request whose response was lost. Cancellation can leave partial edits. A successful provider invocation does not by itself establish verification or delivery.

### When an ACP agent asks first

Each ACP conversation has one permission mode, named as in T3 Code, and the owner alone chooses it.
Supervised, the default, asks before a command and before a file change.
Auto-accept edits asks before a command, and before a file change unless every file it names lies inside the conversation's folder, outside its `.git`, after links are followed and with no `..`.
Full access approves requests automatically except for mode changes and requests that cannot be shown whole.
A complete read, search or thought inside the conversation folder needs no answer.
Plan and review conversations decline everything else.

```sh
curl -X POST -H "X-Goblins-Token: $TOKEN" -H "Origin: http://127.0.0.1:PORT" \
  -d '{"mode": "auto_accept_edits"}' http://127.0.0.1:PORT/v2/chats/app-chat/permission-mode
```

The mode is `supervised`, `auto_accept_edits` or `full_access`, and choosing one also clears what was allowed for the rest of the chat.
To revoke remembered approvals without changing modes, select the current mode and choose Clear approvals in this chat.
That choice appears only when the chat has remembered approvals.
A running turn takes the new mode at its next request.
`full_access` is refused while Away is on and from a paired phone, and no agent bridge tool sets a mode, so an agent never chooses or widens its own.
Away also blocks widening Supervised to Auto-accept edits.
The engine checks Away inside the transaction that changes the mode or grants work outside the sandbox.
An unreadable Away switch blocks mode changes until the owner resets it.
A paired phone can return a chat outside the sandbox to Supervised.
Only the desktop can set Auto-accept edits for such a chat.
A running turn's policy is narrowed before the database changes, so a failure in between leaves the turn asking more, never less.
An agent that asks to change its own mode (`switch_mode`) is always asked, even under Full access.

A request that asks waits in `GET /v2/acp/permissions` as long as its turn runs, across an engine restart, and is never answered by a clock.
It carries the exact command, the folder it runs in, the files it changes and a bounded part of each change.
A request is marked `is_whole: false` and can only be declined when a command, folder or path was too long, too odd or unnamed, a diff was cut, left out or has more parts than a card shows, a path cannot be read, anything was redacted, or a character invisible on screen was found.
An `execute` request that names no command, and a delete or move that names no path, is not whole.
Every card includes the complete sorted JSON input when it can be shown safely within 8 KiB.
Keys, exact numbers, string contents, nulls, array order and nested edits all matter.
An absent input means an empty object.
A duplicate key, a non-object input, raw input larger than 64 KiB or input too large to display makes the card decline-only.
A path under an unrecognized key or more than 64 working folders also prevents approval.
A command at any depth counts as execution, and change content anywhere requires a named file.
Plan declines everything except a pure read inside the conversation folder.
A request to change modes always needs an answer in a writable chat.
If the policy cannot be read, even reads ask in a writable chat.
Invisible characters are shown as `\u{...}` escapes, and a backslash beside one is doubled, so literal text cannot imitate an escape.
Answer it with the index of one option it offers:

```sh
curl -X POST -H "X-Goblins-Token: $TOKEN" -H "Origin: http://127.0.0.1:PORT" \
  -d '{"option_index": 1, "scope": "chat"}' \
  http://127.0.0.1:PORT/v2/chats/app-chat/turns/turn-001/permissions/REQUEST_ID
```

`scope` is `once` by default.
`chat` allows that one operation for the rest of the conversation, and only when it was shown whole.
A single digest covers the kind, the conversation folder, the complete input, the displayed changes and the resolved paths in order.
Different arguments, a reversed move, a changed edit or a link pointing somewhere new asks again.
A path outside the conversation folder, through a parent directory or inside the project's Git metadata cannot receive a chat grant.
A fetch is never allowed ahead of time.
A conversation keeps at most 64 allowed operations, and at most 512 KiB of them, so its policy file always fits; choosing a mode clears them.
If a turn's policy file cannot be read anyway, its journal says so in one line and every request asks.
The answer and its grant are written in one transaction, so a grant that cannot be kept leaves no answer and no recorded decider, and the request waits.
If the answer file then cannot be written, a retry replaces what the first attempt granted, so a retry that declines leaves no grant behind.
A paired phone cannot answer a request in a conversation that works outside the sandbox.
While Away holds a request, an answer to it is refused even by a caller that knows its ID.
The agent is always given its own single-use option, never one that saves its own consent, and it then runs the command itself; a decline reaches it as its reject option.
A request from a conversation working outside the sandbox is a card like any other.

### Take over the same native conversation

After a structured invocation has ended and released its resource reservation:

```sh
goblins chat takeover app-chat --operation-id manual-001
goblins chat takeovers app-chat
```

The response contains a Herdr `session_id`. Home's **Take over** action opens that session in the existing terminal tile. Claude and Codex resume the confirmed conversation ID; Pi opens the same dedicated session file. The provider receives the chat's frozen model, environment, auth references, MCP bridge, resource request, sandbox, and timeout. Goblins never sends an invented prompt to the interactive application.

A pending or running takeover blocks further structured turns, including during a controller restart. Reusing `manual-001` returns the same invocation. Close the provider normally, or cancel explicitly:

```sh
goblins chat cancel-takeover app-chat manual-001 --operation-id stop-manual-001
goblins chat send app-chat --turn-id turn-003 --text "Continue after my interactive changes."
```

Closing the terminal tile only detaches; it does not end the provider. A missing receipt, unknown exit, or unresolved session operation remains visible and blocks continuation. Interactive output is terminal content, not a fabricated structured chat transcript. The handoff remains bound to its original provider session; manually switching or forking conversations inside the provider does not retarget Goblins. Restricted review conversations cannot enter interactive mode because that could weaken their native configuration restrictions. A task interrupted by manual takeover requires an explicit task resume and fresh verification.

## Run an autonomous development task

A task creates an isolated managed worktree and runs Plan, Implement, deterministic Verify, bounded Repair when needed, and an independent Review. The reviewer gets a separate conversation.
Reaching `ready` requires fresh deterministic evidence, the project's rules passing on the verified content and an approved structured review; it does not commit, push, merge, or deploy.
A task whose reviewer or adversary runs on the same harness, executable, agent arguments and model as its implementer is refused when it is created, and a profile that names no model counts as the same as any model on that agent, since the agent's default may be that model.
After the review approves, the task runs the further stages its checking tier requires, each in a new read-only conversation from the reviewer's template, except the adversarial test, which runs on the dispatch policy's escalation lane when the reviewer is chosen automatically, in this order: a product test for Deep and Critical, then a security review and an adversarial test for Critical.
Each of them ends in the same JSON verdict as the review and is bound to the same fresh gate receipt; a stage that requests changes sends its findings to a repair, and every stage runs again after the repair's verification.
A stage that refuses the same verified candidate twice, or reports the same finding on lines the repair left unchanged, stops the task instead of sending another repair.
The finding match reads the reported lines, so a repair can dodge it by editing around those lines or rewording the finding; the tier's total and per-failure repair budgets still bound the task either way.
When the base commit's `.goblins/rules.json` names no product folders, the task records its product test as skipped with the reason `no built product to test` when it is created, and the quest shows that reason beside its tier.
The review and the adversarial test still run, and nothing reaches the repair budget.
The base commit decides this, and a change to the product folders in a worktree needs the owner's decision, so an implementer cannot skip the product test by editing the declaration.
The product tester has no access to the source or diff and uses `goblins_product` to run a program from the snapshot sealed by the gate.
Each attachment in an approval names the run's `receipt_id` and a short `name`.
The engine checks the receipt against the tester's chat, the project, the current gate and the snapshot digest.
For terminal evidence, copy one complete `output` or `stderr` stream into `text`, including trailing newlines.
The engine compares the SHA-256 of that text with the recorded stream digests.
Each stream can use up to 48 KiB after JSON escaping, and the entire verdict must fit in 64 KiB.
For a picture, use `goblins_computer` in the same chat to capture the quest's screen after the cited run finishes and put the picture's SHA-256 in `picture`.
The check keeps each attachment's name and digest.
An approval needs at least one attachment or the test counts as not run and the task stops for inspection.
An approval must also cite a run that exited 0 and carry the output that run printed as `text`, and a picture counts only beside such a text attachment.
A chat has one run at a time, with four in all across the engine.
Each run has no network and a read-only root, and `/tmp`, `/run` and `/dev/shm` hold 64 MiB each.
It cannot create a user namespace, and one process gets at most 4 GiB of address space, 256 open files and files of 64 MiB, with 64 processes in all.
Where the engine's user has a systemd user manager with delegated controllers, each run also has its own scope with 1 GiB of memory, no swap and 64 tasks, so a run that goes past it is killed and reports exit code 137.
On a machine without one, the mounts and limits still apply but nothing caps the run's total memory: the run is recorded with `memory_capped` false and the product test in the Checks section says memory was not capped by a cgroup on this machine.
The controller looks for the user manager once, when it starts, and uses its `systemd-run` only when only root can change that file.
It also starts the product sandbox once at startup, and where that fails, such as with Bubblewrap older than 0.8 or a setuid one, product runs are refused with the reason.
A later run whose sandbox or scope does not start is answered as an error, not as the product's exit code, and is not recorded as memory capped.
An engine running as root refuses product runs unless that scope is available, because the process limit does not bind root.

This example shows both forms for a program that prints `fixture ok` and a newline.
Replace `RUN_ID` and `PICTURE_SHA256` with the values returned by the tools.

```json
{
  "verdict": "approved",
  "summary": "The program printed its status and opened the results screen.",
  "findings": [],
  "attachments": [
    {"receipt_id": "RUN_ID", "name": "Status", "text": "fixture ok\n"},
    {"receipt_id": "RUN_ID", "name": "Results", "picture": "PICTURE_SHA256"}
  ]
}
```

For the Standard, Deep and Critical tiers the plan prompt asks the planner to end the plan with a line `Acceptance checks:` and one `- ` line per check below it: three to five for Standard and at least three for Deep and Critical.
The plan stage reports them as the check `tier:acceptance-first`, passed when the count is what the tier asks for, failed when it is not, and not run when the plan wrote none; the task goes on to implementation either way.

A project keeps its rules in `.goblins/rules.json` in its repository, as `{"rules": [...], "risk_paths": [...], "features": {...}}`.
Each rule has an `id`, a `name` and a `kind`: `forbidden_text` with `text`, `paths` and `except`; `count_down` with `text`, `paths`, `except` and `counts` per file; or `fixed_files` with `files`.
A rule's `paths`, `except` and `files` may name `feature:<name>` from `features`, and an empty `paths` covers the whole repository.
The rules are read at the task's base commit and checked only over the files changed since it.
A rules file at the base that cannot be read or parsed fails the check with a finding, for a repair or the owner to deal with.
A rule's `text` is matched byte for byte, so a `\n` in a rule never matches a carriage return and line feed pair.
A changed file over 8 MiB (8388608 bytes) is not read, and fails every rule that would read it with a finding that names the file and the limit.
One check reads at most 64 MiB (67108864 bytes) of changed files in all, and a file past that total fails the same way.
A nested Git repository in the worktree fails the check with a finding that names its folder; remove the folder or its `.git`.
Git-ignored files are not checked, because delivery stages with `git add --all`, which never includes them.
The engine's status and diff ignore submodules, so it never runs Git inside a folder an agent could replace with its own repository.
A risk path, feature path or claim written as a bare folder covers the files under it.
In a path pattern, `*` and `?` stay within one folder name and `**` crosses folders only as a whole segment; a pattern holds at most four `**` segments and eight other wildcards.
Rule matching runs off the engine's request workers with a bound on its work, and a check that reaches the bound fails with a finding instead of running on.
Findings print paths, names and rule text quoted and escaped, cut at 200 characters.
A task may lower a count, add a rule or add a path to a feature in its own edit of the file; raising a count, removing or changing a rule, adding an exception, releasing a fixed file, or removing a risk path, a feature or a feature's path fails until the owner records a decision with `POST /v2/projects/{id}/rules/decisions` and `{"sha256": "<digest named by the failed check>"}`.
A fixed file changes only under such a decision for that file.
The failed check carries each digest the owner would approve in `evidence.decisions_needed`, as `{kind, path, sha256}` with `kind` either `rules_file` or `fixed_file`, so a screen reads it from that field and never from a finding's text.
The digest covers whether the subject is the rules file or a fixed file, its path, its blob at the base, whether it is deleted or present with which file mode, and its new content, so a decision never approves another file, a deletion, a mode change, or the same edit against another base.
An owner's decision stands for the project, so the same base and content is approved for any quest.
That route takes the owner's instance token like every other owner route, and no agent bridge tool reaches it.
Until the owner session lands, an owner decision is only as strong as the instance token.
`POST /v2/projects/{id}/merge` refuses the checkout of a Critical task, or of a task with no recorded tier, with 409 until the owner records on that route the digest the refusal names, which covers the source project, the task, the gate and the exact head, so a new commit needs a new decision.
The task is found by its worktree project id or by its worktree path, so a worktree registered under another id is still stopped, and Away changes nothing about it.

### Land a ready task

`POST /v2/tasks/{id}/land` with `{"id": "<landing id>"}` puts a ready task on its project's merge train, and the assigned CEO does the same with the bridge tool `goblins_land`, giving the evidence it lands on.
Goblins refuses, with 409 and the reason, a task that is not `ready`, whose worktree is gone, that has already landed, whose verification receipt is stale, or that has a required check that has not passed: on the plan stage and on every stage from the last verification on, each check must be `passed`, so a plan that wrote no acceptance checks keeps a Standard task from landing.
The acceptance check `tier:acceptance-first` passes only once the latest independent review after the last verification answered every acceptance check the plan wrote as met, each with what its answer rests on; an unanswered check leaves it `not_run` and an unmet one makes it `failed`.
Every tier rides the merge train; a Critical task, and a task with no recorded tier, merges only on the owner's decision for its exact head.
While Away is on, the CEO's landing records its decision, with the subject `{kind: "landing", task_id}` and its evidence, in the same transaction as the entry; `goblins_away_decide` refuses that subject, so no other path decides a landing.
An unreadable Away switch refuses every landing.
The owner's landing route and the removal of a merge train entry are steps only the owner takes, so while Away is on or its switch cannot be read both are refused, and the owner turns Away off first.
The landing id is the entry's id: repeating the same call returns the same entry, and an id that already lands another task is refused.
Each controller tick starts the first queued entry of a project when the project has no active entry, and drives it one step: commit the verified fingerprint on the branch `goblins/<task id>`, update it with the default branch, run the task's gate again on the new head, ship a pull request that is not a draft, merge it with the exact head, and read the merge status while a merge queue holds it.
The update fetches the default branch that `origin` names; when the head already holds its tip, nothing changes, and otherwise the tip is merged into the task's worktree, which makes a new head that is verified and shipped again while the agent stages are not run again.
Verification on the train runs the task's gate and checks the project's rules with that tip as the base, and a raise of the tier it finds is recorded on the task.
A conflict, a gate that fails or a rule that fails on the train fails the entry and returns the task to its worker through a repair, with the conflict or the failure as its feedback; entries behind it carry on with the tip without it.
A conflicted merge stays in the worktree with its conflict markers, so the worker resolves them and the merge completes when the task lands again; landing it again is refused, naming the files, while a changed file still holds a line that opens and one that closes a conflict marker.
Before an entry ships, and so before the forge is asked to merge, the train also returns the task to its worker, naming the files, when a file that a merge commit on the task's branch changed against that merge's first parent still holds such lines, so a merge committed with its markers never lands.
A marker is as long as the default branch's `conflict-marker-size` attribute says for that file, seven characters when it says nothing, and lines the default branch's own version of the file already holds are not counted.
The engine's merge into a task worktree reads its attributes from the default branch's tip, never from the worktree, with hooks, file monitors, rerere and submodule recursion off and ignored files never overwritten, so nothing a goblin left in the worktree runs or is lost.
Right before it merges, the train fetches again, and a tip that moved sends the entry back to its update.
The update holds the task's own lock from its idle check to the end of the merge and runs only while the task is ready, so no stage of the task starts in the worktree while the default branch merges into it.
The pull request's title, the squash commit's subject and its body are the engine's own text: the task title's first line and the task's instruction, with hidden characters removed, every mention and issue reference broken and clipped to what the host accepts, so no commit message a goblin wrote on the branch reaches the default branch.
Every step uses an operation id made from the entry id (`<id>-commit`, `<id>-update-<n>` for the entry's n-th update, `<id>-verify`, `<id>-ship`, `<id>-merge`, with a suffix `-<round>` once an update made a new head), so a restart repeats a lookup and never a push or a merge.
A step that reports an unconfirmed outcome makes the entry `uncertain`; it keeps its project's train stopped and is never retried until the owner inspects it and removes it with `POST /v2/merge-train/{id}/remove`.
A step whose call fails before it acts, such as a host that does not answer or a worktree that is briefly busy, is tried again on the next tick, and the entry keeps the error in `note`, with every hidden character removed before it is clipped to 1024 bytes; such an error never fails the entry, and one project's errors never hold another project's train.
Each step records its `deadline_ms`: an hour for the commit, ship and merge steps, twelve hours for verification and a day in a host's merge queue; an entry still in that step past its deadline becomes `uncertain`.
The owner removes a queued, verifying, merge-queued, uncertain or parked entry; an entry in its commit, ship or merge step cannot be removed, since that step may be acting.
Removing a merge-queued or uncertain entry whose push or merge record may have taken effect says so in the entry's reason and in the reply, and that entry stays in the train's list and under what the Away report says needs the owner until the task lands again, so a pull request that merged later is never hidden.
A failed step makes the entry `failed` and frees the train, and the task keeps its work.
It can be landed again with a new landing id: when the failed or removed landing had committed, the new one resumes from that commit, as long as the worktree still holds exactly that commit and content, and verifies it again before it ships.
While a merge of the task's pull request may have happened, only the owner lands it again.
After the train has returned a task to its worker or the owner has removed it three times, only the owner lands it again.
After five of a task's landings failed without returning it to its worker, such as a Git failure of the update, a commit or ship that failed, or a verification on another head, only the owner lands it again too; a failed landing stored before the engine recorded whether it returned the task counts as a return.
Only a real conflict, a path the default branch adds over a file the worktree does not track, or Git's own refusal to overwrite untracked files returns a task to its worker; any other Git failure of the update, such as a lock file or an option an old Git does not know, fails the entry for the owner and returns nothing.
Goblins refuses to start on a Git older than 2.40, which the train needs to read a merge's attributes from the default branch.
The CEO also never lands a task whose change touches an input of its gate that no fixed-files rule of the project covers, whether the file is tracked, untracked or ignored: every file the gate command names, by a relative path or an absolute one inside the worktree or the source checkout, alone or as `--flag=path`; every file under a folder the gate command names, other than the whole worktree; everything under a `.cargo` folder at any depth; and every build manifest, such as `Cargo.toml`, `package.json`, `.npmrc` or `Makefile`, and every test runner configuration, `pytest.ini`, `tox.ini`, `conftest.py`, `jest.config.*`, `vitest.config.*`, `vite.config.*` and `playwright.config.*`, at any depth.
Still not counted: the files those load in turn, a build script with a name other than `build.rs`, programs found through `PATH` such as those in `node_modules/.bin`, and ignored files inside `node_modules`; a project that needs them covered names them in a fixed-files rule.
The CEO's landing decision carries, after its evidence, the task's checking tier, its verification receipt, head and worktree fingerprint, and it is recorded while Away is turning off too.
Landing ends are kept until the CEO was woken for them and a thousand newer ones exist; older ones are pruned on the tick.
A head the owner has not approved parks the entry as `awaiting_owner` and frees the train, and the refusal names the decision digest to record with `POST /v2/projects/{id}/rules/decisions`.
The entry takes its place in the train again only once that decision for its exact head is recorded; an update with a newer tip makes a new head, so his approval is asked again for it while the reviews are not repeated.
`POST /v2/projects/{id}/merge-train/hold` with `{"reason": "..."}` holds the project's train and `POST /v2/projects/{id}/merge-train/release` releases it; both are owner routes and no bridge tool reaches them.
A hold's reason is one line of 1 to 1024 bytes with no control, hidden or direction characters, and any other reason is refused with 400.
While a project is held, nothing in its train merges, and `POST /v2/projects/{id}/merge` refuses with 409 for its task worktrees; entries prepare up to their merge and wait there, and the release lets them merge in their order.
Landing never removes the task's worktree: the entry ends as `landed` and the worktree stays until the owner removes it himself.
`GET /v2/merge-train/{id}` returns the entry, and every entry that lands, fails, parks, becomes uncertain or is removed wakes the CEO once.
`GET /v2/merge-train?project=<id>` lists the project's train: its first hundred entries that have not ended, with `open_not_listed` saying how many more there are, its twenty latest ended ones and every removed entry that may have merged, each with its state, reason, last error and deadline.
Each listed title is clipped to 256 bytes and each reason and last error to 1024, with hidden characters removed.
An entry's reason and the feedback it returns to a worker are cleaned of hidden characters and clipped when they are stored, so the entry, the CEO's wake and the worker's repair all read the same clean text.
The Away return report lists, under what needs the owner, every entry that is uncertain or parked and every failed entry that is its task's latest landing.
It lists uncertain, parked and possibly merged removed entries first and then failures newest first, at most 64 in all, and a note says how many more need the owner.
`GET /v2/tasks/{id}/checks` returns the task's checking tier and, for each stage, the checks the engine ran there with who ran them and their receipt, and every check the tier requires that the engine does not run yet as `not_run`.
The stage kinds are `plan`, `implement`, `verify`, `repair`, `review`, `product_test`, `security_review` and `adversarial_test`.
A task created before checking tiers answers with a `null` tier and a `tier_note` saying that no tier was recorded.
Check ids carry their source as a prefix (`gate:`, `rule:`, `engine:`, `tier:` or `review:`), so a rule can never take a gate's id, and the rows of every receipt are kept, so a repaired step shows each attempt.
A check names a `commit` only when the checked worktree was clean at that commit.
Task stages are not asked to commit, and sandboxed stages cannot write the shared Git directory or the worktree's `.git` file, so a check of uncommitted work carries no commit.
The engine reads a worktree's repository configuration only from the Git directory it recorded when it created the worktree, so a `.git` an agent puts in the worktree is never used, and the owner's own global configuration still applies.
`GET /v2/projects/{id}/rules` lists each rule of the project's checkout with the count its record allows now and in the previous version of the file, and `previous_count` is `null` when the rule did not exist before or the previous version cannot be read.

Save `task.json`, replacing the instruction and repository command:

```json
{
  "id": "fix-parser",
  "project_id": "app",
  "title": "Handle empty parser input",
  "instruction": "Handle empty input without panicking. Add a regression test and keep the public API unchanged.",
  "base": "HEAD",
  "worker": {
    "selection": {"mode": "explicit", "profile_id": "codex"}
  },
  "reviewer": {
    "selection": {"mode": "explicit", "profile_id": "codex"}
  },
  "gate": {
    "argv": ["cargo", "test", "--locked"],
    "environment_digest": "rust-toolchain-and-lockfiles-v1"
  },
  "repair_budget": {"per_signature": 3, "total": 3}
}
```

```sh
goblins task submit --file task.json
goblins task list
goblins task status fix-parser
```

Using the same provider for worker and reviewer still uses separate conversations, but the reviewer must differ from the implementer in harness, executable, agent arguments or model. Choose another eligible profile for cross-provider review. The coordinator enables restricted review switches: Codex uses native read-only execution; Claude and Pi require the Linux read-only filesystem profile. They need provider versions that implement the configured switches. A Mac-only installation can use native Codex review or a Linux environment for the required Bubblewrap profiles; Goblins does not pretend that macOS provides Bubblewrap.

The task status identifies its managed worktree, its separately registered worktree project ID, each stage, repair counts, the final gate, and any uncertainty.
It also carries `checking`, the tier with its reasons and every later raise, and, before the first stage starts, `next_stage`. While the current stage waits for capacity, `waiting_reason` repeats what admission recorded for its queued session. Use that worktree project ID for inspection, commit, gates, and publication. Your source project remains the source of the task's integration authorization.

```sh
goblins task cancel fix-parser
goblins task cleanup fix-parser
```

Cleanup is an explicit action and waits for owned processes and uncertain operations to be resolved. Retained worktrees give you a chance to inspect or publish the result. Task cancellation does not assert that earlier remote effects were undone.
Removing a worktree deletes the files Git ignores in it, such as a local environment file or a local database, and Goblins keeps no backup of them.
So cleanup, `goblins task cleanup` and `POST /v2/projects/{id}/worktrees/{worktree}/remove` refuse with 409 while such files exist, naming some of them, with hidden characters removed from each name, and the worktree id.
Removal reads the Away switch and records the removal in one store transaction, refusing while Away is on or unreadable; Git then removes the worktree outside that transaction, so Away turned on after it does not stop a removal already recorded.
Removal goes ahead only when the owner confirms it for that worktree, with `goblins task cleanup fix-parser --discard-ignored <worktree id>` or `?discard_ignored=<worktree id>` on either route.

A task in `needs_attention` can be resumed with `task resume fix-parser` after resolving its blocker. The default starts fresh verification and retains the existing repair budget. For a specific repair, use `--file resume.json` with `{"instruction":"Your precise follow-up","reset_repair_budget":false}`. Resetting the budget requires explicit `true`; lifetime repair counts remain recorded. Uncertain or still-active child work must be reconciled before resume.
A task that stopped because its tier's automatic repairs are all used also raises a Command Center card in `GET /v2/cards`, of kind `budget_spent`, until it resumes or is cancelled.
The card says which tier ran out and how many repairs were used, and opens the quest.
The engine names no other choice for a spent budget, so the card offers none.

A task that is `ready` and has not landed takes more work as a follow-up, through a portfolio plan node that names it in `follows`.
The follow-up is one more turn in the conversation that last wrote in the task's worktree, so the agent keeps its context, and verification and an independent review in a new conversation run again before the task is `ready`.
The task status lists the applied follow-ups in `follow_ups`, and a follow-up keeps the task's existing repair budget.
See [Follow-ups to held work](portfolio-and-mobile.md#follow-ups-to-held-work).

## Verification and explicit publication

For an existing project or a task worktree project, save `gate.json`:

```json
{
  "id": "verify-001",
  "argv": ["cargo", "test", "--locked"],
  "environment_digest": "rust-toolchain-and-lockfiles-v1"
}
```

```sh
goblins gate run app --file gate.json
goblins gate status app verify-001
```

Choose the repository's actual command: `just verify`, `lefthook run verify`, a native test runner, or another exact argv. Goblins does not infer all CI requirements from the project. Include toolchain/configuration inputs outside Git in your chosen `environment_digest`.

A passing receipt covers the actual tracked and nonignored untracked content plus the observed HEAD. Edits or a new commit invalidate it. To stop a running gate, use `gate cancel app verify-001 --operation-id cancel-check-001`.

Publication commands require explicit JSON requests. The ordinary sequence is:

1. Inspect the ready worktree and its `verified_fingerprint`.
2. `ship commit <worktree-project> --file commit.json`, with `operation_id`, a task `branch`, the exact `message`, and `expected_fingerprint`.
3. Run a new gate after the commit, because HEAD changed.
4. `ship create <worktree-project> --file ship.json`, with `operation_id`, the fresh `gate_id`, PR `title`, `body`, and `draft` (default true).
5. Optionally `ship merge <worktree-project> --file merge.json`, with `operation_id`, `ship_operation_id`, `gate_id`, `expected_head`, `auto:false`, and an explicit `ready` choice. `ready:true` authorizes marking a draft ready. Persistent `auto:true` is rejected before effects: evidence for an exact verified head cannot authorize later commits. A repository's required merge queue may accept the request without reporting an observed merge; inspect the receipt.

`ship commit-status`, `ship status`, and `ship merge-status` take the project and operation ID. These operations preserve durable intent, verify the current ownership/freshness, and report uncertainty instead of silently repeating a potentially completed effect. Merge checks the exact PR head and uses the normal GitHub CLI path; it does not bypass repository protections. GitHub authentication and required checks must already be configured. No real GitHub writes are part of the automated fixture tests.

## Terminals and command graphs

For an interactive shell, build tool, or generic terminal harness:

```sh
goblins session start --id local-shell --cwd /absolute/path/to/app -- /bin/bash
goblins session read local-shell
goblins session events local-shell
```

Home's terminal tile attaches through Herdr's framed byte protocol. Closing a tile detaches the viewer. It does not kill the session. Terminal text is never substituted for a structured assistant transcript.

A command the owner types after `!` in a conversation's composer goes to `POST /v2/chats/{id}/commands` with a body `{"id": "<operation id>", "command": "<text>"}`.
The engine records it first, then starts `bash -lc` with it in the conversation's folder under the conversation's sandbox: the folder writable for a Standard conversation, read-only for Plan or review, the conversation's network setting, and a home of its own under `commands/<chat instance>/home` in the state folder.
A conversation working outside the sandbox runs it outside too, under the owner's live grant.
The command never reaches the agent.
Sending the same ID again finds the same session, and the same ID with another command is refused.
A command that holds what looks like a credential is refused with a line that points to Settings' environment variables, and is not recorded.
The check is the one the engine already uses for credential-shaped text: private key markers, forge and provider tokens, signed tokens, access key IDs and a password inside an address.
It does not catch a secret in another shape.
A paired phone can send a command only to a conversation that works inside the sandbox, and a stored command started outside the sandbox needs its grant to be live again when its ID is sent a second time.
`POST /v2/sessions`, which takes a command and folder as given, is refused to a phone, so a phone cannot start a process of its own choosing.
A phone can send, queue or steer messages and read turn output only in sandboxed conversations.
A phone can read or stream output, type into a session or attach a terminal only when the frozen session launch matches a sandboxed command or turn.
A conflicting start with the same ID gives no access.

`workflow submit --id checks --file examples/workflow.json` stores a dependency graph of sessions and explicit approvals.
The controller no longer advances workflow graphs, so a stored graph does not start or continue its nodes, and every workflow reply carries `"scheduler": "stopped"`.
Use `task` or a portfolio plan to run work; they are the single orchestration path.
`workflow --help` still lists status, cancellation, and node approval for graphs that are already stored.

## Linux resource limits and filesystem isolation

Job resource requests default to admission reservations. To require OS limits, set `resources.enforcement` to `required`; the job must enter a supported systemd user scope. The controller checks delegated controllers and rejects unsupported required enforcement. A pending resource wait consumes no provider invocation. An uncertain job keeps its reservation until its lifetime is reconciled.

Every chat and task agent runs in the Bubblewrap profile unless the owner let its chat work outside the sandbox.
The `sandbox` option has a `mode` and a `network`.
The mode is `project_readonly` for Plan, `project_write` for Standard, which is the default, or `outside_sandbox`.
Whether the agent asks before it acts is the separate permission mode, so Full access means only that it never asks.
A Plan conversation's bridge token is read-only: it is made read-only for a `project_readonly` conversation and narrows at once if its conversation becomes one.
`outside_sandbox` runs the agent with the owner's account and needs the owner's grant, made with `POST /v2/chats/{id}/outside-sandbox` and a body `{"cwd": "<folder>"}` before the chat is created.
A grant covers exactly one chat and the folder it names: the chat created next under that ID takes it for its own instance, so a chat created again under the same ID, or one in another folder, does not inherit it.
A grant ends eight hours after it was made; after that every turn and takeover of the chat is refused until the owner grants it again, and a grant is deleted with its chat.
That route takes only the instance token, is refused while Away is on and to a paired phone, and has no agent bridge tool, so a task stage or a CEO plan cannot leave the sandbox.
`project_write` and `project_readonly` require Bubblewrap and supported Linux user namespaces.
A request cannot name mounts.
The engine mounts only what its own records give for the agent: the project or worktree in the chosen mode, an installed agent's writable home under `agents/<id>/home/default` in the state folder, and read-only the agent's version folder, the chat's bridge folder and, for a managed worktree, the Git common folder.
A project inside or around the Goblins state folder is refused, apart from the engine's own worktrees, and so is any other path inside the state folder, `secrets` included.
Whole-root and whole-home mounts are refused.
The project's `.git` is read-only inside the sandbox, so a goblin cannot commit in a registered project directly; the engine commits for it in a managed worktree.
Inside the sandbox `HOME` is the agent's own home, and the owner's `XDG_*` folders and session bus address are not passed on.
An interactive takeover and a sign-in terminal run the sandboxed program in the terminal's own session, so Ctrl+C, Ctrl+\ and a window resize reach it as they would outside: Bubblewrap and its launcher ignore Ctrl+C and Ctrl+\, and the program gets them back through `/usr/bin/env --default-signal`, which needs GNU coreutils 8.31 or later.
Because these two kinds of launch keep the terminal, Bubblewrap loads a seccomp filter for them that refuses the `TIOCSTI` and `TIOCLINUX` ioctls, so the program cannot type into your terminal even where the kernel still allows it.
On a processor other than x86_64 and aarch64 such a session is refused, and every other launch runs in a session of its own.
A verification gate runs in the same profile with the same tool stores: its worktree writable, the worktree's `.git` and the Git common folder read-only, and a home of its own under `gates/<project>/home` in the state folder for build caches.
A gate starts from an empty environment plus the base list, without proxy settings, because its command is stored with the session.

At start the engine runs the profile once on `/bin/true`.
If Bubblewrap is missing, cannot create its namespaces, lives where your account could replace it, or a session bus listens on an abstract or network socket that a sandboxed agent could reach, `GET /v2/agents` shows every agent as not ready with that one reason and one step under `sandbox`, routing refuses them, and no probe, sign-in or install starts.
The engine looks for such a bus in its own `DBUS_SESSION_BUS_ADDRESS` and among the abstract sockets in `/proc/net/unix` whose name contains `dbus`; a bus under another name is not found.
The Bubblewrap it found at start is used for every launch only because it and every folder above it belong to root and nobody else can write them.
On macOS the same field says the sandbox is unavailable because the sandbox for macOS is not built yet, with the step to let a chat work outside the sandbox or run Goblins on Linux or in WSL: every agent shows as not ready, routing refuses them, no probe, sign-in, install, gate, takeover or sandboxed chat starts, and only a chat under your recorded grant to work outside the sandbox runs, with your account's access.

Probes, agent sign-ins and terminal logins run in the same profile, with the agent's own home as `HOME` and working folder and its version folder read-only.
An npm install runs in the profile too, with only its staging folder writable and a throwaway `HOME`, so npm sees neither your `~/.npmrc` nor your npm cache.
npm must therefore live under `/usr`, `/usr/local` or a tool store such as `~/.nvm/versions`.
An agent that opens a sign-in page calls `xdg-open` or `$BROWSER`, which inside the sandbox is `goblinsd internal-open-link`.
It accepts only an https address to a public host and leaves it for your browser; any other address, such as `file:`, `http:`, `javascript:` or a loopback host, is refused and the agent sees the open fail.
`GET /v2/agents/{id}/sign-in-link` returns the newest address the agent handed out since its last sign-in started.
While that agent's login terminal is open, the first run and Settings show the address's host in plain text beside Open and Copy; Open opens it in a new browser tab only when pressed, and only an https address is offered.
The desktop app refuses new windows, so there Open does nothing today and Copy puts the address on the clipboard for your browser.

### Provider logins

Each installed agent keeps its logins in its own home, so the owner signs each agent in once more after the sandbox is turned on; a login made outside the sandbox is not copied into that home and is not visible there, and no request can mount a login folder into it.
The system keyring is out of reach too, because the session bus socket under `/run/user` is hidden.
Authenticate inside the Linux environment you intend to run; a Mac Keychain login is not a portable Linux credential file.

### Toolchains under your home

The owner's home is not visible in the sandbox; only the tool stores are, read-only, at the same paths, in every chat, probe, sign-in, install and gate.
The list starts from `crates/goblins-core/catalog/tool-stores.json`: `~/.rustup` (as `RUSTUP_HOME`), `~/.cargo/bin`, `~/.nvm/versions`, `~/.volta`, `~/.local/share/fnm`, `~/.local/share/pnpm`, `/usr/local/go`, `~/go/bin`, `~/.local/share/uv/python` and `~/.pyenv`, each mounted only when it exists.
Only the named folder is mounted, never its parent: `~/.cargo` stays out, so `~/.cargo/credentials.toml` is not visible, and `~/.local/bin` with your own scripts stays out.
A global `npmrc` inside an nvm or fnm Node version is covered with an empty file.
Each store's `bin` folders go first on `PATH` inside the sandbox, and its home variable, such as `RUSTUP_HOME`, points at the mounted folder.
Writable caches stay in the agent's own home, because `HOME` is that home: `~/.cargo` there holds the registry and Git checkouts, `~/.npm` the npm cache.
`GET /v2/tool-stores` lists the effective stores with their source and whether they exist.
`POST /v2/tool-stores` with `{"path": "<folder>"}` adds a folder of your own, or brings back a catalog store you removed, and `POST /v2/tool-stores/remove` with the same body removes one.
Both need the instance token, no agent bridge tool can call them, and while Away mode is on they are refused as steps only you take.
A tool store must lie inside your home, `/opt` or `/usr/local`, and is refused when it or the folder a link leads to is your home or holds it, lies in `/proc`, `/sys`, `/dev`, `/run`, `/etc`, `/var` or `/mnt`, is `/home`, holds or lies inside the state folder or a registered project, or holds or lies inside a credentials location such as `~/.ssh`, `~/.aws`, `~/.config/gh`, `~/.npmrc` or `~/.cargo/credentials.toml`.
There are at most 32 stores, each path at most 1024 bytes, and a folder of your own named `bin` also goes on `PATH`.
At each launch a store's path is resolved once and the folder it then leads to is mounted at its own path, so a link changed afterwards cannot move the mount.
A catalog store that a link has turned into such a folder makes every launch fail with that reason until you remove it.
nvm, pyenv and fnm choose a version per shell: the sandbox keeps the engine's own `PATH` after the stores, so the Node or Python version the engine was started with is the one a goblin gets, and the uv binary itself, usually in `~/.local/bin`, is not a store.
Toolchains under `/usr` and `/usr/local` work as before, and `/etc/alternatives` is mounted so that `cc` resolves.

The default sandbox network is `shared`, which allows model requests and the scoped local MCP bridge. It is a filesystem boundary, not a network firewall.
With it a sandboxed agent still reaches every host abstract socket, such as an X11 display's or systemd's, every loopback service, the engine's port included, the local network and cloud metadata addresses.
The profile has no seccomp filter, so an agent can create nested user namespaces and make every system call its account can.
One agent's home is shared by all its chats, so a configuration it writes there in one project is read in the next, and agent homes have no disk quota yet. `disabled` creates a network namespace and is incompatible with the current local MCP bridge. Review tool restrictions also do not guarantee that every possible remote mutation is prevented; managed provider settings and network authorization are distinct concerns. See [structured harness behavior](harness-protocols.md).

On WSL2, put state, repositories, and worktrees in the Linux filesystem, such as `~/projects`, for native filesystem behavior. Check actual systemd/controller/namespace capabilities with the running environment. A Windows path mounted under `/mnt` is not automatically shared into a Bubblewrap job.

## Optional Linux user service

The template at `deploy/systemd/goblinsd.service` expects:

| Item | Template location |
| --- | --- |
| Goblins executable | `~/.local/bin/goblinsd` |
| Pinned Herdr executable | `~/.local/bin/hc` |
| Built Home files | `~/.local/share/goblins-v2/web` |
| Private state | `~/.local/state/goblins-v2` |
| Browser URL | `http://127.0.0.1:4729` |

Install the built Goblins binary and Home files at those paths, or edit the template's `ExecStart`. Keep the pinned `hc` binary installed separately. Then, if you choose to enable the service:

```sh
mkdir -p "$HOME/.config/systemd/user"
cp deploy/systemd/goblinsd.service "$HOME/.config/systemd/user/goblinsd.service"
systemctl --user daemon-reload
systemctl --user enable --now goblinsd.service
systemctl --user status goblinsd.service
journalctl --user -u goblinsd.service -f
```

The template keeps `KillMode=control-group` for the controller service. Pinned Herdr starts separate transient `hc-serve-*.service` and `hc-hold-*.service` user units and remains their lifecycle owner. The template explicitly selects `/run/user/<uid>` as `XDG_RUNTIME_DIR`, requires that user's manager socket and `/usr/bin/systemd-run`, and searches system tools first. These checks matter: with a custom runtime directory or missing `systemd-run`, pinned Herdr falls back to detached children. Detaching with `setsid` does not move a process out of the controller's cgroup, so a service restart could then kill the core and its providers. A failure to start the transient unit is surfaced; Goblins does not install a second Herdr supervisor.

Before relying on restart survival, start one disposable session and inspect the actual service ownership:

```sh
systemctl --user list-units --all --type=service 'hc-serve-*' 'hc-hold-*'
systemctl --user show goblinsd.service --property=MainPID --property=ControlGroup
```

Use `systemctl --user show <unit-name> --property=MainPID --property=ControlGroup` with the reported Herdr unit names. The relevant core and holder groups must be separate from `goblinsd.service`; their provider processes must not remain under the controller's group. A core already running from an earlier launch is reused, so installing this template cannot move it into another cgroup. If ownership is wrong, finish or cancel existing jobs before stopping that core and starting a fresh installation under the corrected service environment. Do not use `KillMode=process` to hide incorrect ownership.

System logout or host/guest shutdown can still stop jobs; enable user lingering only if your operating policy permits running after logout. A Linux user service does not itself keep an outer WSL VM or Mac VM running indefinitely.

These are installation instructions and a template; the build does not install services or change your login configuration. This service ownership has been checked against source, not exercised with a live Herdr binary in this build environment. For the underlying behavior, see the [pinned Herdr startup path](https://github.com/herdrdev/herdr-core/blob/23bae62a2c6e7d8f8580b56f5f8cbe0b882e5c46/crates/herdr-core/src/client.rs), [systemd adapter](https://github.com/herdrdev/herdr-core/blob/23bae62a2c6e7d8f8580b56f5f8cbe0b882e5c46/crates/herdr-core/src/platform/systemd.rs), and [systemd process cleanup documentation](https://www.freedesktop.org/software/systemd/man/latest/systemd.kill.html).

## Shows

Goblins show the owner their work with the bridge tool `goblins_show`, and Home reads the shows from `GET /v2/shows?after_seq=`, which takes the owner's instance token like every other owner route.
Each reply holds at most 200 shows after the given sequence and the quiet switch; ask again from the last sequence until a reply is empty.
A picture is fetched by its digest from `/v2/shows/pictures/{sha256}` with its type, digest, width and height in `x-goblins-*` headers, and `PUT /v2/shows/quiet` with `{"quiet":true}` quiets the shows.
Each show's `in_chat` says whether the engine placed it in the CEO's chat; the limits of one show per goblin in three minutes and two in ten, and eight in ten minutes of which the last two are kept for the CEO's presentations, are in `crates/goblins-core/src/shows.rs` as `POLICY`.
While Away is on nothing is placed, and the return report's `shows_withheld` says how many shows were held back.
The engine also shows each passed stage and each check result as a progress update, an ACP agent's first plan and the pictures it sends, and every chat record carries `activity`, the step its agent last reported.
The CEO answers questions about the crew from `goblins_crew` and `goblins_quest`, and only `goblins_present` puts a show that the engine left on the squares into the chat.
Show pictures live in the state database, at most 64 MiB a project and 16 MiB a chat, and the picture of a show that made room for a newer one is answered with 410 and that reason.

## What Away mode cannot check

Whether an answer or an approved plan deletes data is declared by the CEO when it decides while Away is on, and the engine cannot check that declaration.
Any newest owner message in the CEO's conversation that contains the word away or afk lets the CEO turn Away on, so the judgment that the owner asked for it stays with the CEO.

## Recovery and diagnosis

Restart the controller with the same private state directory and pinned Herdr endpoint. It reconciles saved session identities rather than launching duplicate work. Live jobs survive only when their Herdr owner remains alive; for a systemd installation, verify the separate service ownership described above. A completed turn without a durable receipt is uncertain; a failed connection is not proof that its process never ran. Inspect the session/turn/task before issuing a distinct replacement action.

Common blockers are a missing or mismatched `hc`, an unavailable provider executable, insufficient resource headroom, missing credential/runtime mounts, an unsupported native review flag, and a stale verification receipt. Home and the CLI expose these as actual waits/errors. Provider raw stderr is not copied into public transcript or terminal output because it may contain credentials. Inspect provider configuration directly without placing secrets in bug reports.

Preserve the complete private state directory when backing up an installation, including SQLite WAL companions and private chat/bridge files. A backup copied during active writes needs a consistent filesystem/database snapshot; copying only `state.sqlite3` from a running process is insufficient. Do not restore a copied state directory onto a second live controller and expect it to own the first controller's processes.

Validation in this repository uses real local subprocesses, protocol fixtures, loopback API clients, and a real Bubblewrap test when supported. A compiled-daemon composition test keeps an actual native wrapper and MCP bridge alive across a controller restart, checks rotated scoped capabilities, and proves that replaying the accepted turn ID does not create a second invocation. Its Herdr peer and model provider remain isolated fixtures. These tests do not establish a successful live Claude/Codex/Pi login, an installed Herdr binary on your machine, or real GitHub delivery. Those boundaries are reported explicitly in [validation evidence](validation.md).

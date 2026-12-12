# Structured harness turns

Goblins runs Claude Code, Codex, and Pi through their documented noninteractive JSON interfaces. Herdr owns the session process and its persistence. The one-shot `internal-harness-run` command is a protocol bridge inside that session: it reads one private descriptor, feeds the prompt to stdin, reads bounded JSONL, and writes a durable receipt. It does not implement a terminal server or the provider's agent/tool loop.

## Native interfaces

| Provider | Interface | Continuation |
| --- | --- | --- |
| Claude Code | `-p --output-format stream-json --verbose --include-partial-messages` | Explicit `--resume <session_id>` |
| Codex | `exec --json --sandbox read-only` or `workspace-write`, with stdin prompt `-` | `exec … resume <thread_id> -` |
| Pi | `--print --mode json --session <private-session-file>` | The same private session file |

Prompt text and credentials never appear in the Herdr terminal's argv. The wrapper records only projected user/assistant text, tool names and lifecycle, selected numeric usage, and permission/error events. Provider reasoning, raw stderr, and arbitrary raw protocol fields are not published. Explicit injected secrets are redacted from projected strings. This is not a guarantee that arbitrary source code or tool output contains no secrets.

An exit code alone is insufficient. A successful receipt requires a successful process exit and the provider's completed-run signal. Pi's intermediate `agent_end` with pending retry is not completion. A new provider turn after a completion invalidates that earlier completion. A mismatched resume identity fails closed.

## Durability and cancellation

Chats and turns use the same serialized SQLite writer as sessions. Turn IDs are idempotency keys for exact message text. Every accepted turn has an immutable child-session request and private descriptor. The wrapper creates an exclusive durable claim before starting the provider; it will not repeat a claimed invocation.

The daemon can restart while a wrapper is running. It reconciles the existing Herdr session and reads its receipt. A terminal that finishes without a receipt is uncertain and is not automatically repeated. An unresolved session mutation blocks further turns. Cancel uses the existing session kill operation and its stable operation ID. Partial work can remain after cancellation; no process exit is presented as verification or delivery.

Input is limited to 256 KiB, protocol lines to 1 MiB, and each turn journal to 32 MiB. The default turn timeout is one hour and can be explicitly set up to one day. Oversized, truncated, non-JSON output and incomplete stdin delivery fail closed.

## Interactive continuation

`ChatService.takeover` persists an operation before dispatching `internal-harness-interactive` through the same SessionService queue. It requires a confirmed provider identity and no active or unresolved prior invocation. Claude uses `--resume <session_id>` without print mode; Codex uses `resume <thread_id>` with its configured sandbox; Pi uses the same explicit session file without print mode. The wrapper reuses the frozen environment, credentials, model, MCP configuration, sandbox, and time budget. It inherits Herdr's PTY and creates no terminal or process group. Ctrl+C remains a native terminal signal; the wrapper observes it so a provider that handles it can still produce an exit receipt.

The takeover operation is idempotent across restarts. It blocks structured messages before its underlying session is created and until the process is confirmed finished with its reservation released. Cancellation persists a separate operation key before delegating to SessionService. A missing or mismatched receipt is uncertain; the invocation is never repeated automatically. A successful interactive exit means only that invocation ended. Its output is not parsed into assistant messages, and manually switching native conversations does not change the Goblins conversation binding. Independent restricted-review chats reject takeover rather than silently dropping exec-only restrictions.

## MCP client configuration

The daemon supplies a `McpBridgeConfig` containing an executable and nonsecret arguments pointing to the chat's private scoped bridge descriptor. Provider configuration contains only the descriptor path, not its capability token.

When `mcp --bridge` is a pipe-based provider child, its stdio connection stays open across foreground-group SIGINT so a native Ctrl+C does not accidentally destroy the client's tool connection. Its lifetime follows provider stdin EOF or normal teardown. SIGTERM and Herdr lifecycle control are unchanged; a direct terminal invocation retains ordinary Ctrl+C behavior.

- Claude receives a generated private `--mcp-config` JSON file.
- Codex receives per-process `-c mcp_servers.<unique-name>…` overrides, with the bridge marked required.
- Pi receives a generated extension using its documented `registerMcpServer` API and explicitly loads `builtin:mcp`. If that API is unavailable, the extension exits instead of pretending to register the bridge.

Existing native configuration may still supply other MCP tools; adding the Goblins bridge does not prove those settings were removed. Client registration also does not prove a remote tool or OAuth connection is healthy. The Goblins bridge and integration registry report actual tool failures.

### Independent review restrictions

The task coordinator enables `restricted_review` for its independent reviewer. Claude receives `--restricted`, Plan mode, a built-in read-tool allowlist, and strict MCP configuration. Codex receives its native read-only sandbox plus `--ignore-user-config` and `--ignore-rules`; its authentication remains in the normal account location. Pi receives `--no-extensions`, `--no-mcp`, `--no-skills`, `--no-prompt-templates`, `--no-approve`, and its built-in read-tool allowlist. Pi review gets its context in the prompt and rejects a managed MCP bridge, because explicitly loading Pi's built-in MCP extension would also rediscover user MCP settings.

These flags require provider versions that implement them. An unsupported flag fails the turn; Goblins does not retry with weaker options. Codex's `mcp_servers={}` is deliberately not used as an all-off switch: empty tables merge with existing configuration. The switches constrain discovered tools and settings, while the separately required filesystem boundary protects the repository. They do not establish a universal ban on remote writes: managed/system provider settings and shared network access are separate boundaries.

## Environment and Linux containment

`inherit_core` preserves the existing Herdr account environment only for a native Claude, Codex or Pi child that runs with full access.
Every sandboxed launch starts Bubblewrap with an empty environment and hands it its options, the owner's saved secrets included, through `--args` on an in-memory file, so neither the environment nor the arguments of the Bubblewrap process show a value.
Inside, `--clearenv` starts the program from the fixed base list in `child_process.rs` and the values set for it.
A gate, which Herdr starts directly, gets the same `--clearenv` with its options in its arguments and no secrets.
Every other variable meant for the program, including a registry distribution's and a sign-in method's, goes into the sandbox with `--setenv` and never reaches the Bubblewrap process itself.
A variable that steers the loader or the resolver (`LD_*`, `DYLD_*`, `GCONV_PATH`, `LOCPATH`, `NLSPATH`, `HOSTALIASES`, `RESOLV_HOST_CONF`) is refused everywhere, and no caller sets `PATH`.
A key that a provider reads from your shell's environment must therefore be saved as a secret before a sandboxed session can see it.
The provider keys and variables the owner saved live in the secret store: the system keyring (Secret Service on Linux, Keychain on macOS) or, when none can be reached, an owner-only encrypted file in the controller's state.
Under WSL, which is how Goblins runs on Windows, the store is always that file: the engine never opens, asks or writes the Linux keyring even when one answers, and refuses `POST /v2/secret-store` to the system keyring with a plain sentence.
A record left by an earlier run that names the keyring is not followed: `GET /v2/keys` says in `notice` that keys saved there must be entered again, until the next secret is saved, and nothing is read from the keyring to move them.
The engine tells WSL from either signal: the kernel's release name, or the `/run/WSL` folder that WSL's init creates, and no environment variable is consulted.
The encrypted file's key is a random key stored beside the data in the same owner-only folder, so anyone who can read that folder can read the keys: the same user, an administrator, a backup, or a copy of the WSL disk file.
The encryption protects only against a stray copy of the data file on its own, and it detects tampering.
An agent started over ACP, and its sign-in terminal, receive the saved values only through that child's own environment, read from the store when it starts; nothing stores them in the session's command or descriptor.
A stream scrubber replaces every known secret value in an agent's output, and its base64, URL and percent encoded forms, with `[redacted]`.
`allowlist` clears the actual provider child's environment and copies only named variables, then applies declared nonsecret values and explicit secret references. Private secret files must belong to the current account and deny group/other access. Secret environment references are resolved in the execution environment before clearing. Neither mode changes the user's login files.

Every turn runs in the Bubblewrap profile: `project_readonly` for Plan, `project_write` for Standard, which is the default, and no sandbox only for `full_access`, which needs the owner's grant for that chat.
The profiles require Linux and Bubblewrap. They create user, PID, IPC, UTS, and mount boundaries; use a private `/proc`, `/dev`, `/tmp`, and `/run`; and mount only system runtime files, the project, individual executables and generated configs, and what the engine's own records give for the agent.
No request can name a mount: the installed agent's version folder, the chat's bridge folder and, for a managed worktree, the Git common folder are mounted read-only, and the agent's own home under `agents/<id>/home/default` writable, because the engine recorded them.
Inside, `HOME` is that home and the owner's `XDG_*` folders and session bus address are unset.
The project's `.git`, a folder or a worktree's pointer file, is mounted read-only in every mode, so an agent cannot plant a filter, pager or SSH command that the engine's own Git would run with the owner's account; a project whose `.git` is a link is refused.
Whole-root and whole-home mounts are rejected, a project inside or around the state folder is refused apart from the engine's own worktrees, and nothing else of the state folder is mounted, its `secrets` folder included.
Pi gets only its dedicated session storage directory.
The owner's tool stores, listed in `catalog/tool-stores.json` and changed on the owner's routes, are mounted read-only at their own paths, with their `bin` folders first on `PATH` and their home variables pointing at them; `docs/operations.md` lists them.
A verification gate is launched as Bubblewrap itself, with `--clearenv`, the base variables, the worktree writable, its `.git` and Git common folder read-only, the tool stores and a home under `gates/<project>/home`.

The default sandbox network setting is `shared`, so providers and the scoped local MCP bridge can connect. `disabled` adds a network namespace and cannot use the local MCP bridge without another explicit network proxy. Do not describe a shared-network profile as network isolation. User-namespace restrictions or failed Bubblewrap setup fail the invocation before the provider starts; there is no uncontained fallback. On macOS the sandbox is unavailable until its own back end exists, so only a chat under the owner's full-access grant runs there.

A subscription login made outside the sandbox is not visible inside it, and no request can mount a login folder or a runtime folder into it.

## Primary protocol references

- [Claude Code CLI reference](https://code.claude.com/docs/en/cli-reference)
- [Claude Code noninteractive operation and streaming](https://code.claude.com/docs/en/headless)
- [Codex noninteractive execution](https://developers.openai.com/codex/noninteractive/)
- [Codex interactive resume CLI](https://developers.openai.com/codex/cli/reference/)
- [Codex MCP configuration](https://developers.openai.com/codex/mcp/)
- [Codex exec CLI source and configuration-discovery switches](https://github.com/openai/codex/blob/main/codex-rs/exec/src/cli.rs)
- [Pi command line](https://github.com/earendil-works/pi/blob/main/packages/coding-agent/docs/cli.md)
- [Pi JSON event stream](https://github.com/earendil-works/pi/blob/main/packages/coding-agent/docs/json.md)
- [Pi MCP and extension registration](https://github.com/earendil-works/pi/blob/main/packages/coding-agent/docs/mcp.md)
- [Bubblewrap command reference](https://github.com/containers/bubblewrap/blob/main/bwrap.xml)

The fixtures exercise actual local subprocess, inherited PTY, and stdin/JSONL behavior without provider credentials. The compiled-daemon test preserves an interactive provider and scoped MCP bridge across a controller restart, delivers a real PTY Ctrl+C, and returns to a structured turn using the original conversation ID. Provider protocol/configuration contracts are source-verified; fake-provider tests do not establish paid-provider authentication or live remote MCP availability. The Linux containment test additionally executes the real installed Bubblewrap when the kernel permits its namespaces and otherwise verifies that the required profile fails closed.


## ACP v1 conversations

Register an enabled catalog harness with `protocol: "acp"`, the exact command
and arguments of a trusted local adapter, and `structured_chat` and `streaming`
capabilities. Select that profile explicitly when creating a conversation. Keep
account setup in the adapter's supported login or the catalog credential
configuration. Goblins negotiates ACP v1 at launch and keeps existing native
conversations on their original driver.

Agents are data.
`crates/goblins-core/agents/registry-seed.json` holds the starter set as unchanged entries of the public ACP registry manifest, and a fetched registry document is read by the same parser.
One function turns an installed entry into a catalog profile, so a new agent needs new data and no engine code.
An agent is installed from the registry into its own folder, `agents/<id>/<version>/` under the private state directory, by `POST /v2/agents/{id}/install` or `goblinsd agent install <id>`.
The entry comes from the live registry, or from the starter set when the registry cannot be fetched, and the install record says which.
A binary listed for this platform must publish a SHA-256 and is refused without one.
It is downloaded over credential-free HTTPS from public addresses only, then checked against that SHA-256 and unpacked from the same open file.
The engine unpacks it itself and accepts only `.tar.gz` and `.zip`, the formats the registry uses.
One reader checks and writes each entry: only plain files and folders inside the install folder are made, links, special files, escaping names, duplicates, zip64, encryption and unknown compression are refused, every entry and byte is counted against a limit, and permissions are set by the engine.
The unpacking stops when the install's ten minutes run out, and the staging folder is removed only after it has stopped.
Otherwise the `npx` package the manifest names is installed into the folder with `npm install --prefix <folder> --ignore-scripts --no-audit --no-fund`, and the installed package must report the registry's version.
npm runs in the Bubblewrap profile with only the staging folder writable, the shared network, and a throwaway `HOME` under `/tmp`, so it reads neither the owner's npm settings nor the state folder.
Once installed, the version's folder is made read-only, and its files' digest is recorded.
A probe refuses to run a version whose files no longer match that digest or cannot be read.
A version installed before digests were recorded has its digest taken at its first probe and is trusted from then on; this is left as it is on purpose.
An agent published only for `uvx` is refused with that reason, because this build cannot install one yet.
The catalog profile names the absolute program inside the folder and carries the distribution's arguments; its variables travel in an environment profile named `<id>-env`.
A distribution variable whose name looks like a credential is refused, as it is for any environment profile.
The install record is written before anything is fetched and says `installed` only when the files are in place, and the profile joins the catalog after that, but a first install only once its probe has passed.
An install that fails, runs past ten minutes or is cut off by a restart is recorded as failed with the reason and repeated only when the owner asks again.
Asking again for an installed version fetches nothing.
The request carries an `operation_id`, one per press of the owner's button.
Repeating an operation ID returns what that request did, its error included, and does nothing a second time.
An operation that a restart cut off is answered as uncertain, and a new operation ID is the owner's decision to try again.
An operation ID that already describes another request is refused.
A new catalog lists no ACP agent as runnable; the starter set is offered for install.
An ACP program is never looked up on PATH: a profile without an absolute program is not eligible and says so.
An agent whose program is missing is not eligible, the doctor report and a routing decision that selects it say why, and nothing runs in its place.
A routing decision that cannot select an ACP profile marks it so and does not touch its program.

An installed agent is probed before it gets work: after an install, and on demand with `POST /v2/agents/{id}/probe` or `goblinsd agent probe <id>`.
A probe starts the installed program, sends `initialize` and sets a session up; it never sends a prompt, so it uses no provider allowance.
Each step is given fifteen seconds, and the agent runs as a short-lived child of the controller, not as a Herdr session.
A probe, an `agent` sign-in and a login terminal run the program in the Bubblewrap profile, with the version folder read-only and the agent's home under `agents/<id>/home/default` as `HOME` and working folder.
In that profile `xdg-open` and `$BROWSER` run `goblinsd internal-open-link`, which writes an https address to a public host into the agent's `links` folder and refuses every other address with a failed exit.
`GET /v2/agents/{id}/sign-in-link` checks that address again and returns `{"link": {"url": "https://...", "at_ms": 1765...}}`, or `{"link": null}` when there is none; starting a sign-in clears it.
The engine never opens a browser for a sign-in: the screen the owner is looking at shows the address and its own browser opens it.
The engine keeps, per agent and version, what the agent reported: the protocol version, its name and version, its capabilities, its sign-in methods and, when the session setup returned them, its model, mode and effort options.
A sign-in method is kept with its ID, type, and its name and arguments with anything that looks like a credential replaced; a variable it sets is kept by name only.
A method whose ID looks like a credential is not kept, and the report says that a method was left out and why, without its ID.
An agent is `installed` until its first probe, then `ready`, `needs_sign_in` or `failed` with the reason.
`ready` is only ever the result of a probe that passed: `initialize` answered with ACP version 1 and the session was created.
`needs_sign_in` means the agent refused the session with the protocol's authentication-required error, and the reason is the agent's own words.
`failed` covers an agent that exited, did not answer in time, or returned another error.
Routing gives work to an installed registry agent only while it is `ready`; any other state blocks the profile with the reason, even when a request names it.
A ready installed agent is chosen automatically like any other profile, by rank and then by ID, and an owner lane can name it without having to approve it first.
Its program is an absolute path, so a routing decision looks at one file and scans nothing.
A hand-added ACP profile is still run only when a request names it or an owner lane approves it, and is not looked for otherwise.
A contained turn on an installed agent mounts that version's folder read-only, because the sandbox otherwise mounts a program as one file; the engine takes the folder from the program it runs, not from the request.
A catalog snapshot lists that finding under `agents`, and no request can declare an agent ready.
Every agent with a status is listed there, so one with no version that passed a probe, or whose install record is gone, is not ready and says why.
The application opens the agent service, which fills that list, before anything routes.
A catalog service built on its own outside the application has an empty list and treats an installed agent's profile like a hand-added one; this is left as it is on purpose.
The auth profile kinds and their declared readiness are unchanged for every other profile.

Sign-in uses the methods the agent advertises: `POST /v2/agents/{id}/sign-in` with an `operation_id` and a `method_id`, or `goblinsd agent sign-in <id> --method <method>`.
Without a method the agent's only one is used; when it advertises several, the reply lists them and nothing is started.
For a method of type `agent` the engine calls `authenticate`, waits up to 110 seconds, and then sets a session up, so the agent is `ready` only if that session was created.
For a method of type `terminal` the engine queues the agent's own program as a Herdr terminal session, with the installed arguments followed by the method's, and returns the session ID for a terminal tile.
The session runs `goblinsd internal-agent-login <descriptor>`, which reads a private descriptor file that holds the secret store addresses of the owner's secrets and not their values, deletes the file, reads those values from the store and starts the login program from an empty environment plus the fixed base list.
The method's variables are set over the distribution's in that descriptor, so they are not part of the session's stored command.
The engine does not read, store or log what the owner types into that terminal.
When the terminal ends, the controller probes the agent once and its state is whatever it then reports.
The probe and the sign-in advertise `clientCapabilities.auth.terminal`, because the terminal method is implemented; a turn advertises nothing new.
A sign-in is keyed by its operation ID like an install, and a repeat starts no second terminal.
One login terminal per agent can be open at a time.
An `account_id` is refused, because this build signs an agent in as one account.

An installed agent moves to the version the registry offers with `POST /v2/agents/{id}/update` and an `operation_id`, or `goblinsd agent update <id>`.
The newer version is installed into its own folder beside the running one and given the same probe there, while the catalog still runs the current version.
It takes over when its probe passed.
When the only thing it refused was a session for want of sign-in, it does not take over: the running version keeps working, the agent's `candidate` shows the newer version at the stage `waiting_for_sign_in`, and the owner's sign-in then works on that newer version.
It takes over only when no turn of the agent is queued, running, being cancelled or uncertain in its launch; until then the agent's `candidate` names it at the stage `waiting_for_quiet`, and the controller switches at its next look once the agent is quiet.
After a controller restart a version waiting for quiet goes back to `update_pending` and is probed again, its files' digest included, before it can take over.
A conversation created before the switch moves to the current version at its next turn when that version can load the saved session, and otherwise stays on the version that last ran it.
A version that cannot be fetched or fails its probe never takes over: the agent keeps running what it ran, and the update record says `rolled_back` with the reason in plain words.
Until the new version has completed a turn, `previous_version` names the version to go back to: the one that ran before, or, when a second update comes before the first has worked, the one that worked.
No version folder is removed.
The agent's `update` record keeps the last update's version, the version it came from, its outcome, `switched`, `waiting_for_quiet`, `waiting_for_sign_in`, `rolled_back` or `returned`, and the reason when it did not take over.
An update is keyed by its operation ID like an install, and a repeat installs nothing again.
When the registry offers the version that runs, an update does nothing.

One read serves the first-run screen and Settings: `GET /v2/agents`, or `goblinsd agent list`.
It lists every installed agent with its state, its version, the version the registry offers now, whether those differ, its reason, an open login terminal, the version before its last update, a version waiting to take over, the last update's record and what it reported.
It also lists every registry agent that is not installed, with whether this build can install it and why not when it cannot.
Both lists keep the registry's own order, so the first starter agent is shown first.
The registry is fetched at most every fifteen minutes; when it cannot be fetched the starter set is listed and the reply says so.
`GET /v2/agents/{id}/models`, or `goblinsd agent models <id>`, returns the models, modes and effort levels the running version reported at session setup, by config option category.
It carries no price or context size, because an agent does not report them.
`GET /v2/agents/{id}/accounts/{account}/models` returns the same lists for one account, named as `GET /v2/accounts` names it.
The first account and a key account show what the running version's probe found; a named account shows what its own last passing check found, labelled with the version that check ran, and nothing until it has passed one.
A model that the account's provider lists in the cached public catalog, by its ID or its name, or that the maker lists when the ID is written `maker/model`, carries the catalog's context size, and its price per million tokens when the provider's list names its source and currency; `price_list` then gives that source, the currency and the oldest date of the prices shown.
The catalog lists the Anthropic, OpenAI, Google, Groq, Mistral, xAI, DeepSeek and Moonshot AI models that call tools, with the prices and context sizes models.dev gave on December 11, 2026; these providers have no address in the catalog, so the decision model never calls them.
Routing passes over a lane whose model or effort level the installed agent did not offer at its last probe, before anything is dispatched; a list the agent cut short, or a category the probe could not read, is not used to refuse a lane.
The effort levels are those of the model selected at the probe, so they refuse only a lane that names that model; an agent ready only through named accounts offers what those accounts reported together, and nothing is refused when one of them has not reported.
The reply also carries the owner's default model and effort for the agent and the effort levels a session can be started at.
`POST /v2/agents/{id}/defaults` sets the model and effort a new session of the agent starts with, each among what the agent reported, and a default its running version no longer offers is left out of a new session.
An agent reports its effort levels for the model it has selected only, so a model other than that one is saved without an effort and an effort saved beside another model starts nothing.
`GET /v2/setup`, or `goblinsd setup`, reports Git, Node.js, npm, uv, Bubblewrap, Herdr Core and a system keyring as found or missing with the version each prints, whether a CEO is assigned and how many projects are registered.
A program is looked for on PATH and asked for `--version`; nothing is installed or changed.
Herdr Core is reported by asking the running core, and a keyring by the presence of its client program, `secret-tool` or the macOS `security` tool, without opening it; under WSL no keyring program is looked for, and the key store is reported as Goblins's own encrypted file.
Herdr Core is current only at the pinned version; a core whose hello reports another version is reported out of date with that version, and the plan adds one step, `herdr_core`, that says to update Code Goblins, because the app carries the verified Herdr Core and no press here installs one. A core that does not answer, or answers at the pinned version but is refused for another reason, is reported with no version and no judgement, and nothing is planned for it.
The browser check reports the state of the engine's pinned Chromium install and its sandbox.
Once the system packages are ready, Setup offers its own install step for Chromium when it is missing or fails verification.
The first run shows this report before the agents card when the plan has a step, and shows the agents card while it reads that plan.
One press sends `POST /v2/setup/prepare` with the `install` step and reads the setup again before the press ends.
The card says when the password was refused or the install failed.
A missing program with no preparation step is shown as optional and excluded from the count.
A phone is refused setup with 403, and its first run goes straight to the agents card.
The older registry listing at `GET /v2/acp/registry` is still sorted by name.

A failure is told in plain words.
When a probe, a sign-in or a turn fails for a reason the agent or its provider states, the engine journals one typed failure: a category, the agent's own words, and the time to try again when one is stated.
The categories are `not_signed_in`, `usage_limit`, `not_installed`, `crashed`, `timed_out`, `no_answer`, `install_failed` and `other`.
The words are cut to one line of at most 480 characters, and text that looks like a credential is replaced before anything is stored.
Only the words of the agent, its provider, npm and the archive are redacted; the engine's own words, such as the two checksums of a mismatch, are kept as they are.
The protocol's authentication-required error means `not_signed_in`; every other category is read from words providers commonly use, never from which agent it is.
A retry time is kept only when it is stated and can be placed: a number of seconds or a timestamp the error carries, an RFC 3339 time, a wait such as "in 2 hours 5 minutes", or seconds since 1970 written out.
A clock time without a date or a zone is left in the provider's words and is not guessed.
For a turn the journal event is `agent_failure`, the turn record carries the same failure, and the turn's error is one sentence built from it.
An error the agent gives in reply to the prompt makes the turn `failed`; a reply that never arrives leaves it `uncertain` as before, with a `crashed` or `timed_out` failure beside it.
A turn that ends normally with the agent having said and done nothing after the prompt stays `completed` and carries a `no_answer` failure.
An adapter can end a turn that way when its provider refused the request, and the engine then has no reason to show beyond that.
Text an agent sends before its session reply is not taken as the answer.
The controller copies a turn's failure onto the agent, also after a restart, unless a probe has passed since.
`not_signed_in` makes the agent `needs_sign_in`, and `usage_limit` makes it `failed`.
On a version that has a `previous_version`, `crashed`, `not_installed` or `no_answer`, from a turn or a probe, returns the agent to that version at once, and the update record says `returned` with the reason.
Any other failure on such a version makes it `failed` with the reason, which keeps work away from it while the version stays, and the controller probes it again at its next look.
If that fresh probe passes the version is `ready` again; if it fails too, the agent returns to `previous_version`.
On a version that has worked, `not_installed` makes it `failed`, and other categories are journaled on the agent and leave its state alone.
An agent failed for a usage limit is probed once when the stated time has passed; with no stated time it stays failed until the owner probes it.
`GET /v2/agents/{id}` returns the agent's latest journal entries under `events`, where a failure is the kind `agent.failure` with its `source`, `probe` or `turn`.
The turn wrapper still discards an adapter's standard error, so a crash during a turn is described by its exit status only.

Each turn uses the existing Herdr wrapper, resource reservation and journal.
The saved provider session is loaded only when the adapter advertises
`loadSession`. Replayed history from loading does not become output of the new
turn. `session/new` and `session/load` receive the one MCP server a native
driver receives: the conversation's scoped Goblins bridge. Catalog MCP servers
selected for the conversation are reached through that bridge, where their
tool allowlist and owner approval apply, so no server credential is sent to
the adapter. Handing a catalog server to the adapter directly would bypass
those rules and is not done. A timeout sends
`session/cancel` and waits briefly for a final reply. A lost prompt reply
records uncertainty and blocks another prompt until the invocation is
reconciled.

The event journal records a bounded ACP capability summary and one typed event for every session update the pinned protocol version defines.

| Session update | Journal event |
| --- | --- |
| `agent_message_chunk` | `text_delta`, or `message_content` for a block that is not text |
| `agent_thought_chunk` | `thought_delta`, or `thought_content` |
| `user_message_chunk` | `user_delta`, or `user_content` |
| `tool_call` | `tool_start` with its kind, tool name, content and locations |
| `tool_call_update` | `tool_update`, or `tool_end` once completed or failed |
| `plan` | `agent_plan` with the status and priority of each entry |
| `plan_update`, `plan_removed` | `agent_plan_update`, `agent_plan_removed` |
| `available_commands_update` | `available_commands` |
| `current_mode_update` | `current_mode` |
| `config_option_update` | `acp_config_options` |
| `session_info_update` | `session_info` |
| `usage_update` | `context_usage` with the tokens used, the window size and the reported cost |
| `notice` | `notice` |
| `compaction_update` | `compaction` |
| `compaction_summary_chunk` | `compaction_summary_delta`, or `compaction_summary_content` |
| `subagent_update` | `subagent` |
| `session_message` | `session_message` |
| `session_message_chunk` | `session_message_delta`, or `session_message_content` |
| any other kind | `unhandled_update` naming the kind |

A streamed chunk carries its `message_id` when the agent reports one, so a reader can tell one message from the next.
Tool content keeps text and diffs within a per-event budget, and an event that had to cut anything is marked `truncated`.
A terminal or a helper session is recorded by its identifier, because ACP v1 embeds them by reference.
An image, an audio clip or a binary resource is recorded by its type and encoded size, not its bytes.
An update the pinned SDK cannot parse, or one this client has no projection for, becomes `unhandled_update`; none is dropped.
The SDK skips a tool content item or a config option it cannot parse before this client sees it.
Raw authentication methods, `rawInput`, `rawOutput` and `_meta` are never copied, and known secret values are redacted from every string.
The client advertises no plan, notice, compaction or subagent capability yet, so a conforming agent does not send those kinds.
The latest `context_usage` figures of a conversation are also on its record as `usage`, with the turn that reported them and the time, so a context meter reads the conversation and not the journal.
The controller refreshes that field each time it reconciles the running turn, and keeps the last reported figures after the turn ends.
These are observations, not proof of completed work or remaining subscription allowance.

The driver advertises no direct filesystem or terminal callbacks.
Permission requests are cancelled in uncontained, read-only, restricted-review, inactive or foreign-session turns.
In a contained writable ACP turn, the wrapper can publish a bounded private request record and wait up to five minutes, also subject to the prompt timeout, for an explicit owner choice in Command Center.
While Away is on or its switch cannot be read, the controller holds every waiting request at the start of each tick: it does not expire, the prompt that waits on it is extended, and it stays out of Command Center.
Once Away is off, a held request gets a full five-minute wait from that moment, appears in Command Center, and is listed in the return report.
An answer given through the owner's API while Away is on is listed in the return report with when it was given.

Only offered `allow_once` and `reject_once` options are selectable. Persistent
options are never offered. The owner sees an adapter-reported tool description
and not independently verified command arguments; cancel if that description
is insufficient. The controller stores an immutable choice against the exact
turn and request ID. The wrapper returns the corresponding original SDK
option only while the request is active. Cancel, expiry, missing or conflicting
state fail closed; no decision is reused in a new turn. A recorded choice or
prepared response is not proof the agent executed the tool. Decisions and
requests are private local invocation files; projected journal entries provide
history. The contained adapter is not given access to those files. Filesystem
containment does not establish network isolation or prove adapter honesty.

The authenticated desktop/browser Command Center provides the live inbox.
Mobile approval, unrestricted chat, live provider qualification and complete
restart/cancellation race qualification remain separate work. The task coordinator runs ACP planning and independent
review in required read-only Bubblewrap worktrees with a read-only MCP bridge.
ACP implementation and repair use required worktree containment. Their default
profile allows writes to the worktree. Configured read-only containment is
preserved. Supply an explicit local ACP catalog profile with `coding` or
`review` alongside `structured_chat` and `streaming` for the chosen task role.
Restricted Pi planning and review use the native CLI's restricted tool and
discovery controls. Pi RPC remains available for eligible writable stages.

Explicit models and effort use the adapter's advertised `model` and
`thought_level` selectors. Goblins selects the exact advertised IDs and checks
the last returned configuration before sending the prompt. If the adapter
cannot confirm a requested value, the turn stops before sending the prompt.
Omitting both settings leaves the adapter's current defaults in effect.

Provider Plan mode, native terminal takeover, and live steering remain open
for ACP. Adapter processes use the configured environment and OS containment.
Use `goblinsd acp-qualify` for an explicit one-shot live adapter check. See
[release checkpoint](release-checkpoint.md#acp-prompt-qualification) for
invocation and live qualification limits.

## Live steering with Pi RPC

To opt in, configure a Pi catalog profile with protocol `json_rpc`, the
installed Pi executable, no argument templates, and the structured chat
capability. Choose that profile explicitly when creating a chat. After Pi
has accepted the current prompt and started its run, the composer offers
**Send now**. Pi acknowledges the instruction for delivery at its next
supported boundary, after the current tool calls finish. The ordinary Send
and Send next controls still use the durable turn queue.

Each request belongs to one running turn and one operation ID. A repeat with
the same ID returns its recorded result. If a send may have reached Pi and no
acknowledgment arrives, the turn is marked uncertain and the controller does
not issue it again. Pi RPC adapter behavior is qualified with a subprocess
fixture. Actual account and version qualification remains pending.

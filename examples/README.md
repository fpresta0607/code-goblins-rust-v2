# Goblins V2 examples

These files use the current public CLI and API request formats. Edit the project IDs, absolute paths, task instruction, and repository verification command before submitting them. Keep your edited catalog and credential files outside the repository.

| File | Purpose |
| --- | --- |
| [chat.json](chat.json) | Create a native Codex conversation for a registered project |
| [chat-browser.json](chat-browser.json) | Create a conversation with explicitly selected MCP/browser access after configuring the catalog |
| [task.json](task.json) | Develop a documentation change in a managed worktree, run Rust tests, and request an independent review |
| [task-resume.json](task-resume.json) | Resume a task from `needs_attention` with fresh verification and its existing repair budget |
| [route.json](route.json) | Explain whether the selected harness can satisfy a project's requirements |
| [catalog-mcp-browser.fragment.json](catalog-mcp-browser.fragment.json) | Disabled MCP, browser, environment, and auth records to merge into an exported catalog |
| [workflow.json](workflow.json) | Existing explicit dependency graph with a command and a human approval gate |
| [resource-policy.json](resource-policy.json) | Existing controller admission policy |
| [job-resources.json](job-resources.json) | Existing admission-only job reservation |
| [job-resources-linux.json](job-resources-linux.json) | Existing job reservation requiring supported Linux enforcement |

## Prepare one project

Start Goblins using the [build and launch instructions](../README.md#build-and-launch). The examples below run from this repository's root and use the same state directory as that launch example. If your daemon uses another state directory, change every `--state-dir` value to match it.

Register an existing Git project with at least one commit:

```sh
./target/release/goblinsd --state-dir "$HOME/.local/state/goblins-v2" \
  project add --id demo --name "Demo project" --cwd /absolute/path/to/project

./target/release/goblinsd --state-dir "$HOME/.local/state/goblins-v2" doctor
```

Install and sign into the chosen coding harness in the environment running Goblins. In Home's Connections tile, set its existing auth profile to `declared_ready` after preparing that login. For the examples' `codex` profile, the seeded auth profile is `codex-login`. Readiness is your declaration; it does not establish that a remote login will succeed.

The other seeded native chat profile IDs are `claude-code` and `pi`. A `*-terminal` profile is for terminal execution and cannot substitute for a structured chat driver. Selecting `{"mode":"auto"}` lets routing choose among eligible profiles.

Replace `project_dir` in `route.json` with your project's absolute path, then inspect the routing decision without sending a model request:

```sh
./target/release/goblinsd --state-dir "$HOME/.local/state/goblins-v2" \
  catalog route --file examples/route.json
```

## Create and use a conversation

Creating the chat records its configuration. Sending a turn starts provider work:

```sh
./target/release/goblinsd --state-dir "$HOME/.local/state/goblins-v2" \
  chat create --file examples/chat.json

./target/release/goblinsd --state-dir "$HOME/.local/state/goblins-v2" \
  chat send demo-chat --turn-id explore-001 \
  --text "Explain this project's entry point and test commands. Do not edit files."

./target/release/goblinsd --state-dir "$HOME/.local/state/goblins-v2" \
  chat events demo-chat explore-001 --follow

./target/release/goblinsd --state-dir "$HOME/.local/state/goblins-v2" \
  chat status demo-chat
```

For a longer prompt, replace `--text` with `--file /absolute/path/to/prompt.txt`; `--file -` reads stdin. Use a new turn ID for new work. After a lost HTTP response, reuse the same turn ID and unchanged prompt to reconcile that request. An uncertain outcome remains visible; it does not authorize a second invocation. Stopping `events --follow` only stops observation. To cancel this turn explicitly:

```sh
./target/release/goblinsd --state-dir "$HOME/.local/state/goblins-v2" \
  chat cancel demo-chat explore-001 --operation-id cancel-explore-001
```

The chat example explicitly uses admission estimates and no Bubblewrap boundary. It does not promise process resource caps or filesystem isolation. See [operations](../docs/operations.md) for required Linux enforcement and sandbox profiles.

## Run an autonomous task

`task.json` targets a Rust project with a committed lockfile. Change `gate.argv` to your project's existing deterministic verification command. Each array element is one literal argument: `["cargo", "test", "--locked"]`, for example. Shell expansions and operators are not interpreted automatically. `environment_digest` is your declared identity for external test inputs/toolchain; update it when those inputs change. It is not an automatically measured toolchain hash.

```sh
./target/release/goblinsd --state-dir "$HOME/.local/state/goblins-v2" \
  task submit --file examples/task.json

./target/release/goblinsd --state-dir "$HOME/.local/state/goblins-v2" \
  task status demo-dev-guide
```

The coordinator starts from the committed base in a managed worktree. Uncommitted source edits and ignored dependencies are not silently copied. Prepare your project's dependency setup accordingly. The worker and reviewer in this example both use Codex, with separate conversations. A different eligible native profile can provide cross-provider review. Claude/Pi reviewers require the supported Linux read-only Bubblewrap policy, whose private home does not see a login made outside it; changing only the provider ID does not prepare that environment.

The example allows three repairs per failure signature and three total in the current budget epoch. A task reaching `ready` has fresh checks and an accepted independent review. Publishing is a separate explicit action. Its status reports the managed worktree and worktree project ID for inspecting and delivering the result.

After resolving a `needs_attention` blocker, use the provided resume request:

```sh
./target/release/goblinsd --state-dir "$HOME/.local/state/goblins-v2" \
  task resume demo-dev-guide --file examples/task-resume.json
```

With `instruction: null`, resume starts fresh verification and retains the budget. To request a specific bounded repair, replace `null` with the follow-up instruction. Set `reset_repair_budget` to `true` only when you explicitly intend a new recorded budget epoch; lifetime repair history remains. Active or uncertain child work must be resolved before resume.

Cancellation and cleanup are separate actions:

```sh
./target/release/goblinsd --state-dir "$HOME/.local/state/goblins-v2" \
  task cancel demo-dev-guide

./target/release/goblinsd --state-dir "$HOME/.local/state/goblins-v2" \
  task cleanup demo-dev-guide
```

Inspect or deliver retained changes before requesting cleanup. Cleanup waits for safe lifecycle conditions and does not force removal of a dirty worktree.

## Merge MCP and browser records into your catalog

**The fragment is not a replacement catalog. Do not import it directly.** Catalog import replaces the entire document; omitted arrays become empty. Export first so you retain your existing harnesses, auth profiles, environments, and custom settings:

```sh
./target/release/goblinsd --state-dir "$HOME/.local/state/goblins-v2" \
  catalog export --file "$HOME/goblins-catalog-edit.json"
```

Export refuses to overwrite an existing file. Choose a new filename for a later edit. In that exported snapshot:

1. Keep the top-level `schema_version` and `revision` unchanged. Edit only `document`; `runtime` reports registered implementations and cannot enable a missing driver.
2. Merge the fragment's `environments`, `auth_profiles`, `mcp_servers`, and `browsers` entries into the corresponding `document` arrays **by ID**. Preserve unrelated entries. If an ID already exists, inspect and edit that record instead of appending a duplicate.
3. Replace every `/absolute/...` placeholder with a real path. For browser control, point `example-browser-tools.transport.executable` at your installed Playwright MCP executable or explicit local launcher, and set any exact arguments your installation needs. The example does not install or download a server.
4. To use browser control, enable `example-browser-environment`, `example-browser-tools`, and `example-controlled-browser`. Their `project_roots` must include the registered project's actual directory. Enable `example-preview` separately if you want the URL preview.
5. Add `"example-browser-tools"` to the chosen native harness record's `mcp_server_ids`, retaining its existing allowed server IDs. Keep native structured `arguments` empty. The browser chat example selects `example-controlled-browser` explicitly; you do not need to change a harness's default browser.
6. Keep `approval_required: true` for the example server. `allowed_tools` contains only the three names used by Goblins' browser actions. Confirm those tools exist in your installed server. An empty allowlist permits no calls; it does not mean unrestricted access.

Import the **full edited exported snapshot**:

```sh
./target/release/goblinsd --state-dir "$HOME/.local/state/goblins-v2" \
  catalog import --file "$HOME/goblins-catalog-edit.json"
```

A revision conflict means the catalog changed after export. Export again and reconcile your edits with the new document rather than overriding its revision blindly.

The disabled `example-http-tools` entry separately illustrates streamable HTTP MCP with a bearer credential reference. Replace its endpoint with your actual MCP endpoint, configure its exact allowed tools, and enable both the server and auth profile only when prepared. The referenced private file holds the credential; the catalog holds only its path. For an environment reference, use `{"kind":"environment","name":"MY_MCP_TOKEN"}` instead. Do not place credential values in URLs, arguments, literal environment values, or exported JSON. HTTP MCP authentication belongs to the server, not to the browser record.

Catalog URLs use HTTP(S) without embedded user info, query strings, or fragments. A preview/link profile displays or opens a URL; it does not start the app's development server or grant browser automation. The controlled browser profile delegates actions to the configured MCP server. `http://127.0.0.1:3000/` must be reachable from that server's environment.

Once the browser server, project, and provider are configured, create the example browser-enabled chat:

```sh
./target/release/goblinsd --state-dir "$HOME/.local/state/goblins-v2" \
  chat create --file examples/chat-browser.json

./target/release/goblinsd --state-dir "$HOME/.local/state/goblins-v2" \
  chat send demo-browser-chat --turn-id inspect-browser-001 \
  --text "Open the configured local application and inspect its current page. Ask for any required tool approvals. Do not change project files."
```

Home exposes the corresponding approval requests and browser controls. A successful catalog import or route decision validates configuration; it does not establish that a provider login, remote MCP server, or browser session has connected successfully.

# Goblins V2

A standalone Rust workspace for coordinating coding agents, project commands, resource budgets, and development workflows over Herdr Core.
The web app is React, with selected Home layout and control components adopted from Code Goblins.
The legacy Go application is not a build or runtime dependency.

## Repository layout

| Path | Responsibility |
| --- | --- |
| `crates/goblins-core` | Durable queue, workflow coordination, resource policy, workspace fingerprints, and the Herdr protocol adapter |
| `crates/goblinsd` | Local daemon, authenticated HTTP API, CLI, and delivery of the web app |
| `apps/web` | Combined Home workspace, session controls, task queue, and resource information |
| `docs` | Architecture, supported capabilities, and validation evidence |
| `examples` | Resource policies and development workflow definitions |

Herdr owns persistent terminals.
Goblins owns which jobs run, their resource reservations, dependencies, and the user interface.
Claude Code, Codex, and Pi retain their own reasoning, editing, permissions, authentication, and conversation behavior.

## Prerequisites

- Rust 1.95 or newer and Cargo.
- Node.js 24 and npm for the web build (the version used for validation).
- Git for workspace inspection.
- Herdr Core **0.1.23**, protocol generation **1**.
- Any coding harnesses you want to run, already installed and authenticated in your local environment.

The adapter is pinned to Herdr commit `23bae62a2c6e7d8f8580b56f5f8cbe0b882e5c46`.
It refuses a different runtime version or missing protocol methods before dispatching a job.
Use the [official Herdr installation instructions](https://github.com/herdrdev/herdr-core#install); its installer supports `HC_VERSION=0.1.23` when selecting a release.
Pass an explicit `--hc` path if another application uses a different Herdr version.
Goblins does not install, update, or replace a globally installed Herdr binary.

## Build

From the repository root:

```sh
cargo build --locked --release
npm --prefix apps/web ci --include=dev
npm --prefix apps/web run build
```

## Start Home

```sh
./target/release/goblinsd \
  --state-dir "$HOME/.local/state/goblins-v2" \
  serve \
  --hc /absolute/path/to/hc \
  --ui-dist apps/web/dist
```

Open the loopback address printed by the daemon.
The daemon serves both the application and its API, so no Go process, Node server, Redis, or Docker service is required at runtime.
Node is only needed to build the web app.
Keep the private state directory and project worktrees on local storage.

The state directory is created with private permissions.
An existing directory must already be private.
Only one Goblins controller can own it at a time.
The instance token is stored in a private connection file and delivered to the same-origin web app; it is not placed in URLs.

## Queue a job

```sh
./target/release/goblinsd \
  --state-dir "$HOME/.local/state/goblins-v2" \
  session start \
  --id example-check \
  --cwd /absolute/path/to/project \
  -- cargo test
```

Arguments after `--` are an exact argument vector.
Goblins does not construct a shell command from those arguments.
To run a coding harness, supply its installed executable, such as `claude`, `codex`, or `pi`, and its supported arguments.

The command enqueues work durably.
The scheduler starts it when the resource policy permits, and Home explains a capacity wait.
Higher priorities run first; jobs of equal priority use enqueue order.
A smaller independent job may run while a larger job is waiting for capacity.

```sh
./target/release/goblinsd --state-dir "$HOME/.local/state/goblins-v2" resources
./target/release/goblinsd --state-dir "$HOME/.local/state/goblins-v2" session list
./target/release/goblinsd --state-dir "$HOME/.local/state/goblins-v2" session read example-check
```

For a stable input retry, provide an operation ID:

```sh
./target/release/goblinsd \
  --state-dir "$HOME/.local/state/goblins-v2" \
  session send example-check \
  --operation-id followup-001 \
  --text "Summarize the result."
```

If the response is lost, reusing that operation ID retrieves a completed result or reports uncertainty.
It never silently sends the input twice.
Use a new operation ID only for an intentional new action.

If a response remains uncertain after inspection, Home provides an explicit acknowledgement control.
The acknowledgement is durable and allows new input, but never repeats the old action or changes its unknown outcome into a success.
It does not release an uncertain launch's resource reservation.
The CLI offers the same action:

```sh
./target/release/goblinsd \
  --state-dir "$HOME/.local/state/goblins-v2" \
  session acknowledge example-check \
  --operation-id followup-001 \
  --note "Inspected the terminal and accepted the unknown outcome."
```

## Development workflows

A workflow is a directed graph of command sessions and explicit approval steps.
Dependencies must be acyclic, and the whole graph is validated before any node is dispatched.
Each command uses the same resource-aware session queue.

Copy `examples/workflow.json` and replace its project directory and check command with your own.
Then submit it:

```sh
./target/release/goblinsd \
  --state-dir "$HOME/.local/state/goblins-v2" \
  workflow submit --id project-check --file examples/workflow.json
```

Home shows the graph as dependency-labelled cards and provides the approval control when that node is ready.
The CLI can also inspect, cancel, and approve a workflow; use `goblinsd workflow --help` for the command interface.
A failed, cancelled, or uncertain prerequisite cannot silently unlock its dependent nodes.
The graph records invocation outcomes and does not turn those outcomes into verification or shipping claims.

## Resource policies

The defaults reserve host headroom, admit at most four concurrent jobs, and give each job a scheduling reservation of 2 GiB of memory, one CPU slot, and 256 MiB of future disk usage.
Reservations are estimates rather than measurements or hard operating-system limits.
Admission also checks actual available memory, measured disk space, and the freshness of measurements.
Unknown measurements prevent admission rather than being treated as unlimited capacity.

Use `serve --policy examples/resource-policy.json` to change the global policy.
Use `session start --resources examples/job-resources.json` to change a job's request.
All capacities are measured inside the execution environment; a Linux VM or WSL2 measurement does not describe the outer Mac or Windows host.

### Required Linux limits

Set `enforcement` to `required` in a job resource request to require supported systemd user scopes.
Goblins submits `systemd-run` as the actual Herdr job command with memory, CPU, and process limits.
It does not apply limits to the short-lived `hc` transport process.
Required enforcement is rejected when the local user manager or delegated controllers are unavailable.
These resource limits are not a security sandbox.

The unique systemd scope is stopped before a required-enforcement reservation is released.
Uncertain cleanup keeps the reservation held and remains visible.
Admission-only mode supports macOS and Linux without this boundary, but does not promise to reap deliberately detached descendants.

## Recovery and evidence

- Queue entries, launch intents, operation IDs, reservations, and events persist in SQLite WAL.
- Restarting Goblins reconciles existing Herdr terminals by core identity and a unique launch label.
- A lost launch response never causes an automatic second launch.
- Closing Home does not cancel a session.
- A successful executable exit is an invocation outcome, not proof that code was reviewed, verified, or shipped.
- Herdr events start from a fresh snapshot; its transient sequence is not used as a durable replay cursor.
- Workspace fingerprints cover actual tracked and nonignored untracked content without staging it.

See [architecture](docs/architecture.md), [capabilities](docs/capabilities.md), and [validation](docs/validation.md) for the exact boundaries.

## Development checks

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
npm --prefix apps/web test
npm --prefix apps/web run build
```

Protocol and recovery tests use isolated fake Herdr subprocesses and temporary state.
They do not use provider subscriptions or alter the user's real Herdr sessions.
The Linux subprocess fixtures require Python 3 at `/usr/bin/python3`.
The browser check uses Playwright Chromium; install it with `npx --prefix apps/web playwright install chromium` if it is not already available, then run `npm --prefix apps/web run test:browser`.

## License and provenance

MIT.
Retained source from Code Goblins keeps its original copyright and license.
Herdr remains an independently installed Apache-2.0 dependency.
See [third-party provenance](docs/provenance.md).

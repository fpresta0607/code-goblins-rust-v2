# Development qualification checkpoint

This source extends `078e111`. It advances four release workstreams but does not declare Goblins V2.0 complete. The existing local orchestration, Herdr ownership and native drivers remain in place.

## ACP prompt qualification

The pinned official ACP Rust SDK (5.6.1) is used by `goblinsd acp-qualify` for a single owner-started adapter invocation. Unlike `acp-probe`, it negotiates v1, creates a session and sends a real prompt. It receives session update notifications, bounds its projected assistant text and event counts, records tool-call/update counts, ignores other session IDs and cancels every permission request. It exposes neither filesystem nor terminal RPC callbacks. Agent thoughts, raw tool input and arbitrary provider metadata are not copied into its report. The output is a final JSON report, not a streaming UI or durable chat event journal.

Use an already installed and trusted adapter with a disposable working directory and a prompt that does not contain secrets. Adapter processes may access their own environment and filesystem and may make provider calls; denying ACP callbacks does not sandbox the adapter. Explicit `--allow-provider-call` acknowledges these effects. No live call is performed by the release scripts or CI. Check your account and allowance before running the command. For example:

```sh
mkdir -p "$HOME/acp-disposable"
printf '%s\n' 'Reply with the word READY. Do not edit files or run commands.' > "$HOME/acp-disposable/prompt.txt"
./target/release/goblinsd acp-qualify \
  --cwd "$HOME/acp-disposable" --prompt-file "$HOME/acp-disposable/prompt.txt" \
  --timeout-seconds 120 --allow-provider-call -- /absolute/path/to/installed-acp-adapter
```

An adapter-specific invocation must be supplied; the registry never installs or runs distributions. Read the reported stop reason and event counts, including truncation and denied requests. Do not retry a timeout automatically. The authored Rust fixtures check session/new, prompt, streaming and a cancelled permission. The SDK API is based on the pinned upstream [5.6.1 one-shot example](https://github.com/agentclientprotocol/rust-sdk/blob/v5.6.1/src/agent-client-protocol/examples/yolo_one_shot_client.rs), replacing its auto-approval behavior with cancellation. The Rust fixtures have not been run in this editing environment.

The production ACP driver still needs Herdr-owned execution, scoped MCP configuration, bounded wire-level transport, durable permissions, authenticated account binding, exact session resume and uncertain-operation reconciliation. No runtime capability was enabled merely because the qualification command exists.

## Versioned signed development installation

The owner-operated `scripts/install-development.py` verifies and stages a development archive into a private, versioned installation directory. See [development signatures](development-signatures.md) for commands. It copies the archive into private staging before verification, rejects nonregular members, links, unsafe paths, duplicates and unexpected runtime paths, checks the signed commit and full internal checksum inventory, and installs beside existing versions. Selection and rollback are atomic metadata changes, not daemon restart operations. The current process, project folders, state database and credentials remain untouched. Old binaries are retained for running wrappers. The selection record identifies the binary/UI for a future explicit launch. It does not certify database downgrade compatibility or automatic updates.

## Multi-account quota snapshot ingestion and portable skills

`watch-quota` polls a private, owner-managed exporter snapshot file. It never calls an undocumented provider endpoint, reads subscription tokens or fabricates remaining allowance. A malformed, missing or stale-overwriting snapshot leaves the last observation to expire naturally. `import-skill-pack` atomically imports a reviewed portable pack for explicitly named projects. The supplied six V2 instructions adapt the intent of original Goblins routing, delegation, self-review, owner step cards, context stow and delivery readiness; they do not execute V1 commands or grant new tools. Complete V1 migration, native account sign-in and provider-side quota APIs remain separate work.

## Worker lease foundation

`goblins_core::worker_ledger::WorkerLedger` implements explicit project grants, host measurement freshness, conservative per-host reservation accounting, immutable operation and commit identity, monotonic fencing tokens and a durable dispatch effect boundary. Revocation or timeout makes active work uncertain; the SQL unique writer index continues to hold ownership. Only an explicit owner reconciliation with independently obtained stopped-process evidence can release an uncertain lease. A completion digest is not a verification receipt. SQLite constraints are tested directly; additional Rust tests exercise restart, reserve, duplicate dispatch, wrong-owner finish, expiry, revocation and resource limits.

This module is **not** registered in production routing, and cannot dispatch remote work. It is a control-plane foundation that needs authenticated worker transport, local/remote writer arbitration, Git transfer, remote process containment, scoped credentials and event sync before activation. It does not reserve or spend cloud money. The host sample is trusted only after a future transport authenticates its sender.

## Exact evidence and remaining gates

Passed in the editing environment: 23 Python tests (policy import, quota, skill pack, signed manifest, installer/rollback and SQL schema invariants), and eight dependency-free frontend unit tests (client, delivery journal, graph and resource freshness). Git whitespace and integrity checks were performed before export. Python tests use inert fake runtime files and temporary Ed25519 keys, not a compiled Goblins binary. No paid provider or cloud calls were made. Rust and full npm/browser builds still require the missing toolchain, locked dependencies and network access. The historical 171-test Rust baseline remains tied to its original revision, not to this checkpoint.

Open release gates: qualified production ACP driver and live account runs; complete V1 role/skill migration and actual provider quotas; remote worker execution and cloud budget/lease enforcement; Tauri desktop, shared isolated browser and editable IDE/LSP; full mobile scope and live pairing; production-signed installers, state-compatible update and rollback; cross-platform and sustained end-to-end verification. The public repository must receive the full Git history from a connected machine and the exact qualified revision must be verified on `main` before publication. See the [release roadmap](release-roadmap.md).

## Subsequent verified GitHub publication and source qualification

The standalone repository now contains the original Git history and exact imported source. The earlier toolchain limitations above are historical. [Main 5bfcafd](https://github.com/fpresta0607/code-goblins-rust-v2/actions/runs/47750507189) and [visual chat aea47d2](https://github.com/fpresta0607/code-goblins-rust-v2/actions/runs/47750864489) passed the locked Rust and Python source checks, strict Clippy, frontend build, Chromium fixtures and optimized binary smoke checks on Linux. The 61f133a qualification run recorded 203 Rust and 23 Python tests. Genuine README screenshots depict the deterministic fixture, not live authenticated agents. The visual renderer was merged in [PR 3](https://github.com/fpresta0607/code-goblins-rust-v2/pull/3). The [production acceptance plan](production-acceptance.md) governs further work; live provider, remote machine, platform and installer gates remain open.

## Operator-run ACP evidence

Use `scripts/qualify-acp-local.py` on a host with a trusted, already authenticated adapter. It makes exactly one explicitly authorized random challenge call through `goblinsd acp-qualify`, records a private immutable intent and separate result, binds the observation to executable hashes and an operator-supplied commit/account label, and retains no prompt response or provider session ID. A timeout stays uncertain; there is no automatic retry. A successful challenge establishes only the observed protocol interaction, not the complete provider, account or durable execution acceptance matrix. Do not upload the private receipt without reviewing the labels. No CI job sends a real model request by default.

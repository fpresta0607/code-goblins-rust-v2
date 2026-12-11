# Run Code Goblins V2

This is a development runtime, not a production-signed installer. Use a disposable test repository and trusted accounts until the remaining production acceptance gates are satisfied. Linux x86-64 is the current automated runtime qualification target. Windows users run Linux builds inside WSL2, with projects and state on the Linux filesystem. Native macOS builds require separate qualification.

## Start from source

Install Git, Rust 1.95+, Node.js 24, Python 3, and the separately supplied pinned Herdr Core 0.1.23. Use the provider's supported login flow for any installed coding agent. Redis and an embedding service are optional; neither is needed to open Home.

```sh
git clone https://github.com/fpresta0607/code-goblins-rust-v2.git
cd code-goblins-rust-v2
npm --prefix apps/web ci --include=dev
npm --prefix apps/web run build
cargo build --locked --release
./target/release/goblinsd --state-dir "$HOME/.local/state/goblins-v2" \
  serve --hc /absolute/path/to/hc --ui-dist apps/web/dist
```

Open Home with `./target/release/goblinsd --state-dir "$HOME/.local/state/goblins-v2" open`, which hands the browser the loopback address with a single-use launch code; `open --print` prints that address instead.
The address the controller prints when it starts carries no code, so opened on its own it shows a screen that says to open Goblins again.
Replace the Herdr path with your actual installed executable. Keep this checkout and the built executable stable while agents run.
In Setup, install the pinned Chromium to preview a project's running local sites in the Browser tile.
The tile can list sites while the browser is unavailable.
See [browser setup in Operations](operations.md#configure-harnesses-authentication-mcp-and-browsers) for the sandbox requirements.

## Run a signed development archive

A successful [release-validation run](https://github.com/fpresta0607/code-goblins-rust-v2/actions/workflows/release-validation.yml) may provide a Linux development archive. Inspect the exact checked-out commit in its validation record and verify provenance before use. A CI disposable test key is not a production signing identity. The owner-operated signing and installation procedure requires an independently trusted key and exact commit; follow [development signatures](development-signatures.md). Downloaded CI artifacts are not automatically trusted production installers.

After installing and selecting a verified development archive using the trusted source checkout:

```sh
ROOT="$HOME/.local/share/code-goblins-v2"
python3 scripts/install-development.py --root "$ROOT" launch \
  --state-dir "$HOME/.local/state/goblins-v2" \
  --hc /absolute/path/to/hc
```

The launcher rechecks the selected runtime, then replaces its own process with the foreground Rust controller. Its HTTP listener is loopback-only. It never stops another controller or changes your saved projects.

## First five minutes

1. Open Help & setup and confirm the controller is connected.
2. Add a disposable Git project.
3. In Connections, discover or configure a trusted installed ACP adapter, or use an existing native harness. Complete the provider's own login flow. Set up its account profile; configuration readiness is not live authentication.
4. Run ACP connection Doctor for a configured adapter and address any blockers. Explicitly select a profile when creating the first chat.
5. Create or assign the persistent CEO and explicitly start its conversation. Use a simple read-only prompt first. Check activity and Command Center before authorizing writable tasks.

## Diagnose and recover

Run the same selected binary with the same state directory and `doctor` or `resources` while the controller is running. These commands do not send model requests. The CLI, browser Home and authorized paired views share the controller state.

Closing a browser or tile does not stop Herdr jobs. Keep the installed binary version available until its active sessions settle. Do not restart Herdr merely to reload Home. Preserve private state and dirty/unlanded work; reconcile uncertain operations instead of replaying them.

See [operations](operations.md), [capabilities](capabilities.md), [portfolio and phone access](portfolio-and-mobile.md), and [desktop lifecycle](desktop-lifecycle.md). Native desktop packages, full mobile use and distributed workers remain separate release gates.

## Preserve private state before upgrades

Run `goblinsd --state-dir <state> backup --to <new path>` before an upgrade; `goblinsd restore` brings it back and [capabilities](capabilities.md#state-backup-restore-and-uninstall) says what a backup holds. The older [state snapshot](state-recovery.md) script requires an offline controller. Neither authorizes replay of old jobs. Back up repositories and unlanded work separately.

## Windows setup and guided host connections

Use the Windows PowerShell commands `wsl --list --verbose` and, if needed, `wsl --install -d Ubuntu` as described in the [Microsoft WSL installation guide](https://learn.microsoft.com/en-us/windows/wsl/install). Confirm the intended distribution is version 2. If Windows requests a restart, complete it before starting the Linux shell. The controller, Herdr, Git, agent executables and their authentication must run in the same Linux user environment. Use the Linux filesystem (for example `~/projects` and `~/.local/state/goblins-v2`), not a mounted Windows drive for controller state. Follow the source or verified archive steps above inside the distribution. No production Windows installer is asserted. Do not expose the owner API to your LAN or the internet.

The desktop shell on Windows takes those steps itself once WSL 2 and Ubuntu exist.
It checks Ubuntu for Git, Python 3, Bubblewrap, Node.js with npx, and OpenSSL.
It installs the signed engine archive shipped in its installer into `~/.local/share/code-goblins-v2` and places Herdr Core 0.1.23 beside it after checking its SHA-256.
It starts the controller from the Linux home directory and opens Home when `127.0.0.1` answers from Windows.
The window names each step and, when one fails, the reason and the one action to take.
When Ubuntu lacks a tool, run `sudo apt update && sudo apt install -y git python3 bubblewrap nodejs npm openssl` in Ubuntu and choose Try again.
When WSL or Ubuntu is missing, the window gives the `wsl --install -d Ubuntu` step, which needs an administrator PowerShell and a restart.
Quitting the shell stops an idle engine it installed and leaves an engine with running or queued work alone.
The engine's log is `~/.local/state/goblins-v2/desktop-engine.log` inside Ubuntu.
No Windows installer has been built or tested yet, so today this path runs from source: see [desktop lifecycle](desktop-lifecycle.md#windows-what-the-shell-does-today) for what was checked and how.

Open **Help & setup**, select the controller's execution environment and follow its prerequisites. The guide can prepare a request for the assigned CEO; copy it and send it explicitly in the coordinator conversation. It does not start an agent, install dependencies, or grant permissions. Use Connections and Doctor for actual agent readiness. Sign in using the provider's supported login process, not by pasting keys into chat.

Quick Connect is reachable from Connections or a blank tile. In the SSH Terminal path, install the operating system's OpenSSH client, verify the server's host-key fingerprint through a trusted independent channel, and configure the controller user's known_hosts and default public-key identity or SSH agent. The client uses strict host-key checking, ignores arbitrary ssh_config directives, and disables password prompts and forwarding. The saved host is scoped to the selected project. Opening it requests a Herdr-owned SSH client session through the existing admission queue; a running client alone does not prove authentication succeeded. Inspect terminal output. If the admission response is lost, retry the recorded attempt rather than starting a second one. Revocation prevents new admissions; it does not terminate already admitted sessions. Remote workspace/worker pairing remains unavailable, and SSH access does not authorize automated dispatch or measure the remote machine's resources.

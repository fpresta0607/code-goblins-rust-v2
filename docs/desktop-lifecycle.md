# Desktop and mobile lifecycle release contract

Status: required for the native shell release. The browser build includes Help & setup. The separate [Tauri desktop candidate](../apps/desktop/README.md) implements an offline screen, explicit local launch/reconnect, restart UI and quit without stopping the engine. Its native packages and exact dependency lock require qualification; the remaining lifecycle and platform gates below are still open.

## Ownership and install

Tauri is the intended thin native shell. Goblins Rust remains the single controller; Herdr owns persistent terminal processes. The shell may start/reconnect to an authorized controller and invoke narrowly scoped native lifecycle operations. Do not start a second controller for a second window or put operating-system lifecycle powers in a remote or untrusted browser view.

Deliver a signed, versioned platform package with one native entry point, built UI, compatible runtime artifacts, third-party notices, uninstall and recovery instructions. Linux packages need an explicit supported distribution/architecture/glibc matrix; Mac supports standalone use with qualified native capabilities or a managed Linux VM for Linux-only isolation; Windows provisions or reconnects to an explicitly approved WSL2 distribution. A mobile client pairs to the existing host; it does not install the Linux engine on the phone. Do not claim an installer for a platform that has not passed its clean-install tests.

Install into a managed versioned application directory and keep private state, project worktrees, credentials and retained results separate. Keep the executable paths referenced by running wrappers/bridges available until their owners settle. Detect existing V1 and V2 installations and offer an explicit migration/import; do not replace either automatically. Dependency checks cover Herdr version/protocol, provider binaries, git, gh when requested, isolation capabilities, disk space, native/guest path mapping and network access. Install or update a third-party dependency only through a disclosed, verified, user-approved mechanism. Existing compatible installs should be reused.

## First run and ongoing onboarding

Use a resumable setup flow inside the actual app, with a Help & setup entry accessible even before project registration. Persist setup progress independently from claims of readiness. Steps:

1. Choose local runtime or pair with a trusted existing controller. Start/check the environment, report version and missing dependencies, and allow retry with actionable errors.
2. Connect one or more existing Claude Code, Codex, Pi or negotiated ACP accounts. Use official provider login flows, support multiple named accounts per provider, and distinguish not installed, needs login, operator-declared ready, verified, expired, unavailable, and revoked when those states can be established.
3. Add the first project with native folder selection, scoped access, and review of any import/dirty state. Existing checkouts remain untouched until explicitly authorized.
4. Set optional resource budget, project verification policy, MCP/browser capabilities and approval settings. Show defaults and avoid requiring optional services for first use.
5. Land on global CEO Home. Show how to open the Command Center and create a blank tile, then select a tool in the tile. Allow skipping optional steps and reopening setup at any time.

A clean install needs a useful offline/error page before a controller is reachable. Never display a fabricated connection, readiness, successful account login, or empty attention queue while disconnected. The local shell and remote/mobile clients use the same authoritative state.

## Multiple accounts and shared distributed access

Retain a global catalog of named account identities, provider and harness capabilities, explicitly granted projects, execution hosts and MCP/browser profiles. Accounts are not merely model labels. Each account needs isolated provider configuration/home where supported, independent readiness, sign-in, refresh, revoke/forget, and account selection. Persist the exact selected account in an execution record. Failover respects explicit policy, availability, quota observations and permissions; do not silently run a task under a different account, especially for a different organization. Do not assume a provider permits concurrent use or sharing of subscription credentials.

The CEO is one durable identity, not a per-host or per-project executive. A trusted coordinator owns approvals, jobs, event replay, account references, context and graph state. Worker nodes use scoped credentials and ownership leases; remote clients receive only authorized state and operations. Sync project data via versioned APIs, Git/object transfers and explicit conflict handling, not by copying the live SQLite WAL database or broad home folders. Keep provider secrets in the appropriate native/host secret storage, with explicit per-node grants or provider-supported separate logins. Never replicate raw tokens, browser cookies, or complete credential directories indiscriminately. Mobile pairing is revocable and authenticated. A revoked device/account must lose new access without discarding existing project history.

## Application menu and lifecycle semantics

Expose platform-appropriate application menu items, keyboard shortcuts and accessible in-app controls. The following operations are distinct:

| Control | Required behavior |
| --- | --- |
| About Goblins | Show shell, UI, controller, Herdr and negotiated protocol versions; build/channel and license information. |
| Help & setup | Reopen onboarding, connection diagnostics, usage guide, keyboard shortcuts, troubleshooting and redacted support export. |
| Restart UI | Restore workspace layout, drafts, tiles, selected conversations and scoped views; do not start another agent. |
| Restart controller | Confirm current active/queued work and compatible runtime ownership. Preserve Herdr jobs when the qualified environment supports it; otherwise offer a safe drain or decline. Fence scheduling and reconcile uncertain operations. Reconnect to the new controller instance before showing success. |
| Close window / Quit app | Close the client, normally leaving the authorized backend running; clearly disclose any platform where that is not possible. Closing a mobile client is never a task cancellation. |
| Stop engine | Separate explicit action with current running/queued counts, safe drain or supported cancellation options and confirmation. Do not stop shared Herdr sessions, unrelated workers or another user's process. |
| Start engine | Reconnect if already running; launch only the owned instance otherwise. Surface diagnostics on failure, never launch repeatedly after an ambiguous response. |
| Check for updates | Fetch signed release metadata, show channel, versions, compatibility, notes, and download/apply choice. |
| Install update / Restart to update | Stage and verify the package, check running jobs and compatibility, coordinate required drains, back up consistent state, apply atomically where supported, reconnect and verify. Retain a known-good version and an explicit rollback path. |
| Uninstall | Remove application files/registered services; preserve projects, credentials and retained task data by default. Explicitly distinguish optional data removal. |

No forced update or restart while work is active unless the actual versions have proven compatibility with running wrappers and sessions. Check protocol and schema compatibility before migration. An interrupted update must retain recoverable previous state; never downgrade a database blindly. Verify platform package signatures and updater signatures; no arbitrary script execution from release notes. Stable channels and optional preview channels are separate. Downloading an update does not install it. Record attempted, staged, applied, failed and rolled-back state accurately.

## Release acceptance

- Fresh native install and first project, including missing Herdr, failed account login, recovery, setup resumption and standalone Mac/WSL onboarding.
- Start, reconnect, restart UI, close/reopen window, quit/relaunch, controller restart and deliberate stop, with active and queued jobs. No duplicate daemon, agent or MCP operations. Unknown job survival is not presented as safe.
- Multiple account profiles including distinct credentials, provider reauthentication, account switching, revocation and explicit failover; no secret in logs, diagnostics, untrusted browser view or mobile data.
- Desktop plus creates a blank tile; mobile uses the same tool picker and a focused pane. Layout, drafts, CEO conversation and attention decisions persist according to their defined storage policy.
- Signed update, corrupt signature rejection, interrupted installation, incompatible active run, schema migration, rollback and uninstall preserving user data. Test on each advertised platform, not merely the build host.
- Help is reachable with no project, at narrow viewport widths and after a connection failure. Provide actionable repair steps and redacted diagnostic export. Test reduced-motion preference and keyboard navigation.

This is an implementation and acceptance contract, not evidence that the native shell, distributed account grants, remote pairing, ACP, or signed updater are already delivered.

## Current source-pass evidence

The React Help & setup dialog reads the existing connection, project, declared account readiness and job counts; it links into registration and Connections. It does not invoke a host restart or update. Original art files remain byte-identical to `8a11f5d`; 2D CSS motion replaces the optional Blender-sheet importer. Six changed TS/TSX modules transpiled without syntax diagnostics, PostCSS parsed the stylesheet, the browser test script parsed, five dependency-free client/delivery unit tests passed, and `git diff --check` passed. Added desktop/first-run mobile Help browser cases are not executed here: the pinned web dependencies and Chromium test environment are unavailable. A new native or Linux binary was not built.

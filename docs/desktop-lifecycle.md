# Desktop and mobile lifecycle release contract

Status: required for the native shell release. The browser build includes Help & setup. The separate [Tauri desktop candidate](../apps/desktop/README.md) implements an offline screen, restart UI, restart controller, stop engine and quit.
On Windows and macOS closing the last window hides it and the app stays in the tray, where a click brings it back; on Linux, where not every desktop shows a tray, closing the last window quits the shell and leaves the engine running.
Restart controller and Stop engine first read what the engine is running, then ask in a native dialog that shows the running and queued counts.
If a turn, a terminal takeover, a message or a job is running or queued, the dialog reports the work and leaves the engine running.
After confirmation the engine pauses scheduling, lets a tick already running finish, then checks the counts under the session and chat locks.
It resumes scheduling and refuses to stop if any work is running or queued.
A quiet stop ends scheduling and closes the desktop, phone (including legacy mobile) and optional worker listeners to new connections.
When the engine receives a stop signal, it lets the current scheduler tick finish before closing admission.
That wait, requests in flight, upgraded connections, background tasks and screen cleanup share ten seconds to finish.
The engine reports an incomplete stop if that deadline expires.
The stop client checks the completion record for that engine after its state lock is released.
New turns, terminal takeovers, messages, gates, workflows and session starts waiting for admission are refused once shutdown wins the lock.
Messages committed before shutdown stay in the database for the next start.
Drafts and the tile layout are kept by the engine, so they survive an engine restart on a new port.
Home reads them before writing, and offers both copies when two windows change the same draft or an older browser copy differs.
Before the shell leaves Home or stops the engine, it waits up to six seconds for Home to confirm its saves.
If Home cannot confirm them the shell asks whether to continue and lose unsaved drafts, with Cancel selected by default.
Quit remains available during setup before an engine is connected.
On a Mac, choosing Quit from the Dock or logging out may close Home without giving the shell a chance to ask about unsaved drafts.
Any changes the engine has not yet confirmed could be lost.
Use Quit in the Workshop menu when you need the shell to check for unsaved changes.
After an engine restart, Reconnect or Try again in the shell requests a fresh launch code.
When Home trims a draft from its thirty most recent chats, it deletes that entry from the engine too.
On ordinary browser navigation Home sends each pending entry separately with a revision and uses keepalive only while outstanding bodies total less than 64 KiB.
Delivery on unload is best effort, especially for larger writes that depend on the shell's acknowledged save.
At launch it reaches the running engine or starts it without a menu choice, on every platform.
The window shows one line per step, then Home, or the reason and the one action to take.
On Windows that line sits in a short list of what the shell is preparing, under a block meter.
On Windows it builds and hosts the engine inside WSL2, as described under [Windows: what the shell does today](#windows-what-the-shell-does-today).
Its native packages and exact dependency lock require qualification; the remaining lifecycle and platform gates below are still open.

## Ownership and install

Tauri is the intended thin native shell. Goblins Rust remains the single controller; Herdr owns persistent terminal processes. The shell may start/reconnect to an authorized controller and invoke narrowly scoped native lifecycle operations. Do not start a second controller for a second window or put operating-system lifecycle powers in a remote or untrusted browser view.

Deliver a signed, versioned platform package with one native entry point, built UI, compatible runtime artifacts, third-party notices, uninstall and recovery instructions. Linux packages need an explicit supported distribution/architecture/glibc matrix; Mac supports standalone use with qualified native capabilities or a managed Linux VM for Linux-only isolation; Windows provisions or reconnects to an explicitly approved WSL2 distribution. A mobile client pairs to the existing host; it does not install the Linux engine on the phone. Do not claim an installer for a platform that has not passed its clean-install tests.

Install into a managed versioned application directory and keep private state, project worktrees, credentials and retained results separate. Keep the executable paths referenced by running wrappers/bridges available until their owners settle. Detect existing V1 and V2 installations and offer an explicit migration/import; do not replace either automatically. Dependency checks cover Herdr version/protocol, provider binaries, git, gh when requested, isolation capabilities, disk space, native/guest path mapping and network access. Install or update a third-party dependency only through a disclosed, verified, user-approved mechanism. Existing compatible installs should be reused.
On Windows the first-run window lists by name everything it will turn on, install, create or add, and the owner's one press of Prepare under that list is this approval; it covers the listed items, for as long as the app runs, and nothing found later.

### Windows: what the shell does today

The shell hosts the engine inside the owner's WSL 2 Ubuntu.
It reads `wsl.exe --status` and `wsl.exe --list --verbose`, and when no Ubuntu exists also `wsl.exe --version` and whether the Windows services WSL 2 needs are present.
It uses the default distribution when that is a WSL 2 Ubuntu, and otherwise the first WSL 2 Ubuntu listed.
Inside Ubuntu it reads the default user, runs every engine command as that user or, when the default is root, as the first regular user, and checks for Git, Python 3, Bubblewrap, Node.js with npx, and OpenSSL.
It prepares what the machine lacks itself, one step at a time, and never opens a terminal.
Before it changes anything it lists every change with the names involved, and nothing on the machine changes until the owner presses Prepare once; something the list did not name waits for a new list and a new press.
The press is held only while the app runs and is never saved, because any process running as the same user could write a saved approval, and Windows' data protection (DPAPI) cannot tell such a process from Code Goblins; after a restart the window lists what remains and asks again.
A step that fails or is declined loses its approval, and its Try again shows the list once more.
Only a press on the shell's own page counts; the same address reached from any other page does nothing.
When Windows lacks what WSL 2 needs, or WSL itself, the shell starts its own program once through the Windows consent prompt to run `wsl.exe --install --no-distribution` and nothing else.
When no WSL 2 Ubuntu exists and WSL is older than 2.4.4, that start runs `wsl.exe --update` instead.
The elevated start finds `wsl.exe` through the system directory Windows reports, never through an environment variable, and exits at once with its own code when another elevated start holds its named mutex; "Check again" on that answer only looks.
It runs `wsl.exe` with a cleared environment rebuilt from Windows itself: `SystemRoot`, `windir`, `SystemDrive`, `PATH` and `ComSpec` from the Windows and system directories, `ProgramFiles`, `ProgramFiles(x86)`, `ProgramW6432`, `CommonProgramFiles`, `ProgramData` and `ALLUSERSPROFILE` from the known folders.
`TEMP` and `TMP` point to a new folder under the Windows temp folder that only administrators and SYSTEM can open, removed when the start ends.
Whether `wsl.exe --install` needs anything more in its environment is unproven until a machine without WSL runs it.
The shell itself never runs elevated.
When Windows needs a restart, the shell first records where it is in `windows-setup.json` in its local data folder and registers itself to start once after the next sign-in, then offers Restart as its own press.
Without a WSL 2 Ubuntu it runs `wsl.exe --install Ubuntu-24.04 --no-launch` as the signed-in user, the release the release build and the recorded tests use.
An existing Ubuntu is the owner's: the list names it, its regular user is used as it is, and only the missing packages are added.
In a distribution with no regular user it creates one as root, named after the Windows user, or `goblin`, `goblin2` and so on when that name belongs to a system user or group.
That user has no password and joins no extra group, because the engine needs none; `wsl -u root passwd <name>` sets a password, and Ubuntu's own first-run prompt finds the user and asks nothing.
It adds the missing Ubuntu packages as root with `apt-get install --no-install-recommends`, with no input and keeping existing configuration files.
Every change is recorded before it starts and observed after it ends, and a change whose outcome is unknown is never repeated by itself: the window names it and offers the press.
A WSL 1 Ubuntu is left as it is, and the window names the command that moves it to WSL 2.
The window is served by the shell itself without any script, and shows the default night theme, because the owner's theme is chosen in Home.
It installs the engine from the signed archive in the installer's `runtime/engine` folder into `~/.local/share/code-goblins-v2`, with the install and select steps of `scripts/install-development.py`.
A version folder is never overwritten, and a new version is installed only while no engine is running.
When an updated engine exits before it answers, the shell selects the previous version again with the installer's rollback and says so.
Herdr Core 0.1.23 is unpacked to `herdr-core/0.1.23` in the same folder after its archive matches the pinned SHA-256.
The controller is started from the Linux home directory, never from a mounted Windows drive.
Its state is in `~/.local/state/goblins-v2` and its output goes to the private `desktop-engine.log` there.
The shell opens Home only after the controller answers on the Windows side of the forwarded loopback address, and says so when WSL does not forward it.
The controller's instance token stays inside Ubuntu.
The engine's own client authenticates there with the private connection record, and only the address, the counts of running and queued jobs, a single-use launch code and a signature reach Windows.
Before it opens Home the shell sends a random nonce and the address it will open to the host script, which mints the launch code and signs the nonce, the code's SHA-256 and that address inside Ubuntu with the token.
The shell then asks the program on the forwarded port to sign the same nonce and code digest, which the engine does only for a code it currently holds and only for its own address, and asks once more as the last step before opening; Home opens only when every signature matches, so a program that took the port is shown as a problem and never handed the code.
Home opens with the launch code in the address fragment, and the page redeems it for the token, which stays in that page's session storage.
On Linux and macOS the shell reads the record itself, checks the token against the engine and mints the code the same way.
When the page has no session, Try again asks the shell for a new code.
Closing the last window hides it in the tray and leaves the engine running.
Quitting asks an engine started from the shell's own installation to stop when quiet, so that WSL can release its memory.
The engine refuses while turns, messages or jobs are running or queued and the shell reports the reason.
Quit never signals a Herdr-owned terminal or stops an engine started any other way.
The preparation is exercised only through its ports with recorded and published `wsl.exe` output; no machine without WSL or without Ubuntu has run it.
The shell never unlocks the Linux keyring: on Windows the engine keeps keys in its own owner-only encrypted file inside WSL, so nothing is asked when WSL starts.
Not yet built or tested: the signed Windows installer package (MSI) with the engine archive inside it, code signing, a run on a machine without WSL or without Ubuntu, the consent prompt and restart on a real machine, a stopped distribution, and update checks.
The hand-run live checks are the ignored `live_` tests in `apps/desktop/src-tauri/src/engine_windows.rs`.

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
| Close window / Quit app | Close the client, normally leaving the authorized backend running; clearly disclose any platform where that is not possible. On Windows the shell stops an engine it installed when it reports no running or queued turns, messages or jobs, and leaves it running otherwise. Closing a mobile client is never a task cancellation. |
| Stop engine | Separate explicit action with current running/queued counts, safe drain or supported cancellation options and confirmation. Do not stop shared Herdr sessions, unrelated workers or another user's process. |
| Start engine | Reconnect if already running; launch only the owned instance otherwise. Surface diagnostics on failure, never launch repeatedly after an ambiguous response. |
| Check for updates | Fetch signed release metadata, show channel, versions, compatibility, notes, and download/apply choice. |
| Install update / Restart to update | Stage and verify the package, check running jobs and compatibility, coordinate required drains, back up consistent state, apply atomically where supported, reconnect and verify. Retain a known-good version and an explicit rollback path. |
| Uninstall | Remove application files/registered services; preserve projects, credentials and retained task data by default. Explicitly distinguish optional data removal. |

The engine side of Uninstall is built as `goblinsd uninstall`, and the consistent state backup that an update needs is built as `goblinsd backup` and `goblinsd restore`; [capabilities](capabilities.md#state-backup-restore-and-uninstall) says what each holds, keeps and refuses.
The uninstall removes the installed engine programs by default and keeps projects, keys and all task data; `--remove-data` is the optional data removal, and it removes only what a verified backup holds and worktrees with nothing unlanded in them.
Not built: the desktop shell does not offer or call these commands, an update does not take the backup, and the removal of a platform package does not reach the engine's install or state folders.
Not tested on a real machine: uninstall and restore on macOS and inside WSL on Windows.

No forced update or restart while work is active unless the actual versions have proven compatibility with running wrappers and sessions. Check protocol and schema compatibility before migration. An interrupted update must retain recoverable previous state; never downgrade a database blindly. Verify platform package signatures and updater signatures; no arbitrary script execution from release notes. Stable channels and optional preview channels are separate. Downloading an update does not install it. Record attempted, staged, applied, failed and rolled-back state accurately.

## Release acceptance

- Fresh native install and first project, including missing Herdr, failed account login, recovery, setup resumption and standalone Mac/WSL onboarding.
- Start, reconnect, restart UI, close/reopen window, quit/relaunch, controller restart and deliberate stop, with active and queued jobs. No duplicate daemon, agent or MCP operations. Unknown job survival is not presented as safe.
- On a Mac, type a draft while the engine is unreachable and try Quit from the Dock, then repeat with logout.
  Check whether the shell asks before discarding the draft, whether Cancel keeps Home open and whether the draft survives when you reopen Home.
  Repeat with Quit in the Workshop menu and with a draft the engine has already saved.
- Multiple account profiles including distinct credentials, provider reauthentication, account switching, revocation and explicit failover; no secret in logs, diagnostics, untrusted browser view or mobile data.
- Desktop plus creates a blank tile; mobile uses the same tool picker and a focused pane. Layout, drafts, CEO conversation and attention decisions persist according to their defined storage policy.
- Signed update, corrupt signature rejection, interrupted installation, incompatible active run, schema migration, rollback and uninstall preserving user data. Test on each advertised platform, not merely the build host.
- Help is reachable with no project, at narrow viewport widths and after a connection failure. Provide actionable repair steps and redacted diagnostic export. Test reduced-motion preference and keyboard navigation.

This is an implementation and acceptance contract, not evidence that the native shell, distributed account grants, remote pairing, ACP, or signed updater are already delivered.

## Current source-pass evidence

The React Help & setup dialog reads the existing connection, project, declared account readiness and job counts; it links into registration and Connections. It does not invoke a host restart or update. Original art files remain byte-identical to `8a11f5d`; 2D CSS motion replaces the optional Blender-sheet importer. Six changed TS/TSX modules transpiled without syntax diagnostics, PostCSS parsed the stylesheet, the browser test script parsed, five dependency-free client/delivery unit tests passed, and `git diff --check` passed. Added desktop/first-run mobile Help browser cases are not executed here: the pinned web dependencies and Chromium test environment are unavailable. A new native or Linux binary was not built.

Windows shell, December 8, 2026, on Windows 11 with WSL 2.6.3 in NAT mode and Ubuntu 24.04.
The shell's unit tests pass on Windows, including the reading of recorded `wsl.exe` output for every detection state.
The outputs for a missing WSL, no distribution, WSL 1 and a translated list are Microsoft's published wording, not recordings, because that machine has WSL 2 and Ubuntu.
The live checks ran against the real Ubuntu in scratch folders, with an engine built earlier on that machine, packed and signed with a throwaway key, and a local copy of Herdr Core.
They showed detection, the tool check, a signed install and select, refusal of a Herdr archive that does not match the pinned SHA-256, start, and an answer on `127.0.0.1` from Windows.
A first start with the install took 3.4 seconds, and later starts took 1.5 to 2.3 seconds from launch of the shell to the answer.
They also showed that the engine survives the exit of the process that started it, that exit leaves an engine with one running job alone and stops an idle one, that a stale record left by a killed engine does not block the next start, and that an update whose engine exits at once is rolled back.
The debug build of the shell opened its window on that machine and showed each step and a failure block.
Not shown by this: the Try again link was not clicked, and no installer bundle, signed build, machine without WSL, stopped distribution or published Herdr Core archive was used.

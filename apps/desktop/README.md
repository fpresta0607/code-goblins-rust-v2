# Native desktop development shell

The standalone Tauri 2.13.0 shell uses the existing controller and Home. It does not contain a second scheduler, database, browser engine, or provider driver. The crate is isolated from the headless engine dependency graph.

At launch the shell reaches the running private controller or starts it, without a menu choice.
The window shows one line per step, then Home, or the reason and the one action to take.
The Workshop menu reconnects, restarts the UI, and quits without signalling Herdr.
On Linux and macOS quitting never stops the controller.
On Windows the controller runs inside WSL2, and quitting stops one the shell installed when it has no running or queued job.
A missing or unverified connection record never grants access to another service.
Only the verified loopback origin and the packaged disconnected screen can be navigated.
The workshop grants the file command to the verified engine origin.
Open in editor and Show in folder pass the resolved project file path to the system text editor or file manager.
On Windows the shell resolves links and checks the project boundary inside WSL before mapping the result to a Windows path.
These applications open a path by name, so a process with write access could still replace the resolved file or one of its parent directories before the application opens it.
A link or navigation to an https address of another machine, without a user name or password, opens in the system browser; every other address is refused.
The shell grants the microphone only to the verified engine's page, and leaves every other permission request to the webview.
On macOS the menu bar has an Edit menu, and the released app is signed with the audio input entitlement.
The disconnected screen has no script: its Try again link is a navigation the shell intercepts.

Use the Linux/macOS candidate workflow for dependencies, native icon generation, package construction and verification. The initial desktop dependency lock is generated and included as an artifact; review and commit it before the native build can be called reproducible. Production signing, real desktop clean-install and lifecycle certification, the Windows installer, native folder picker, safe engine restart/stop, notifications and signed automatic updates remain acceptance work. Do not replace an application bundle while its engine or wrappers are active.
The Windows job in the same workflow proves the Windows build and the logic that reads `wsl.exe` output against recorded output; it starts no engine and builds no installer.
What the Windows shell does inside WSL2, and what was checked on a real machine, is in [desktop lifecycle](../../docs/desktop-lifecycle.md#windows-what-the-shell-does-today).

On Linux and macOS the shell reads the private `$HOME/.local/state/goblins-v2` directory by default. Set an absolute canonical `GOBLINS_STATE_DIR` for a different local installation and `GOBLINS_HC` for an explicitly installed Herdr Core 0.1.23 executable. Missing login or tool dependencies remain visible in the existing Home Doctor.
On Windows the state directory is the same path inside Ubuntu, and neither variable is read.

See [desktop lifecycle](../../docs/desktop-lifecycle.md) and [run guide](../../docs/RUN.md).

The Linux visual smoke now requires a mapped application window and a nonblank window capture under a window manager. Earlier root-window captures were black despite successful process startup and must not be cited as evidence of a rendered WebView.

The strengthened native test also starts the installed bundled controller with pinned Herdr, opens the authenticated native Home, and checks that closing the client leaves the same controller alive. macOS validation mounts the DMG and checks the actual contained executable and Home assets. These tests do not yet establish all menu controls or clean physical-device qualification.

The extended Linux native smoke checks two close/reopen cycles while a real Herdr terminal remains live, asserts unchanged controller and terminal identities, and verifies one launch and retained output. This is a test contract until the corresponding exact-commit workflow succeeds.

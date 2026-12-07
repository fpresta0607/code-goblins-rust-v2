# Native desktop development shell

The standalone Tauri 2.13.0 shell uses the existing controller and Home. It does not contain a second scheduler, database, browser engine, or provider driver. The crate is isolated from the headless engine dependency graph.

The Workshop menu can reconnect to an existing private controller, start the bundled controller on explicit request, restart the UI, and quit without signalling Herdr or the controller. A missing or unverified connection record never grants access to another service. Only the verified loopback origin and the packaged disconnected screen can be navigated; no remote Tauri IPC capabilities or custom invoke handlers are installed.

Use the Linux/macOS candidate workflow for dependencies, native icon generation, package construction and verification. The native Cargo.lock is committed. Its initial bytes were independently reconstructed from the successful Linux/macOS recovery qualification logs (jobs 146939781356 and 146939781830), matched byte-for-byte and checked against the runners' reported SHA-256 (`bfeee0d0a15f96cf2e2474953c4a333ed585242090f2a44790249099a3f073f0`). Both platforms used the same desktop Cargo.toml. Native CI now requires the tracked lock and rejects resolution changes; the newly committed lock still requires exact-revision qualification. Production signing, real desktop clean-install and lifecycle certification, WSL2 Windows launcher, native folder picker, safe engine restart/stop, notifications and signed automatic updates remain acceptance work. Do not replace an application bundle while its engine or wrappers are active.

By default the shell reads the private `$HOME/.local/state/goblins-v2` directory. Set an absolute canonical `GOBLINS_STATE_DIR` for a different local installation and `GOBLINS_HC` for an explicitly installed Herdr Core 0.1.23 executable. Missing login or tool dependencies remain visible in the existing Home Doctor.

See [desktop lifecycle](../../docs/desktop-lifecycle.md) and [run guide](../../docs/RUN.md).

The Linux visual smoke now requires a mapped application window and a nonblank window capture under a window manager. Earlier root-window captures were black despite successful process startup and must not be cited as evidence of a rendered WebView.

The strengthened native test also starts the installed bundled controller with pinned Herdr, opens the authenticated native Home, and checks that closing the client leaves the same controller alive. macOS validation mounts the DMG and checks the actual contained executable and Home assets. These tests do not yet establish all menu controls or clean physical-device qualification.

The extended Linux native smoke checks two close/reopen cycles while a real Herdr terminal remains live, asserts unchanged controller and terminal identities, and verifies one launch and retained output. This is a test contract until the corresponding exact-commit workflow succeeds.

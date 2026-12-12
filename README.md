# Code Goblins 2.0

[![Source qualification](https://github.com/fpresta0607/code-goblins-rust-v2/actions/workflows/check.yml/badge.svg)](https://github.com/fpresta0607/code-goblins-rust-v2/actions/workflows/check.yml)

Code Goblins runs coding agents on your own machine and keeps their work in order.
You talk to one CEO, an agent that turns what you ask for into a plan.
Once you approve a plan, each piece of work is a quest, and each quest runs as a goblin: an agent session working in a Git worktree of its own, with checks that the engine runs itself.
Anything that needs your decision waits in the Command Center as one card.
The app is a Rust engine and a React interface in a Tauri desktop shell, Herdr Core keeps its terminals open, and on Windows the engine and every agent run inside Ubuntu on WSL2.

[Getting started on Windows](#getting-started-on-windows) · [In this pre-release](#in-this-pre-release) · [Coming next](#coming-next) · [Architecture](docs/architecture.md) · [Operations](docs/operations.md) · [Contributing](CONTRIBUTING.md) · [Security](SECURITY.md)

## Status of this pre-release

Version 2.0.0-3 is the third pre-release of Code Goblins 2.0.
It has been tested against stand-in agents and a fixture controller, not against live agent accounts.
No agent has a recorded passing live run yet, and the installers have not yet been run on a clean machine.
So this README says what the build does with each agent, never that an agent works.
The release contract is [production acceptance](docs/production-acceptance.md), and [capabilities](docs/capabilities.md) lists the engine's boundaries.

![Home: the CEO's greeting and composer over the night workshop](docs/screenshots/goblins-home.webp)

![A goblin's live session in a tile beside the CEO](docs/screenshots/goblins-goblin-tile.webp)

![A question waiting in the Command Center](docs/screenshots/goblins-command-center.webp)

![A quest's stage map with its checks and the project's rules](docs/screenshots/goblins-quests.webp)

These pictures show sample data from the test fixture controller, captured from 2.0.0-1 in the night theme.

## In this pre-release

### The CEO conversation and plans

- **First run** checks what your computer needs, offers Claude Code, Codex and Pi first and finds your projects folder.
  You choose which repositories to add and which agent runs your CEO.
- **The CEO conversation**: the composer on Home and the CEO row at the top of the sidebar open one lasting conversation with the CEO, which streams its answers and queues what you send while it is busy.
- **Plan review**: a plan the CEO proposes waits as a card in the Command Center, where you approve it, decline it with a note, or send it back with notes and answers for the CEO to propose again.
- **Files in messages** let you attach a picture or file, paste it or drop a folder to send its files.
- **Queued messages** can be edited, cancelled or sent next, and Send now appears only when the agent takes input during a turn.
- **Shell commands** start with `!` in an empty composer and run in a terminal tile in the chat's folder, outside the chat's sandbox.
- **Saved drafts** keep your words, queued edits, attachments and tile layout in the engine.

### Quests and checks

- **Stages** start from the verified work of the stages they depend on, and an agent that wrote or repaired the work cannot review it or run its risk check.
- **Waiting questions** free a place in the plan for the next quest while a goblin waits for you.
- **Quests tile**: the Quests tool in the launcher lists every quest under its project, with what each one is waiting for.
- **Stage map and checks**: opening a quest shows its stages as a map with one block per check, and a check opens to its command, its output and its receipt.
- **A quest's route**: a quest shows the kind of work it was sorted as, and the agent and model each of its stages got with the reason.
- **Context for each stage**: every stage starts with a recorded pack of the project notes and code that fit it.
- **The merge train**: verified work lands in order, each piece checked on the tip it will join, and the Command Center lists what is waiting and why.
- **The decision model**: Settings can let a small model help sort new work, off until you turn it on and allow a project, with a daily cap and a price ceiling.

### The Command Center

- **One card at a time**: questions from goblins, permission requests from agents, connector calls that need approval, plan reviews and high-risk work ready to merge wait here one card at a time, opened from the Command Center button in the sidebar, which shows their count.
- **Sign-in and keys** have their own cards when an agent needs you to sign in again or supply a key or project secret.
- **Answers** can be dictated or sent with a file or picture, and a correction from your answer history goes to the goblin that asked.
- **Number keys** from 1 to 9 choose an option on a card.
- **Count and notifications**: the window title carries the number of waiting cards, and Settings, Alerts turns on a desktop notification for each new card while the window is in the background.

### Tiles

- **Launcher and tiles**: Ctrl K, Search in the sidebar or the plus on any tile opens the launcher, and tiles split, resize, maximize and swap by dragging a title or with Alt, Shift and an arrow key.
- **Crew** gives each goblin session its own square, even when several goblins share a quest, and a press opens that session.
- **Charts, diagrams, tables and pictures** open from the chat in a read-only tile, and Files also previews GIF and WebP pictures.
- **Browser** shows a project's running local sites and reloads a preview as a goblin changes the site, using the Chromium you name in `GOBLINS_CHROMIUM`.
- **Terminal, files and Git**: the Terminal tile attaches to a terminal that Herdr Core keeps open, the Files tile browses a project or a quest's worktree, and the Git tile shows changes and diffs and, once a check has passed on the current commit, offers Commit, Ship as a draft pull request, and Merge.
- **Git** groups pull requests, the merge train, issues and changes in one tile across projects.
  You can read a diff in one column, side by side or in the whole file, send the CEO a note on a range of lines and open a changed file in your desktop editor.
- **Connections** previews a connector from an MCP registry `server.json` before you add it to a project.
- **Help and the tour**: Help, under Settings, About or through the launcher's search, holds four ways to start, the five ideas, the keys worth knowing and a field that asks the CEO, and it starts a five-card tour.

### Agents and keys

- **Agents from the registry**: Settings, Agents, More agents installs an agent in its own folder and probes it to see what it can do.
  A passing probe lets the engine assign work, but it does not show that the agent can finish a quest.
- **Agent sign-in**: Sign in uses the methods the agent itself reports, either finishing in a terminal tile that runs the agent's own login or offering the https sign-in address the agent gives to open in your browser.
- **Provider keys**: a key entered once under Settings, Keys is stored encrypted, is never shown again, and signs in each installed agent that reads that provider's key once a probe with the key passes.
- **Plan limits**: the Usage tile shows when a plan is at its limit and when it resets, only as its provider reports it.
- **Models** are listed by agent and account, with modes, effort levels and the prices and context sizes the catalog has.

### Settings and the desktop

- **Settings** has search, controls for text size, the send key and messages sent during a turn, and a Diagnostics section with the engine's checks.
- **Light theme** shows the workshop on Home, at work and while Away.
- **Storage** shows disk use and lets you read archived chats and old CEO replies.
  At the disk limit, cleanup starts with the oldest folders it can rebuild.
- **Back up** in Storage saves the engine's state while it runs and shows the commands for restoring or uninstalling after you quit.
- **About** lists pending updates and lets you turn on automatic adapter updates for idle agents.
- **Update Code Goblins** in the Workshop menu checks the download's signature before installing and keeps the previous build so it can return to the old engine and state if the new engine fails its first check.
  A signed upgrade and rollback still need a live run.
- **The tray** keeps the app running on Windows and macOS when you close the last window.

### Away

- **Away mode**: Shift Tab in a composer, the mode word on the Home composer or the Away row in the sidebar switches between Ask first and Away, and while Away the CEO may decide goblins' questions and plans for you, and steps that only you can take wait for you.
- **Return report**: turning Away off opens a report of what finished, what was decided for you, each with a way to change it, and what still needs you.

### Safety of work in worktrees

- **A worktree per quest**: each quest works in its own Git worktree from a fixed base commit, and the engine refuses to clean up a worktree that holds uncommitted changes or a commit that has not landed.
- **Sandboxed agents**: on Linux and inside Ubuntu on Windows every agent runs inside Bubblewrap with a home of its own, and a chat gets full access to your account only when you grant it.
- **A goblin's own screen**: on Linux and inside Ubuntu on Windows a goblin can open and use an application on a virtual display of its own, never on yours; watching that display from the app comes next.

## Getting started on Windows

### Install

Download `Code-Goblins_2.0.0-3_x64.msi` from the [Releases](https://github.com/fpresta0607/code-goblins-rust-v2/releases) page and run it.
Each release also lists a `SHA256SUMS` file to check the download against.
The installer uses the Microsoft Edge WebView2 runtime already on the machine and does not install it.

### The first launch

On its first launch the app prepares Ubuntu on WSL2 itself, in one window with a six-block meter and a short list of what it is doing.
It first checks Linux support in Windows and looks for an Ubuntu distribution on WSL 2, and it uses yours when there is one: the default distribution if that is Ubuntu, otherwise the first Ubuntu listed.
An Ubuntu that still runs on WSL 1 stops the setup with the instruction to run `wsl --set-version Ubuntu 2` in PowerShell.
When something is missing, the window lists what it will do under "Before it starts, Code Goblins will", and nothing on the computer changes until you press Prepare.
The list holds only the steps your machine needs:

1. Turn on Linux support in Windows (Windows Subsystem for Linux and Virtual Machine Platform), or update it when `wsl --version` is older than 2.4.4, and Windows asks for your permission; turning it on may need one restart, after which the app opens again when you sign in to Windows.
2. Install Ubuntu 24.04 LTS as the distribution `Ubuntu-24.04`.
3. Create a Linux user with no password, named after your Windows user name, unless Ubuntu already has an ordinary user, which it then uses.
4. Install with `apt-get` whichever of Git, Python 3, Bubblewrap, Node.js with npm, and OpenSSL Ubuntu lacks.

It asks for nothing else: no Linux user name, no password and no terms.
Then, without another press, it installs the signed engine that ships inside the installer into Ubuntu, places Herdr Core 0.1.23 beside it after checking its checksum, starts the engine and connects the window to it.
A step that fails shows what Windows or the installer printed with a Try again button, and an interrupted step never runs again without your press.
If Windows cannot reach the engine, the window points to the `localhostForwarding` setting in `.wslconfig`.
Inside Ubuntu the engine lives under `~/.local/share/code-goblins-v2` and keeps its state in `~/.local/state/goblins-v2`.

On first run, choose your agents, confirm the projects folder or browse for another one, then choose who runs your CEO.
You can pick a folder in Ubuntu or on a Windows drive.
Ship and Merge in the Git tile run GitHub's `gh` command inside Ubuntu, which the setup does not install, so install it and sign it in there before you ship.

### Claude Code with a Claude subscription

Install **Claude Agent**, the registry's `claude-acp` entry ("ACP wrapper for Anthropic's Claude"), from the agents card of the first run or from Settings, Agents.
The engine installs it inside Ubuntu, from the checked binary archive the registry lists for Linux when there is one, and probes it before it gives it any work.
Press Sign in on its row: the engine uses only the sign-in methods Claude Agent reports, and asks you to choose when it reports more than one.
A method of the terminal kind runs the adapter's own login in a terminal tile inside Ubuntu, and an https sign-in address the adapter gives appears on the sign-in step with Open, which opens it in your Windows browser, and Copy address.
Nothing in this build is specific to a Claude subscription, so whether you can sign in with yours depends on the methods the adapter reports.
Leave the Anthropic key in Settings empty if you mean to use the subscription: while Claude Agent still needs a sign-in, a saved Anthropic key signs it in with that key, and its work is then charged per use.
Your machine will be its first live run.

### Codex

Install **Codex**, the registry's `codex-acp` entry ("ACP adapter for OpenAI's coding assistant"), the same way.
It installs from npm (`@agentclientprotocol/codex-acp`) inside Ubuntu with package scripts turned off, and it is probed before any work.
Sign in offers the methods Codex reports, with no special handling for a ChatGPT sign-in or a device code.
The only key it reads is `OPENAI_API_KEY`, so a saved OpenAI key signs it in per use while it still needs a sign-in.
The 2.0 release requires a live run for Claude Code, Codex and Pi, and none has a recorded pass yet.
In this build Codex can be given work once its probe passes.
Your machine will be its first live run.

### Pi with an OpenRouter key

Install **pi ACP**, the registry's `pi-acp` entry ("ACP adapter for pi coding agent"), which installs from npm (`pi-acp`) inside Ubuntu.
Save your OpenRouter key in Settings, Keys: press Add key on the OpenRouter row, type the key into the masked field and press Enter.
On Windows the engine keeps keys in its own owner-only encrypted file inside Ubuntu and never in the Linux keyring, and the app never shows a saved key again.
Saving the key probes each installed agent that reads `OPENROUTER_API_KEY` and still needs a sign-in, Pi among them, with the key.
When that probe passes, the engine records that the key signs in Pi, the OpenRouter row says so, and Pi's sessions start with the key in their environment.
If you install Pi after saving the key, the engine tries the saved keys when the first probe asks for a sign-in.
If Pi's probe passes without asking for a sign-in, the key is not linked to it, so check that the OpenRouter row lists Pi.
Where `goblinsd` is on your path, as in a source build, `goblinsd --state-dir <state folder> key save openrouter` does the same from a terminal: it asks for the key at a prompt that hides what you type, saves it through the running engine and prints which agents it signs in.
On Windows the desktop app does not put `goblinsd` on the path inside Ubuntu, so use Settings there.
This build sets no price ceiling for a per-use key, so OpenRouter charges your account for every call Pi makes.
Your machine will be its first live run.

### Signing in on Windows

The engine never opens a browser itself for a sign-in: an agent's sign-in address is checked and handed to the app, which opens it in your Windows browser when you press Open.
Only an https address on a public host is handed on, and nothing forwards a sign-in callback from your Windows browser to a local address inside Ubuntu, so a sign-in that finishes by sending the browser to a local address cannot finish yet.
What the app offers instead is the agent's own login in a terminal tile, an https sign-in address with Open and Copy address, or, for an agent that reads a provider key, a key saved in Settings.

## Linux and macOS

**Linux.**
The release workflow builds a Debian package, `Code-Goblins_2.0.0-3_amd64.deb`, that holds the app, the engine and the web interface.
The package includes Herdr Core 0.1.23 and depends on Git, Bubblewrap, passt and Xvfb, so installing it with `apt` brings those in.
Its first run opens with a card that lists what the computer still lacks, and where `apt-get` and `pkexec` are present one Install press installs the missing packages with `apt-get` once the system grants administrator access.
A program the package manager does not have, such as uv, is listed as a step to do by hand, and without `apt-get` and `pkexec` the card lists the packages to install yourself.
On Linux the engine keeps provider keys in the desktop keyring when one answers, and otherwise in its own owner-only encrypted file.

**macOS.**
The Mac version follows the Windows and Linux ones.
The release workflow can build a disk image for Apple silicon, but the macOS sandbox is not built yet.
On a Mac every agent is therefore shown as not ready, installing, probing or signing in an agent is refused, and an agent runs only in a chat you have granted full access, without a sandbox.
On first run the app installs a missing Git, Node.js or uv with Homebrew after one press, and asks you to install Homebrew first when it is missing.

## Coming next

### Built and in review

These changes are in open pull requests and are outside 2.0.0-3.

- Checking tiers for quests, including a product test in a sandbox.
- A pinned Chromium with a separate profile for each project.
- Sign-in for MCP connectors that use OAuth.
- Root issues and scheduled asks, both in draft for after 2.0.

### Planned

- Permission modes for each chat and usage limits for per-use keys.
- A live qualification run for every agent, a qualified state that routing respects, and one ACP driver for all of them.
- An importer that carries Code Goblins 1 rulings, memory files and settings over.
- Child quests with limits.
- Stages the engine repeats until their checks pass.
- Editing playbooks and saving a plan as a playbook.
- Conversation search.
- The composer's shell mode run inside the chat's sandbox.
- Rules and skills of your own that every agent reads.
- Moving a stalled quest to another agent, and permission requests that last across a restart.
- A network of its own for each sandbox.
- Watching and taking over a goblin's own screen from the app.
- Site approval in the Browser tile.
- The phone's screens for its new pairing, with notifications and private access over Tailscale.
- The macOS sandbox, so agents run on a Mac.
- Forwarding a local sign-in callback from Windows into WSL.

## Build and launch

Prerequisites are Linux or a WSL2 guest, Git, Rust 1.95 or newer, Node.js 24 with npm, Python 3, OpenSSL 3 and [Herdr Core 0.1.23](https://github.com/herdrdev/herdr-core#install).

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

In a second terminal, `./target/release/goblinsd --state-dir "$HOME/.local/state/goblins-v2" open` opens Home in your browser with a single-use launch code.
The engine binds to loopback and serves both Home and its API.
Keep its state outside your project checkouts, on local storage.
[Run a development build](docs/RUN.md) covers signed development archives, and the [desktop shell](apps/desktop/README.md) has its own notes.

## Development checks

```sh
./scripts/check.sh
npm --prefix apps/web run test:browser
```

The browser suites run in Playwright Chromium against the fixture controller in `apps/web/tests`, and `node apps/web/tests/feature.mjs <feature>` captures any screen of the app from it.
These checks are distinct from a live agent account, a real Herdr daemon or a live GitHub delivery; [validation](docs/validation.md) records what was exercised.

## Organization

| Path | Responsibility |
| --- | --- |
| `crates/goblins-core` | State, scheduling, agents, sandbox, quests, checks, Away and the Herdr adapter |
| `crates/goblinsd` | The engine's CLI, its authenticated loopback HTTP API and web delivery |
| `apps/web` | The React app, its gallery at `#gallery` and its browser tests |
| `apps/desktop` | The Tauri desktop shell and the Windows setup of Ubuntu on WSL2 |
| `docs` | Architecture, operations, the release contract and the handoff |

[DESIGN.md](DESIGN.md) is the single design authority for the app.

## License

MIT.
Selected Code Goblins source keeps its original license.
Herdr Core is an independently supplied Apache-2.0 dependency, and [provenance](docs/provenance.md) lists the rest.

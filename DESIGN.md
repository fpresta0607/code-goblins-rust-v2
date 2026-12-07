# Goblins V2 design contract

Status: approved direction from the user's requirements, not a claim that the native shell or global CEO Home is implemented. Preserve the existing independent Rust repository, React components, original mascot, workshop illustration and role portraits. This document guides all coding agents alongside AGENTS.md.

## Product hierarchy

One CEO coordinates all registered projects, using a persistent conversation and global priority/attention feed. Workers, reviewers, chats and terminals belong to projects; a project is not a separate CEO. Home is a global chat-first command center, not the currently selected project dashboard. Selecting a project or a card opens its scoped workspace without changing the identity of the CEO conversation. Return to Home in one action. Do not introduce a CFO or separate executive layer.

## Visual system

Use the existing Goblins dark design tokens in `apps/web/src/styles.css`: canvas `#080d12`, surface `#121a1e`, border `#2a3834`, text `#edf4f0`, muted `#95a79f`, accent `#6ee7b7`. Preserve the existing asset attribution. Pixelify Sans is for branding and occasional game-like headings; Inter/system sans for reading and controls; monospace for code and terminal output. Keep character art as meaningful decoration or role identity, never a substitute for real task status. Preserve the original crowned CEO, builder, reviewer, tester, planner and finisher atlas, workshop, mascot and Pixelify Sans branding. Aim for an 80s arcade/streaming overlay feel through pixel headings, restrained jade/amber highlights, and lightweight 2D motion built from the original atlas rather than generic robot icons or heavy effects. No Blender, 3D-rendered loops or replacement character art. Working motion follows reported activity; waiting and attention have bounded effects, and reduced-motion mode keeps the original portraits static. Keep text/code clear and avoid flashing, noisy backgrounds or animation that implies activity without runtime evidence. Provide static reduced-motion states. Use the existing focus outlines, icon set and component spacing. Avoid giant dashboard metric cards, redundant toolbars and excessive decoration in working panes. All text and controls must remain legible at narrow widths and when zoomed.

## Desktop Home

- Collapsible left sidebar: global Home, new conversation, projects with activity/attention counts, recent conversations, settings. Keep the machine connection indicator available.
- Center: persistent CEO conversation and modern multiline composer. Project/context chips, attachments, model/harness auto/manual selection, MCP availability, permissions and send/stop controls. Show action status and tool activity inline, collapsed when appropriate. Preserve draft and scroll position across navigation.
- Optional right-side Command Center tile: CEO action-required cards, ordered by actionable urgency and time, plus compact links to active and queued work. It is a functional inbox, not a decorative summary. Empty state: no decisions currently required. A disconnected feed must show stale/unknown, not empty.
- The `+` button first creates a real blank tab. Inside that tab, a searchable tool picker offers chat, terminal/shell, browser, IDE/files, Git/changes, tasks, board/graph, resources/diagnostics, verification, context, MCP/connections and Command Center. Choosing a tool retains the tab identity, dock placement and project scope; no command launches merely by choosing its tile. A layout control can create a blank split to the right or below. Keep the existing FlexLayout implementation and per-project layout persistence. Add a separate global Home layout identity. Independent tiles have stable identities; closing a view does not stop a session. Use draggable tabs, resizable splits, maximize/restore, keyboard switching, and qualified pop-out windows only once their lifetime/ownership is tested.

## Attention cards

A card identifies its project, task, request type, short reason, recommended next action, available evidence, and supported actions. Examples: review a verified diff, authorize a tool request, reconnect a harness, resolve a conflict, answer a blocking question, approve publication, or acknowledge a resource shortage. Show honest distinctions among queued, running, awaiting decision, verified, PR opened, merge queued, merged, and cleanup pending. Never imply verification from a worker's text or present fabricated activity counts.

Preserve V1 card behavior as the migration target: global inbox, one-at-a-time card stack, asker identity, recommendation and editable radio choices, explicit Send decision, Skip, attachment drafts, execution output with exit status, delivery receipts, browser sign-in/credential requests, review and shipped cards, and decision history. A failed delivery is distinct from a sent answer. Open a card to the exact task/conversation/diff. Approve or decline only a current supported request with the relevant scope, candidate, and revision. Snoozing or dismissing a notification cannot grant an approval or unblock a task. Persist card state on the backend and show the same queue on desktop/mobile. Group repetitive observations; don't duplicate an approval card after reconnect. See `docs/native-command-center.md` for the backend contract.

## Project workbench

A project workspace opens with conversation and relevant work, not a forced fixed arrangement. The file/IDE pane should support project-scoped file tree, read/edit, syntax highlighting, exact-revision saving, diff and diagnostics. Language server features depend on configured tools; do not imply full IDE functionality from a read-only file browser. The native Browser pane includes real tabs, URL, navigation, refresh, local previews and developer diagnostics; agent control requires scoped permissions. Untrusted websites must never share the privileged Goblins control surface or controller credentials. Retain existing Herdr terminals and their attach/reconnect semantics.

## Phone

The same global CEO conversation and attention queue are the primary views. Use one focused pane at a time, a project/chat drawer, a tile picker, safe-area-aware composer and compact header. Open cards into their scoped view, back to the same scroll position. No miniature desktop grid. Push notifications may point to cards after authenticated pairing; approval authority stays with the backend. Phone use is remote control of an available host, not a claim that a phone runs the Linux execution runtime.

## Application lifecycle and setup

The app must feel complete from installation to exit: native installer, resumable first-run setup, Help & setup available before adding a project, account connection and troubleshooting, About, Restart UI, Restart controller, Quit app, Stop engine, and signed update/rollback controls. Distinguish view lifetime from engine lifetime and preserve active jobs where the qualified runtime supports it. Multiple AI accounts and per-host scoped grants use the universal registry; do not copy raw credentials or live database files between machines. See `docs/desktop-lifecycle.md` for platform-specific behavior and acceptance. The browser Help & setup guide is an initial UI feature; native lifecycle operations still require shell implementation.

## Reference evidence

- [Awesome DESIGN.md](https://github.com/VoltAgent/awesome-design-md): repository-level design instructions; not a visual template to copy wholesale.
- [Claude chat home (Mobbin web)](https://mobbin.com/screens/e8c0af18-6e3a-4273-93c1-935e958ff8b3): compact sidebar and central composer.
- [Claude split workspace (Mobbin web)](https://mobbin.com/screens/ea9df9ea-cd7c-453a-8744-8a2fa3f34ff3): chat beside a live preview.
- [Bolt coding workspace (Mobbin web)](https://mobbin.com/screens/38707e43-1f98-49b6-9d21-7c607db610d3): side-by-side chat, code and console tabs.
- [Graphite code and agent view (Mobbin web)](https://mobbin.com/screens/c450a8b2-7986-4be5-bd77-abf387bde25f): file/code inspection with an adjacent agent conversation.
- [Claude Code desktop documentation](https://code.claude.com/docs/en/desktop#arrange-your-workspace): documented native pane arrangement, file editing, diff, browser, terminals, plan and task views. [Browser pane](https://code.claude.com/docs/en/desktop#browse-external-sites) describes real tab navigation and a separate browser profile.
- [Introducing the Codex app](https://openai.com/index/introducing-the-codex-app/): project-organized threads and review of agent changes. [Codex April 2026 update](https://openai.com/index/codex-for-almost-everything/): in-app browser, multiple files and terminals, PR review and remote devboxes.

Mobbin returned web alternatives, not actual native Claude Code or Codex captures in the current search. Use official desktop documentation for those specific product capabilities. Maintain the Goblins identity; do not copy a reference's visual branding.

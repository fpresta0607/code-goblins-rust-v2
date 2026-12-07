# The Goblins Workshop: V2 design system

Status: owner-directed design contract. This is the canonical experience and art direction for V2, not a statement that all implementation gates are complete. It supersedes conflicting older UI layout and art restrictions, not the security, permission, runtime or delivery contracts.

## North star
A joyful, colorful, finely pixelated fantasy workshop inside a fast Mac/iOS-inspired development environment. One durable CEO and a recognizable crew of Goblins. Draw on the owner-approved V1 identity; evolve it before replacing it. Art should be friendly, warm, whimsical and expressive: smiling jade goblins, sky blue, lavender, sunny gold, cream, bright accents, detailed stepped silhouettes. No horror, snarling faces, skulls, generic robots, noisy gradients, fake progress or generic AI dashboard cards. The uploaded pixel-art mood reference informs color and density; do not copy or redistribute it.

## Product model
- CEO: one durable cross-project conversation. No second executive and no duplicate startup.
- Project: repository, worktree, context and permission boundary. Manage or select it when needed; it must not dictate every visible pane.
- Conversation: persistent messages, turns, drafts, queued messages, model selection and history.
- Session: runtime identity and capability negotiation. Navigation must not create, steer, stop or duplicate execution.
- Task: durable orchestrated objective with dependencies and verification.
- Tile: disposable view with stable identity onto a conversation, terminal, file, browser, review, graph, settings or resource data. Multiple views may refer to one session.

## Layout and interaction
- Default target: full-height global CEO chat. No compulsory board, empty split, terminal or large project sidebar. Keep a compact optional/pinnable activity rail or drawer for CEO, decision inbox, active/recent sessions, search, projects and settings. Project filters affect the list, not all visible panes.
- Like the user's browser-new-tab reference: plus opens a real blank tab, with a centered short search, compact launcher choices and suggested authorized work. Searching files/sessions/URLs is a separate integration; do not advertise it until supported. Existing FlexLayout owns docking, splitting, drag, resize and maximize. Selecting a tool fills its existing tile and does not launch a job. Preserve stored layouts and scope; migrate with compatibility tests. No free-form canvas.
- Selecting a Goblin or inline delegation opens its exact live conversation beside CEO or in a selected tile. One shared conversation renderer for CEO and workers: streaming text, collapsible tool output, plan, context, file/terminal links, provenance, queue/steer and scoped permissions. Show capability-dependent controls honestly. Keep context visible but concise.
- Live crew is a temporary drawer or optional tile, not a permanent status wall. Show original character, session title, role, provider mark as secondary, actual state and project context. One character consistently identifies one conversation across views, machines and reconnects. Role must come from explicit controller CEO binding/task-stage metadata, never from provider brand or a title guess. If role is unknown, use a friendly neutral Goblin. Distinguish same-role sessions with stable conversation identity and text; do not randomize on render. Use existing scope-aware navigation until cross-project docking is qualified.
- Phone: one focused pane, safe-area composer, tap-friendly navigation, back to prior scroll/draft, no miniature desktop. Respect keyboard focus, 44px touch targets and reduced motion.
- Full-bleed working panes, one toolbar per pane, minimal border layers, no cards in cards. Use dividers and spacing before boxes. Progressive disclosure for long output and advanced settings. Short labels with useful accessible names.

## Art and motion
Preserve V1 mascot, role atlas, workshop scene, baby/specialist portraits where useful, and original attribution. Bring back the V1 mint-to-sky-to-lavender brand gradient. Pixelify Sans for short headings; readable system/Nunito for UI and JetBrains Mono for code when the actual licensed local fonts are present. Use the original art as the production baseline, and create optional original pixel-art packs with editable SVG/grid source, consistent palette and character silhouettes. New art can replace a role only after visual review; retain the old pack as a fallback. Do not force 3D or heavy runtime animation. If porting V1 3D-rendered sprite sheets, treat them as static pre-rendered 2D assets and inspect whether they fit the brighter art direction.

Character states: idle/blink; queued/waiting; running/role-specific work; streamed output/subtle cursor; actual message handoff/scroll or envelope; actual permission request/lantern; rate limited/rest with a real reset time if known; failed/concerned; disconnected/static; verified task/brief celebration only after verification receipt. Never infer activity or percentages from generated text, stale data or animation. Finished turn is not a verified delivery.

Use CSS steps, transform/opacity and short bounded transitions; suspend offscreen work, respect prefers-reduced-motion and user motion preference. No constant full-screen loop, WebGL, video, gratuitous motion or unbounded animation per message. Keep animations out of text and code. Store images and fonts locally; use efficient dimensions, lazy-loading where appropriate and no runtime third-party requests. Record provenance, original license and dimensions of every art asset. Provider/vendor icons identify services, never a Goblin's identity; restore licensed V1 connector assets and retain trademark attribution.

## Component and token contract
- Primitive tokens: palette, font families, space scale (4/8/12/16/24/32), radii (8/12/18), duration (120/180ms), eased motion.
- Semantic tokens: canvas, surface, raised, text, muted, divider, focus, action, info, warning, danger and brand gradient. Daylight variant may be previewed; do not claim complete light theme until audited.
- Components: PixelGoblin, stable character identity, ActivityLabel, CrewSessionRow, QuestHeading, LauncherChoice, StreamMarker, shared agent composer, compact tool call, handoff receipt, decision control, provider mark, dock header, empty/error/loading/stale states.
- Each new primitive is typed, accessible, composable, documented, fixture-previewable and tested. Do not invent new arbitrary colors or nested cards in feature panes. Native HTML controls first; use vetted headless primitives for harder interactions. No new large component system just to change colors.
- Keep one source of truth for components. A shadcn-compatible registry should distribute reviewed editable files and theme tokens, not invent a separate runtime. A local developer showcase must not call real agents or fake production evidence.

## Universal agent UI
Rust owns durable identity, authority, execution, verification and policy. ACP negotiates agent communication, AG-UI projects ordered runtime events, A2UI describes allowlisted native components. These are complementary. Use shared normalized events, dedupe by stable identity/cursor, reconnect without replaying uncertain commands; separate actual tool/agent messages from summaries. Multiple tiles observing one turn should share a single subscription/cache, use bounded/virtualized histories, stop expensive rendering when hidden. Current polling/basic catalog are migration work, not final compliance. Extend the existing A2UI schema validator/catalog with typed Goblins adapters; reject unknown/unsafe props, arbitrary HTML/JS/CSS, generated URLs and any permission bypass. Explicit scoped backend actions remain authoritative; choices can prepare a draft but not grant permission.

## Approved research procedure
Before changing UI, read this file, root DESIGN.md and AGENTS.md, inspect current component and actual reference screens. Use [Awesome DESIGN.md](https://github.com/VoltAgent/awesome-design-md) for design analysis, Mobbin for real relevant navigation and interaction patterns, Context7 for pinned APIs. Use [shadcn/ui](https://github.com/shadcn-ui/ui), [Radix](https://github.com/radix-ui/primitives), [8bitcn](https://www.8bitcn.com/), [Pixelact](https://pixelactui.com/) as source/reference candidates; [Motion](https://motion.dev/), [Streamdown](https://github.com/vercel/streamdown), [TanStack Virtual](https://tanstack.com/virtual/latest/docs/introduction), [Lobe Icons](https://github.com/lobehub/lobe-icons), [Simple Icons](https://simpleicons.org/) selectively for justified gaps. These are candidates, not installed dependencies or automatic license approval. Inspect the exact item license, dependency compatibility, keyboard/mobile states and bundle cost; pin versions and retain notices. Do not install everything or replace FlexLayout, xterm, React or Rust orchestration. Never use reference-product branding as Goblins art. Record inaccessible research rather than inventing evidence.

## Acceptance and integration sequence
1. Land canonical docs, tokens, asset provenance, reusable primitives and offline fixture preview.
2. Restore permitted V1 assets/fonts/provider marks; introduce friendly optional originals; compare visually with V1.
3. Migrate existing welcome, launcher, chat and crew identity incrementally. Preserve every action, draft, permission and stable ID.
4. Qualify CEO-first global Home, optional rail and cross-project scoped tiles with existing saved layout migration. Actual agent handoffs, one shared event stream, worker parity, mobile focus and native shell.
5. Adopt approved component registry and custom A2UI catalog with validated data/actions. No model-specific UI forks.
6. Run npm typecheck/build/unit/browser tests and relevant Rust checks; test actual desktop, narrow dock, phone, keyboard, zoom, contrast, stale/error/empty/loading, reduced motion, close/reopen and multi-agent load. Capture real screenshots for README, record commit and fixture/live boundaries. No fake screenshots, completion badges or unverified release.

A UI change is not complete until the relevant checks and independent review are recorded. Design-system completion is part of E03/E10/C01/C02 and the desktop/mobile acceptance gates, not a substitute for them.

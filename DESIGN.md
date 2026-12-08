# Goblins design

This file is the single design authority for Goblins V2.
It states decisions only.
To change a rule, edit it in place; never append a correction beneath it.
The owner set this direction on December 8, 2026.
Where the code differs from this file, the code is behind.

## Product in one screen

You talk to one CEO.
The CEO dispatches goblins, and each goblin is one agent session.
You open a goblin only when you want to see its work.

- **CEO**: one durable conversation. It is Home.
- **Goblin**: an agent session with a character, a name and a live stream.
- **Quest**: the UI word for a task.
- **Project**: where a quest is dispatched (repository, worktree, permissions). It is a chip on the composer, not a place to navigate to.
- **Tile**: a view of one goblin, terminal, diff or file. Closing a tile never stops a session.

## The look

The structure is a modern agent app, in the family of Claude and Cursor: quiet, typographic, with room to breathe.
The character is retro arcade, and it is carried by exactly four elements.
Everything else stays plain so those four stand out.

1. **Goblin portraits.** The original 2D goblin crew, brought to life with small stepped movements.
2. **Pixel headings.** Pixelify Sans on the wordmark and large headings, with the brand gradient (mint, sky, lavender).
3. **Keycap buttons.** A hard bottom edge on the primary action. One per view.
4. **The dialogue frame.** Stepped corners on the decision card, and nowhere else.

The default theme is night: deep indigo with mint and lavender light.
A light theme ships with it through the same tokens.

## Layout

- **Crew sidebar.** Wordmark, New quest, the CEO pinned on top, then one plain row per goblin: portrait, name, one status word. Settings sit at the bottom. It collapses to a 56px column of faces.
- **Home.** The CEO's greeting and one composer, centered, over a pixel night sky of moon, stars and cloud ridges. One line under the composer counts what needs you, what is working and what is queued. The sky appears on Home only, never behind a working tile.
- **Dig in.** Clicking a goblin opens its live session as a tile to the right of the chat.
- **Tiles.** They split right or down, resize, maximize, close, and swap by dragging the title. They snap to a grid. There is no free canvas.
- **Tile chrome.** One thin title line: portrait, name, harness mark, new tile, close. No tab strip, no second toolbar.
- **Stream.** One renderer for the CEO and every goblin. Tool activity folds to one line with a count and opens on click.
- **Decisions.** One card docked above the composer, with numbered options, a recommended mark and keyboard hints.
- **New tile.** A plus opens a new tile, and an empty tile is the launcher: one search field, a short grid of tools, and suggestions from your active work. Ctrl K opens the same launcher. It is the only menu of tools; there is no tab list and no separate palette.
- **Phone.** One focused pane, a composer that respects the safe area, and 44px touch targets. No miniature desktop.

A decision card exists only for a decision the CEO cannot make under its existing authority.
Progress and results belong in the CEO's messages.

## Rules

These rules remove the look of generated UI.
Each has an automated check, and a change that fails a check is not done.

| Rule | Check |
|---|---|
| No disclosure carets or dropdown arrows. No `<details>`. A foldable row is clickable as a whole and shows its count | Source lint |
| No pill shapes. State is one plain word or the goblin's animation. The composer may carry two chips at most | Source lint (`rounded-full` on portraits only) |
| No dot or bullet separators between pieces of metadata. One secondary line per row | Source lint |
| No truncated primary labels. Titles are written short and wrap to two lines. Tiles have a minimum width and reflow | Browser check for clipped text |
| Border depth of one. Lists use spacing and dividers. Chat text sits on the canvas with no bubble | Browser check for nested visible borders |
| Labels are two words or fewer. No helper text and no disclaimers. An empty state is one line | Copy budget in the gallery |
| Spacing comes only from the scale: 4, 8, 12, 16, 24, 32 | Source lint for arbitrary values |
| Colors come only from tokens | Source lint for hex colors outside the token file |
| Pixelify Sans is used at 18px and above only. No text is smaller than 12px | Source lint and browser check |
| One primary action per view | Review against the gallery |

## Tokens

All values live in `apps/web/src/styles/tokens.css` and nowhere else.
The file has three layers: primitive (raw palette and scales), semantic (canvas, surface, text, muted, divider, focus, action, success, warning, danger) and component.
Night values sit on `:root` and light values on `[data-theme=light]`.

- **Type.** Pixelify Sans for display, JetBrains Mono for code, and one body face chosen by the owner. Five sizes: 12, 14, 16, 20, 28, plus one hero size (40) used once, on Home.
- **Space.** 4, 8, 12, 16, 24, 32. Section, block and inline gaps are named tokens.
- **Shape.** Two radii, one for controls and one for surfaces. Stepped corners belong to the dialogue frame.
- **Brand gradient.** Mint to sky to lavender at 105 degrees, used on pixel headings only. Night uses V1's stops; light uses deeper stops of the same hues so the heading keeps its contrast.
- **Edges.** The composer, the dialogue frame and the keycap carry the only strong outlines. Everything else separates with space or a divider. On Home the composer's edge is the brand gradient with a soft glow, and that is the only glow in the product.

## Goblins

Each conversation keeps one character across views and restarts.
The role comes from the controller (CEO binding or task stage), never from the provider or a guess.
An unknown role uses the neutral goblin.
Provider and connector logos identify services and never stand in for a goblin.

A portrait has four states: still, working, waiting and done.
A state changes only when the real runtime state changes.
Animation is a small stepped movement of the unchanged portrait, played with CSS `steps()`.
With reduced motion, every portrait is still.

Art is the original V1 crew: the role atlas and the two specialist atlases.
Record the source, license and dimensions of every asset in `apps/web/NOTICE.md`.

## Motion

Transitions take 120ms or 180ms and use transform and opacity only.
Nothing loops for decoration.
Motion never implies activity that the runtime has not reported.
`prefers-reduced-motion` turns all of it off.

## Words

Use sentence case.
The UI says CEO, goblin, crew and quest.
A status is one word: working, waiting, done, failed, offline.
Never show a state the controller has not reported, and never show a finished turn as a verified delivery.
A control for something unavailable is absent or disabled.

## Components

Shared primitives live in `apps/web/src/ui`, and each one appears in the gallery at `#gallery` in every state and both themes.
A feature composes primitives; it does not restyle them.
A new primitive needs a gallery entry and a line in this file's rules if it adds one.

Not part of the design: tab-docked panes, a background illustration behind working panes, keycap tabs, status pills, the Arcade and Minimal appearance switch, 3D-rendered goblin loops, and the pixel crew sheet.

## How to change the UI

1. Read this file and open the gallery.
2. Find the pattern in real products with Mobbin.
3. Look for candidate component code in shadcn, 21st.dev or Magic Patterns, and check the API with Context7.
4. Build from tokens and the primitives in `src/ui`.
5. Run the design checks and compare screenshots in both themes.

## References

- [Claude home](https://mobbin.com/screens/e8c0af18-6e3a-4273-93c1-935e958ff8b3): a greeting, one composer and a slim sidebar of plain rows.
- [Cursor agents](https://mobbin.com/screens/ef7c23a0-61cc-4d41-8988-7c3d84610f2f): each agent as a quiet row with one status.
- [Cursor workbench](https://mobbin.com/screens/facfdb37-d755-40d8-b4c9-40f630d826f3): one thin row of text tabs.
- [Bolt.new](https://mobbin.com/screens/38707e43-1f98-49b6-9d21-7c607db610d3) and [Lindy](https://mobbin.com/screens/9f4affd5-f387-4149-860e-95c83f9bbba5): chat on the left, work on the right.
- [Replit agent](https://mobbin.com/screens/20a3ac62-d3ef-4bd1-9feb-235af79faa5c): tool activity folded to one line.
- [Productboard](https://mobbin.com/screens/a4aa36d8-9151-4cc1-bec6-704a1bb846ce): a decision docked above the composer.
- [Cloudflare AI Playground](https://mobbin.com/screens/7f00be02-2c7c-4b74-b3d2-f15fd334fe55): parallel agents as equal columns.

References show structure only.
Goblins never uses another product's branding.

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
- **Goblin**: an agent session with a character, a short name and a live stream. It is identified by its quest first, then its name, its repository and its harness mark.
- **Quest**: the UI word for a task.
- **Project**: where a quest is dispatched (repository, worktree, permissions). The CEO works across every project and decides where a quest goes; you name a project in words when it matters. It is not a control on the composer and not a place to navigate to.
- **Tile**: a view of one goblin, terminal, diff or file. Closing a tile never stops a session.

## The look

The structure is a modern agent app, in the family of Claude and Cursor: quiet, typographic, with room to breathe.
The character is retro arcade, and it is carried by exactly five elements.
Everything else stays plain so those five stand out.

1. **Goblin portraits.** The 22 goblins of the V1 crew, each with its own eight-frame loops for what it is doing.
2. **Pixel headings.** Pixelify Sans on the wordmark and large headings, with the brand gradient (mint, sky, lavender).
3. **Keycap buttons.** A hard bottom edge on the primary action. One per view.
4. **The dialogue frame.** Stepped corners on Command Center cards and on the alert that points to one, and nowhere else.
5. **The working goblin.** A small pixel goblin that acts out what a goblin is doing while it works, and the terminal-style receipt a finished quest leaves in the chat.

The default theme is night: deep indigo with mint and lavender light.
A light theme ships with it through the same tokens.

## Layout

- **Crew sidebar.** The original app icon and wordmark, New quest, Search, the Command Center, the CEO pinned on top, then one plain row per goblin: portrait, quest, then name, repository and harness mark, with a state mark at the end. Away and Settings sit at the bottom. It collapses to a 56px column of faces.
- **Home.** The CEO's greeting and one composer, centered, over the night workshop scene, with its art at the edges and open sky behind the composer. Nothing sits under the composer: a waiting card shows on the Command Center entry in the sidebar, green with its count, and on a phone in the top bar.
- **Dig in.** Clicking a goblin opens its live session as a tile to the right of the chat.
- **Tiles.** They split right or down, resize, maximize, close, and swap by dragging the title or with Alt, Shift and an arrow key. The tile a drag would swap with shows an outline in the focus color, with no motion. A maximized tile takes the whole window beside the sidebar, over the CEO's column, and the same press or Escape returns it; a long review reads best this way, with the document scrolling and the notes staying in view. They snap to a grid. There is no free canvas. Thin lines divide the tiles from one another and from the CEO's column.
Only Home and the CEO's conversation show the workshop scene.
A goblin's conversation tile has a quiet, static gradient from the theme's tokens in both themes.
Other tiles have no gradient or art of their own.
- **Tile chrome.** One thin title line: portrait or icon, name, a short detail such as the repository or the address, one action that belongs to the tile where it needs one, new tile, close. No tab strip, no second toolbar. The title has room above it and never touches the top edge. A tile shows that it has focus by light on its top edge: when it takes focus the light runs once from left to right and then rests as a thin line. No word says a tile is in focus.
- **Stream.** One renderer for the CEO and every goblin. Each action a goblin takes is one row: an icon, a verb and its target, with the result at the end. A row opens on click to show the command and its output, or the edit. A call to a connector wears that connector's logo and reads as its name and its tool in words. A helper a goblin starts is a row with its own face that opens the helper's session. A plan a goblin writes is a checklist with a block meter. A long run of finished actions folds to one line with a count, thinking folds to one line with its duration, and long output shows its first lines with one line that opens the rest. Numbers, charts, tables and pictures a goblin produces render in the stream at the point where it produced them. They are drawn from the theme's tokens and switch with the theme; only real pictures and live pages keep their own colors. A file a goblin produces opens in a tile, never in another window. While a turn runs, its last line is the working goblin beside the harness's own word for what it is doing, and it reads Compacting, Retrying with the attempt and reason, or Stopping when that is the truth. The goblin acts out what the turn last reported. It is the stream's only animation, it shows no clock, and it moves in whole cells by a stepped transform alone. The CEO's chat shows it the same way whenever the CEO is in a turn, and shows nothing moving when it is not. A finished message ends with one quiet line: the speaker's face, the date and time it finished, and Copy, which copies that message. The stream follows new output until you scroll up, and then offers one control to jump to the latest.
- **Command Center.** A tile that holds everything waiting on you as a stack of cards, one at a time: a question, a permission an agent asks for, a sign-in or credential step, a review of a finished quest. A question card shows who asks, the question, short notes, radio answers with the recommended one marked, a free answer, and Send decision. A permission card shows the exact command or file change an agent asks to make and the folder it works in, and answers it with Allow once, Allow in this chat or Decline; the agent then runs it itself, and its stream shows the command and how it ended. Each conversation has one permission mode: Supervised asks before commands and file changes, Auto-accept edits asks before commands only, and Full access asks for nothing. A command you must type into opens a terminal tile beside the conversation. A step card lists only the steps that need you, and a secret goes to the keychain without a goblin seeing it. A review card shows the checks, the size of the change and its evidence, with Merge and Send back; it opens here, not in a separate browser. A plan review fills the tile: the plan on the left and your notes on the right. You mark a phrase, a part of a diagram or a point on a picture, type or dictate a note, and send the notes back or approve. Marking anything puts the cursor in the note field with that mark attached. Every note wears its number where it points: a small numbered square beside the phrase, on the stage, or on the corner of the hollow square that leaves a marked spot visible, and the same number leads the note in the list. The mark being written wears the next number. Pressing a number in the plan goes to its note, and pressing a note shows its mark. The note field says what the note will attach to and adds it with its arrow or Enter; nothing is sent until you send. A question in the plan sits where it belongs in the text, one press answers it, and the answer joins your notes. Notes and answers go back together with one action, Send. With nothing in your notes the actions are Approve and Decline. Once a note or an answer is there, Send takes their place, because sending them is your answer. One line under the action says what it does. While a card is waiting, the Command Center entry in the sidebar is the green keycap with its count. The CEO's chat is a live conversation, as with any coding agent: you talk and the CEO answers, streaming, and it brings you only what matters to someone overseeing the work. The CEO is the one voice of the workshop: it answers anything about the goblins and the orchestration, checks in on how things are going, reports progress in its own words, explains, and shows visuals, mock-ups and finished pieces as components in the conversation. However many cards wait, the chat says so in one quiet line with their count and no control; the cards are answered in the Command Center. The chat never repeats the card and carries no Command Center button.
- **Plans and playbooks.** A playbook is a saved graph for one kind of work: design work, a bug fix, a new feature, a security review. The CEO picks the playbook that fits and proposes it as a card in the Command Center. The card lists the stages in order, with stages that run together side by side; each stage shows its goblin, its harness and model, and how many skills and connectors it carries. Choosing a stage shows why its model was routed: a six-axis radar of what the stage needs, drawn dashed, against the model, drawn solid, then the lane, the fallback, the skills and the connectors. You can edit the graph, save it as a playbook, add a note to any stage, and approve.
- **Checking.** Every quest carries one of four checking tiers: mechanical, standard, deep or critical. The plan card names the tier, and a finished quest shows one line of what was checked and by whom, which opens to the evidence. Only a critical quest waits for you before it merges. A check is one block: filled when it passed, the danger color when it failed, hollow when it has not run.
- **Quests tile.** One row per quest, grouped under the name of its project. A quest that waits says what it waits for in its one secondary line. Opening a quest shows its stage map, and it reads as a roadmap, never as a list: each stage is a node, a goblin's portrait in its round frame with its state mark, its name and one block per check, and the nodes are joined by one line that branches where stages run together and joins again after them. The line is drawn in the action color as far as the work has got and in the divider color beyond it. Stages have no boxes. The map runs left to right where the tile is wide enough for it and top to bottom where it is not. It changes while you watch, one node or one block at a time, when the engine reports a change, and nothing else moves. It is the plan card's graph, live. Choosing a stage shows its checks as a timeline that hangs from that stage: the stage's portrait and name are repeated at the head of one vertical line, and each check is its block on that line, top to bottom in the order the checks run. The line follows the map's rule, the action color as far as the work has got and the divider color beyond it, and a check that has not run is dimmed. Each check has its name, one line that says in plain words who ran it and on which commit, and its result at the end, with a count of what failed where it has one. A check opens to its evidence beside the line, set apart by the list spacing above and below: the command and its output, one sentence of what was found, and the receipt. A stage with no checks says so in one line. The timeline is the same at phone width. Under the quests, Rules lists the project's standing rules, each with its count now and before; a rule that slipped is in the danger color.
- **Settings.** Settings has two parts: its sections down the left side under short group headings, with a search field above them, and one section at a time on the right. The groups are Preferences (General, Alerts), Agents (Agents, CEO, Keys, Decision model), Projects (Variables, Connectors, Playbooks) and This computer (Phone, Storage, Diagnostics, About). In a narrow tile and on a phone the sections come first and the open one covers them, with a back arrow. Each setting is one row: its name, one short line that says what it does, and its control on the right, with a way back to the default once it is changed. A setting that can differ by project applies to all projects, and a picker at the top of its section switches to one project, where a row says whether it follows the default. Settings shows a setting only when the engine or the app acts on it. Diagnostics lists each check the engine reports for this computer and each project's routing, one row each with its check block and one line, and reads them again on a press. About shows the app's version and offers an update as the tile's one keycap, and a waiting update marks About in the list. Agents lists the main agents first, each with its logo and its accounts grouped beneath it, then the others on the computer, and More agents opens the registry. Each account row shows the email or key name the account reports, its version, whether its work is charged to a plan or per use, and one action: install, update or sign in. A key row says what the key is used for. Keys live in the keychain and are never shown again.
- **Help.** Help is a tile: a field that asks the CEO, the tour, the five ideas, four ways to start, and the keys worth knowing. The five ideas are the CEO, a quest, a goblin, the Command Center and Away, each as one short entry that opens the real thing.
- **Tour.** The tour starts once, immediately after first run and before the CEO's first message.
A layer over the whole app dims everything except the real control for each idea in turn: the CEO's composer, a quest and how it is checked, a goblin in the sidebar, the Command Center entry and the Away switch.
A small card beside the control explains the idea in two sentences or fewer and offers one press to use it.
Next and Back move between cards, and Escape or End tour leaves on any card.
Focus moves into the card and returns afterwards.
Reduced motion shows no movement.
The tour never returns by itself and can always be started from Help.
- **Usage tile.** One tile for what has been used this month: each plan as a block meter against its limit with its reset time, each per-use key in money against its cap, and GitHub Actions minutes and cost by repository. A goblin's tile shows a context meter in its title line that opens to what fills the context and when it will compact.
- **Alerts.** When a card arrives while you are elsewhere, the Command Center button turns green with its count and one alert in the dialogue frame names the goblin and opens the card. While cards wait, the window title carries their count, as in (3) Goblins. When the window is in the background, each new card raises one desktop notification that names who asks and the card's title, never a command or a secret; Settings turns notifications on. What's New shows a release's changes one at a time and then what comes next, once, the first time the app opens on that release and never over a card that waits for you, and Settings opens it again.
- **Composer.** One field with attach, dictate and send, and one quiet word for the mode. Nothing else. The CEO's harness and model are chosen once at setup and changed in Settings, goblins are routed, and the CEO picks the project, so the composer asks for none of them. Typing a slash lists the skills and commands the harness offers, and typing an at sign lists files and goblins. An exclamation mark typed into an empty field opens a command: the send key reads Run, and the command starts in a terminal tile in the conversation's folder and never reaches the goblin. Only words you type open a command; words a goblin offers and you pick are always a message. Files are attached with the attach control, a paste or a drop, and a paste over 8 KiB is kept as a file instead of filling the field. Each attached file is one line above the field with its name, its size and a control that removes it, and a message carries at most eight. Connections live in their own tile. Every composer on screen sits on one line: the CEO's and a goblin tile's beside it have the same height and the same distance from the bottom edge. Dictation follows focus: one shortcut starts it from anywhere in the app, and the words go to the composer of the pane that has focus. Selecting text with the pointer copies it when the pointer is released, and a copy the browser refuses says Not copied.
- **Modes.** There are two: Ask first and Away. In Ask first the CEO brings every decision it may not make alone to the Command Center. In Away it decides within the authority you gave it and reports when you return. Shift Tab switches, and the outline of the composer shows which is on: the brand gradient for Ask first, gold for Away. The sidebar's Away row is the same switch.
- **Walls.** The workshop scene fills Home and the CEO's conversation only, with no empty band.
Home shows it around the greeting, and the CEO's conversation shows it under a veil of the canvas color, calmer where most reading happens and lighter toward the foot.
A goblin's conversation tile shows a quiet, static gradient from the theme's tokens instead, in both night and light.
Text and marks keep their contrast against the actual wall or gradient, measured on the rendered page.
Code, a terminal, a diff and a live page sit on an opaque panel. The scene follows the workshop: the working scene while a conversation is open and the Away scene while Away is on. Each scene is one small file of at most 200 KB, loaded once and only when shown, and the canvas color stands in until it has loaded. The light theme shows the same scenes in a daylight palette, drawn from the same pixel art.
- **New tile.** A plus opens a new tile, and an empty tile is the launcher: one search field, a grid of nine tools (goblin, terminal, browser, files, Git, quests, Command Center, connections, usage), and suggestions from your active work. The search finds goblins, files, quests and settings. Ctrl K opens the same launcher. It is the only menu of tools; there is no tab list and no separate palette.
- **Browser tile.** A slim browser of its own inside a tile: one line at the top with back, forward, reload and the address, and under it the page a goblin is driving, live, with one line that says who is acting. With no page open it shows the running local sites as cards, each with the site's name, its project, the goblins working on it and a picture of its first screen, and a press opens one. A local site of the project updates in the tile as a goblin's edits land, with no press. Take control is one press; while you drive, goblin calls are refused and the line says so, and Release, closing the tile or a lost connection hands back. While in control it opens any http or https address; a file or any other address is refused in one plain line. The page is drawn as a picture inside a bounded area and never looks like part of the app. At phone width it shows the page without control.
- **Git tile.** Everything about the code and its host is grouped in one tile, laid out after T3 Code's pull requests page, for every project at once. The tile's title is a menu of four sections: Pull requests, Merge train, Issues and Changes. Pull requests is one list across all projects, most recent activity first: each row has its state icon, the project and number, the title in up to two lines, how long ago it last changed, its checks as one mark, and the lines added and removed. Above the list sit a search button and a row of chips: Views, Filters, state (Open, Merged, Closed) and whose (All, Mine, Goblins'). A pull request opens to its description, checks, diff and comments, with the quest that made it. Merge train shows each project's queue of pull requests waiting to land, in order, each with its checks and its place; a stopped train says why in one line. Issues is the same list for issues, with labels and a comment count in place of checks and lines. Changes is the working tree: changes and history on the left, the diff on the right. At phone width each section is one column, with the section menu in the title as on T3's phone page.
- **Shows.** A show is a piece of goblin work: a picture, a before and after, a diagram, a chart, a change, a route a goblin chose, an explanation of how something works or why it was done that way, or a progress update. Every show appears on its goblin's square in the Crew tile and in that goblin's own tile. Only what an overseer needs reaches the CEO's chat, between its messages and as it happens: visuals, a major architectural decision with its reason, a teaching explanation, and anything the CEO chooses to present in its own words. Routine progress and routine changes never do. A show is the CEO's one line, the goblin's portrait and name, the piece and the goblin's caption as plain text, and it opens the goblin or the file. An explanation teaches: plain words, one idea, a term defined when it first appears, and why it matters to you. Every show has one quiet action, Explain this, which puts a question about it into the CEO's composer and sends nothing by itself. A show's portrait is still, the CEO's line is muted and the piece sits under the goblin's name. A page or mock-up is always a picture. A chart, diagram, table or change that the app draws follows the theme; a picture a goblin made keeps its own colors and sits on a neutral mat. A show has no frame, no keycap and no alert, so it never reads as a card that waits on you or as your own message. More than three in a row fold to one line. Shows are held while Away, and one Settings switch quiets them.
- **Empty panels.** A tile or panel with nothing in it shows one centered empty state: a goblin, one large line that says what will be here, and one button for the next step, with a back arrow where the panel was opened from another. A short group inside a fuller view keeps one quiet line.
- **Crew tile.** One tile shows every goblin as a square: latest show or portrait, quest, name, state mark and current step. Squares run oldest first, so a goblin who joins takes the next square; they fill rows and do not move. A square opens that goblin's tile, arrow keys move between squares, and a phone shows two a row. The launcher's goblin tool opens it.
- **Away.** Home shows the away scene while Away is on. When you return, the report opens as one panel over the center of the screen with even margins on every side, never in line with the composer. What needs you comes first, with one button that opens it. Below it come what finished, what was decided for you and what is still under way, each row with its icon and the portrait of the goblin it concerns, in the manner of V1's return report.
- **Install and first run.** The app installs from each platform's own signed package: the Windows installer package, a disk image on macOS and a package on Linux. On first launch one window with a block meter and a short list of what it is doing prepares whatever the machine lacks; on Windows it prepares the Linux subsystem itself, and it never opens a terminal. Then the CEO greets you over the workshop scene and walks three cards: your agents, your projects, and who runs your CEO. The agents card lists Claude Code, Codex and Pi first and then any other agent already on the computer, each with its logo and found, signed in or one press from it; every other agent waits behind More agents, and one that cannot be installed here is not offered. The projects card finds the folder that holds your projects, such as dev or projects, names it and asks if it is the right one. Choose another opens a folder browser inside the app, so a path is never typed, and where no such folder exists the card offers to create one. The projects in it are listed with the recent ones ticked. Signing in to an agent is a step card. Nothing else is asked.
- **Phone.** One top bar and one focused pane. The top bar carries the Command Center with its count and the new-tile plus. Home shows the crew as a row of faces. Touch targets are 44px and the composer respects the safe area. No bottom navigation and no miniature desktop.

A decision card exists only for a decision the CEO cannot make under its existing authority.
Progress and results belong in the CEO's messages.
When several quests finish together the CEO reports them in one message, grouped by project.

## Rules

These rules remove the look of generated UI.
Each has an automated check, and a change that fails a check is not done.

| Rule | Check |
|---|---|
| No disclosure carets or dropdown arrows, except one down chevron after a tile's title when that title opens a menu. No `<details>`. A foldable row is clickable as a whole and shows its count | Source lint |
| No pill shapes. State is a mark (moving pips, an alert, a check) or the goblin's movement, never a badge | Source lint (`rounded-full` on portraits and radios only) |
| No dot or bullet separators between pieces of metadata. One secondary line per row | Source lint |
| No truncated primary labels. Titles are written short and wrap to two lines. Tiles have a minimum width and reflow | Browser check for clipped text |
| Border depth of one. Lists use spacing and dividers. Chat text sits on the canvas with no bubble | Browser check for nested visible borders |
| Prefer an icon to a word wherever the icon is unambiguous: start, pause, delete, branch, repository, provider. Every icon button has an accessible name and a tooltip | Browser check for unnamed buttons |
| Labels are two words or fewer, except a send action, which names its count and recipient. No helper text and no disclaimers, except the one line under a setting. An empty panel is one large line and one button, and an empty group is one quiet line. Sentences that teach live only in Help and the tour, in one content file | Source lint for sentences outside that file |
| Spacing comes only from the scale: 4, 8, 12, 16, 24, 32 | Source lint for arbitrary values |
| Colors come only from tokens | Source lint for hex colors outside the token file |
| Pixelify Sans is used at 18px and above only. No text is smaller than 12px | Source lint and browser check |
| One primary action per view. The Command Center button is the one addition, and only while a card is waiting | Review against the gallery |

## Tokens

All values live in `apps/web/src/styles/tokens.css` and nowhere else.
The file has three layers: primitive (raw palette and scales), semantic (canvas, surface, text, muted, divider, focus, action, success, warning, danger) and component.
Night values sit on `:root` and light values on `[data-theme=light]`.

- **Type.** Pixelify Sans for display, JetBrains Mono for code, and IBM Plex Sans for body. Five sizes: 12, 14, 16, 20, 28, plus one hero size (40) used once, on Home.
- **Space.** 4, 8, 12, 16, 24, 32. Section, block and inline gaps are named tokens.
- **Shape.** Two radii, one for controls and one for surfaces. Stepped corners belong to the dialogue frame.
- **Brand gradient.** Mint to sky to lavender at 105 degrees, used on pixel headings only. Night uses V1's stops; light uses deeper stops of the same hues so the heading keeps its contrast.
- **Contrast.** Text meets 4.5 to 1 against every surface it sits on and a mark or outline that carries meaning meets 3 to 1, in both themes. `apps/web/src/token-contrast.test.ts` measures each pair from the token file, so a new token or a changed value that fails cannot merge.
- **Edges.** The composer, the dialogue frame and the keycap carry the only strong outlines. Everything else separates with space or a divider. On Home the composer's edge is the brand gradient with a soft glow, and that is the only glow in the product.

## Goblins

Each conversation keeps one character across views and restarts.
Every portrait sits in the same round frame at one of the portrait sizes, filled and centered the same way for every goblin, the neutral one included, so no goblin looks smaller or lower than another.
The role comes from the controller (CEO binding or task stage), never from the provider or a guess.
An unknown role uses the neutral goblin.
A quest that has not started, or whose next stage has no session yet, wears the portrait of the goblin that stage will use, so the neutral goblin stands only for a session whose role nobody declared.
Provider and connector logos identify services and never stand in for a goblin.
They are the repository's own marks in `apps/web/src/design-system/art/providers`, drawn in the text color so they hold in both themes.

A goblin has eight states: idle, thinking, working, waiting, done, failed, away and demon time.
A state changes only when the real runtime state changes.
Each state plays the pack's own eight-frame loop for that goblin.
An idle goblin shows its still portrait, except the CEO on Home, which plays the idle loop.
Done plays once and then rests on the still portrait.
With reduced motion, every goblin shows its still portrait.

Art is the V1 animated roster in `apps/web/src/assets/roster`: 22 personas, each with a portrait and eight loops, four workshop scenes and the brand marks.
Its source is the `assets/v1-animated-goblin-roster` branch.
Record the source, license and dimensions of every asset in `apps/web/NOTICE.md`.

The working goblin is not one of the crew.
It is the product's own mark: a whole goblin on a 16 by 16 grid, with a head, ears, eyes, a body, arms and feet.
Its frames are data in `apps/web/src/ui/sprite-layout.ts`, never image files, in four tones from tokens: skin, shade, ink and glow.
Ink follows the sunk surface and glow follows the text color, so it holds in both themes.
It is 32px in the stream and 64px on the receipt.
It has eight activities: thinking, reading, running, searching, waiting, done, failed and idle.
Each activity is a loop of six to ten frames on a clock of eight ticks a second, and a frame is held for whole ticks.
Thinking looks around and twitches an ear.
Reading scans a lit page.
Running taps at a terminal whose cursor blinks.
Searching reaches out and pulls a find back.
Waiting looks straight out and taps a foot.
Idle breathes by one cell.
Done hops once and failed droops once, and each then rests on its last frame.
Every move is a whole cell: nothing rotates, scales, fades or lands between cells.
A tap or a hop has an anticipation frame before it and a settle frame after, and the ears follow the head a frame late.
The activity comes from the state of the turn and the latest event it journaled, and anything unknown is thinking.
Standing still, or with reduced motion, it shows the one still frame of its activity.

## Motion

Transitions take 120ms or 180ms and use transform and opacity only.
The light that runs along a tile's top edge when it takes focus is the one longer motion: a single pass of 480ms, never a loop.
The only loop that is not a reported state is the CEO's idle on Home.
Motion never implies activity that the runtime has not reported.
`prefers-reduced-motion` turns all of it off.

## Words

Use sentence case.
The UI says CEO, goblin, crew and quest.
A state is shown by its mark and named for assistive technology: working, waiting, done, failed, offline.
Never show a state the controller has not reported, and never show a finished turn as a verified delivery.
A control for something unavailable is absent or disabled.

## Components

Shared primitives live in `apps/web/src/ui`, and each one appears in the gallery at `#gallery` in every state and both themes.
A feature composes primitives; it does not restyle them.
A new primitive needs a gallery entry and a line in this file's rules if it adds one.

Not part of the design: tab-docked panes, a picture behind code, a terminal or a diff, keycap tabs, status pills, the Arcade and Minimal appearance switch, 3D-rendered goblin loops, and the pixel crew sheet.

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

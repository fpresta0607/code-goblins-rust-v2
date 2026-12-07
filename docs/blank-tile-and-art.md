# Blank tiles and original Goblins art

## Implemented source changes

- The header plus creates a blank docked tile. The picker is inside that tile, not an overlay; select a supported tool to replace the picker at the same ID. The layout menu can create blank splits. Mobile focuses the new pane.
- The picker uses the existing original mascot and workshop illustration. Pixelify Sans headings and restrained jade accents keep the arcade identity while the established chat/editor typography remains readable.
- A Command Center tile indexes existing task results and pending MCP requests across registered projects. It uses the original crowned CEO and role atlas and opens the exact task or tool approval. It shows stale data honestly; approval actions remain in the existing scoped controls. This is a read-only attention index, not yet the planned durable CEO inbox or a global CEO conversation.
- Tasks is a standalone tile in addition to the existing Board. A referenced Tasks tile filters to the requested task.
- Original V1 motion assets have a pinned, checksum-verified optional importer. Static assets are already present. Motion sheets are not present in this checkout, so actual animation has not been exercised. Rebuild after importing from the original Git repository.

## Still required

Port the original Command Center's durable question stack, explicit Send decision and Skip, answer/delivery recovery, review, run, credential and browser sign-in cards, history, and global CEO Home. The picker exposes existing tools; IDE editing, general real-time embedded browsing, native desktop shell, ACP and authenticated remote phone access remain separate implementation work. Browser currently means the existing managed preview/MCP browser capability, not a native browser engine.

## Evidence and validation

V1 behavior read from [CommandCenter.tsx](https://github.com/fpresta0607/code-goblins/blob/c6c3449e321b7509906d52c9c83b48bb6b7c21e8/frontend/src/CommandCenter.tsx) and [QuestionCard.tsx](https://github.com/fpresta0607/code-goblins/blob/c6c3449e321b7509906d52c9c83b48bb6b7c21e8/frontend/src/QuestionCard.tsx). The existing unmodified atlas includes all six characters; original asset provenance is in `apps/web/NOTICE.md`. The prior 171 Rust and 8 web unit test results apply to commit `8a11f5d`, not these new frontend edits. The new layout and browser acceptance tests require the pinned frontend dependencies. This execution environment lacks those installations and access to the package registry. Syntax and standalone layout checks can be run without them; full compilation and rendered verification must be completed before publishing a new binary.

# Visual chat protocol v1

Opt in with Visual in the chat composer. Goblins appends the bounded schema contract to the next owner-submitted message, using the existing selected native harness and durable turn identity. The protocol works with any harness that can emit Markdown. There is no arbitrary generated executable UI.

A fenced `goblin-ui` block accepts one version 1 object: metrics, bar, line, diagram, drawing, checklist, choice, table, diff or image. See `apps/web/src/visual-schema.ts` for exact fields and caps. Coordinates are normalized to 0–100. Charts use finite data. All input is untrusted and projected into a closed set of React/SVG components. No links, HTML, styles, event handlers, tool calls or execution are accepted from the schema. Incomplete blocks stay inert during streaming. Invalid blocks are inspectable as text. Choice buttons only prepare editable local drafts; checklist marks are local and not completion evidence. Standard Markdown and code fences remain available.

Example:

```goblin-ui
{"version":1,"kind":"diagram","title":"Local architecture","nodes":[{"id":"home","label":"Home","x":10,"y":50},{"id":"rust","label":"Rust controller","x":50,"y":50},{"id":"herdr","label":"Herdr Core","x":90,"y":50}],"edges":[{"from":"home","to":"rust"},{"from":"rust","to":"herdr"}]}
```

This is a first declarative renderer, not a general app runtime, pixel editor, persistent annotation store, production ACP driver, or live performance telemetry system. Fixture charts are not measurements. Source qualification and browser assertions must pass before merging.

## Decision-card evidence

Question cards may use the same bounded renderer and are read-only until an explicit owner response is submitted. Tables use columns and rows, diffs use a project-relative path and lines with context/add/remove tones, and images use a project-relative PNG/JPEG path and a SHA-256 digest. Images are fetched through the authenticated project image endpoint and refused if the digest changes. The image point target uses normalized coordinates from 0 to 10000. No external image URLs are accepted. Notes on a component or subtarget are saved atomically with the decision, not executed as commands. The underlying decision remains authoritative. Standalone raster Review is an optional workspace tool, not a dependency of the Command Center.

# Visual chat protocol v1

Opt in with Visual in the chat composer. Goblins appends the bounded schema contract to the next owner-submitted message, using the existing selected native harness and durable turn identity. The protocol works with any harness that can emit Markdown. There is no arbitrary generated executable UI.

A fenced `goblin-ui` block accepts one version 1 object: metrics, bar, line, diagram, drawing, checklist or choice. See `apps/web/src/visual-schema.ts` for exact fields and caps. Coordinates are normalized to 0–100. Charts use finite data. All input is untrusted and projected into a closed set of React/SVG components. No links, HTML, styles, event handlers, tool calls or execution are accepted from the schema. Incomplete blocks stay inert during streaming. Invalid blocks are inspectable as text. Choice buttons only prepare editable local drafts; checklist marks are local and not completion evidence. Standard Markdown and code fences remain available.

Example:

```goblin-ui
{"version":1,"kind":"diagram","title":"Local architecture","nodes":[{"id":"home","label":"Home","x":10,"y":50},{"id":"rust","label":"Rust controller","x":50,"y":50},{"id":"herdr","label":"Herdr Core","x":90,"y":50}],"edges":[{"from":"home","to":"rust"},{"from":"rust","to":"herdr"}]}
```

This is a first declarative renderer, not a general app runtime, pixel editor, persistent annotation store, production ACP driver, or live performance telemetry system. Fixture charts are not measurements. Source qualification and browser assertions must pass before merging.

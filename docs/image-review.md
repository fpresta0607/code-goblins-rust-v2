# Raster preview and point review

Home's Files pane supports owner-authenticated PNG and JPEG preview (8 MiB, each dimension at most 8192, at most 32 million pixels). The existing directory capability reader prevents project-root escape. No SVG or HTML is served. Images are delivered with a content digest and validated metadata; the browser decodes the raster and revokes temporary object URLs on close/reload.

Type a short review note and select a point, or use the keyboard-accessible centered note button. Save explicitly to project context. The controller rechecks the image digest first; saved notes describe an immutable byte identity and normalized coordinates. They can be read through existing project-scoped context tools by a selected harness. No automatic edits, tool calls or permission grants occur. This does not implement uploads, full Scrawl, browser takeover, pixel editing, immutable artifact storage or automatic handoff.

Rust tests exercise path escape, invalid format, bounded dimensions and identity. The Home browser fixture checks image decoding, explicit context submission and content-bound review. Run full pinned source and browser qualification before merging.

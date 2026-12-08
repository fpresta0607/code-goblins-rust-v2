# Presentation dependencies and provenance

The line icons in `src/Icon.tsx` are adopted from `fpresta0607/code-goblins`, baseline `11f2fb23519d7e34fd723fbe5bc6ad44df9f54bb`, under its MIT license. The original license is retained in `LICENSE.code-goblins`.

Home uses the Goblins charcoal, jade, and amber palette and a standalone React workspace. The former fixed grid and custom pane divider were replaced by FlexLayout; no legacy Go API or donor runtime imports remain.

## Goblins artwork and typography

The unmodified files in `src/assets` are copied from the same Code Goblins baseline above. Its MIT attribution is retained in `LICENSE.code-goblins`.

- `goblin-app.png` and `goblin-personas.webp`: original artwork generated for Code Goblins and approved on September 22, 2026. The atlas was resized per cell by its original project on October 6, 2026. Home uses the crowned CEO and the original builder, reviewer, tester, planner, and finisher portraits as decoration beside actual reported state.
- `goblin-workshop.webp`: original workshop artwork generated and approved September 23, 2026, then regenerated in the project's palette and approved September 30, 2026. It appears only behind welcome/empty states.
- `goblin-mark.svg`: the original `frontend/public/favicon.svg`, drawn for Code Goblins after its approved app icon and approved September 30, 2026.
- `pixelify-sans.woff2`: unmodified local Latin subset of Pixelify Sans, Copyright 2021 The Pixelify Sans Project Authors. The SIL Open Font License 1.1 is included in `src/assets/pixelify-sans-OFL.txt`. Pixelify is used only for the brand and short welcome heading; interface and code text keep system fonts.

The approval dates and original production history above are recorded in the donor's `frontend/public/assets/NOTICE.txt`. No external image service, font service, or donor checkout is needed at runtime.

## Open-source UI components

- FlexLayout React 0.11.2 — MIT, https://github.com/caplin/FlexLayout. Owns desktop docking, tabs, dragging, resizing, and layout serialization.
- xterm.js 6.0.0 and FitAddon 0.11.0 — MIT, https://github.com/xtermjs/xterm.js. Renders and sizes the real Herdr terminal attachment; it does not create or supervise processes.
- React and React DOM 19.3.0 — MIT, https://github.com/facebook/react.
- react-markdown 10.1.0 — MIT, https://github.com/remarkjs/react-markdown. Renders structured agent messages with raw HTML disabled.

Exact versions and registry integrity hashes are recorded in `package-lock.json`. Dependency packages include their upstream license notices. Home uses the standalone Rust `/v2` API and has no runtime import from another checkout.

## Goblin state pictures and frame strips

The files in `src/assets/goblins` are copied unmodified from `fpresta0607/code-goblins` at `c6c3449e321b7509906d52c9c83b48bb6b7c21e8`, directory `frontend/public/assets`, under its MIT license (`LICENSE.code-goblins`).
That project rendered them from its own 3D goblin model with `frontend/art/goblin-3d/render_states.py` and `render_loops.py`.
The owner chose this art for V2 on December 8, 2026.

- `ceo-states-96.webp` (288x192) and `ceo-states-192.webp` (576x384): six CEO state pictures, three across and two down, in the order idle, thinking, working, waiting, done, failed.
- `ceo-working-96.webp` (768x96) and `ceo-working-192.webp` (1536x192): the CEO's eight-frame working loop.
- `builder-`, `reviewer-` and `tester-still-40.webp` (40x40) and `-still-80.webp` (80x80): one still picture per role.
- `builder-`, `reviewer-` and `tester-working-40.webp` (320x40) and `-working-80.webp` (640x80): an eight-frame working loop per role.
- `specialists.webp` and `specialists-2.webp` (864x576 each, 288 px cells, three across and two down): twelve further role portraits, generated for Code Goblins and approved on September 22, 2026.

A loop plays its eight frames with CSS `steps()` only while the controller reports that goblin as working.
Reduced-motion preferences show a still picture.
The pictures do not certify a task result or substitute for the status word beside them.

## Workshop V1 typography restoration

Restored Nunito and JetBrains Mono Latin WOFF2 fonts, unmodified, with their respective original SIL OFL 1.1 license files. Donor: `fpresta0607/code-goblins` at `c6c3449e321b7509906d52c9c83b48bb6b7c21e8`. Copyright 2014 The Nunito Project Authors and Copyright 2020 The JetBrains Mono Project Authors. Keep the donor's MIT attribution.

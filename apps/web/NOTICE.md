# Reused presentation components

The Home grid, pane divider, icons, responsive control row, menu, and row-fit utility are adopted from `fpresta0607/code-goblins`, baseline `11f2fb23519d7e34fd723fbe5bc6ad44df9f54bb`, under its MIT license.
The corresponding source files are `home-panels.tsx`, `PaneDivider.tsx`, `Icon.tsx`, `panel-row.tsx`, `panel-more.tsx`, and `panel-fit.ts`.
`home-panel-row.tsx` adapts that repository's component to the implemented V2 resource, queue, and session views.
The original license is retained in `LICENSE.code-goblins`.

The application uses the standalone Rust `/v2` API.
It has no Go backend, `/api` proxy, or runtime import from the original checkout.

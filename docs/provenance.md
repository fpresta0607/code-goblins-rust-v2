# Source provenance

## Code Goblins

Repository: https://github.com/fpresta0607/code-goblins

The standalone workspace was extracted from the locally developed Rust foundation on branch `v2/rust-linux`, based on upstream commit `c6c3449e321b7509906d52c9c83b48bb6b7c21e8`.
The legacy checkout and its history were preserved separately.
Selected React Home layout and control components were copied with their MIT license.
The SQLite writer actor and workspace fingerprint primitives were adapted into the new core crate.
The old Go runtime, experimental native runner, and Zeroshot adapter are not runtime dependencies of this repository.

## Herdr Core

Repository: https://github.com/herdrdev/herdr-core

License: Apache-2.0.
Pinned source commit: `23bae62a2c6e7d8f8580b56f5f8cbe0b882e5c46`.
Pinned runtime version: `0.1.23`.
Protocol generation: `1`.

The adapter follows the pinned `api/types.rs`, terminal records, and `schema/README.md`.
Herdr's runtime source is not vendored into Goblins.
The `hc` executable is supplied independently.

## Agent Client Protocol registry

Repository: https://github.com/agentclientprotocol/registry

License: Apache-2.0, kept in `apps/web/src/design-system/art/ACP-REGISTRY-LICENSE.txt`.
Pinned source commit: `60104176bc6df15e12f1488c98bab4c1a51712bc`.
The agent marks under `apps/web/src/design-system/art/agents` are copied unmodified.
`apps/web/NOTICE.md` records them.

## Other dependencies

Rust dependencies are pinned by `Cargo.lock`.
React build dependencies are pinned by `apps/web/package-lock.json`.
Resource collection uses `sysinfo` rather than custom OS metric parsers.
Systemd supplies supported Linux enforcement.
SQLite supplies durable local storage.
Git supplies repository inspection.
Project text reads use `cap-std` directory capabilities instead of a custom path resolver. The lockfile uses `cap-std` and `cap-primitives` 4.0.3, including the upstream fix for [GHSA-hp8f-xmx4-4qrg](https://github.com/cap-std/cap-std/security/advisories/GHSA-hp8f-xmx4-4qrg).

## Adopted UI and protocol libraries

| Component | Adopted implementation | Role |
| --- | --- | --- |
| Docked workspace | [FlexLayout](https://github.com/caplin/FlexLayout), MIT | Split panes, tabs, dragging and layout persistence |
| Terminal renderer | [xterm.js](https://github.com/xtermjs/xterm.js), MIT | ANSI terminal rendering and fit addon |
| UI | React / React DOM, MIT; react-markdown, MIT | Application and chat rendering |
| MCP | [Official Rust SDK](https://github.com/modelcontextprotocol/rust-sdk), MIT | Client and server protocol transports |
| Browser controller | Configured provider, such as [Playwright MCP](https://github.com/microsoft/playwright-mcp), Apache-2.0 | Browser automation through the managed broker |
| Delivery | [GitHub CLI](https://cli.github.com/manual/gh_pr_merge), MIT | PR and merge operations, including expected-head checks |

These are dependencies or externally configured tools, not copied competing orchestrators. Rust lockfile versions and the web package lock determine the actual build inputs.

## Design references

Desktop structure was informed by these inspected Mobbin screens:

- [Replit](https://mobbin.com/screens/a72098df-885f-42d0-8abf-6427d5368413?utm_source=chatgpt&utm_medium=ai-assistant&utm_source_platform=mcp): conversation beside a tabbed work area.
- [Bolt.new](https://mobbin.com/screens/c69383d1-1eab-438b-b9aa-a36dff219c28?utm_source=chatgpt&utm_medium=ai-assistant&utm_source_platform=mcp): chat beside code/preview tabs and a lower terminal.
- [Claude](https://mobbin.com/screens/e8c0af18-6e3a-4273-93c1-935e958ff8b3?utm_source=chatgpt&utm_medium=ai-assistant&utm_source_platform=mcp): a clear composer and persistent sidebar.

The app keeps Goblins styling and product behavior. No Codex desktop screen was returned by that Mobbin search, and the references are not represented as copied application source.

## Goblins visual identity

The final Home pass reuses the original project mascot, workshop background, uncrowned role portraits, and SVG mark from the preserved Code Goblins checkout. The original asset notice records that these were created for the project; no reference-product artwork is used in the application. Pixelify Sans is used only for branding and short welcome headings, with its SIL Open Font License supplied alongside the source asset. Detailed attribution is retained in `apps/web/NOTICE.md` and `apps/web/LICENSE.code-goblins`.

The additional inspected Mobbin anchors for the final pass are:

- [Claude home](https://mobbin.com/screens/e8c0af18-6e3a-4273-93c1-935e958ff8b3?utm_source=chatgpt&utm_medium=ai-assistant&utm_source_platform=mcp): a prominent composer and persistent project/conversation navigation.
- [Claude workspace](https://mobbin.com/screens/ea9df9ea-cd7c-453a-8744-8a2fa3f34ff3?utm_source=chatgpt&utm_medium=ai-assistant&utm_source_platform=mcp): conversation and inline tool activity beside a tabbed work area.
- [Claude conversation list](https://mobbin.com/screens/ef4dc71f-9d6e-4b35-89d7-26c2393c58c0?utm_source=chatgpt&utm_medium=ai-assistant&utm_source_platform=mcp): persistent recent conversations and a visible new-chat action.
- [Bolt.new coding workspace](https://mobbin.com/screens/38707e43-1f98-49b6-9d21-7c607db610d3?utm_source=chatgpt&utm_medium=ai-assistant&utm_source_platform=mcp): chat beside code/preview tabs, with a lower terminal.

Mobbin identifies these Claude results as Claude. They are layout examples, not a claim that a separate Claude Code application or its source was inspected. The game-like art and styling come from the user's requested Goblins identity and existing project assets.

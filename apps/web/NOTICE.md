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

- FlexLayout React 0.11.2 - MIT, https://github.com/caplin/FlexLayout. Owns desktop docking, tabs, dragging, resizing, and layout serialization.
- xterm.js 6.0.0 and FitAddon 0.11.0 - MIT, https://github.com/xtermjs/xterm.js. Renders and sizes the real Herdr terminal attachment; it does not create or supervise processes.
- React and React DOM 19.3.0 - MIT, https://github.com/facebook/react.
- react-markdown 10.1.0 - MIT, https://github.com/remarkjs/react-markdown. Renders structured agent messages with raw HTML disabled.

Exact versions and registry integrity hashes are recorded in `package-lock.json`. Dependency packages include their upstream license notices. Home uses the standalone Rust `/v2` API and has no runtime import from another checkout.

## V1 animated goblin roster

`src/assets/roster` holds the owner's animated roster, taken from the `assets/v1-animated-goblin-roster` branch of this repository at `584bd85`, package `assets/releases/v1-animated-goblin-roster`.
The following source files are copied unmodified from that package.

- `portraits/<persona>.png`: 22 still portraits, 192x192, transparent.
- `animations/<persona>/<state>.webp`: eight animated loops per persona (idle, thinking, working, waiting, done, failed, afk, demon), eight frames each on a 192x192 transparent canvas.
- `backgrounds/workshop-<mode>.webp`: four night workshop scenes (regular, working, review, afk), 1672x941.
- `brand/`: the wordmark, the app icon at 192 and 512, and the favicons.

Nineteen personas come from the V1 crew in `fpresta0607/code-goblins` at `c6c3449e321b7509906d52c9c83b48bb6b7c21e8`, directory `frontend/public/assets`, under its MIT license (`LICENSE.code-goblins`).
Navigator, Observability and Toolsmith extend that cast and were generated for Code Goblins by the owner.
The package's sprite sheets and the original V1 sheets stay on the asset branch and are not shipped in the app.

From the original regular, working and afk scenes, `scripts/make_wall_veils.py` derives three 1672x941 daylight palettes (`backgrounds/workshop-<mode>-light.webp`) and six 105x59 contrast masks (`backgrounds/*-veil.png`) under the same MIT license.
Run the script with NumPy and Pillow to rebuild them and their checksums in `backgrounds/walls.json`.

The owner chose this roster for V2 on December 8, 2026.
A goblin plays a loop only for a state the controller reports, and reduced-motion preferences show the still portraits.

## Show pictures

`src/assets/shows` holds the pictures the gallery and the browser tests use as goblin shows.
They are original mock-ups drawn for this repository on December 8, 2026 as plain HTML and captured with the test browser, under the repository's license, with no external image, font or service.

- `login-mockup.png`: a sign-in page, 640x400.
- `checkout-before.png` and `checkout-after.jpg`: a checkout page before and after a retry fix, 520x360 each, the second as JPEG.

## Workshop V1 typography restoration

Restored Nunito and JetBrains Mono Latin WOFF2 fonts, unmodified, with their respective original SIL OFL 1.1 license files. Donor: `fpresta0607/code-goblins` at `c6c3449e321b7509906d52c9c83b48bb6b7c21e8`. Copyright 2014 The Nunito Project Authors and Copyright 2020 The JetBrains Mono Project Authors. Keep the donor's MIT attribution.

## Workshop pixel character pack

`src/design-system/pixel-character.tsx` is original editable vector pixel artwork created for this V2 continuation. The owner-provided reference was used for art direction, not redistributed. No external image, third-party game artwork, model logo or font download is used by this pack. Existing V1 assets and notices remain intact; the classic portrait pack can be selected by a caller. Registry entries distribute the same source under the repository's license. New pack remains subject to visual review.

## Restored V1 connector branding

The 36 local SVGs under `src/design-system/art/providers/` were restored unmodified from `fpresta0607/code-goblins` commit `c6c3449e321b7509906d52c9c83b48bb6b7c21e8`, `frontend/src/connector-logos`. Donor asset notice: https://github.com/fpresta0607/code-goblins/blob/c6c3449e321b7509906d52c9c83b48bb6b7c21e8/frontend/public/assets/NOTICE.txt .
Most originate from Simple Icons 16.32.0 (CC0 1.0). The OpenRouter mark is the glyph OpenRouter publishes on openrouter.ai, taken on December 8, 2026, replacing the Simple Icons drawing; it is OpenRouter's trademark and is used only to identify the service. Context7: derived from Upstash's MIT-licensed icon, copyright (c) 2021 Upstash, Inc. (see accompanying license). PrecisionDocs: original project-drawn mark. Runpod: official brand kit (https://www.runpod.io/brandkit). All remain their owners' trademarks, used only for identification, not endorsement, authentication, availability or a claim that an integration is enabled. Local selection uses known provider identifiers; unknown integrations get a neutral initial. The art catalog records source, fonts, roles and pack selection.

Original Goblins is the default pack. Pixel Workshop is an optional built-in presentation pack selected in Settings. Neither art pack changes agent identity, authorization or execution.

## Agent logos

The 47 SVGs under `src/design-system/art/agents` are the marks the agent registry publishes, copied unmodified from `https://cdn.agentclientprotocol.com/registry/v1/latest` on December 10, 2026, matching `agentclientprotocol/registry` at `60104176bc6df15e12f1488c98bab4c1a51712bc`.
Each is a one-color mark on a 16 by 16 pixel canvas, and the file name is the registry's agent ID.
The registry is licensed under Apache-2.0, kept in `src/design-system/art/ACP-REGISTRY-LICENSE.txt`.
Each mark remains its owner's trademark and is used only to identify the agent, not to claim endorsement.
They ship in the app because the app never loads a picture from another site.

## Browser tile fixture

`src/gallery/sample-page.jpg` is an 800x500 JPEG of a made-up Atlas sign-in page, rendered for this repository from inline HTML with the Playwright Chromium the tests already use.
The gallery paints it as the page in the Browser tile's states, and `tests/fixture-controller.mjs` sends it as the fixture's frames.
It is covered by the repository's license and holds no third-party artwork.
`src/gallery/sample-site.jpg` is a 640x400 JPEG of a made-up bakery site with invented names, drawn for this repository on December 9, 2026 from inline HTML and captured with the same Chromium.
The gallery shows it as a running site's picture on its card, and `tests/fixture-controller.mjs` serves it from the sites picture route.
It is covered by the repository's license and holds no third-party artwork.

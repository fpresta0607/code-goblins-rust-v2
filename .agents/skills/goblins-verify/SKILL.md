---
name: goblins-verify
description: Use to verify a Goblins V2 UI change by naming a feature from the feature map and driving it in a browser, instead of exploring the page.
---

# Goblins verify

Run these in `apps/web`.
Build first, because the driver serves `dist`.

- Build: `npm run build`
- List the feature ids and names: `node tests/feature.mjs`
- Drive one feature: `node tests/feature.mjs <feature> [--theme night|light] [--width desktop|phone] [--out picture.png]`
- Walk every feature in both themes at desktop and phone width: `node tests/features.browser.mjs`

The driver prints one JSON report with each design check and the picture's path, and exits non-zero when the feature is not reached, a check reports anything or the page logs an error.
The map is `apps/web/src/feature-map.ts`.

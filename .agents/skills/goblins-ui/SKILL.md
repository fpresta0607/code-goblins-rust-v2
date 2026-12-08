---
name: goblins-ui
description: Use for any Code Goblins V2 React, desktop, mobile, visual, agent conversation, A2UI, asset or motion change.
---

# Goblins Workshop UI

Read root AGENTS.md, DESIGN.md and docs/design-system/README.md first. Use this skill for Goblins itself; external client projects use their own design system and the general design-method.

1. Inspect the actual source, existing tokens/components and relevant V1 artwork before editing.
2. Inspect relevant real UI references in Mobbin or official product docs; use Awesome DESIGN.md for design rules and Context7 for pinned API details. Record source URLs and limitations.
3. Extend the shared design system. Keep Original Goblins as the default and optional art packs as presentation only. Use the original Home model: one CEO-first conversation, compact active crew above it, collapsed utility navigation, contextual full-bleed tiles, same rich live chat for every agent. Known provider logos are secondary, accessible identifiers. One short title and one compact metadata line; no explanatory copy for obvious controls, repeated pills, nested cards or hard-coded model catalog. Preserve stable IDs and project permissions. No fake progress or generic nested dashboard cards.
4. Prefer existing components or vetted, license-checked source from shadcn/Radix/retro registries; do not add redundant engines, libraries or remote assets. Use original/approved artwork with provenance, bounded runtime-backed motion and reduced-motion fallback.
5. Test real rendered desktop/mobile/narrow panes, keyboard/focus/touch and disconnect/error/loading states. Preserve queue, steering, drafts and scoped action semantics. Run actual checks and cite actual screenshots. Do not claim live integration from fixtures or approve your own independent review.

---
name: goblins-ui
description: Use for any Code Goblins V2 React, desktop, mobile, visual, agent conversation, asset or motion change.
---

# Goblins UI

Read root `DESIGN.md` first. It is the only design authority.
Use this skill for Goblins itself; client projects use their own design system.

1. Open the gallery at `#gallery` and read the source of the primitives in `apps/web/src/ui` before editing.
2. Find the pattern in real products with Mobbin, look for candidate component code in shadcn, 21st.dev or Magic Patterns, and check library APIs with Context7. Record the source URLs you used.
3. Build from the tokens in `apps/web/src/styles/tokens.css` and the existing primitives. Add a primitive only with a gallery entry.
4. Keep every rule in the `DESIGN.md` rules table: no carets, no pills, no dot separators, no truncated labels, border depth of one, spacing from the scale, colors from tokens.
5. Run the design checks, then review real screenshots of desktop, a narrow tile and phone in both themes, with keyboard focus and reduced motion.
6. To change a rule, edit `DESIGN.md` in place. Do not add a second design document or append a correction.

Show only state the controller reports, preserve queue, steering, draft and permission behavior, and do not approve your own review.

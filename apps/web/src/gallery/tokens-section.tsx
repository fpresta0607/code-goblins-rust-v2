import { GalleryGroup } from "./gallery-group";
import { GallerySection } from "./gallery-section";

const COLORS = [
  { name: "canvas", swatch: "bg-canvas" },
  { name: "sunk", swatch: "bg-sunk" },
  { name: "surface", swatch: "bg-surface" },
  { name: "text", swatch: "bg-text" },
  { name: "muted", swatch: "bg-muted" },
  { name: "edge", swatch: "bg-edge" },
  { name: "divider", swatch: "bg-divider" },
  { name: "tint", swatch: "bg-tint" },
  { name: "focus", swatch: "bg-focus" },
  { name: "action", swatch: "bg-action" },
  { name: "action-edge", swatch: "bg-action-edge" },
  { name: "on-action", swatch: "bg-on-action" },
  { name: "working", swatch: "bg-working" },
  { name: "waiting", swatch: "bg-waiting" },
  { name: "danger", swatch: "bg-danger" },
  { name: "added", swatch: "bg-added" },
  { name: "removed", swatch: "bg-removed" },
];

const TEXT_SIZES = [
  { name: "xs", size: "text-xs", pixels: 12 },
  { name: "sm", size: "text-sm", pixels: 14 },
  { name: "md", size: "text-md", pixels: 16 },
  { name: "lg", size: "text-lg", pixels: 20 },
  { name: "xl", size: "text-xl", pixels: 28 },
  { name: "hero", size: "text-hero", pixels: 40 },
];

const SPACING = [
  { step: 1, bar: "w-1", pixels: 4 },
  { step: 2, bar: "w-2", pixels: 8 },
  { step: 3, bar: "w-3", pixels: 12 },
  { step: 4, bar: "w-4", pixels: 16 },
  { step: 6, bar: "w-6", pixels: 24 },
  { step: 8, bar: "w-8", pixels: 32 },
];

export function TokensSection() {
  return (
    <GallerySection id="tokens" title="Tokens">
      <GalleryGroup title="Colors">
        <ul className="flex flex-wrap gap-x-6 gap-y-3">
          {COLORS.map((color) => (
            <li key={color.name} className="flex items-center gap-3">
              <span className={`${color.swatch} size-8 flex-none rounded-control border border-divider`} />
              <span className="font-mono text-xs">{color.name}</span>
            </li>
          ))}
        </ul>
      </GalleryGroup>

      <GalleryGroup title="Type sizes">
        <ul className="grid gap-2">
          {TEXT_SIZES.map((entry) => (
            <li key={entry.name} className="flex items-baseline gap-4">
              <span className="w-16 font-mono text-xs text-muted">
                {entry.name} {entry.pixels}
              </span>
              <span className={entry.size}>Goblins at work</span>
            </li>
          ))}
        </ul>
      </GalleryGroup>

      <GalleryGroup title="Spacing">
        <ul className="grid gap-2">
          {SPACING.map((entry) => (
            <li key={entry.step} className="flex items-center gap-4">
              <span className="w-16 font-mono text-xs text-muted">
                {entry.step} {entry.pixels}
              </span>
              <span className={`${entry.bar} h-4 rounded-control bg-action`} />
            </li>
          ))}
        </ul>
      </GalleryGroup>
    </GallerySection>
  );
}

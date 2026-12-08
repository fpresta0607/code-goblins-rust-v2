import { Goblin } from "../ui/goblin";
import { GalleryGroup } from "./gallery-group";
import { GallerySection } from "./gallery-section";
import { ALL_PERSONAS, ALL_STATES } from "./fixtures";

export function GoblinsSection() {
  return (
    <GallerySection id="goblins" title="Goblins">
      <GalleryGroup title="The crew: 22 goblins">
        <ul className="flex flex-wrap gap-x-2 gap-y-3">
          {ALL_PERSONAS.map((persona) => (
            <li key={persona} className="grid w-portrait-lg justify-items-center gap-1 text-xs text-muted">
              <Goblin persona={persona} state="idle" size="lg" />
              {persona}
            </li>
          ))}
          <li className="grid w-portrait-lg justify-items-center gap-1 text-xs text-muted">
            <Goblin persona="unknown role" state="idle" size="lg" />
            unknown
          </li>
        </ul>
      </GalleryGroup>

      <GalleryGroup title="One goblin, eight states">
        <ul className="flex flex-wrap gap-x-2 gap-y-3">
          {ALL_STATES.map((entry) => (
            <li key={entry.state} className="grid w-portrait-lg justify-items-center gap-1 text-xs text-muted">
              <Goblin persona="builder" state={entry.state} size="lg" />
              {entry.label}
            </li>
          ))}
        </ul>
      </GalleryGroup>

      <GalleryGroup title="Sizes and live idle">
        <ul className="flex flex-wrap items-end gap-6">
          {(["sm", "md", "lg", "hero"] as const).map((size) => (
            <li key={size} className="grid justify-items-center gap-1 text-xs text-muted">
              <Goblin persona="ceo" state="working" size={size} />
              {size}
            </li>
          ))}
          <li className="grid justify-items-center gap-1 text-xs text-muted">
            <Goblin persona="ceo" state="idle" size="lg" isLive />
            live idle
          </li>
          <li className="grid justify-items-center gap-1 text-xs text-muted">
            <Goblin persona="ceo" state="idle" size="lg" />
            still idle
          </li>
        </ul>
      </GalleryGroup>
    </GallerySection>
  );
}

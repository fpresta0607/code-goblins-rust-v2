import { useState } from "react";
import { applyTheme, persistTheme, readTheme, type Theme } from "../theme";
import { ComposerSection } from "./composer-section";
import { ControlsSection } from "./controls-section";
import { FramesSection } from "./frames-section";
import { GoblinsSection } from "./goblins-section";
import { HomeScene } from "./home-scene";
import { PlanSection } from "./plan-section";
import { SessionScene } from "./session-scene";
import { StreamSection } from "./stream-section";
import { TileSection } from "./tile-section";
import { TokensSection } from "./tokens-section";
import { GallerySection } from "./gallery-section";

const THEMES: readonly { theme: Theme; label: string }[] = [
  { theme: "night", label: "Night" },
  { theme: "light", label: "Light" },
];

export function Gallery() {
  const [theme, setTheme] = useState<Theme>(() => {
    const stored = readTheme(localStorage);
    applyTheme(stored, document.documentElement);
    return stored;
  });

  const chooseTheme = (next: Theme) => {
    applyTheme(next, document.documentElement);
    persistTheme(next, localStorage);
    setTheme(next);
  };

  return (
    <div className="ui grid min-h-screen content-start gap-8 bg-canvas p-8 font-body text-sm text-text">
      <header className="flex items-center justify-between gap-6">
        <h1 className="font-display text-xl">Gallery</h1>
        <div className="flex gap-2" role="group" aria-label="Theme">
          {THEMES.map((option) => (
            <button
              key={option.theme}
              type="button"
              aria-pressed={theme === option.theme}
              onClick={() => chooseTheme(option.theme)}
              className="rounded-control px-3 py-1 text-text hover:bg-tint aria-pressed:bg-tint aria-pressed:font-semibold"
            >
              {option.label}
            </button>
          ))}
        </div>
      </header>

      <TokensSection />
      <GoblinsSection />
      <ControlsSection />
      <FramesSection />
      <StreamSection />
      <ComposerSection />
      <TileSection />
      <PlanSection />
      <GallerySection id="scenes" title="Scenes">
        <HomeScene />
        <SessionScene />
      </GallerySection>
    </div>
  );
}

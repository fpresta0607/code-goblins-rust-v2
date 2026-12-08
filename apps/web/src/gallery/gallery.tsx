import { useState } from "react";
import { applyTheme, persistTheme, readTheme, type Theme } from "../theme";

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
    <div className="ui min-h-screen bg-canvas p-8 font-body text-sm text-text">
      <header className="mb-8 flex items-center justify-between gap-6">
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

      <section className="grid gap-6" aria-labelledby="tokens-heading">
        <h2 id="tokens-heading" className="font-display text-lg">
          Tokens
        </h2>

        <div className="grid gap-3">
          <h3 className="font-semibold text-muted">Colors</h3>
          <ul className="grid grid-cols-[repeat(auto-fill,minmax(160px,1fr))] gap-3">
            {COLORS.map((color) => (
              <li key={color.name} className="flex items-center gap-3">
                <span className={`${color.swatch} size-8 flex-none rounded-control border border-divider`} />
                <span className="font-mono text-xs">{color.name}</span>
              </li>
            ))}
          </ul>
        </div>

        <div className="grid gap-3">
          <h3 className="font-semibold text-muted">Type sizes</h3>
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
        </div>

        <div className="grid gap-3">
          <h3 className="font-semibold text-muted">Spacing</h3>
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
        </div>
      </section>
    </div>
  );
}

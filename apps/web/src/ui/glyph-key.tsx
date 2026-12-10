import type { ButtonHTMLAttributes } from "react";
import { joinClasses } from "./join-classes";

export type KeyGlyph = "send" | "stop" | "now" | "confirm" | "run";

type GlyphKeyProps = Omit<ButtonHTMLAttributes<HTMLButtonElement>, "type" | "className" | "children" | "aria-label" | "title"> & {
  glyph: KeyGlyph;
  label: string;
};

// Glyphs on an eight cell grid, drawn at two pixels a cell so every edge lands on a pixel.
const GLYPHS: Record<KeyGlyph, string> = {
  send: "M3 0h2v1h1v1h1v1h1v1h-3v4h-2v-4h-3v-1h1v-1h1v-1h1z",
  stop: "M1 1h6v6h-6z",
  now: "M4 0h2v1h-2zM3 1h2v1h-2zM2 2h2v1h-2zM2 3h4v1h-4zM4 4h2v1h-2zM3 5h2v1h-2zM2 6h2v1h-2zM2 7h1v1h-1z",
  confirm: "M7 1h1v2h-1zM6 2h1v2h-1zM5 3h1v2h-1zM4 4h1v2h-1zM0 3h1v2h-1zM1 4h1v2h-1zM2 5h2v2h-2z",
  run: "M0 1h2v1h-2zM1 2h2v1h-2zM2 3h2v1h-2zM1 4h2v1h-2zM0 5h2v1h-2zM4 6h4v1h-4z",
};

/** The one green key of a field: a keycap that carries a single pixel glyph. */
export function GlyphKey({ glyph, label, ...buttonProps }: GlyphKeyProps) {
  return (
    <button
      type="button"
      data-keycap=""
      {...buttonProps}
      aria-label={label}
      title={label}
      className={joinClasses("glyph-key grid h-control-md w-control-lg flex-none place-content-center", glyph === "stop" && "glyph-key-stop")}
    >
      <svg viewBox="0 0 8 8" aria-hidden="true" focusable="false" shapeRendering="crispEdges" className="size-icon-md fill-current stroke-none">
        <path d={GLYPHS[glyph]} />
      </svg>
    </button>
  );
}

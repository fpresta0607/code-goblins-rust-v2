/// <reference types="vite/client" />
import type { CSSProperties } from "react";
// Original Code Goblins artwork; see NOTICE.md and LICENSE.code-goblins.
// Decorative portraits never stand in for reported runtime state.
const mark = new URL("./assets/goblin-mark.svg", import.meta.url).href;
const app = new URL("./assets/goblin-app.png", import.meta.url).href;

export function GoblinMark() {
  return <img className="goblin-mark" src={mark} alt="" aria-hidden="true" />;
}

export function GoblinWelcome() {
  return <img className="goblin-welcome" src={app} alt="" aria-hidden="true" />;
}

export type GoblinRole = "ceo" | "builder" | "reviewer" | "tester" | "planner" | "finisher";

// Optional original V1 motion sheets are imported from a verified local checkout.
// Vite bundles only assets present at build time. The original static atlas is
// always available, including for reduced-motion users.
const motionArt = import.meta.glob<string>("./assets/motion/*.webp", {
  eager: true, query: "?url", import: "default",
});
export function GoblinPortrait({ role = "builder", motion }: {
  role?: GoblinRole;
  motion?: "working" | "demon";
}) {
  const size = role === "ceo" ? 96 : 80;
  const url = motion && motionArt[`./assets/motion/goblin-${role}-${motion}-${size}.webp`];
  return <span className={`goblin-portrait goblin-${role}${url ? " goblin-motion" : ""}`}
    style={url ? { "--goblin-motion-image": `url("${url}")` } as CSSProperties : undefined}
    aria-hidden="true" />;
}

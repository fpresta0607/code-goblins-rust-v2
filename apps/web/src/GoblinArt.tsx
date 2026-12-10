// Original Code Goblins artwork; see NOTICE.md and LICENSE.code-goblins.
// Decorative portraits never stand in for reported runtime state.
const mark = new URL("./assets/goblin-mark.svg", import.meta.url).href;

export function GoblinMark() {
  return <img className="goblin-mark" src={mark} alt="" aria-hidden="true" />;
}

export function GoblinWelcome() {
  return <span className="goblin-welcome"><GoblinPortrait role="neutral" isPixelArt /></span>;
}

export type GoblinRole = "ceo" | "builder" | "reviewer" | "tester" | "planner" | "finisher";

export type GoblinMotion = "working" | "waiting" | "attention" | "celebrate";
export function GoblinPortrait({ role = "builder", motion, isPixelArt }: {
  role?: GoblinRole | "neutral";
  motion?: GoblinMotion;
  isPixelArt?: boolean;
}) {
  return <span className={`goblin-portrait goblin-${role}${isPixelArt ? " goblin-pixel-art" : ""}${motion ? ` goblin-motion-${motion}` : ""}`}
    aria-hidden="true" />;
}

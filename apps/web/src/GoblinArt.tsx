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

// Motion is a lightweight 2D treatment of the original role atlas. No 3D
// model, generated replacement portrait, downloaded sprite sheet or video.
export type GoblinMotion = "working" | "waiting" | "attention" | "celebrate";
export function GoblinPortrait({ role = "builder", motion }: {
  role?: GoblinRole;
  motion?: GoblinMotion;
}) {
  return <span className={`goblin-portrait goblin-${role}${motion ? ` goblin-motion-${motion}` : ""}`}
    aria-hidden="true" />;
}

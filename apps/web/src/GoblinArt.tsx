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

export type GoblinRole = "builder" | "reviewer" | "tester" | "planner" | "finisher";

export function GoblinPortrait({ role = "builder" }: { role?: GoblinRole }) {
  return <span className={`goblin-portrait goblin-${role}`} aria-hidden="true" />;
}

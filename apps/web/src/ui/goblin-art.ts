export const PERSONAS = [
  "ceo",
  "builder",
  "reviewer",
  "tester",
  "planner",
  "finisher",
  "general",
  "debugger",
  "security",
  "database",
  "designer",
  "documentation",
  "operations",
  "researcher",
  "performance",
  "integrations",
  "git",
  "accessibility",
  "releases",
  "navigator",
  "observability",
  "toolsmith",
] as const;

export const GOBLIN_STATES = ["idle", "thinking", "working", "waiting", "done", "failed", "afk", "demon"] as const;

export type Persona = (typeof PERSONAS)[number];
export type GoblinState = (typeof GOBLIN_STATES)[number];
export type StateMarkKind = "pips" | "alert" | "check" | "failed";

const STILL_STATES: readonly GoblinState[] = ["idle", "done"];

export function resolvePersona(persona: string): Persona {
  return (PERSONAS as readonly string[]).includes(persona) ? (persona as Persona) : "general";
}

export function playsLoop(state: GoblinState, isLive: boolean): boolean {
  return isLive || !STILL_STATES.includes(state);
}

export function portraitKey(persona: string): string {
  return `../assets/roster/portraits/${resolvePersona(persona)}.png`;
}

export function animationKey(persona: string, state: GoblinState): string {
  return `../assets/roster/animations/${resolvePersona(persona)}/${state}.webp`;
}

export function stateMarkKind(state: GoblinState): StateMarkKind | null {
  switch (state) {
    case "thinking":
    case "working":
      return "pips";
    case "waiting":
      return "alert";
    case "done":
      return "check";
    case "failed":
      return "failed";
    default:
      return null;
  }
}

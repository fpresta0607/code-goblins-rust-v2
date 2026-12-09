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

const ART_SIZE = 192;
const PORTRAIT_SCALE = 1.1;
const EAR_LINE_IN_FRAME = 0.4;

export const PORTRAIT_ANCHORS: Readonly<Record<Persona, { earLine: number; center: number }>> = {
  ceo: { earLine: 66, center: 101 },
  builder: { earLine: 71, center: 96 },
  reviewer: { earLine: 69, center: 90 },
  tester: { earLine: 55, center: 102 },
  planner: { earLine: 56, center: 97 },
  finisher: { earLine: 56, center: 92 },
  general: { earLine: 72, center: 96 },
  debugger: { earLine: 63, center: 103 },
  security: { earLine: 54, center: 95 },
  database: { earLine: 57, center: 94 },
  designer: { earLine: 50, center: 102 },
  documentation: { earLine: 51, center: 98 },
  operations: { earLine: 49, center: 95 },
  researcher: { earLine: 56, center: 99 },
  performance: { earLine: 55, center: 97 },
  integrations: { earLine: 56, center: 94 },
  git: { earLine: 40, center: 99 },
  accessibility: { earLine: 47, center: 97 },
  releases: { earLine: 44, center: 94 },
  navigator: { earLine: 46, center: 100 },
  observability: { earLine: 46, center: 96 },
  toolsmith: { earLine: 46, center: 91 },
};

const asPercent = (fraction: number) => `${Math.round(fraction * 1000) / 10}%`;

export function portraitPlacement(persona: string): { width: string; left: string; top: string } {
  const anchor = PORTRAIT_ANCHORS[resolvePersona(persona)];
  return {
    width: asPercent(PORTRAIT_SCALE),
    left: asPercent(0.5 - (PORTRAIT_SCALE * anchor.center) / ART_SIZE),
    top: asPercent(EAR_LINE_IN_FRAME - (PORTRAIT_SCALE * anchor.earLine) / ART_SIZE),
  };
}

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

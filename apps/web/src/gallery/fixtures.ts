import { PERSONAS, type GoblinState } from "../ui/goblin-art";

export const noop = () => undefined;

export type CrewFixture = {
  id: string;
  persona: string;
  state: GoblinState;
  title: string;
  detail?: string;
  goblinName?: string;
  repository?: string;
  harness?: string;
  isLive?: boolean;
};

export const CEO_CREW: CrewFixture = { id: "ceo", persona: "ceo", state: "idle", title: "CEO", detail: "all projects" };

export const CREW: readonly CrewFixture[] = [
  { id: "login", persona: "builder", state: "working", title: "Login tests", goblinName: "Pip", repository: "atlas", harness: "codex" },
  { id: "checkout", persona: "reviewer", state: "waiting", title: "Checkout review", goblinName: "Moss", repository: "shop-api", harness: "claude" },
  { id: "export", persona: "tester", state: "done", title: "Export speed", goblinName: "Fig", repository: "atlas", harness: "pi" },
  { id: "deploy", persona: "operations", state: "thinking", title: "Deploy script", goblinName: "Rook", repository: "shop-api", harness: "gemini" },
];

export const ALL_PERSONAS = PERSONAS;

export const ALL_STATES: readonly { state: GoblinState; label: string }[] = [
  { state: "idle", label: "idle" },
  { state: "thinking", label: "thinking" },
  { state: "working", label: "working" },
  { state: "waiting", label: "waiting" },
  { state: "done", label: "done" },
  { state: "failed", label: "failed" },
  { state: "afk", label: "away" },
  { state: "demon", label: "demon time" },
];

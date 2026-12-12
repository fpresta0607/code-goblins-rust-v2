import type { Persona } from "./goblin-art";

export type NextStep =
  | "new-quest"
  | "classic-workspace"
  | "add-project"
  | "pick-project"
  | "open-terminal"
  | "new-tab"
  | "open-crew"
  | "set-up-phone"
  | "set-up-ceo"
  | "add-variable"
  | "open-connections"
  | "find-file"
  | "open-change"
  | "open-files"
  | "ask-ceo"
  | "message-goblin"
  | "open-agents";

const STEP_LABELS: Readonly<Record<NextStep, string>> = {
  "new-quest": "New quest",
  "classic-workspace": "Classic workspace",
  "add-project": "Add project",
  "pick-project": "Pick project",
  "open-terminal": "Open terminal",
  "new-tab": "New tab",
  "open-crew": "Open crew",
  "set-up-phone": "Set up",
  "set-up-ceo": "Set up",
  "add-variable": "Add variable",
  "open-connections": "Open connections",
  "find-file": "Find file",
  "open-change": "Open change",
  "open-files": "Open files",
  "ask-ceo": "Ask CEO",
  "message-goblin": "Message goblin",
  "open-agents": "Open agents",
};

type EmptyPanel = {
  persona: Persona;
  title: string;
  steps: readonly NextStep[];
};

const PANELS = {
  crew: { persona: "general", title: "Your crew works here", steps: ["new-quest"] },
  quests: { persona: "planner", title: "Quests appear here", steps: ["new-quest"] },
  usage: { persona: "performance", title: "Usage shows here", steps: ["new-quest"] },
  connections: { persona: "integrations", title: "Connections live here", steps: ["classic-workspace"] },
  connectors: { persona: "integrations", title: "Connections live here", steps: ["open-connections"] },
  "command-center": { persona: "ceo", title: "Decisions wait here", steps: ["open-crew"] },
  "no-file-open": { persona: "navigator", title: "Files open here", steps: ["find-file"] },
  "no-files": { persona: "navigator", title: "Files appear here", steps: ["new-quest"] },
  "nothing-open": { persona: "git", title: "Diffs show here", steps: ["open-change", "open-files"] },
  "no-changes": { persona: "git", title: "Changes show here", steps: ["open-files"] },
  "pull-requests": { persona: "git", title: "Pull requests show here", steps: ["add-project"] },
  "merge-train": { persona: "git", title: "Landings line up here", steps: ["new-quest"] },
  issues: { persona: "git", title: "Issues show here", steps: ["add-project"] },
  terminals: { persona: "operations", title: "Terminals open here", steps: ["add-project", "open-terminal"] },
  pages: { persona: "researcher", title: "Pages show here", steps: ["new-tab"] },
  phone: { persona: "accessibility", title: "Your phone connects here", steps: ["set-up-phone"] },
  projects: { persona: "builder", title: "Projects appear here", steps: ["add-project"] },
  "project-gone": { persona: "debugger", title: "Project is gone", steps: ["pick-project"] },
  "goblin-gone": { persona: "debugger", title: "Goblin is gone", steps: ["open-crew"] },
  ceo: { persona: "ceo", title: "Your CEO answers here", steps: ["ask-ceo"] },
  goblin: { persona: "general", title: "Replies show here", steps: ["message-goblin"] },
  "ceo-runner": { persona: "ceo", title: "Your CEO runs here", steps: ["set-up-ceo"] },
  keys: { persona: "security", title: "Keys live here", steps: ["open-agents"] },
  variables: { persona: "toolsmith", title: "Variables live here", steps: ["add-variable"] },
  playbooks: { persona: "documentation", title: "Playbooks save here", steps: ["new-quest"] },
} as const satisfies Record<string, EmptyPanel>;

export type EmptyPanelId = keyof typeof PANELS;

export type NextSteps = Partial<Record<NextStep, () => void>>;

export type EmptyView = { persona: string; title: string; action?: { label: string; onPress: () => void } };

export function emptyPanel(id: EmptyPanelId, handlers: NextSteps = {}): EmptyView {
  const { persona, title, steps }: EmptyPanel = PANELS[id];
  for (const step of steps) {
    const onPress = handlers[step];
    if (onPress) return { persona, title, action: { label: STEP_LABELS[step], onPress } };
  }
  return { persona, title };
}

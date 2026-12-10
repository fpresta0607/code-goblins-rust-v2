import type { Playbook } from "../settings-api";

type StageRole = Playbook["stages"][number]["role"];

/** The goblin a stage's role is drawn as. The role comes from the stage, never from a guess. */
const ROLE_PERSONAS: Readonly<Record<StageRole, string>> = {
  plan: "planner",
  implement: "builder",
  verify: "tester",
  repair: "debugger",
  review: "reviewer",
};

export function playbookPersonas(playbook: Playbook): string[] {
  return playbook.stages.map((stage) => ROLE_PERSONAS[stage.role]);
}

export function playbookDetail(playbook: Playbook): string {
  const count = playbook.stages.length;
  return `${count} ${count === 1 ? "stage" : "stages"}, ${playbook.default_tier} checking`;
}

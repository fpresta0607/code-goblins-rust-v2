import { ROLE_PERSONAS } from "../plan-graph.ts";
import type { Playbook } from "../settings-api";

export function playbookPersonas(playbook: Playbook): string[] {
  return playbook.stages.map((stage) => ROLE_PERSONAS[stage.role]);
}

export function playbookDetail(playbook: Playbook): string {
  const count = playbook.stages.length;
  return `${count} ${count === 1 ? "stage" : "stages"}, ${playbook.default_tier} checking`;
}

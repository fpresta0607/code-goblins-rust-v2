import type { Project, TaskRecord } from "../workspace-api";
import { isQuestInPlay } from "./crew-model.ts";

export type ProjectChoice = { id: string; title: string; detail: string };

export function projectChoices(projects: readonly Project[], tasks: readonly TaskRecord[]): { projects: ProjectChoice[]; quests: ProjectChoice[] } {
  const worktreeIds = new Set(tasks.map((task) => task.worktree_project_id));
  const nameOf = (id: string) => projects.find((project) => project.id === id)?.name ?? id;
  return {
    projects: projects.filter((project) => !worktreeIds.has(project.id)).map((project) => ({ id: project.id, title: project.name, detail: project.cwd })),
    quests: tasks
      .filter((task) => isQuestInPlay(task) && projects.some((project) => project.id === task.worktree_project_id))
      .map((task) => ({ id: task.worktree_project_id, title: task.title, detail: nameOf(task.project_id) })),
  };
}

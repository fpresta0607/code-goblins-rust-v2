import { ApiError } from "../client";
import { usePolled } from "../use-polled";
import type { Chat, CeoBinding, Project, TaskRecord, WorkspaceClient } from "../workspace-api";

const POLL_INTERVAL_MS = 2500;
const NO_PROJECTS: readonly Project[] = [];
const NO_CHATS: readonly Chat[] = [];
const NO_TASKS: readonly TaskRecord[] = [];

type Snapshot = { projects: Project[]; chats: Chat[]; ceo: CeoBinding | null; wakeError: string | null; tasks: TaskRecord[] };

/** The controller's view of projects, conversations, the CEO and quests.
 * One failed read marks the whole snapshot stale rather than mixing ages. */
export function useShellData(api: WorkspaceClient) {
  const snapshot = usePolled<Snapshot>(async (signal) => {
    try {
      const [projects, chats, status, tasks] = await Promise.all([api.projects(signal), api.chats(signal), api.ceoStatus(signal), api.tasks(signal)]);
      return { projects, chats, ceo: status.ceo, wakeError: status.wakeError, tasks };
    } catch (error) {
      if (error instanceof ApiError && error.status === 403) throw new Error("The engine restarted. Reload to reconnect.");
      throw error;
    }
  }, POLL_INTERVAL_MS);

  return {
    projects: snapshot.value?.projects ?? NO_PROJECTS,
    chats: snapshot.value?.chats ?? NO_CHATS,
    ceo: snapshot.value?.ceo ?? null,
    /** Why the controller could not hand the CEO its pending wake. It retries by itself. */
    wakeError: snapshot.value?.wakeError ?? null,
    tasks: snapshot.value?.tasks ?? NO_TASKS,
    isLoaded: snapshot.value !== null,
    isFresh: snapshot.value !== null && snapshot.error === "",
    error: snapshot.error,
    refresh: snapshot.refresh,
  };
}

export type ShellData = ReturnType<typeof useShellData>;

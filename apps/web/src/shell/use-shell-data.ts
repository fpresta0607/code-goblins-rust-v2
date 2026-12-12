import { useRef } from "react";
import { ApiError } from "../client";
import { ownerSessionRefused } from "../owner-session";
import type { ShowsClient } from "../shows-api";
import { usePolled } from "../use-polled";
import type { Chat, CeoBinding, Project, TaskRecord, WorkspaceClient } from "../workspace-api";
import { nextShowFeed, type ShowFeed } from "./shows-model";

export const POLL_INTERVAL_MS = 2500;
const NO_PROJECTS: readonly Project[] = [];
const NO_CHATS: readonly Chat[] = [];
const NO_TASKS: readonly TaskRecord[] = [];

type Snapshot = { projects: Project[]; chats: Chat[]; ceo: CeoBinding | null; wakeError: string | null; tasks: TaskRecord[]; shows: ShowFeed | null };

async function readShowFeed(client: ShowsClient, previous: ShowFeed | null, signal: AbortSignal): Promise<ShowFeed | null> {
  try {
    return nextShowFeed(previous, await client.shows(previous?.lastSeq ?? 0, signal));
  } catch (error) {
    if (error instanceof ApiError && error.status === 404) return null;
    throw error;
  }
}

/** The controller's view of projects, conversations, the CEO and quests.
 * One failed read marks the whole snapshot stale rather than mixing ages. */
export function useShellData(api: WorkspaceClient, showsClient: ShowsClient) {
  const shownFeed = useRef<ShowFeed | null>(null);
  const isServingShows = useRef(true);
  const snapshot = usePolled<Snapshot>(async (signal) => {
    try {
      const [projects, chats, status, tasks, shows] = await Promise.all([
        api.projects(signal),
        api.chats(signal),
        api.ceoStatus(signal),
        api.tasks(signal),
        isServingShows.current ? readShowFeed(showsClient, shownFeed.current, signal) : null,
      ]);
      shownFeed.current = shows;
      isServingShows.current = shows !== null;
      return { projects, chats, ceo: status.ceo, wakeError: status.wakeError, tasks, shows };
    } catch (error) {
      if (error instanceof ApiError && error.status === 403) throw new Error(ownerSessionRefused());
      throw error;
    }
  }, POLL_INTERVAL_MS);

  return {
    projects: snapshot.value?.projects ?? NO_PROJECTS,
    chats: snapshot.value?.chats ?? NO_CHATS,
    ceo: snapshot.value?.ceo ?? null,
    wakeError: snapshot.value?.wakeError ?? null,
    tasks: snapshot.value?.tasks ?? NO_TASKS,
    shows: snapshot.value?.shows ?? null,
    isLoaded: snapshot.value !== null,
    isFresh: snapshot.value !== null && snapshot.error === "",
    error: snapshot.error,
    refresh: snapshot.refresh,
  };
}

export type ShellData = ReturnType<typeof useShellData>;

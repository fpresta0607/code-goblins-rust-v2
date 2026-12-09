import type { Show, ShowPicture, ShowsPage } from "../shows-api.ts";
import type { ChatTurn } from "../workspace-api";

export type ShowFeed = { shows: readonly Show[]; lastSeq: number; isQuiet: boolean };
export type ShowPlacement = { leading: readonly Show[]; afterTurn: ReadonlyMap<string, readonly Show[]> };

export const MAX_OPEN_SHOWS = 3;

export function nextShowFeed(previous: ShowFeed | null, page: ShowsPage | null): ShowFeed | null {
  if (page === null) return null;
  const bySeq = new Map((previous?.shows ?? []).map((show) => [show.seq, show]));
  for (const show of page.shows) if (!bySeq.has(show.seq)) bySeq.set(show.seq, show);
  return {
    shows: [...bySeq.values()].sort((a, b) => a.seq - b.seq),
    lastSeq: Math.max(previous?.lastSeq ?? 0, page.lastSeq),
    isQuiet: page.isQuiet,
  };
}

export function chatShows(feed: ShowFeed | null, isAway: boolean): readonly Show[] {
  if (feed === null || feed.isQuiet || isAway) return [];
  return feed.shows.filter((show) => show.in_chat);
}

export function placeShows(turns: readonly Pick<ChatTurn, "id" | "created_at_ms">[], shows: readonly Show[]): ShowPlacement {
  const leading: Show[] = [];
  const afterTurn = new Map<string, Show[]>();
  for (const show of [...shows].sort((a, b) => a.seq - b.seq)) {
    const newest = turns.filter((turn) => turn.created_at_ms <= show.created_at_ms).at(-1);
    if (!newest) leading.push(show);
    else afterTurn.set(newest.id, [...(afterTurn.get(newest.id) ?? []), show]);
  }
  return { leading, afterTurn };
}

export function isFoldedRun(run: readonly Show[]): boolean {
  return run.length > MAX_OPEN_SHOWS;
}

export function latestPictures(shows: readonly Show[]): ReadonlyMap<string, ShowPicture> {
  const pictures = new Map<string, ShowPicture>();
  for (const show of [...shows].sort((a, b) => a.seq - b.seq)) {
    if (show.piece.kind === "picture") pictures.set(show.chat_id, show.piece.picture);
    if (show.piece.kind === "pair") pictures.set(show.chat_id, show.piece.after);
  }
  return pictures;
}

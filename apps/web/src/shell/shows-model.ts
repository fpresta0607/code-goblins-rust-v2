import type { Show, ShowKind, ShowPicture, ShowsPage } from "../shows-api.ts";
import type { ComposerMode } from "../ui/composer-mode.ts";
import type { ChatTurn } from "../workspace-api";

export type ShowFeed = { shows: readonly Show[]; lastSeq: number; isQuiet: boolean };
export type ShowPlacement = { leading: readonly Show[]; afterTurn: ReadonlyMap<string, readonly Show[]> };
export type SquareFace =
  | { kind: "picture"; picture: ShowPicture }
  | { kind: "progress"; stepsDone: number | null; stepsTotal: number | null; stage: string | null }
  | { kind: "explain"; title: string };

const KIND_NOUNS: Readonly<Record<ShowKind, string>> = {
  picture: "picture",
  pair: "before and after",
  diagram: "diagram",
  chart: "chart",
  change: "change",
  route: "route",
  explain: "explanation",
  progress: "update",
};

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

export function areShowsHeld(mode: ComposerMode): boolean {
  return mode !== "ask";
}

export function chatShows(feed: ShowFeed | null, isHeld: boolean): readonly Show[] {
  if (feed === null || feed.isQuiet || isHeld) return [];
  return feed.shows.filter((show) => show.in_chat);
}

export function goblinShows(feed: ShowFeed | null, chatId: string): readonly Show[] {
  return (feed?.shows ?? []).filter((show) => show.chat_id === chatId);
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

export function showSubject(show: Show): string {
  if (show.piece.kind === "explain") return show.piece.title;
  if (show.caption !== null) return show.caption;
  if (show.piece.kind === "progress") return show.piece.happened;
  return KIND_NOUNS[show.kind];
}

export function explainRequest(show: Show, quest: string | null): string {
  const about = quest ? ` on ${quest}` : "";
  return `Explain in plain words what ${show.goblin} showed${about}: ${showSubject(show)}`;
}

function faceOf(show: Show): SquareFace | null {
  switch (show.piece.kind) {
    case "picture":
      return { kind: "picture", picture: show.piece.picture };
    case "pair":
      return { kind: "picture", picture: show.piece.after };
    case "progress":
      return { kind: "progress", stepsDone: show.piece.stepsDone, stepsTotal: show.piece.stepsTotal, stage: show.stage };
    case "explain":
      return { kind: "explain", title: show.piece.title };
    default:
      return null;
  }
}

export function latestFaces(shows: readonly Show[]): ReadonlyMap<string, SquareFace | null> {
  const faces = new Map<string, SquareFace | null>();
  for (const show of [...shows].sort((a, b) => a.seq - b.seq)) faces.set(show.chat_id, faceOf(show));
  return faces;
}

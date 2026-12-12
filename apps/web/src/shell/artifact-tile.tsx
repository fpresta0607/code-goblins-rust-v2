import { useMemo } from "react";
import { Icon } from "../Icon";
import { turnStreamItems } from "../stream-items";
import { StateLine } from "../ui/state-line";
import { useTurnObservation } from "../use-turn-observation";
import type { ArtifactView } from "../workspace-layout";
import { Artifact } from "./artifact";
import { useShell } from "./shell-context";
import { TileFrame } from "./tile-frame";

export function ArtifactTile({ tileId, view }: { tileId: string; view: ArtifactView }) {
  const { api, chats, isFresh } = useShell();
  const chat = chats.find((candidate) => candidate.id === view.chatId);
  const turn = chat?.turns.find((candidate) => candidate.id === view.turnId) ?? null;
  const { events, error } = useTurnObservation(api, view.chatId, turn);
  const block = useMemo(() => turn && turnStreamItems(turn, events).find((item) => item.id === view.blockId), [turn, events, view.blockId]);
  const part = block?.kind === "artifact" ? block.part : null;
  const title = part?.kind === "widget" ? part.widget.title : "Artifact";
  const isLoading = turn ? events.length === 0 : !isFresh;

  return (
    <TileFrame tileId={tileId} data-feature="artifact" lead={<Icon name="images" />} name={title} heading={<span className="wrap-anywhere">{title}</span>}>
      <div className="min-w-0 p-4 wrap-anywhere">
        {part ? (
          <Artifact part={part} projectId={null} isWide />
        ) : error ? (
          <StateLine kind="error" text={error} />
        ) : isLoading ? (
          <StateLine kind="loading" />
        ) : (
          <StateLine kind="note" text="Artifact unavailable" />
        )}
      </div>
    </TileFrame>
  );
}

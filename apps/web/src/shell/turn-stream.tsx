import { useMemo } from "react";
import { projectOfChat } from "../chat-session";
import { streamBlocks, turnStreamItems } from "../stream-items";
import { useTurnObservation } from "../use-turn-observation";
import type { ChatTurn } from "../workspace-api";
import { useShell } from "./shell-context";
import { StreamBlockView } from "./stream-block-view";
import { StreamNote } from "./stream-note";

type TurnStreamProps = {
  chatId: string;
  turn: ChatTurn;
  pointsToCards: boolean;
  onPickChoice?: (option: string) => void;
};

/** One turn: what the owner asked, then everything its journal reports, in order. */
export function TurnStream({ chatId, turn, pointsToCards, onPickChoice }: TurnStreamProps) {
  const { api, isFresh, chats, projects, tiles } = useShell();
  const projectId = projectOfChat(chats.find((chat) => chat.id === chatId), projects);
  const openFile = projectId === null ? undefined : (path: string) => tiles.open({ kind: "files", projectId, path });
  const { events, error } = useTurnObservation(api, chatId, turn);
  const blocks = useMemo(
    () => streamBlocks(turnStreamItems({ id: turn.id, text: turn.text, state: turn.state, error: turn.error }, events)),
    [turn.id, turn.text, turn.state, turn.error, events],
  );
  // A lost connection never leaves a turn looking busy.
  const shown = isFresh ? blocks : blocks.filter((block) => block.kind !== "working");
  return (
    <>
      {shown.map((block) => (
        <StreamBlockView key={block.id} block={block} pointsToCards={pointsToCards} onPickChoice={onPickChoice} onOpenFile={openFile} />
      ))}
      {error && <StreamNote icon="warning" tone="danger" text={error} />}
    </>
  );
}

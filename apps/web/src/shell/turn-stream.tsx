import { useMemo } from "react";
import { projectOfChat } from "../chat-session";
import { finishedMessage, streamBlocks, turnStreamItems } from "../stream-items";
import { MessageFoot } from "../ui/stream/message-foot";
import { useTurnObservation } from "../use-turn-observation";
import type { ChatTurn } from "../workspace-api";
import { useShell } from "./shell-context";
import { StreamBlockView } from "./stream-block-view";
import { StreamNote } from "./stream-note";

export type Speaker = { persona: string; name: string };

type TurnStreamProps = {
  chatId: string;
  turn: ChatTurn;
  step: string | null;
  speaker: Speaker;
  pointsToCards: boolean;
  onPickChoice?: (option: string) => void;
};

/** One turn: what the owner asked, then everything its journal reports, in order. */
export function TurnStream({ chatId, turn, step, speaker, pointsToCards, onPickChoice }: TurnStreamProps) {
  const { api, isFresh, chats, projects, copyText } = useShell();
  const projectId = projectOfChat(chats.find((chat) => chat.id === chatId), projects);
  const { events, error } = useTurnObservation(api, chatId, turn);
  const { blocks, finished } = useMemo(() => {
    const reported = { owner_report: turn.owner_report, id: turn.id, text: turn.text, state: turn.state, error: turn.error };
    const items = turnStreamItems(reported, events, step);
    return { blocks: streamBlocks(items), finished: finishedMessage(reported, items, events) };
  }, [turn.id, turn.owner_report, turn.text, turn.state, turn.error, events, step]);
  // A lost connection never leaves a turn looking busy.
  const shown = isFresh ? blocks : blocks.filter((block) => block.kind !== "working");
  return (
    <>
      {shown.map((block) => (
        <StreamBlockView key={block.id} block={block} chatId={chatId} turnId={turn.id} pointsToCards={pointsToCards} projectId={projectId} onPickChoice={onPickChoice} />
      ))}
      {finished && <MessageFoot persona={speaker.persona} speaker={speaker.name} finishedAtMs={finished.finishedAtMs} onCopy={(at) => void copyText(finished.text, at)} />}
      {error && <StreamNote icon="warning" tone="danger" text={error} />}
    </>
  );
}

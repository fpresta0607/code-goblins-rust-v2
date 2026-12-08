import { useState } from "react";
import { Icon } from "../Icon";
import type { HelpStartId } from "../ui/help/help-content";
import { HelpPanel } from "../ui/help/help-panel";
import { errorMessage } from "../use-polled";
import { useShell } from "./shell-context";
import { StatusLine } from "./status-line";
import { TileFrame } from "./tile-frame";

/** Help: a question goes to the CEO as a message, and each way to start does what it says. */
export function HelpTile({ tileId }: { tileId: string }) {
  const { api, intents, ceoChat, isFresh, refresh, showCeo, newQuest, openCommandCenter, setMode, tiles } = useShell();
  const [failure, setFailure] = useState("");

  const ask = (chatId: string) => (question: string) => {
    const scope = `help:${chatId}`;
    setFailure("");
    api.enqueueMessage(chatId, { id: intents.operation(scope, { text: question }), text: question }).then(
      () => {
        intents.complete(scope);
        refresh();
        showCeo();
      },
      (error: unknown) => setFailure(errorMessage(error)),
    );
  };
  const start = (id: HelpStartId) => {
    if (id === "quest") newQuest();
    if (id === "card") openCommandCenter();
    if (id === "away") setMode("away");
    if (id === "tile") tiles.openLauncher(tileId);
  };

  return (
    <TileFrame tileId={tileId} lead={<Icon name="spark" />} name="Help">
      {failure && <StatusLine tone="danger" text={failure} className="px-4 pt-2" />}
      <HelpPanel onAsk={ceoChat && isFresh ? ask(ceoChat.id) : undefined} onStart={start} />
    </TileFrame>
  );
}

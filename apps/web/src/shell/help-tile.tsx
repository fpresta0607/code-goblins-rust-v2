import { useState } from "react";
import { withSendKeys } from "../composer-preferences";
import { Icon } from "../Icon";
import { HELP_KEYS, type HelpStartId } from "../ui/help/help-content";
import { HelpPanel } from "../ui/help/help-panel";
import { errorMessage } from "../use-polled";
import { isCeoRunning } from "./first-run-cards";
import { useShell } from "./shell-context";
import { StatusLine } from "./status-line";
import { TileFrame } from "./tile-frame";
import { useComposerPreferences } from "./use-composer-preferences";

export function HelpTile({ tileId }: { tileId: string }) {
  const { api, intents, ceoChat, crewSources, isFresh, refresh, showHome, isPhone, newQuest, openCommandCenter, away, tiles, moveTour, openIdea } = useShell();
  const [failure, setFailure] = useState("");
  const sendKeys = useComposerPreferences();

  const ask = (chatId: string) => (question: string) => {
    const scope = `help:${chatId}`;
    setFailure("");
    api.enqueueMessage(chatId, { id: intents.operation(scope, { text: question }), text: question }).then(
      () => {
        intents.complete(scope);
        refresh();
        newQuest();
      },
      (error: unknown) => setFailure(errorMessage(error)),
    );
  };
  const start = (id: HelpStartId) => {
    if (id === "quest") newQuest();
    if (id === "card") openCommandCenter();
    if (id === "away") away.turnOn();
    if (id === "tile") tiles.openLauncher(tileId);
  };
  const startTour = () => {
    moveTour("start");
    if (!isPhone) showHome();
  };

  return (
    <TileFrame tileId={tileId} data-feature="help" lead={<Icon name="spark" />} name="Help">
      {failure && <StatusLine tone="danger" text={failure} className="px-4 pt-2" />}
      <HelpPanel
        onAsk={ceoChat && isFresh ? ask(ceoChat.id) : undefined}
        onTour={isCeoRunning(crewSources.ceo, ceoChat) ? startTour : undefined}
        onIdea={openIdea}
        onStart={start}
        keys={withSendKeys(HELP_KEYS, sendKeys)}
      />
    </TileFrame>
  );
}

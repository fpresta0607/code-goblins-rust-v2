import { useMemo } from "react";
import { chatContext } from "../chat-usage";
import { Icon } from "../Icon";
import { monthName, monthOf } from "../ui/figure-format";
import { UsageLive } from "../ui/usage/usage-live";
import { memberForChat, nameOrRole } from "./crew-model";
import { useShell } from "./shell-context";
import { TileFrame } from "./tile-frame";

export function UsageTile({ tileId, chatId }: { tileId: string; chatId: string | null }) {
  const { token, chats, crewSources, tiles, newQuest } = useShell();
  const contexts = useMemo(
    () =>
      chats.flatMap((chat) => {
        const member = memberForChat(chat.id, crewSources);
        const context = member && chatContext({ chatId: chat.id, quest: member.title, goblinName: nameOrRole(member), persona: member.persona }, chat.usage, chat.compaction);
        return context ? [context] : [];
      }),
    [chats, crewSources],
  );
  return (
    <TileFrame tileId={tileId} data-feature="usage" lead={<Icon name="gauge" />} name="Usage" detail={monthName(monthOf(Date.now()))}>
      <UsageLive token={token} chatContexts={contexts} openChatId={chatId ?? undefined} steps={{ "new-quest": newQuest }} onBack={tiles.backFrom(tileId)} />
    </TileFrame>
  );
}

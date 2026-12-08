import { useMemo } from "react";
import { chatContext } from "../chat-usage";
import { Icon } from "../Icon";
import { monthName, monthOf } from "../ui/figure-format";
import { UsageLive } from "../ui/usage/usage-live";
import { memberForChat } from "./crew-model";
import { useShell } from "./shell-context";
import { TileFrame } from "./tile-frame";

/** What has been used this month, then how full each conversation's context is.
 * The engine reports each context on its chat record, so those are read from there. */
export function UsageTile({ tileId, chatId }: { tileId: string; chatId: string | null }) {
  const { token, chats, crewSources } = useShell();
  const contexts = useMemo(
    () =>
      chats.flatMap((chat) => {
        const member = memberForChat(chat.id, crewSources);
        const context = member && chatContext({ chatId: chat.id, quest: member.title, goblinName: member.roleName, persona: member.persona }, chat.usage);
        return context ? [context] : [];
      }),
    [chats, crewSources],
  );
  return (
    <TileFrame tileId={tileId} lead={<Icon name="gauge" />} name="Usage" detail={monthName(monthOf(Date.now()))}>
      <UsageLive token={token} chatContexts={contexts} openChatId={chatId ?? undefined} />
    </TileFrame>
  );
}

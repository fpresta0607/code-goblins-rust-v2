import { projectOfChat } from "../chat-session";
import type { Show as ShowRecord } from "../shows-api";
import { Show } from "../ui/stream/show";
import { ShowChange } from "../ui/stream/show-change";
import { ShowPair } from "../ui/stream/show-pair";
import { Artifact } from "./artifact";
import { memberForChat } from "./crew-model";
import { FetchedShowPicture } from "./fetched-show-picture";
import { useShell } from "./shell-context";

export function ShowView({ show }: { show: ShowRecord }) {
  const { crewSources, chats, projects, tiles, openGoblin } = useShell();
  const member = memberForChat(show.chat_id, crewSources);
  const open = member ? () => openGoblin(show.chat_id) : undefined;
  const projectId = projectOfChat(chats.find((chat) => chat.id === show.chat_id), projects);
  const { piece } = show;
  return (
    <Show line={show.line} persona={member?.persona ?? "general"} goblinName={show.goblin} quest={member?.title ?? null} caption={show.caption} onOpenGoblin={open}>
      {piece.kind === "picture" && <FetchedShowPicture picture={piece.picture} alt={show.caption} onOpen={open} />}
      {piece.kind === "pair" && (
        <ShowPair
          before={<FetchedShowPicture picture={piece.before} alt={show.caption} label="Before" onOpen={open} />}
          after={<FetchedShowPicture picture={piece.after} alt={show.caption} label="After" onOpen={open} />}
        />
      )}
      {piece.kind === "widget" && <Artifact widget={piece.widget} projectId={null} />}
      {piece.kind === "change" && (
        <ShowChange
          path={piece.change.path}
          added={piece.change.added}
          removed={piece.change.removed}
          rows={piece.change.lines}
          onOpen={projectId === null ? undefined : () => tiles.open({ kind: "files", projectId, path: piece.change.path })}
        />
      )}
    </Show>
  );
}
